pub mod postgres;
pub mod repository;
pub mod retention;

pub use postgres::{bundle_depuis_data, PostgresStorage};
pub use repository::{
    compute_bundle_hash, hash_api_key, ApiKeyRow, AuditRow, CriterionResultRow, FindingRow,
    OrganizationRow, Repository,
};
pub use retention::{
    declaration_valide_par_precaution, eaa_retention_effective, partitionner, DeclarationValide,
    PurgeReport, Seuils, EAA_PLANCHER_JOURS,
};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rgaa_core::eaa_approbation::EvenementEaa;
use rgaa_core::{AuditBundle, AuditResult, AuditRun, ReviewDecision};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

/// Owner of every pre-tenancy row and of unscoped writers (orchestrator,
/// CLI, MCP). Mirrored by `003_tenancy.sql`, which gives every `org_id`
/// column this value as its default. A literal UUID is an identifier, not a
/// secret, so it is safe to keep in code.
pub const LEGACY_ORG_ID: &str = "00000000-0000-0000-0000-000000000001";

/// Research plan row as stored in the database (Postgres).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct ResearchPlanRow {
    pub id: Uuid,
    pub org_id: Uuid,
    pub compte_id: Uuid,
    pub statut: String,
    pub description: String,
    pub marche: String,
    pub langue: String,
    pub concurrents: Vec<String>,
    pub seeds: Vec<String>,
    pub pages_cibles: i32,
    pub requetes_ciblees: i32,
    pub estimation_cout: f64,
    pub cout_reel: f64,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub completed_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// Research GSC observation row as stored in the database.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct ResearchObservationRow {
    pub id: Uuid,
    pub plan_id: Uuid,
    pub requete: String,
    pub page_url: Option<String>,
    pub impressions: i32,
    pub clics: i32,
    pub position_moyenne: Option<f64>,
    pub preuve_sha256: String,
    pub tronque: bool,
    pub collecte_le: chrono::DateTime<chrono::Utc>,
}

/// Research cluster row as stored in the database.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct ResearchClusterRow {
    pub id: Uuid,
    pub plan_id: Uuid,
    pub requete_principale: String,
    pub requetes: Vec<String>,
    pub pages_communes: Vec<String>,
    pub impressions: i64,
    pub cible: String,
}

/// Parsed form of [`LEGACY_ORG_ID`]. Fails only on a programmer error.
#[must_use]
pub fn legacy_org_id() -> Uuid {
    Uuid::parse_str(LEGACY_ORG_ID).expect("LEGACY_ORG_ID is a valid UUID")
}

/// Deterministic audit id for one item of one batch, scoped to its tenant
/// and account. A runner replaying the item after a crash between the audit
/// commit and the batch checkpoint derives the same id, so the audit table's
/// primary key — not a lookup race — keeps a single observation. Another
/// batch, account or URL derives another id and stays independent.
#[must_use]
pub fn batch_item_audit_id(
    org_id: Uuid,
    compte_id: Option<Uuid>,
    batch_id: &str,
    url: &str,
) -> String {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    // NUL separators: no field can contain one, so fields cannot bleed into each other.
    for part in [
        "rgaa-batch-item",
        &org_id.to_string(),
        &compte_id.map(|id| id.to_string()).unwrap_or_default(),
        batch_id,
        url,
    ] {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    let digest = hasher.finalize();
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    Uuid::from_bytes(bytes).to_string()
}

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("migration error: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("content_conflict: audit {0} is already stored with different content")]
    Conflict(String),
    #[error("audit_id is required")]
    InvalidAuditId,
    #[error("audit cannot be mapped to a bundle: {0}")]
    InvalidBundle(String),
    #[error("review decisions are not supported by this storage")]
    UnsupportedReviewDecisions,
    #[error("EAA dossier storage is not supported by this backend")]
    UnsupportedEaaDossiers,
    #[error("audit run updates are not supported by this backend")]
    UnsupportedAuditRunUpdate,
}

#[derive(Debug, Clone)]
pub struct EaaDossierArchive {
    pub id: Uuid,
    pub dossier: Value,
    pub archive: Vec<u8>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// Opens a transaction scoped to `org_id` for the row-level-security policies
/// of migration 022: `app.org_id` is set with `SET LOCAL` semantics
/// (`set_config(..., true)`), so it dies with the transaction and can never
/// leak to the next user of the pooled connection. Every statement on a tenant
/// table (audits, evidence, batches, accounts, assets) must run inside one.
pub async fn begin_tenant(
    pool: &PgPool,
    org_id: Uuid,
) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT set_config('app.org_id', $1, true)")
        .bind(org_id.to_string())
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

#[async_trait]
pub trait Storage: Send + Sync {
    fn pool(&self) -> &PgPool;
    /// See [`begin_tenant`].
    async fn tenant_tx(
        &self,
        org_id: Uuid,
    ) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, StorageError> {
        Ok(begin_tenant(self.pool(), org_id).await?)
    }
    async fn save_audit(&self, audit: &AuditResult) -> Result<String, StorageError>;
    async fn get_audit(&self, id: &str) -> Result<Option<AuditResult>, StorageError>;
    async fn list_audits(
        &self,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<AuditSummary>, StorageError>;
    async fn delete_audit(&self, id: &str) -> Result<(), StorageError>;
    async fn save_audit_log(
        &self,
        audit_id: &str,
        action: &str,
        details: Option<Value>,
    ) -> Result<String, StorageError>;
    async fn put_bundle(&self, bundle: &AuditBundle) -> Result<(), StorageError>;
    async fn get_bundle_by_audit_id(
        &self,
        audit_id: &str,
    ) -> Result<Option<AuditBundle>, StorageError>;
    async fn page_reviews(
        &self,
        _org_id: Uuid,
        _digests: &[String],
    ) -> Result<Vec<ReviewDecision>, StorageError> {
        Err(StorageError::UnsupportedReviewDecisions)
    }

    async fn save_page_reviews(
        &self,
        _org_id: Uuid,
        _decisions: &[ReviewDecision],
    ) -> Result<(), StorageError> {
        Err(StorageError::UnsupportedReviewDecisions)
    }

    async fn save_review_decision(
        &self,
        org_id: Uuid,
        decision: &ReviewDecision,
    ) -> Result<Uuid, StorageError> {
        let _ = (org_id, decision);
        Err(StorageError::UnsupportedReviewDecisions)
    }

    /// The decision of `org_id` carrying `signature`, if any: what a contestation points at.
    async fn review_decision_by_signature(
        &self,
        _org_id: Uuid,
        _signature: &str,
    ) -> Result<Option<ReviewDecision>, StorageError> {
        Err(StorageError::UnsupportedReviewDecisions)
    }

    /// Saves the audit under `org_id` without ever overwriting an existing
    /// row. Saving the same id with the same content again succeeds.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::InvalidAuditId`] if `audit.audit_id` is not a
    /// UUID, [`StorageError::Conflict`] if `org_id` already holds different
    /// content under that id, [`StorageError::NotFound`] if the id belongs to
    /// another organization, or a serialization/database error.
    async fn save_audit_for_org(
        &self,
        org_id: Uuid,
        audit: &AuditResult,
    ) -> Result<String, StorageError>;
    /// Saves an audit and associates it with a client account when provided.
    async fn save_audit_for_org_and_compte(
        &self,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        audit: &AuditResult,
    ) -> Result<String, StorageError> {
        let _ = compte_id;
        self.save_audit_for_org(org_id, audit).await
    }
    /// Saves an audit whose id is an idempotency key ([`batch_item_audit_id`])
    /// and returns the observation that is stored: the first writer wins. A
    /// replay or a concurrent former runner that audited the same item again
    /// gets the already-stored audit back instead of a duplicate row or a
    /// content conflict.
    async fn save_audit_once_for_org_and_compte(
        &self,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        audit: &AuditResult,
    ) -> Result<AuditResult, StorageError> {
        match self
            .save_audit_for_org_and_compte(org_id, compte_id, audit)
            .await
        {
            Ok(_) => Ok(audit.clone()),
            Err(StorageError::Conflict(id)) => self
                .get_audit_for_org(org_id, &id)
                .await?
                .ok_or(StorageError::NotFound(id)),
            Err(e) => Err(e),
        }
    }
    /// Updates only the provenance run of an audit already owned by this org/account.
    async fn update_audit_run_for_org_and_compte(
        &self,
        _org_id: Uuid,
        _compte_id: Option<Uuid>,
        _audit_id: &str,
        _audit_run: &AuditRun,
    ) -> Result<(), StorageError> {
        Err(StorageError::UnsupportedAuditRunUpdate)
    }
    /// Gets an audit only when it belongs to `org_id`.
    ///
    /// Returns `Ok(None)` for a missing audit or one owned by another
    /// organization. A database or decoding failure is returned as an error.
    async fn get_audit_for_org(
        &self,
        org_id: Uuid,
        id: &str,
    ) -> Result<Option<AuditResult>, StorageError>;
    async fn audit_compte_for_org(
        &self,
        org_id: Uuid,
        id: &str,
    ) -> Result<Option<Option<Uuid>>, StorageError> {
        let _ = (org_id, id);
        Ok(None)
    }
    /// Lists only audits owned by `org_id`, newest first.
    ///
    /// # Errors
    ///
    /// Returns a database error if the query fails.
    async fn list_audits_for_org(
        &self,
        org_id: Uuid,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<AuditSummary>, StorageError>;
    async fn list_audits_for_comptes(
        &self,
        org_id: Uuid,
        comptes: &[Uuid],
        limit: usize,
        offset: usize,
    ) -> Result<Vec<AuditSummary>, StorageError> {
        let _ = (org_id, comptes, limit, offset);
        Ok(Vec::new())
    }
    /// Deletes only when the row belongs to `org_id`. A missing or foreign
    /// row is reported as [`StorageError::NotFound`] so callers can answer
    /// 404 without revealing that the id exists in another organization.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::NotFound`] for a missing or foreign-owned row,
    /// or a database error if the delete fails.
    async fn delete_audit_for_org(&self, org_id: Uuid, id: &str) -> Result<(), StorageError>;
    /// Stores a bundle only under `org_id`; it cannot take over another
    /// organization's audit id.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::NotFound`] for a foreign-owned audit id, or a
    /// serialization/database error if the write fails.
    async fn put_bundle_for_org(
        &self,
        org_id: Uuid,
        bundle: &AuditBundle,
    ) -> Result<(), StorageError>;
    /// Saves a bundle and associates all generated artifact rows with a client account.
    async fn put_bundle_for_org_and_compte(
        &self,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        bundle: &AuditBundle,
    ) -> Result<(), StorageError> {
        let _ = compte_id;
        self.put_bundle_for_org(org_id, bundle).await
    }
    /// Gets a bundle only when its audit belongs to `org_id`.
    ///
    /// Returns `Ok(None)` for a missing or foreign-owned audit. A database or
    /// decoding failure is returned as an error.
    async fn get_bundle_for_org(
        &self,
        org_id: Uuid,
        audit_id: &str,
    ) -> Result<Option<AuditBundle>, StorageError>;

    /// Stores a dossier and `propose`, the first entry of its journal, atomically.
    async fn save_eaa_dossier(
        &self,
        _org_id: Uuid,
        _compte_id: Uuid,
        _dossier: &Value,
        _archive: &[u8],
        _expires_at: DateTime<Utc>,
        _propose: &EvenementEaa,
    ) -> Result<Uuid, StorageError> {
        Err(StorageError::UnsupportedEaaDossiers)
    }

    async fn get_eaa_dossier(
        &self,
        _org_id: Uuid,
        _compte_id: Uuid,
        _id: Uuid,
    ) -> Result<Option<EaaDossierArchive>, StorageError> {
        Err(StorageError::UnsupportedEaaDossiers)
    }

    /// The most recently stored dossier of a service, expired or not.
    async fn latest_eaa_dossier(
        &self,
        _org_id: Uuid,
        _compte_id: Uuid,
        _service_id: &str,
    ) -> Result<Option<Value>, StorageError> {
        Err(StorageError::UnsupportedEaaDossiers)
    }

    async fn eaa_dossier_events(
        &self,
        _org_id: Uuid,
        _compte_id: Uuid,
        _id: Uuid,
    ) -> Result<Vec<EvenementEaa>, StorageError> {
        Err(StorageError::UnsupportedEaaDossiers)
    }

    /// Appends one journal entry. `Ok(false)` when its `seq` is already taken:
    /// someone else wrote first and nothing was stored.
    async fn append_eaa_dossier_event(
        &self,
        _org_id: Uuid,
        _compte_id: Uuid,
        _id: Uuid,
        _event: &EvenementEaa,
    ) -> Result<bool, StorageError> {
        Err(StorageError::UnsupportedEaaDossiers)
    }

    // Research plan methods (T1, #824)
    async fn save_research_plan(
        &self,
        org_id: Uuid,
        plan: &ResearchPlanRow,
    ) -> Result<String, StorageError>;
    async fn get_research_plan(
        &self,
        org_id: Uuid,
        plan_id: Uuid,
    ) -> Result<Option<ResearchPlanRow>, StorageError>;
    async fn list_research_plans(
        &self,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<ResearchPlanRow>, StorageError>;
    async fn update_research_plan_status(
        &self,
        org_id: Uuid,
        plan_id: Uuid,
        new_status: &str,
    ) -> Result<(), StorageError>;
    async fn save_research_observations(
        &self,
        org_id: Uuid,
        plan_id: Uuid,
        observations: &[ResearchObservationRow],
    ) -> Result<(), StorageError>;
    async fn get_research_observations(
        &self,
        org_id: Uuid,
        plan_id: Uuid,
    ) -> Result<Vec<ResearchObservationRow>, StorageError>;
    async fn save_research_clusters(
        &self,
        org_id: Uuid,
        plan_id: Uuid,
        clusters: &[ResearchClusterRow],
    ) -> Result<(), StorageError>;
    async fn get_research_clusters(
        &self,
        org_id: Uuid,
        plan_id: Uuid,
    ) -> Result<Vec<ResearchClusterRow>, StorageError>;
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AuditSummary {
    pub id: String,
    pub url: String,
    pub taux_global: f64,
    pub etat_conformite: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

#[cfg(test)]
mod batch_item_audit_id_tests {
    use super::*;

    #[test]
    fn id_is_stable_and_scoped_by_org_account_batch_and_url() {
        let org = Uuid::new_v4();
        let account = Some(Uuid::new_v4());
        let id = batch_item_audit_id(org, account, "b1", "https://a.test");
        assert_eq!(
            id,
            batch_item_audit_id(org, account, "b1", "https://a.test")
        );
        assert!(Uuid::parse_str(&id).is_ok());
        for other in [
            batch_item_audit_id(Uuid::new_v4(), account, "b1", "https://a.test"),
            batch_item_audit_id(org, None, "b1", "https://a.test"),
            batch_item_audit_id(org, account, "b2", "https://a.test"),
            batch_item_audit_id(org, account, "b1", "https://b.test"),
            // Field boundaries are part of the key: "b1"+"x" is not "b"+"1x".
            batch_item_audit_id(org, account, "b", "1https://a.test"),
        ] {
            assert_ne!(id, other);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::PgPool;

    #[test]
    fn legacy_org_id_is_a_stable_valid_uuid() {
        assert_eq!(
            legacy_org_id().to_string(),
            "00000000-0000-0000-0000-000000000001"
        );
    }

    #[tokio::test]
    #[ignore = "requires database"]
    async fn test_create_audit() {
        let pool = PgPool::connect("postgres://localhost/rgaa").await.unwrap();
        let repo = Repository::new(&pool);
        let id = repo.create_audit("https://example.test").await.unwrap();
        assert!(!id.is_nil());
    }
}
