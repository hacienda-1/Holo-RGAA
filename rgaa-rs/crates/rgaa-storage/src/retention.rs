//! Data retention (#1051, décision 34).
//!
//! [`PostgresStorage::purge_retention`] is the function the daily job calls
//! (`rgaa-api` starts it, see `spawn_retention_job`). Per organization it
//! deletes, inside that organization's RLS scope:
//!
//! | data                                    | kept                                              |
//! |-----------------------------------------|---------------------------------------------------|
//! | audits and their evidence (preuves)     | 5 years, or `organizations.retention_audit_years` |
//! | imported AEO snapshots                  | same as audits                                    |
//! | EAA technical dossiers (`eaa_dossiers`) | same rule: the glossary requires 5 years          |
//! | batches                                 | 12 months                                         |
//! | logs (`audit_logs`)                     | 12 months                                         |
//! | generated export files                  | 90 days: **no table yet**, see [`EXPORTS_JOURS`]  |
//!
//! An audit, a log or an EAA dossier that a still-valid accessibility
//! declaration covers is never deleted. There is no declarations table yet
//! (#1058): the caller supplies a predicate `(org_id, id) -> valid?`, and the
//! day the table exists, the job swaps [`declaration_valide_par_precaution`]
//! for a lookup, with no change here. Every run writes one `retention_purges`
//! row per organization and a `tracing` event.

use chrono::{DateTime, Duration, Months, Utc};
use uuid::Uuid;

use crate::{PostgresStorage, Storage, StorageError};

pub const AUDITS_ANNEES_PAR_DEFAUT: u32 = 5;
pub const BATCHES_MOIS: u32 = 12;
pub const JOURNAUX_MOIS: u32 = 12;
/// Retention of generated export files (JSON, HTML, PDF, SARIF reports and
/// archives produced on demand). Hook: no table stores them today (they are
/// built per request, not kept), so [`Seuils::exports`] is computed but applies
/// to nothing. The day exports are persisted, delete rows older than
/// `seuils.exports` in `purge_org`, next to the other tables. EAA dossiers are
/// not exports: they are technical documentation kept like audits.
pub const EXPORTS_JOURS: i64 = 90;

/// Minimum lifetime of an EAA dossier (technical documentation: the glossary
/// requires 5 years). 5 × 365.25 days, rounded up.
pub const EAA_PLANCHER_JOURS: u32 = 1826;

/// Effective EAA dossier lifetime for an operator-configured one: never below
/// [`EAA_PLANCHER_JOURS`], whatever `RGAA_EAA_DOSSIER_RETENTION_DAYS` asks.
#[must_use]
pub fn eaa_retention_effective(configured_days: u32) -> u32 {
    configured_days.max(EAA_PLANCHER_JOURS)
}

/// Answers "does a still-valid declaration cover this audit or dossier?" for
/// `(org_id, id)`. `true` forbids deletion.
pub type DeclarationValide<'a> = &'a (dyn Fn(Uuid, &str) -> bool + Sync);

/// The predicate used until the declarations table (#1058) exists.
///
/// shortcut: every record counts as covered by a valid declaration, so the job
/// purges no audit, log or dossier when in doubt; replace by a lookup in the
/// declarations table when #1058 lands.
#[must_use]
pub fn declaration_valide_par_precaution(_org_id: Uuid, _id: &str) -> bool {
    true
}

/// Splits `ids` into (purgeable, protected) according to `valide`.
#[must_use]
pub fn partitionner(
    org_id: Uuid,
    ids: Vec<String>,
    valide: DeclarationValide<'_>,
) -> (Vec<String>, Vec<String>) {
    ids.into_iter().partition(|id| !valide(org_id, id))
}

/// Rows older than these instants are purged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seuils {
    pub audits: DateTime<Utc>,
    pub batches: DateTime<Utc>,
    pub journaux: DateTime<Utc>,
    pub exports: DateTime<Utc>,
    /// EAA dossiers: the organization's audit duration, but never under 5 years.
    pub eaa: DateTime<Utc>,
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
            eaa: now.checked_sub_months(Months::new(
                audit_years.max(AUDITS_ANNEES_PAR_DEFAUT).checked_mul(12)?,
            ))?,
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
    /// EAA technical dossiers, purged with the audits (5 years by default).
    pub dossiers_eaa: u64,
    /// Imported AEO snapshots, kept for the organization's audit duration.
    pub snapshots_aeo: u64,
    /// Expired audits, logs and dossiers kept because of a valid declaration.
    pub proteges: u64,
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
        valide: DeclarationValide<'_>,
    ) -> Result<Vec<PurgeReport>, StorageError> {
        let orgs: Vec<(Uuid, i32)> =
            sqlx::query_as("SELECT id, retention_audit_years FROM organizations ORDER BY id")
                .fetch_all(&self.pool)
                .await?;
        let mut reports = Vec::with_capacity(orgs.len());
        let mut first_error = None;
        for (org_id, years) in orgs {
            let years = u32::try_from(years).unwrap_or(AUDITS_ANNEES_PAR_DEFAUT);
            match self.purge_org(org_id, years, now, valide).await {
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
        valide: DeclarationValide<'_>,
    ) -> Result<PurgeReport, StorageError> {
        let seuils = Seuils::at(now, audit_years)
            .ok_or_else(|| StorageError::NotFound(format!("retention thresholds for {org_id}")))?;
        let mut tx = self.tenant_tx(org_id).await?;
        let mut proteges = 0;

        let expired: Vec<(String,)> = sqlx::query_as(
            "SELECT id FROM audits WHERE org_id = $1 AND created_at < $2 FOR UPDATE",
        )
        .bind(org_id)
        .bind(seuils.audits)
        .fetch_all(&mut *tx)
        .await?;
        let (expired, kept) = partitionner(
            org_id,
            expired.into_iter().map(|(id,)| id).collect(),
            valide,
        );
        proteges += kept.len();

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

        // Logs older than 12 months, except those of an audit a declaration covers.
        let old_logs: Vec<(String,)> = sqlx::query_as(
            "SELECT DISTINCT audit_id FROM audit_logs WHERE org_id = $1 AND timestamp < $2",
        )
        .bind(org_id)
        .bind(seuils.journaux)
        .fetch_all(&mut *tx)
        .await?;
        let (log_audits, kept_logs) = partitionner(
            org_id,
            old_logs.into_iter().map(|(id,)| id).collect(),
            valide,
        );
        proteges += kept_logs.len();
        journaux += sqlx::query(
            "DELETE FROM audit_logs WHERE org_id = $1 AND timestamp < $2 AND audit_id = ANY($3)",
        )
        .bind(org_id)
        .bind(seuils.journaux)
        .bind(&log_audits)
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

        let dossiers: Vec<(Uuid,)> =
            sqlx::query_as("SELECT id FROM eaa_dossiers WHERE org_id = $1 AND created_at < $2")
                .bind(org_id)
                .bind(seuils.eaa)
                .fetch_all(&mut *tx)
                .await?;
        let (dossiers, kept_dossiers) = partitionner(
            org_id,
            dossiers.into_iter().map(|(id,)| id.to_string()).collect(),
            valide,
        );
        proteges += kept_dossiers.len();
        let dossiers: Vec<Uuid> = dossiers.iter().filter_map(|id| id.parse().ok()).collect();
        let dossiers_eaa =
            sqlx::query("DELETE FROM eaa_dossiers WHERE org_id = $1 AND id = ANY($2)")
                .bind(org_id)
                .bind(&dossiers)
                .execute(&mut *tx)
                .await?
                .rows_affected();

        let snapshots_aeo =
            sqlx::query("DELETE FROM aeo_import_snapshots WHERE org_id = $1 AND created_at < $2")
                .bind(org_id)
                .bind(seuils.audits)
                .execute(&mut *tx)
                .await?
                .rows_affected();

        let report = PurgeReport {
            org_id,
            audits,
            preuves,
            journaux,
            batches,
            dossiers_eaa,
            snapshots_aeo,
            proteges: proteges as u64,
        };
        sqlx::query(
            "INSERT INTO retention_purges (id, org_id, purged_at, audits, preuves, journaux, batches, dossiers_eaa, snapshots_aeo, proteges) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(Uuid::new_v4())
        .bind(org_id)
        .bind(now)
        .bind(report.audits as i64)
        .bind(report.preuves as i64)
        .bind(report.journaux as i64)
        .bind(report.batches as i64)
        .bind(report.dossiers_eaa as i64)
        .bind(report.snapshots_aeo as i64)
        .bind(report.proteges as i64)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        tracing::info!(
            %org_id,
            audits = report.audits,
            preuves = report.preuves,
            journaux = report.journaux,
            batches = report.batches,
            dossiers_eaa = report.dossiers_eaa,
            snapshots_aeo = report.snapshots_aeo,
            proteges = report.proteges,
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
        assert_eq!(seuils.eaa, at("2021-12-23T00:00:00Z"));
        // Configured per organization, except EAA dossiers keep their 5-year floor.
        assert_eq!(Seuils::at(now, 1).unwrap().eaa, at("2021-12-23T00:00:00Z"));
        assert_eq!(
            Seuils::at(now, 2).unwrap().audits,
            at("2024-12-23T00:00:00Z")
        );
    }

    #[test]
    fn eaa_dossiers_never_live_under_five_years_whatever_the_operator_asks() {
        assert_eq!(eaa_retention_effective(30), EAA_PLANCHER_JOURS);
        assert_eq!(eaa_retention_effective(1826), 1826);
        assert_eq!(eaa_retention_effective(3650), 3650);
    }

    #[test]
    fn a_covered_record_is_never_purgeable() {
        let org = Uuid::new_v4();
        let ids = || vec!["valide".to_owned(), "libre".to_owned()];
        let seule = |o: Uuid, id: &str| o == org && id == "valide";
        assert_eq!(
            partitionner(org, ids(), &seule),
            (vec!["libre".to_owned()], vec!["valide".to_owned()])
        );
        // Another organization's declaration covers nothing here.
        assert_eq!(
            partitionner(Uuid::new_v4(), ids(), &seule).1,
            Vec::<String>::new()
        );
    }

    #[test]
    fn the_precautionary_predicate_protects_everything() {
        let org = Uuid::new_v4();
        let (purgeable, kept) = partitionner(
            org,
            vec!["a".into(), "b".into()],
            &declaration_valide_par_precaution,
        );
        assert!(purgeable.is_empty());
        assert_eq!(kept.len(), 2);
    }
}
