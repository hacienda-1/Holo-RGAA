//! Data retention (#1051, décision 34).
//!
//! [`PostgresStorage::purge_retention`] is the function a daily job calls.
//! Per organization it deletes, inside that organization's RLS scope:
//!
//! | data                                  | kept                                   |
//! |---------------------------------------|----------------------------------------|
//! | audits and their evidence (preuves)   | 5 years, or `organizations.retention_audit_years` |
//! | batches                               | 12 months                              |
//! | logs (`audit_logs`)                   | 12 months                              |
//! | exports (`eaa_dossiers`)              | 90 days                                |
//!
//! An audit with a still-valid accessibility declaration is never deleted,
//! nor are its logs. There is no declarations table yet: the caller passes the
//! valid declarations as [`DeclarationValide`] values, and the day a table
//! exists, the job loads it and passes it here (the only change needed).
//! Every run writes one `retention_purges` row per organization and a
//! `tracing` event.

use chrono::{DateTime, Duration, Months, Utc};
use uuid::Uuid;

use crate::{PostgresStorage, StorageError};

pub const AUDITS_ANNEES_PAR_DEFAUT: u32 = 5;
pub const BATCHES_MOIS: u32 = 12;
pub const JOURNAUX_MOIS: u32 = 12;
pub const EXPORTS_JOURS: i64 = 90;

/// An accessibility declaration that still binds its audit.
#[derive(Debug, Clone)]
pub struct DeclarationValide {
    pub org_id: Uuid,
    pub audit_id: String,
    pub valide_jusqu_a: DateTime<Utc>,
}

impl DeclarationValide {
    #[must_use]
    pub fn protege(&self, now: DateTime<Utc>) -> bool {
        self.valide_jusqu_a > now
    }
}

/// Ids of `org_id`'s audits that a valid declaration forbids deleting.
#[must_use]
pub fn audits_proteges(
    declarations: &[DeclarationValide],
    org_id: Uuid,
    now: DateTime<Utc>,
) -> Vec<String> {
    declarations
        .iter()
        .filter(|d| d.org_id == org_id && d.protege(now))
        .map(|d| d.audit_id.clone())
        .collect()
}

/// Rows older than these instants are purged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seuils {
    pub audits: DateTime<Utc>,
    pub batches: DateTime<Utc>,
    pub journaux: DateTime<Utc>,
    pub exports: DateTime<Utc>,
}

impl Seuils {
    /// `None` only if a date underflows, which no sane `audit_years` reaches.
    #[must_use]
    pub fn at(now: DateTime<Utc>, audit_years: u32) -> Option<Self> {
        Some(Self {
            audits: now.checked_sub_months(Months::new(audit_years.checked_mul(12)?))?,
            batches: now.checked_sub_months(Months::new(BATCHES_MOIS))?,
            journaux: now.checked_sub_months(Months::new(JOURNAUX_MOIS))?,
            exports: now.checked_sub_signed(Duration::try_days(EXPORTS_JOURS)?)?,
        })
    }
}

/// What one run deleted for one organization.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PurgeReport {
    pub org_id: Uuid,
    pub audits: u64,
    /// Findings, checkpoints and bundle versions of the deleted audits.
    pub preuves: u64,
    pub journaux: u64,
    pub batches: u64,
    pub exports: u64,
    /// Old audits kept because of a valid declaration.
    pub audits_proteges: u64,
}

impl PostgresStorage {
    /// Runs the retention purge for every organization at instant `now`.
    ///
    /// Organizations are purged one transaction each, so one failing
    /// organization does not roll back the others; the first error is
    /// returned after all have been tried.
    pub async fn purge_retention(
        &self,
        now: DateTime<Utc>,
        declarations: &[DeclarationValide],
    ) -> Result<Vec<PurgeReport>, StorageError> {
        let orgs: Vec<(Uuid, i32)> =
            sqlx::query_as("SELECT id, retention_audit_years FROM organizations ORDER BY id")
                .fetch_all(&self.pool)
                .await?;
        let mut reports = Vec::with_capacity(orgs.len());
        let mut first_error = None;
        for (org_id, years) in orgs {
            let years = u32::try_from(years).unwrap_or(AUDITS_ANNEES_PAR_DEFAUT);
            match self.purge_org(org_id, years, now, declarations).await {
                Ok(report) => reports.push(report),
                Err(error) => {
                    tracing::error!(%org_id, %error, "retention purge failed");
                    first_error.get_or_insert(error);
                }
            }
        }
        first_error.map_or(Ok(reports), Err)
    }

    async fn purge_org(
        &self,
        org_id: Uuid,
        audit_years: u32,
        now: DateTime<Utc>,
        declarations: &[DeclarationValide],
    ) -> Result<PurgeReport, StorageError> {
        let seuils = Seuils::at(now, audit_years)
            .ok_or_else(|| StorageError::NotFound(format!("retention thresholds for {org_id}")))?;
        let proteges = audits_proteges(declarations, org_id, now);
        let mut tx = self.tenant_tx(org_id).await?;

        let (audits_proteges,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM audits WHERE org_id = $1 AND created_at < $2 AND id = ANY($3)",
        )
        .bind(org_id)
        .bind(seuils.audits)
        .bind(&proteges)
        .fetch_one(&mut *tx)
        .await?;
        let expired: Vec<(String,)> = sqlx::query_as(
            "SELECT id FROM audits WHERE org_id = $1 AND created_at < $2 AND NOT (id = ANY($3)) FOR UPDATE",
        )
        .bind(org_id)
        .bind(seuils.audits)
        .bind(&proteges)
        .fetch_all(&mut *tx)
        .await?;
        let expired: Vec<String> = expired.into_iter().map(|(id,)| id).collect();

        // Children first, explicitly, like `delete_audit_for_org`: the FKs
        // would cascade, but rows written before them must go too and the
        // counts below are the journal's.
        let mut preuves = 0;
        for statement in [
            "DELETE FROM findings WHERE org_id = $1 AND audit_id = ANY($2)",
            "DELETE FROM checkpoints WHERE org_id = $1 AND audit_id = ANY($2)",
            "DELETE FROM audit_bundle_versions WHERE org_id = $1 AND audit_id = ANY($2)",
        ] {
            preuves += sqlx::query(statement)
                .bind(org_id)
                .bind(&expired)
                .execute(&mut *tx)
                .await?
                .rows_affected();
        }
        let mut journaux =
            sqlx::query("DELETE FROM audit_logs WHERE org_id = $1 AND audit_id = ANY($2)")
                .bind(org_id)
                .bind(&expired)
                .execute(&mut *tx)
                .await?
                .rows_affected();
        let audits = sqlx::query("DELETE FROM audits WHERE org_id = $1 AND id = ANY($2)")
            .bind(org_id)
            .bind(&expired)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        // Old logs of an audit under a valid declaration stay with it.
        journaux += sqlx::query(
            "DELETE FROM audit_logs WHERE org_id = $1 AND timestamp < $2 AND NOT (audit_id = ANY($3))",
        )
        .bind(org_id)
        .bind(seuils.journaux)
        .bind(&proteges)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        let batches =
            sqlx::query("DELETE FROM audit_batches WHERE org_id = $1 AND created_at < $2")
                .bind(org_id)
                .bind(seuils.batches)
                .execute(&mut *tx)
                .await?
                .rows_affected();
        let exports = sqlx::query("DELETE FROM eaa_dossiers WHERE org_id = $1 AND created_at < $2")
            .bind(org_id)
            .bind(seuils.exports)
            .execute(&mut *tx)
            .await?
            .rows_affected();

        let report = PurgeReport {
            org_id,
            audits,
            preuves,
            journaux,
            batches,
            exports,
            audits_proteges: u64::try_from(audits_proteges).unwrap_or(0),
        };
        sqlx::query(
            "INSERT INTO retention_purges (id, org_id, purged_at, audits, preuves, journaux, batches, exports, audits_proteges) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(Uuid::new_v4())
        .bind(org_id)
        .bind(now)
        .bind(report.audits as i64)
        .bind(report.preuves as i64)
        .bind(report.journaux as i64)
        .bind(report.batches as i64)
        .bind(report.exports as i64)
        .bind(report.audits_proteges as i64)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        tracing::info!(
            %org_id,
            audits = report.audits,
            preuves = report.preuves,
            journaux = report.journaux,
            batches = report.batches,
            exports = report.exports,
            audits_proteges = report.audits_proteges,
            "retention purge"
        );
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(date: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(date)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn seuils_use_the_decided_durations() {
        let now = at("2026-12-23T00:00:00Z");
        let seuils = Seuils::at(now, AUDITS_ANNEES_PAR_DEFAUT).unwrap();
        assert_eq!(seuils.audits, at("2021-12-23T00:00:00Z"));
        assert_eq!(seuils.batches, at("2025-12-23T00:00:00Z"));
        assert_eq!(seuils.journaux, at("2025-12-23T00:00:00Z"));
        assert_eq!(seuils.exports, at("2026-09-24T00:00:00Z"));
        // Configured per organization.
        assert_eq!(
            Seuils::at(now, 2).unwrap().audits,
            at("2024-12-23T00:00:00Z")
        );
    }

    #[test]
    fn a_valid_declaration_protects_its_audit_and_an_expired_one_does_not() {
        let now = at("2026-12-23T00:00:00Z");
        let org = Uuid::new_v4();
        let declaration = |org_id, audit: &str, jusqu_a| DeclarationValide {
            org_id,
            audit_id: audit.to_owned(),
            valide_jusqu_a: at(jusqu_a),
        };
        let declarations = [
            declaration(org, "valide", "2027-01-01T00:00:00Z"),
            declaration(org, "expiree", "2026-12-23T00:00:00Z"),
            declaration(Uuid::new_v4(), "autre-org", "2030-01-01T00:00:00Z"),
        ];
        assert_eq!(audits_proteges(&declarations, org, now), ["valide"]);
    }
}
