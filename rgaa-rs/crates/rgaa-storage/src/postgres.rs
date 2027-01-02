use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rgaa_core::eaa_approbation::EvenementEaa;
use rgaa_core::{AuditBundle, AuditResult, AuditRun, ReviewDecision};
use serde_json::Value;
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::Executor;
use std::time::Duration;
use uuid::Uuid;

use crate::repository::compute_bundle_hash;
use crate::{
    legacy_org_id, AuditSummary, EaaDossierArchive, ResearchClusterRow, ResearchObservationRow,
    ResearchPlanRow, Storage, StorageError,
};

/// Max simultaneous connections in the pool. Sized for the batch operating
/// point (#42: 8 concurrent audits) plus headroom for `save_audit_log` and
/// admin/listing calls sharing the pool, without dedicating a whole
/// connection to every one of the 8.
const MAX_POOL_CONNECTIONS: u32 = 10;
/// How long a caller waits for a free connection before giving up loudly
/// instead of queueing indefinitely under a connection-pool burst.
const POOL_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);
/// Cap each statement at 30 seconds so one query cannot hold a pooled connection indefinitely.
const STATEMENT_TIMEOUT_SQL: &str = "SET statement_timeout = 30000";

pub struct PostgresStorage {
    pub(crate) pool: PgPool,
}

impl PostgresStorage {
    async fn insert_reviews(
        &self,
        org_id: Uuid,
        reviews: Vec<(Uuid, &ReviewDecision)>,
    ) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        for (id, decision) in reviews {
            let data = serde_json::to_value(decision)?;
            sqlx::query(
                "INSERT INTO review_decisions (id, org_id, account, evidence_digest, control_version, signature, decision, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, NOW())",
            )
            .bind(id)
            .bind(org_id)
            .bind(decision.account.as_deref())
            .bind(decision.evidence_digest.as_deref())
            .bind(decision.control_version.as_deref())
            .bind(decision.signature.as_deref())
            .bind(data)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn new(database_url: &str) -> Result<Self, StorageError> {
        let pool = PgPoolOptions::new()
            .max_connections(MAX_POOL_CONNECTIONS)
            .acquire_timeout(POOL_ACQUIRE_TIMEOUT)
            .after_connect(|conn, _meta| {
                Box::pin(async move {
                    conn.execute(STATEMENT_TIMEOUT_SQL).await?;
                    Ok(())
                })
            })
            .connect(database_url)
            .await?;

        // Single schema source: migrations/001 (the union of legacy /audit
        // columns and every /v1 table/column). Replaces the old inline DDL
        // that created only `audits`+`audit_logs` and left /v1 500-ing.
        // Two processes migrating a fresh database at once (tests, a rolling
        // deploy) can deadlock: Postgres aborts one with 40P01 and the other
        // completes, so the loser retries and finds the migrations applied.
        let mut attempt = 0;
        loop {
            match sqlx::migrate!("./migrations").run(&pool).await {
                Err(sqlx::migrate::MigrateError::Execute(sqlx::Error::Database(e)))
                    if e.code().as_deref() == Some("40P01") && attempt < 5 =>
                {
                    attempt += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(200 * attempt)).await;
                }
                result => break result?,
            }
        }

        Ok(Self { pool })
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Wraps an already-migrated pool, e.g. one whose connections run as a
    /// restricted role. Does not run migrations.
    #[must_use]
    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// Listing-only projection: never selects the `data` JSONB column, which
/// holds the whole `AuditResult` (every page, finding, and violation) —
/// `list_audits` only ever needed the summary fields already in
/// `AuditSummary`, so reading `data` on every row was pure waste that grows
/// with the number of audits listed, not just the number of pages shown.
#[derive(sqlx::FromRow)]
struct AuditSummaryDbRow {
    id: String,
    url: String,
    taux_global: f64,
    etat_conformite: String,
    created_at: DateTime<Utc>,
}

/// Hard ceiling on `list_audits`' page size, regardless of what a caller
/// requests, so listing stays fast even at thousands of audits.
const MAX_LIST_PAGE_SIZE: usize = 200;

/// Under row-level security an `ON CONFLICT DO UPDATE` that hits another
/// organization's (invisible) audit row fails with `insufficient_privilege`
/// instead of matching nothing. Callers report it as `NotFound`, exactly like
/// the explicit owner check does, so the owner stays private.
fn rls_denied(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Database(db) if db.code().as_deref() == Some("42501"))
}

/// An account id that is unknown or owned by another organization violates the
/// composite `(org_id, compte_id)` FK. Report it as `NotFound` (a 404, without
/// revealing the owner) instead of a generic database error (a 500).
fn compte_fk_error(error: sqlx::Error, compte_id: Option<Uuid>) -> StorageError {
    match (&error, compte_id) {
        (sqlx::Error::Database(db), Some(compte_id))
            if db.is_foreign_key_violation()
                && db.constraint().is_some_and(|c| c.ends_with("_compte")) =>
        {
            StorageError::NotFound(compte_id.to_string())
        }
        _ => error.into(),
    }
}

/// The one `AuditResult` → `AuditBundle` mapping, shared with the Local store
/// (NF-U2, #1142): an audit that cannot be represented as a bundle is refused.
fn audit_bundle(audit: &AuditResult) -> Result<AuditBundle, StorageError> {
    AuditBundle::try_from(audit.clone()).map_err(|e| StorageError::InvalidBundle(e.to_string()))
}

/// Reads an `audits.data` value back as a bundle: `put_bundle` stores a bundle,
/// `save_audit` an `AuditResult`, and both go through the same mapping (NF-U2,
/// #1142). Shared with the signing routes, which hash the raw `data` itself.
pub fn bundle_depuis_data(data: serde_json::Value) -> Result<AuditBundle, StorageError> {
    match serde_json::from_value::<AuditBundle>(data.clone()) {
        Ok(bundle) => Ok(bundle),
        Err(_) => audit_bundle(&serde_json::from_value(data)?),
    }
}

/// Writes the `findings` rows of a freshly inserted audit, in its transaction,
/// with the same columns as `put_bundle_for_org`. Checkpoints are skipped:
/// the mapping from an `AuditResult` never produces any.
async fn insert_bundle_findings(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    org_id: Uuid,
    compte_id: Option<Uuid>,
    audit_id: &str,
    bundle: &AuditBundle,
) -> Result<(), StorageError> {
    for finding in &bundle.findings {
        sqlx::query("INSERT INTO findings (id,audit_id,finding_id,rule,criterion_id,url,target,component_path,status,severity,fingerprint,evidence_kind,evidence_hash,source,details,org_id,compte_id,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,NOW())")
            .bind(Uuid::new_v4()).bind(audit_id).bind(&finding.id).bind(&finding.rule)
            .bind(finding.criterion_id.as_ref().map(|id| id.finding_wire_id().into_owned()))
            .bind(&finding.url).bind(&finding.target).bind(&finding.component_path)
            .bind(format!("{:?}", finding.status)).bind(&finding.severity)
            .bind(rgaa_core::FindingFingerprint::from_finding(finding))
            .bind(finding.evidence.iter().map(|e| e.kind.clone()).collect::<Vec<_>>())
            .bind(finding.evidence.iter().map(|e| e.hash.clone()).collect::<Vec<_>>())
            .bind(&finding.source).bind(serde_json::to_value(&finding.details)?).bind(org_id).bind(compte_id)
            .execute(&mut **tx).await?;
    }
    Ok(())
}

#[async_trait]
impl Storage for PostgresStorage {
    // Unscoped callers (orchestrator, CLI, MCP) keep their old behaviour:
    // they read and write the legacy organization, not every organization.
    async fn save_audit(&self, audit: &AuditResult) -> Result<String, StorageError> {
        self.save_audit_for_org(legacy_org_id(), audit).await
    }

    async fn get_audit(&self, id: &str) -> Result<Option<AuditResult>, StorageError> {
        self.get_audit_for_org(legacy_org_id(), id).await
    }

    async fn list_audits(
        &self,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<AuditSummary>, StorageError> {
        self.list_audits_for_org(legacy_org_id(), limit, offset)
            .await
    }

    async fn delete_audit(&self, id: &str) -> Result<(), StorageError> {
        self.delete_audit_for_org(legacy_org_id(), id).await
    }

    async fn save_audit_log(
        &self,
        audit_id: &str,
        action: &str,
        details: Option<Value>,
    ) -> Result<String, StorageError> {
        let id = Uuid::new_v4().to_string();
        sqlx::query(
            r#"
            INSERT INTO audit_logs (id, audit_id, action, timestamp, details)
            VALUES ($1, $2, $3, NOW(), $4)
            "#,
        )
        .bind(&id)
        .bind(audit_id)
        .bind(action)
        .bind(details)
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    fn pool(&self) -> &PgPool {
        &self.pool
    }

    async fn put_bundle(&self, bundle: &AuditBundle) -> Result<(), StorageError> {
        self.put_bundle_for_org(legacy_org_id(), bundle).await
    }

    async fn get_bundle_by_audit_id(
        &self,
        audit_id: &str,
    ) -> Result<Option<AuditBundle>, StorageError> {
        self.get_bundle_for_org(legacy_org_id(), audit_id).await
    }

    async fn page_reviews(
        &self,
        org_id: Uuid,
        digests: &[String],
    ) -> Result<Vec<ReviewDecision>, StorageError> {
        let rows = sqlx::query_scalar::<_, Value>(
            "SELECT decision FROM review_decisions WHERE org_id = $1 AND evidence_digest = ANY($2) AND decision->>'geste' IS NOT NULL ORDER BY created_at DESC, id DESC"
        ).bind(org_id).bind(digests).fetch_all(&self.pool).await?;
        rows.into_iter()
            .map(|row| Ok(serde_json::from_value(row)?))
            .collect()
    }

    async fn save_review_decision(
        &self,
        org_id: Uuid,
        decision: &ReviewDecision,
    ) -> Result<Uuid, StorageError> {
        let id = Uuid::new_v4();
        self.insert_reviews(org_id, vec![(id, decision)]).await?;
        Ok(id)
    }

    async fn review_decision_by_signature(
        &self,
        org_id: Uuid,
        signature: &str,
    ) -> Result<Option<ReviewDecision>, StorageError> {
        let row = sqlx::query_scalar::<_, Value>(
            "SELECT decision FROM review_decisions WHERE org_id = $1 AND signature = $2 ORDER BY created_at, id LIMIT 1",
        )
        .bind(org_id)
        .bind(signature)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(serde_json::from_value).transpose()?)
    }

    async fn save_page_reviews(
        &self,
        org_id: Uuid,
        decisions: &[ReviewDecision],
    ) -> Result<(), StorageError> {
        self.insert_reviews(
            org_id,
            decisions.iter().map(|d| (Uuid::new_v4(), d)).collect(),
        )
        .await
    }

    async fn save_audit_for_org(
        &self,
        org_id: Uuid,
        audit: &AuditResult,
    ) -> Result<String, StorageError> {
        let audit_uuid =
            Uuid::parse_str(&audit.audit_id).map_err(|_| StorageError::InvalidAuditId)?;
        let id = audit_uuid.to_string();

        let data = serde_json::to_value(audit)?;
        let bundle = audit_bundle(audit)?;
        let mut tx = self.tenant_tx(org_id).await?;
        let written = sqlx::query(
            r#"
            INSERT INTO audits (id, url, data, taux_global, etat_conformite, schema_version, audit_id, config, org_id, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $1, $7, $8, NOW(), NOW())
            ON CONFLICT (id) DO NOTHING
            "#,
        )
        .bind(&id)
        .bind(&audit.url)
        .bind(&data)
        .bind(audit.taux_global)
        .bind(&audit.etat_conformite)
        .bind(&bundle.schema_version)
        .bind(serde_json::to_value(&bundle.config)?)
        .bind(org_id)
        .execute(&mut *tx)
        .await?;
        if written.rows_affected() == 1 {
            insert_bundle_findings(&mut tx, org_id, None, &id, &bundle).await?;
        }
        tx.commit().await?;

        if written.rows_affected() == 0 {
            return match self.get_audit_for_org(org_id, &id).await? {
                None => Err(StorageError::NotFound(id)),
                Some(existing) => {
                    if serde_json::to_value(existing)? == data {
                        Ok(id)
                    } else {
                        Err(StorageError::Conflict(id))
                    }
                }
            };
        }

        Ok(id)
    }

    async fn save_audit_for_org_and_compte(
        &self,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        audit: &AuditResult,
    ) -> Result<String, StorageError> {
        let audit_uuid =
            Uuid::parse_str(&audit.audit_id).map_err(|_| StorageError::InvalidAuditId)?;
        let id = audit_uuid.to_string();
        let data = serde_json::to_value(audit)?;
        let bundle = audit_bundle(audit)?;
        let mut tx = self.tenant_tx(org_id).await?;
        let written = sqlx::query(
            "INSERT INTO audits (id, url, data, taux_global, etat_conformite, schema_version, audit_id, config, org_id, compte_id, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $1, $7, $8, $9, NOW(), NOW()) ON CONFLICT (id) DO NOTHING",
        )
        .bind(&id).bind(&audit.url).bind(&data).bind(audit.taux_global)
        .bind(&audit.etat_conformite).bind(&bundle.schema_version)
        .bind(serde_json::to_value(&bundle.config)?).bind(org_id).bind(compte_id)
        .execute(&mut *tx).await
        .map_err(|e| compte_fk_error(e, compte_id))?;
        if written.rows_affected() == 0 {
            let existing: Option<(Option<Uuid>, sqlx::types::Json<Value>)> = sqlx::query_as(
                "SELECT compte_id, data FROM audits WHERE id = $1 AND org_id = $2 FOR UPDATE",
            )
            .bind(&id)
            .bind(org_id)
            .fetch_optional(&mut *tx)
            .await?;
            return match existing {
                None => Err(StorageError::NotFound(id)),
                Some((stored_compte, sqlx::types::Json(stored_data)))
                    if stored_compte == compte_id && stored_data == data =>
                {
                    tx.commit().await?;
                    Ok(id)
                }
                Some(_) => Err(StorageError::Conflict(id)),
            };
        }
        insert_bundle_findings(&mut tx, org_id, compte_id, &id, &bundle).await?;
        tx.commit().await?;
        Ok(id)
    }

    async fn update_audit_run_for_org_and_compte(
        &self,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        audit_id: &str,
        audit_run: &AuditRun,
    ) -> Result<(), StorageError> {
        let id = Uuid::parse_str(audit_id)
            .map_err(|_| StorageError::InvalidAuditId)?
            .to_string();
        let run = serde_json::to_value(audit_run)?;
        let mut tx = self.tenant_tx(org_id).await?;
        let updated = sqlx::query(
            "UPDATE audits SET data = jsonb_set(data, '{audit_run}', $1, true), updated_at = NOW() WHERE id = $2 AND org_id = $3 AND compte_id IS NOT DISTINCT FROM $4",
        )
        .bind(run)
        .bind(&id)
        .bind(org_id)
        .bind(compte_id)
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(StorageError::NotFound(id));
        }
        tx.commit().await?;
        Ok(())
    }

    async fn get_audit_for_org(
        &self,
        org_id: Uuid,
        id: &str,
    ) -> Result<Option<AuditResult>, StorageError> {
        let Ok(id) = Uuid::parse_str(id) else {
            return Ok(None);
        };
        let id = id.to_string();
        let mut tx = self.tenant_tx(org_id).await?;
        let row: Option<(sqlx::types::Json<AuditResult>,)> =
            sqlx::query_as("SELECT data FROM audits WHERE id = $1 AND org_id = $2")
                .bind(&id)
                .bind(org_id)
                .fetch_optional(&mut *tx)
                .await?;
        Ok(row.map(|(data,)| data.0))
    }

    async fn audit_compte_for_org(
        &self,
        org_id: Uuid,
        id: &str,
    ) -> Result<Option<Option<Uuid>>, StorageError> {
        let mut tx = self.tenant_tx(org_id).await?;
        let row: Option<(Option<Uuid>,)> =
            sqlx::query_as("SELECT compte_id FROM audits WHERE id = $1 AND org_id = $2")
                .bind(id)
                .bind(org_id)
                .fetch_optional(&mut *tx)
                .await?;
        Ok(row.map(|(compte_id,)| compte_id))
    }

    async fn list_audits_for_org(
        &self,
        org_id: Uuid,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<AuditSummary>, StorageError> {
        let limit = limit.clamp(1, MAX_LIST_PAGE_SIZE);
        let offset = offset.min(i64::MAX as usize);
        let mut tx = self.tenant_tx(org_id).await?;
        let rows: Vec<AuditSummaryDbRow> = sqlx::query_as(
            r#"
            SELECT id, url, taux_global, etat_conformite, created_at
            FROM audits
            WHERE org_id = $1
            ORDER BY created_at DESC, id DESC
            LIMIT $2 OFFSET $3
            "#,
        )
        .bind(org_id)
        .bind(limit as i64)
        .bind(offset as i64)
        .fetch_all(&mut *tx)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| AuditSummary {
                id: r.id,
                url: r.url,
                taux_global: r.taux_global,
                etat_conformite: r.etat_conformite,
                created_at: r.created_at,
            })
            .collect())
    }

    async fn list_audits_for_comptes(
        &self,
        org_id: Uuid,
        comptes: &[Uuid],
        limit: usize,
        offset: usize,
    ) -> Result<Vec<AuditSummary>, StorageError> {
        let mut tx = self.tenant_tx(org_id).await?;
        let rows: Vec<AuditSummaryDbRow> = sqlx::query_as(
            "SELECT id, url, taux_global, etat_conformite, created_at FROM audits WHERE org_id = $1 AND compte_id = ANY($2) ORDER BY created_at DESC, id DESC LIMIT $3 OFFSET $4"
        ).bind(org_id).bind(comptes).bind(limit.clamp(1, MAX_LIST_PAGE_SIZE) as i64).bind(offset.min(i64::MAX as usize) as i64).fetch_all(&mut *tx).await?;
        Ok(rows
            .into_iter()
            .map(|r| AuditSummary {
                id: r.id,
                url: r.url,
                taux_global: r.taux_global,
                etat_conformite: r.etat_conformite,
                created_at: r.created_at,
            })
            .collect())
    }

    async fn delete_audit_for_org(&self, org_id: Uuid, id: &str) -> Result<(), StorageError> {
        let mut tx = self.tenant_tx(org_id).await?;
        let owner: Option<(Uuid,)> =
            sqlx::query_as("SELECT org_id FROM audits WHERE id = $1 AND org_id = $2 FOR UPDATE")
                .bind(id)
                .bind(org_id)
                .fetch_optional(&mut *tx)
                .await?;
        if owner.is_none() {
            return Err(StorageError::NotFound(id.to_string()));
        }
        // FKs would cascade the children, but doing it explicitly keeps the
        // delete a single auditable transaction and also covers rows written
        // before the FK existed.
        for statement in [
            "DELETE FROM findings WHERE audit_id = $1 AND org_id = $2",
            "DELETE FROM checkpoints WHERE audit_id = $1 AND org_id = $2",
            "DELETE FROM audit_bundle_versions WHERE audit_id = $1 AND org_id = $2",
            "DELETE FROM audit_logs WHERE audit_id = $1 AND org_id = $2",
        ] {
            sqlx::query(statement)
                .bind(id)
                .bind(org_id)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("DELETE FROM audits WHERE id = $1 AND org_id = $2")
            .bind(id)
            .bind(org_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn put_bundle_for_org(
        &self,
        org_id: Uuid,
        bundle: &AuditBundle,
    ) -> Result<(), StorageError> {
        let mut tx = self.tenant_tx(org_id).await?;

        // Refuse to let another organization take over an existing audit id.
        // Reporting it as NotFound keeps the id's owner private.
        let owner: Option<(Uuid,)> =
            sqlx::query_as("SELECT org_id FROM audits WHERE id = $1 FOR UPDATE")
                .bind(&bundle.audit_id)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some((owner,)) = owner {
            if owner != org_id {
                return Err(StorageError::NotFound(bundle.audit_id.clone()));
            }
        }

        let passed = bundle.summary.passed;
        let failed = bundle.summary.failed;
        let total_checked = passed as f64 + failed as f64;
        let taux_global = if total_checked > 0.0 {
            (passed as f64 / total_checked) * 100.0
        } else {
            0.0
        };
        // A bundle's `audit_complete` covers automatic verdicts only. The
        // server has not verified every human decision and its evidence.
        let etat_conformite = "incomplet";

        let written = sqlx::query(
            r#"
            INSERT INTO audits (id, url, data, taux_global, etat_conformite, schema_version, audit_id, config, org_id, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, NOW(), NOW())
            ON CONFLICT (id) DO UPDATE SET
                url = EXCLUDED.url,
                data = EXCLUDED.data,
                taux_global = EXCLUDED.taux_global,
                etat_conformite = EXCLUDED.etat_conformite,
                audit_id = EXCLUDED.audit_id,
                schema_version = EXCLUDED.schema_version,
                config = EXCLUDED.config,
                updated_at = NOW()
            WHERE audits.org_id = EXCLUDED.org_id
            "#,
        )
        .bind(&bundle.audit_id)
        .bind(&bundle.url)
        .bind(serde_json::to_value(bundle)?)
        .bind(taux_global)
        .bind(etat_conformite)
        .bind(&bundle.schema_version)
        .bind(&bundle.audit_id)
        .bind(serde_json::to_value(&bundle.config)?)
        .bind(org_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            if rls_denied(&e) {
                StorageError::NotFound(bundle.audit_id.clone())
            } else {
                e.into()
            }
        })?;
        if written.rows_affected() == 0 {
            return Err(StorageError::NotFound(bundle.audit_id.clone()));
        }

        let finding_ids: Vec<String> = bundle.findings.iter().map(|f| f.id.clone()).collect();
        for finding in &bundle.findings {
            sqlx::query(
                r#"
                INSERT INTO findings (id, audit_id, finding_id, rule, criterion_id, url, target, component_path, status, severity, fingerprint, evidence_kind, evidence_hash, source, details, org_id, created_at)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, NOW())
                ON CONFLICT (audit_id, finding_id) DO UPDATE SET
                    rule = EXCLUDED.rule,
                    criterion_id = EXCLUDED.criterion_id,
                    url = EXCLUDED.url,
                    target = EXCLUDED.target,
                    component_path = EXCLUDED.component_path,
                    status = EXCLUDED.status,
                    severity = EXCLUDED.severity,
                    fingerprint = EXCLUDED.fingerprint,
                    evidence_kind = EXCLUDED.evidence_kind,
                    evidence_hash = EXCLUDED.evidence_hash,
                    source = EXCLUDED.source,
                    details = EXCLUDED.details
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(&bundle.audit_id)
            .bind(&finding.id)
            .bind(&finding.rule)
            .bind(
                finding
                    .criterion_id
                    .as_ref()
                    .map(|id| id.finding_wire_id().into_owned()),
            )
            .bind(&finding.url)
            .bind(&finding.target)
            .bind(&finding.component_path)
            .bind(format!("{:?}", finding.status))
            .bind(&finding.severity)
            .bind(rgaa_core::FindingFingerprint::from_finding(finding))
            .bind(finding.evidence.iter().map(|e| e.kind.clone()).collect::<Vec<_>>())
            .bind(finding.evidence.iter().map(|e| e.hash.clone()).collect::<Vec<_>>())
            .bind(&finding.source)
            .bind(serde_json::to_value(&finding.details)?)
            .bind(org_id)
            .execute(&mut *tx)
            .await?;
        }
        // A replacement bundle is authoritative: children absent from it must
        // not survive as stale evidence. Done in the same transaction as the
        // upsert so a partial write can never be observed.
        sqlx::query(
            "DELETE FROM findings WHERE audit_id = $1 AND org_id = $2 AND NOT (finding_id = ANY($3))",
        )
        .bind(&bundle.audit_id)
        .bind(org_id)
        .bind(&finding_ids)
        .execute(&mut *tx)
        .await?;

        let checkpoint_ids: Vec<String> = bundle
            .checkpoints
            .iter()
            .map(|c| c.checkpoint_id.clone())
            .collect();
        for checkpoint in &bundle.checkpoints {
            sqlx::query(
                r#"
                INSERT INTO checkpoints (id, audit_id, checkpoint_id, criterion_id, status, evidence, summary, org_id, created_at)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, NOW())
                ON CONFLICT (audit_id, checkpoint_id) DO UPDATE SET
                    criterion_id = EXCLUDED.criterion_id,
                    status = EXCLUDED.status,
                    evidence = EXCLUDED.evidence,
                    summary = EXCLUDED.summary
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(&bundle.audit_id)
            .bind(&checkpoint.checkpoint_id)
            .bind(&checkpoint.criterion_id)
            .bind(format!("{:?}", checkpoint.status))
            .bind(serde_json::to_value(&checkpoint.evidence)?)
            .bind(&checkpoint.summary)
            .bind(org_id)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query(
            "DELETE FROM checkpoints WHERE audit_id = $1 AND org_id = $2 AND NOT (checkpoint_id = ANY($3))",
        )
        .bind(&bundle.audit_id)
        .bind(org_id)
        .bind(&checkpoint_ids)
        .execute(&mut *tx)
        .await?;

        // Bundle versions are history, not children to prune: each upload
        // appends one, keyed by (audit_id, version).
        let _version = sqlx::query_scalar::<_, i32>(
            r#"
            INSERT INTO audit_bundle_versions (id, audit_id, version, bundle_hash, schema_version, org_id, uploaded_at)
            VALUES ($1, $2, COALESCE((SELECT MAX(version) FROM audit_bundle_versions WHERE audit_id = $2 AND org_id = $5), 0) + 1, $3, $4, $5, NOW())
            ON CONFLICT (audit_id, version) DO NOTHING
            RETURNING version
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(&bundle.audit_id)
        .bind(compute_bundle_hash(bundle)?)
        .bind(&bundle.schema_version)
        .bind(org_id)
        .fetch_optional(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(())
    }

    async fn put_bundle_for_org_and_compte(
        &self,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        bundle: &AuditBundle,
    ) -> Result<(), StorageError> {
        // The account FK is composite (org_id, compte_id), so PostgreSQL rejects
        // cross-organization account ids atomically with the bundle transaction.
        let mut tx = self.tenant_tx(org_id).await?;
        // Same guard as `put_bundle_for_org`: another organization must not
        // reach (or overwrite the children of) an existing audit id.
        let owner: Option<(Uuid,)> =
            sqlx::query_as("SELECT org_id FROM audits WHERE id = $1 FOR UPDATE")
                .bind(&bundle.audit_id)
                .fetch_optional(&mut *tx)
                .await?;
        if owner.is_some_and(|(owner,)| owner != org_id) {
            return Err(StorageError::NotFound(bundle.audit_id.clone()));
        }
        let data = serde_json::to_value(bundle)?;
        let passed = bundle.summary.passed;
        let failed = bundle.summary.failed;
        let total = passed as f64 + failed as f64;
        let taux = if total > 0.0 {
            passed as f64 / total * 100.0
        } else {
            0.0
        };
        let written = sqlx::query("INSERT INTO audits (id, url, data, taux_global, etat_conformite, schema_version, audit_id, config, org_id, compte_id, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,NOW(),NOW()) ON CONFLICT (id) DO UPDATE SET url=EXCLUDED.url, data=EXCLUDED.data, taux_global=EXCLUDED.taux_global, etat_conformite=EXCLUDED.etat_conformite, audit_id=EXCLUDED.audit_id, schema_version=EXCLUDED.schema_version, config=EXCLUDED.config, updated_at=NOW() WHERE audits.org_id=EXCLUDED.org_id AND audits.compte_id IS NOT DISTINCT FROM EXCLUDED.compte_id")
            .bind(&bundle.audit_id).bind(&bundle.url).bind(data).bind(taux).bind("incomplet")
            .bind(&bundle.schema_version).bind(&bundle.audit_id).bind(serde_json::to_value(&bundle.config)?)
            .bind(org_id).bind(compte_id).execute(&mut *tx).await
            .map_err(|e| {
                if rls_denied(&e) {
                    StorageError::NotFound(bundle.audit_id.clone())
                } else {
                    compte_fk_error(e, compte_id)
                }
            })?;
        // The owner is this organization (checked above), so a refused upsert
        // means the audit is already attached to another account (or none):
        // reassigning it would split its children from the audit row.
        if written.rows_affected() == 0 {
            return Err(StorageError::Conflict(bundle.audit_id.clone()));
        }
        let finding_ids: Vec<&str> = bundle.findings.iter().map(|f| f.id.as_str()).collect();
        for finding in &bundle.findings {
            sqlx::query("INSERT INTO findings (id,audit_id,finding_id,rule,criterion_id,url,target,component_path,status,severity,fingerprint,evidence_kind,evidence_hash,source,details,org_id,compte_id,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,NOW()) ON CONFLICT (audit_id,finding_id) DO UPDATE SET rule=EXCLUDED.rule,criterion_id=EXCLUDED.criterion_id,url=EXCLUDED.url,target=EXCLUDED.target,component_path=EXCLUDED.component_path,status=EXCLUDED.status,severity=EXCLUDED.severity,fingerprint=EXCLUDED.fingerprint,evidence_kind=EXCLUDED.evidence_kind,evidence_hash=EXCLUDED.evidence_hash,source=EXCLUDED.source,details=EXCLUDED.details,compte_id=EXCLUDED.compte_id")
                .bind(Uuid::new_v4()).bind(&bundle.audit_id).bind(&finding.id).bind(&finding.rule)
                .bind(finding.criterion_id.as_ref().map(|id| id.finding_wire_id().into_owned()))
                .bind(&finding.url).bind(&finding.target).bind(&finding.component_path)
                .bind(format!("{:?}", finding.status)).bind(&finding.severity)
                .bind(rgaa_core::FindingFingerprint::from_finding(finding))
                .bind(finding.evidence.iter().map(|e| e.kind.clone()).collect::<Vec<_>>())
                .bind(finding.evidence.iter().map(|e| e.hash.clone()).collect::<Vec<_>>())
                .bind(&finding.source).bind(serde_json::to_value(&finding.details)?).bind(org_id).bind(compte_id)
                .execute(&mut *tx).await?;
        }
        sqlx::query("DELETE FROM findings WHERE audit_id=$1 AND org_id=$2 AND compte_id IS NOT DISTINCT FROM $3 AND NOT (finding_id=ANY($4))")
            .bind(&bundle.audit_id).bind(org_id).bind(compte_id).bind(&finding_ids).execute(&mut *tx).await?;
        let checkpoint_ids: Vec<&str> = bundle
            .checkpoints
            .iter()
            .map(|c| c.checkpoint_id.as_str())
            .collect();
        for checkpoint in &bundle.checkpoints {
            sqlx::query("INSERT INTO checkpoints (id,audit_id,checkpoint_id,criterion_id,status,evidence,summary,org_id,compte_id,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,NOW()) ON CONFLICT (audit_id,checkpoint_id) DO UPDATE SET criterion_id=EXCLUDED.criterion_id,status=EXCLUDED.status,evidence=EXCLUDED.evidence,summary=EXCLUDED.summary,compte_id=EXCLUDED.compte_id")
                .bind(Uuid::new_v4()).bind(&bundle.audit_id).bind(&checkpoint.checkpoint_id).bind(&checkpoint.criterion_id)
                .bind(format!("{:?}", checkpoint.status)).bind(serde_json::to_value(&checkpoint.evidence)?).bind(&checkpoint.summary)
                .bind(org_id).bind(compte_id).execute(&mut *tx).await?;
        }
        sqlx::query("DELETE FROM checkpoints WHERE audit_id=$1 AND org_id=$2 AND compte_id IS NOT DISTINCT FROM $3 AND NOT (checkpoint_id=ANY($4))")
            .bind(&bundle.audit_id).bind(org_id).bind(compte_id).bind(&checkpoint_ids).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO audit_bundle_versions (id,audit_id,version,bundle_hash,schema_version,org_id,compte_id,uploaded_at) VALUES ($1,$2,COALESCE((SELECT MAX(version) FROM audit_bundle_versions WHERE audit_id=$2 AND org_id=$5 AND compte_id IS NOT DISTINCT FROM $6),0)+1,$3,$4,$5,$6,NOW()) ON CONFLICT (audit_id,version) DO NOTHING")
            .bind(Uuid::new_v4()).bind(&bundle.audit_id).bind(compute_bundle_hash(bundle)?).bind(&bundle.schema_version).bind(org_id).bind(compte_id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO audit_logs (id,audit_id,action,org_id,compte_id,timestamp) VALUES ($1,$2,'bundle_saved',$3,$4,NOW())")
            .bind(Uuid::new_v4()).bind(&bundle.audit_id).bind(org_id).bind(compte_id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn get_bundle_for_org(
        &self,
        org_id: Uuid,
        audit_id: &str,
    ) -> Result<Option<AuditBundle>, StorageError> {
        let mut tx = self.tenant_tx(org_id).await?;
        let row: Option<(Value,)> = sqlx::query_as(
            r#"
            SELECT data FROM audits
            WHERE audit_id = $1 AND org_id = $2
            ORDER BY updated_at DESC LIMIT 1
            "#,
        )
        .bind(audit_id)
        .bind(org_id)
        .fetch_optional(&mut *tx)
        .await?;

        row.map(|(data,)| bundle_depuis_data(data)).transpose()
    }

    // Research plan methods (T1, #824)
    async fn save_research_plan(
        &self,
        org_id: Uuid,
        plan: &ResearchPlanRow,
    ) -> Result<String, StorageError> {
        let written = sqlx::query(
            r#"
            INSERT INTO research_plans
                (id, org_id, compte_id, statut, description, marche, langue,
                 concurrents, seeds, pages_cibles, requetes, estimation_cout, cout_reel, created_at, completed_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
            ON CONFLICT (id) DO UPDATE SET
                statut = EXCLUDED.statut,
                description = EXCLUDED.description,
                marche = EXCLUDED.marche,
                langue = EXCLUDED.langue,
                concurrents = EXCLUDED.concurrents,
                seeds = EXCLUDED.seeds,
                pages_cibles = EXCLUDED.pages_cibles,
                requetes = EXCLUDED.requetes,
                estimation_cout = EXCLUDED.estimation_cout,
                cout_reel = EXCLUDED.cout_reel,
                completed_at = EXCLUDED.completed_at
            WHERE research_plans.org_id = EXCLUDED.org_id
            "#,
        )
        .bind(plan.id)
        .bind(org_id)
        .bind(plan.compte_id)
        .bind(&plan.statut)
        .bind(&plan.description)
        .bind(&plan.marche)
        .bind(&plan.langue)
        .bind(&plan.concurrents)
        .bind(&plan.seeds)
        .bind(plan.pages_cibles)
        .bind(plan.requetes_ciblees)
        .bind(plan.estimation_cout)
        .bind(plan.cout_reel)
        .bind(plan.created_at)
        .bind(plan.completed_at)
        .execute(&self.pool)
        .await?;
        // Aucune ligne écrite : l'id appartient à une autre organisation.
        if written.rows_affected() == 0 {
            return Err(StorageError::NotFound(plan.id.to_string()));
        }
        Ok(plan.id.to_string())
    }

    async fn get_research_plan(
        &self,
        org_id: Uuid,
        plan_id: Uuid,
    ) -> Result<Option<ResearchPlanRow>, StorageError> {
        let row: Option<ResearchPlanRow> = sqlx::query_as(
            r#"
            SELECT id, org_id, compte_id, statut, description, marche, langue,
                   concurrents, seeds, pages_cibles, requetes AS requetes_ciblees,
                   estimation_cout::float8 AS estimation_cout, cout_reel::float8 AS cout_reel,
                   created_at, completed_at
            FROM research_plans
            WHERE id = $1 AND org_id = $2
            "#,
        )
        .bind(plan_id)
        .bind(org_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    async fn list_research_plans(
        &self,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<ResearchPlanRow>, StorageError> {
        let limit = limit.clamp(1, 200);
        let offset = offset.min(i64::MAX as usize);

        let rows = if let Some(compte_id) = compte_id {
            sqlx::query_as(
                r#"
                SELECT id, org_id, compte_id, statut, description, marche, langue,
                       concurrents, seeds, pages_cibles, requetes AS requetes_ciblees,
                       estimation_cout::float8 AS estimation_cout, cout_reel::float8 AS cout_reel,
                       created_at, completed_at
                FROM research_plans
                WHERE org_id = $1 AND compte_id = $2
                ORDER BY created_at DESC, id DESC
                LIMIT $3 OFFSET $4
                "#,
            )
            .bind(org_id)
            .bind(compte_id)
            .bind(limit as i64)
            .bind(offset as i64)
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query_as(
                r#"
                SELECT id, org_id, compte_id, statut, description, marche, langue,
                       concurrents, seeds, pages_cibles, requetes AS requetes_ciblees,
                       estimation_cout::float8 AS estimation_cout, cout_reel::float8 AS cout_reel,
                       created_at, completed_at
                FROM research_plans
                WHERE org_id = $1
                ORDER BY created_at DESC, id DESC
                LIMIT $2 OFFSET $3
                "#,
            )
            .bind(org_id)
            .bind(limit as i64)
            .bind(offset as i64)
            .fetch_all(&self.pool)
            .await?
        };
        Ok(rows)
    }

    async fn update_research_plan_status(
        &self,
        org_id: Uuid,
        plan_id: Uuid,
        new_status: &str,
    ) -> Result<(), StorageError> {
        let completed_at = if new_status == "completed" || new_status == "partially_completed" {
            Some(chrono::Utc::now())
        } else {
            None
        };
        let rows = sqlx::query(
            r#"
            UPDATE research_plans
            SET statut = $1, completed_at = $2
            WHERE id = $3 AND org_id = $4
            "#,
        )
        .bind(new_status)
        .bind(completed_at)
        .bind(plan_id)
        .bind(org_id)
        .execute(&self.pool)
        .await?;
        if rows.rows_affected() == 0 {
            return Err(StorageError::NotFound(plan_id.to_string()));
        }
        Ok(())
    }

    async fn save_research_observations(
        &self,
        org_id: Uuid,
        plan_id: Uuid,
        observations: &[ResearchObservationRow],
    ) -> Result<(), StorageError> {
        if observations.is_empty() {
            return Ok(());
        }
        let mut tx = self.pool.begin().await?;

        for obs in observations {
            let inserted = sqlx::query(
                r#"
                INSERT INTO research_observations
                    (id, plan_id, requete, page_url, impressions, clics, position_moyenne, preuve_sha256, tronque, collecte_le)
                SELECT $1, p.id, $3, $4, $5, $6, $7, $8, $9, $10
                FROM research_plans p
                WHERE p.id = $2 AND p.org_id = $11
                ON CONFLICT (plan_id, requete, page_url) DO UPDATE SET
                    impressions = EXCLUDED.impressions,
                    clics = EXCLUDED.clics,
                    position_moyenne = EXCLUDED.position_moyenne,
                    preuve_sha256 = EXCLUDED.preuve_sha256,
                    tronque = EXCLUDED.tronque,
                    collecte_le = EXCLUDED.collecte_le
                "#,
            )
            .bind(obs.id)
            .bind(plan_id)
            .bind(&obs.requete)
            .bind(&obs.page_url)
            .bind(obs.impressions)
            .bind(obs.clics)
            .bind(obs.position_moyenne)
            .bind(&obs.preuve_sha256)
            .bind(obs.tronque)
            .bind(obs.collecte_le)
            .bind(org_id)
            .execute(&mut *tx)
            .await?;
            // Plan absent ou d'une autre organisation : rien n'est écrit.
            if inserted.rows_affected() == 0 {
                return Err(StorageError::NotFound(plan_id.to_string()));
            }
        }

        tx.commit().await?;
        Ok(())
    }

    async fn get_research_observations(
        &self,
        org_id: Uuid,
        plan_id: Uuid,
    ) -> Result<Vec<ResearchObservationRow>, StorageError> {
        let rows: Vec<ResearchObservationRow> = sqlx::query_as(
            r#"
            SELECT o.id, o.plan_id, o.requete, o.page_url, o.impressions, o.clics,
                   o.position_moyenne::float8 AS position_moyenne, o.preuve_sha256, o.tronque, o.collecte_le
            FROM research_observations o
            JOIN research_plans p ON p.id = o.plan_id
            WHERE o.plan_id = $1 AND p.org_id = $2
            ORDER BY o.collecte_le DESC
            "#,
        )
        .bind(plan_id)
        .bind(org_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    async fn save_research_clusters(
        &self,
        org_id: Uuid,
        plan_id: Uuid,
        clusters: &[ResearchClusterRow],
    ) -> Result<(), StorageError> {
        if clusters.is_empty() {
            return Ok(());
        }
        let mut tx = self.pool.begin().await?;

        for cluster in clusters {
            let inserted = sqlx::query(
                r#"
                INSERT INTO research_clusters
                    (id, plan_id, requete_principale, requetes, pages_communes, impressions, cible)
                SELECT $1, p.id, $3, $4, $5, $6, $7
                FROM research_plans p
                WHERE p.id = $2 AND p.org_id = $8
                ON CONFLICT (id) DO UPDATE SET
                    requete_principale = EXCLUDED.requete_principale,
                    requetes = EXCLUDED.requetes,
                    pages_communes = EXCLUDED.pages_communes,
                    impressions = EXCLUDED.impressions,
                    cible = EXCLUDED.cible
                WHERE research_clusters.plan_id = EXCLUDED.plan_id
                "#,
            )
            .bind(cluster.id)
            .bind(plan_id)
            .bind(&cluster.requete_principale)
            .bind(&cluster.requetes)
            .bind(&cluster.pages_communes)
            .bind(cluster.impressions)
            .bind(&cluster.cible)
            .bind(org_id)
            .execute(&mut *tx)
            .await?;
            // Plan absent ou d'une autre organisation, ou id déjà pris par un autre plan.
            if inserted.rows_affected() == 0 {
                return Err(StorageError::NotFound(plan_id.to_string()));
            }
        }

        tx.commit().await?;
        Ok(())
    }

    async fn get_research_clusters(
        &self,
        org_id: Uuid,
        plan_id: Uuid,
    ) -> Result<Vec<ResearchClusterRow>, StorageError> {
        let rows: Vec<ResearchClusterRow> = sqlx::query_as(
            r#"
            SELECT c.id, c.plan_id, c.requete_principale, c.requetes, c.pages_communes,
                   c.impressions::bigint AS impressions, c.cible
            FROM research_clusters c
            JOIN research_plans p ON p.id = c.plan_id
            WHERE c.plan_id = $1 AND p.org_id = $2
            ORDER BY c.impressions DESC, c.requete_principale
            "#,
        )
        .bind(plan_id)
        .bind(org_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    async fn save_eaa_dossier(
        &self,
        org_id: Uuid,
        compte_id: Uuid,
        dossier: &Value,
        archive: &[u8],
        expires_at: DateTime<Utc>,
        propose: &EvenementEaa,
    ) -> Result<Uuid, StorageError> {
        let id = Uuid::new_v4();
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO eaa_dossiers (id, org_id, compte_id, dossier, archive, expires_at) VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(id)
        .bind(org_id)
        .bind(compte_id)
        .bind(dossier)
        .bind(archive)
        .bind(expires_at)
        .execute(&mut *tx)
        .await
        .map_err(|error| compte_fk_error(error, Some(compte_id)))?;
        insert_eaa_event(&mut *tx, org_id, compte_id, id, propose).await?;
        tx.commit().await?;
        Ok(id)
    }

    async fn latest_eaa_dossier(
        &self,
        org_id: Uuid,
        compte_id: Uuid,
        service_id: &str,
    ) -> Result<Option<Value>, StorageError> {
        Ok(sqlx::query_scalar(
            "SELECT dossier FROM eaa_dossiers WHERE org_id = $1 AND compte_id = $2 AND dossier->>'service_id' = $3 ORDER BY created_at DESC LIMIT 1",
        )
        .bind(org_id)
        .bind(compte_id)
        .bind(service_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    async fn eaa_dossier_events(
        &self,
        org_id: Uuid,
        compte_id: Uuid,
        id: Uuid,
    ) -> Result<Vec<EvenementEaa>, StorageError> {
        let rows: Vec<Value> = sqlx::query_scalar(
            "SELECT event FROM eaa_dossier_events WHERE org_id = $1 AND compte_id = $2 AND dossier_id = $3 ORDER BY seq",
        )
        .bind(org_id)
        .bind(compte_id)
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| Ok(serde_json::from_value(row)?))
            .collect()
    }

    async fn append_eaa_dossier_event(
        &self,
        org_id: Uuid,
        compte_id: Uuid,
        id: Uuid,
        event: &EvenementEaa,
    ) -> Result<bool, StorageError> {
        insert_eaa_event(&self.pool, org_id, compte_id, id, event).await
    }

    async fn get_eaa_dossier(
        &self,
        org_id: Uuid,
        compte_id: Uuid,
        id: Uuid,
    ) -> Result<Option<EaaDossierArchive>, StorageError> {
        let row = sqlx::query_as::<_, (Value, Vec<u8>, DateTime<Utc>, DateTime<Utc>)>(
            // Readable for the whole effective retention: an `expires_at` shorter
            // than the 5-year floor (legacy rows, short operator setting) is ignored.
            "SELECT dossier, archive, created_at, GREATEST(expires_at, created_at + make_interval(days => $4)) AS expires_at FROM eaa_dossiers WHERE id = $1 AND org_id = $2 AND compte_id = $3 AND GREATEST(expires_at, created_at + make_interval(days => $4)) > NOW()",
        )
        .bind(id)
        .bind(org_id)
        .bind(compte_id)
        .bind(crate::EAA_PLANCHER_JOURS as i32)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(
            |(dossier, archive, created_at, expires_at)| EaaDossierArchive {
                id,
                dossier,
                archive,
                created_at,
                expires_at,
            },
        ))
    }
}

async fn insert_eaa_event(
    executor: impl sqlx::PgExecutor<'_>,
    org_id: Uuid,
    compte_id: Uuid,
    dossier_id: Uuid,
    event: &EvenementEaa,
) -> Result<bool, StorageError> {
    let inserted = sqlx::query(
        "INSERT INTO eaa_dossier_events (org_id, compte_id, dossier_id, seq, etat, event) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (dossier_id, seq) DO NOTHING",
    )
    .bind(org_id)
    .bind(compte_id)
    .bind(dossier_id)
    .bind(event.seq)
    .bind(event.etat.as_str())
    .bind(serde_json::to_value(event)?)
    .execute(executor)
    .await?;
    Ok(inserted.rows_affected() == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A native `AuditResult` (what `save_audit` stores) is read back as a
    /// bundle, RGESN observations included; a bundle is read as itself.
    #[test]
    fn bundle_depuis_data_accepte_audit_result_et_bundle() {
        let audit = AuditResult {
            echantillon_propose: Vec::new(),
            cost: None,
            audit_run: None,
            audit_id: "a".into(),
            navigateur_audit: None,
            url: "https://exemple.fr/".into(),
            pages: Vec::new(),
            site_criteria: Vec::new(),
            total_criteria: 0,
            passed: 0,
            failed: 0,
            na: 0,
            overall_compliance: 0.0,
            taux_global: 0.0,
            coverage_percent: 0.0,
            automatic_verdict_coverage_percent: 0.0,
            test_evidence_coverage_percent: 0.0,
            verified_compliance_percent: 0.0,
            etat_conformite: "partielle".into(),
            duration_ms: 1,
            audit_complete: false,
            audit_type: rgaa_core::AuditType::Complet,
            domain_observations: Vec::new(),
            preuves_plugins: Vec::new(),
        };
        let data = serde_json::to_value(&audit).unwrap();
        let bundle = bundle_depuis_data(data).expect("AuditResult natif");
        assert_eq!(bundle.url, "https://exemple.fr/");
        let again = bundle_depuis_data(serde_json::to_value(&bundle).unwrap()).expect("bundle");
        assert_eq!(again.url, bundle.url);
        assert!(bundle_depuis_data(serde_json::json!({"x": 1})).is_err());
    }

    /// `compte_fk_error` only recognizes constraints named `*_compte`; an unnamed FK
    /// would be auto-named by PostgreSQL and turn an unknown account into a 500.
    #[test]
    fn eaa_dossiers_fk_is_named_so_unknown_accounts_map_to_not_found() {
        let migration = include_str!("../migrations/019_eaa_dossiers.sql");
        assert!(migration.contains("CONSTRAINT fk_eaa_dossiers_compte FOREIGN KEY"));
    }
}
