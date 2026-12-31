//! Mode Local of the audit storage contract (ADR 0009): one SQLite file,
//! `~/.rgaa/audits.db`, read and written by the TUI, `rgaa history` and the
//! MCP servers alike.

mod dossier;
mod jetons;
mod pieces;
pub use dossier::{
    Dossier, DossierEvent, DossierSnapshot, EtapeDossier, EvenementKind, NewDecision, NewDossier,
    DOSSIER_SCHEMA_VERSION,
};
pub use jetons::{ErreurJeton, JetonAcces, MagasinJetons};
pub use pieces::{AjoutPiece, PieceStockee};

use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditSummary {
    pub id: String,
    pub url: String,
    pub taux_global: f64,
    pub etat_conformite: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// Research plan row as stored in the local database.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchPlanRow {
    pub id: String,
    pub org_id: String,
    pub compte_id: String,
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

/// Research GSC observation row as stored in the local database.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchObservationRow {
    pub id: String,
    pub plan_id: String,
    pub requete: String,
    pub page_url: Option<String>,
    pub impressions: i32,
    pub clics: i32,
    pub position_moyenne: Option<f64>,
    pub preuve_sha256: String,
    pub tronque: bool,
    pub collecte_le: chrono::DateTime<chrono::Utc>,
    pub org_id: String,
}

/// Research cluster row as stored in the local database.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchClusterRow {
    pub id: String,
    pub plan_id: String,
    pub requete_principale: String,
    pub requetes: Vec<String>,
    pub pages_communes: Vec<String>,
    pub impressions: i64,
    pub cible: String,
    pub org_id: String,
}

/// Observation importée d'un connecteur, isolée par compte et inspectable après redémarrage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectorObservation {
    pub id: String,
    pub compte_id: String,
    pub fournisseur: String,
    pub identifiant_externe: String,
    pub portee: String,
    pub periode: String,
    pub reference_autorisation: String,
    pub collecte_le: String,
    pub provenance_sha256: String,
    pub donnees: String,
}

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("content_conflict: audit {0} is already stored with different content")]
    Conflict(String),
    #[error("audit_id is required")]
    InvalidAuditId,
    #[error("cannot locate a home directory to store audits in; set HOME")]
    NoHomeDirectory,
    #[error("research plan not found: {0}")]
    ResearchPlanNotFound(String),
    #[error("audit cannot be mapped to a bundle: {0}")]
    InvalidBundle(String),
    #[error("invalid dossier: {0}")]
    InvalidDossier(String),
    #[error("audit {0} is a snapshot of a dossier and cannot be deleted")]
    LinkedToDossier(String),
}

/// Version of the local schema, kept in `PRAGMA user_version` (NF-U2, #1142).
/// 0: `audits` holds the `AuditResult` JSON only. 1: adds `findings`, the
/// findings of each audit's bundle, keyed like the Instance `findings` table.
pub const SCHEMA_VERSION: i32 = 1;

/// The one `AuditResult` → `AuditBundle` mapping, the one `rgaa-storage` uses
/// for the Instance: both modes read an audit back as the same bundle.
fn audit_bundle(audit: &rgaa_core::AuditResult) -> Result<rgaa_core::AuditBundle, StorageError> {
    rgaa_core::AuditBundle::try_from(audit.clone())
        .map_err(|e| StorageError::InvalidBundle(e.to_string()))
}

fn insert_findings(
    conn: &Connection,
    audit_id: &str,
    bundle: &rgaa_core::AuditBundle,
) -> Result<(), StorageError> {
    for finding in &bundle.findings {
        conn.execute(
            "INSERT OR IGNORE INTO findings (audit_id, finding_id, rule, criterion_id, url, target, component_path, status, severity, fingerprint, source, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                audit_id,
                &finding.id,
                &finding.rule,
                finding
                    .criterion_id
                    .as_ref()
                    .map(|id| id.finding_wire_id().into_owned()),
                &finding.url,
                &finding.target,
                &finding.component_path,
                format!("{:?}", finding.status),
                &finding.severity,
                rgaa_core::FindingFingerprint::from_finding(finding),
                &finding.source,
                serde_json::to_string(finding)?,
            ],
        )?;
    }
    Ok(())
}

/// Brings a database to [`SCHEMA_VERSION`]. Version 1 backfills the findings
/// of audits stored before it; an audit the mapping refuses keeps its
/// `AuditResult`, readable by `get_audit`, and simply has no findings rows.
fn migrate(conn: &Connection) -> Result<(), StorageError> {
    let current =
        |conn: &Connection| conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i32>(0));
    if current(conn)? >= SCHEMA_VERSION {
        return Ok(());
    }
    // Immediate, and checked again: two processes opening an old file at once
    // must not both backfill.
    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if current(&tx)? >= SCHEMA_VERSION {
        return Ok(());
    }
    tx.execute(
        "CREATE TABLE IF NOT EXISTS findings (
            audit_id TEXT NOT NULL,
            finding_id TEXT NOT NULL,
            rule TEXT NOT NULL,
            criterion_id TEXT,
            url TEXT NOT NULL,
            target TEXT NOT NULL,
            component_path TEXT,
            status TEXT NOT NULL,
            severity TEXT,
            fingerprint TEXT NOT NULL,
            source TEXT NOT NULL,
            data TEXT NOT NULL,
            PRIMARY KEY (audit_id, finding_id)
        )",
        [],
    )?;
    let audits: Vec<(String, String)> = tx
        .prepare("SELECT id, data FROM audits")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (id, data) in audits {
        let bundle = serde_json::from_str(&data)
            .map_err(StorageError::from)
            .and_then(|audit| audit_bundle(&audit));
        match bundle {
            Ok(bundle) => insert_findings(&tx, &id, &bundle)?,
            Err(error) => {
                tracing::warn!(audit_id = %id, %error, "audit kept without findings rows")
            }
        }
    }
    tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
    tx.commit()?;
    Ok(())
}

fn liste_json(colonne: usize, json: &str) -> rusqlite::Result<Vec<String>> {
    serde_json::from_str(json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(colonne, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub struct Storage {
    conn: Connection,
}

impl Storage {
    /// Opens an existing audit database for reading only: no file, directory,
    /// permission or schema change. A missing database is an error, never created.
    pub fn open_read_only(db_path: &Path) -> Result<Self, StorageError> {
        Ok(Self {
            conn: Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?,
        })
    }

    /// Opens (creating if needed) the audit database at `db_path`.
    ///
    /// The directory and the file are restricted to the owner on Unix.
    /// `create_dir_all` and SQLite both apply the process umask, which is
    /// commonly 022 — leaving `~/.rgaa` world-readable. A stored audit holds
    /// every URL crawled, page titles and the full evaluation, so on a shared
    /// host that is a real disclosure. Nothing wrote to this database before,
    /// so the permissions never mattered; now they do.
    pub fn new(db_path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
            restrict_to_owner(parent, 0o700)?;
        }
        let conn = Connection::open(db_path)?;
        restrict_to_owner(db_path, 0o600)?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS audits (
                id TEXT PRIMARY KEY,
                url TEXT NOT NULL,
                data TEXT NOT NULL,
                taux_global REAL NOT NULL,
                etat_conformite TEXT NOT NULL,
                created_at TEXT NOT NULL
            )",
            [],
        )?;
        // Research tables (T1, #824)
        conn.execute(
            "CREATE TABLE IF NOT EXISTS research_plans (
                id TEXT PRIMARY KEY,
                org_id TEXT NOT NULL,
                compte_id TEXT NOT NULL,
                statut TEXT NOT NULL CHECK (statut IN ('draft', 'estimated', 'pending_approval', 'approved', 'running', 'completed', 'partially_completed', 'refused', 'cancelled')),
                description TEXT NOT NULL,
                marche TEXT NOT NULL,
                langue TEXT NOT NULL,
                concurrents TEXT NOT NULL DEFAULT '[]',
                seeds TEXT NOT NULL DEFAULT '[]',
                pages_cibles INTEGER NOT NULL CHECK (pages_cibles > 0),
                requetes_ciblees INTEGER NOT NULL CHECK (requetes_ciblees > 0),
                estimation_cout REAL NOT NULL CHECK (estimation_cout >= 0),
                cout_reel REAL NOT NULL DEFAULT 0 CHECK (cout_reel >= 0),
                created_at TEXT NOT NULL,
                completed_at TEXT
            )",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS research_plans_compte_id ON research_plans (compte_id)",
            [],
        )?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS research_observations (
                id TEXT PRIMARY KEY,
                plan_id TEXT NOT NULL,
                requete TEXT NOT NULL,
                page_url TEXT,
                impressions INTEGER NOT NULL CHECK (impressions >= 0),
                clics INTEGER NOT NULL CHECK (clics >= 0),
                position_moyenne REAL,
                preuve_sha256 CHAR(64) NOT NULL,
                tronque BOOLEAN NOT NULL DEFAULT 0,
                collecte_le TEXT NOT NULL,
                org_id TEXT NOT NULL,
                FOREIGN KEY (plan_id) REFERENCES research_plans(id) ON DELETE CASCADE
            )",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS research_observations_plan_id ON research_observations (plan_id)",
            [],
        )?;
        conn.execute(
            "CREATE UNIQUE INDEX IF NOT EXISTS research_observations_plan_requete_page ON research_observations (plan_id, requete, page_url)",
            [],
        )?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS research_clusters (
                id TEXT PRIMARY KEY,
                plan_id TEXT NOT NULL,
                requete_principale TEXT NOT NULL,
                requetes TEXT NOT NULL DEFAULT '[]',
                pages_communes TEXT NOT NULL DEFAULT '[]',
                impressions INTEGER NOT NULL DEFAULT 0,
                cible TEXT NOT NULL CHECK (cible IN ('maj_page', 'nouvelle_page', 'consolidation')),
                org_id TEXT NOT NULL,
                FOREIGN KEY (plan_id) REFERENCES research_plans(id) ON DELETE CASCADE
            )",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS research_clusters_plan_id ON research_clusters (plan_id)",
            [],
        )?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS connector_observations (
                id TEXT PRIMARY KEY,
                compte_id TEXT NOT NULL,
                fournisseur TEXT NOT NULL,
                identifiant_externe TEXT NOT NULL,
                portee TEXT NOT NULL,
                periode TEXT NOT NULL,
                reference_autorisation TEXT NOT NULL,
                collecte_le TEXT NOT NULL,
                provenance_sha256 TEXT NOT NULL,
                donnees TEXT NOT NULL
            )",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS connector_observations_compte ON connector_observations (compte_id, collecte_le)",
            [],
        )?;
        // Append-only: an audit stays immutable (ADR 0009); decisions on it are added here.
        conn.execute(
            "CREATE TABLE IF NOT EXISTS review_decisions (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                audit_id TEXT NOT NULL,
                evidence_digest TEXT,
                decision TEXT NOT NULL,
                created_at TEXT NOT NULL
            )",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS review_decisions_audit ON review_decisions (audit_id, seq)",
            [],
        )?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS audit_batches (
                batch_id TEXT PRIMARY KEY,
                record TEXT NOT NULL,
                expires_at INTEGER NOT NULL
            )",
            [],
        )?;
        crate::dossier::create_schema(&conn)?;
        crate::pieces::create_schema(&conn)?;
        migrate(&conn)?;
        Ok(Self { conn })
    }

    /// Stores a campaign batch (#1038) as the opaque JSON its owner serialised,
    /// replacing the previous version of the same `batch_id`. The record's
    /// shape belongs to `rgaa-api`; this store only round-trips it. Rows past
    /// their `expires_at` (unix seconds) are dropped on every write.
    pub fn save_batch(
        &self,
        batch_id: &str,
        record: &str,
        expires_at: i64,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "DELETE FROM audit_batches WHERE expires_at <= ?1",
            params![chrono::Utc::now().timestamp()],
        )?;
        self.conn.execute(
            "INSERT INTO audit_batches (batch_id, record, expires_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(batch_id) DO UPDATE SET record = excluded.record, expires_at = excluded.expires_at",
            params![batch_id, record, expires_at],
        )?;
        Ok(())
    }

    /// The batch as last saved, expired or not: expiry is the owner's decision.
    pub fn get_batch(&self, batch_id: &str) -> Result<Option<String>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT record FROM audit_batches WHERE batch_id = ?1")?;
        let mut rows = stmt.query(params![batch_id])?;
        Ok(rows.next()?.map(|row| row.get(0)).transpose()?)
    }

    /// Persists a connector observation without allowing one account to overwrite another.
    pub fn save_connector_observation(
        &self,
        observation: &ConnectorObservation,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO connector_observations (id, compte_id, fournisseur, identifiant_externe, portee, periode, reference_autorisation, collecte_le, provenance_sha256, donnees) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            rusqlite::params![observation.id, observation.compte_id, observation.fournisseur, observation.identifiant_externe, observation.portee, observation.periode, observation.reference_autorisation, observation.collecte_le, observation.provenance_sha256, observation.donnees],
        )?;
        Ok(())
    }

    /// Lists only observations owned by `compte_id`.
    pub fn list_connector_observations(
        &self,
        compte_id: &str,
    ) -> Result<Vec<ConnectorObservation>, StorageError> {
        let mut statement = self.conn.prepare(
            "SELECT id, compte_id, fournisseur, identifiant_externe, portee, periode, reference_autorisation, collecte_le, provenance_sha256, donnees FROM connector_observations WHERE compte_id = ?1 ORDER BY collecte_le, id",
        )?;
        let rows = statement.query_map([compte_id], |row| {
            Ok(ConnectorObservation {
                id: row.get(0)?,
                compte_id: row.get(1)?,
                fournisseur: row.get(2)?,
                identifiant_externe: row.get(3)?,
                portee: row.get(4)?,
                periode: row.get(5)?,
                reference_autorisation: row.get(6)?,
                collecte_le: row.get(7)?,
                provenance_sha256: row.get(8)?,
                donnees: row.get(9)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Lists observation IDs without loading their report payloads.
    pub fn list_connector_observation_ids(
        &self,
        compte_id: &str,
    ) -> Result<Vec<String>, StorageError> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM connector_observations WHERE compte_id = ?1 ORDER BY collecte_le, id",
        )?;
        let rows = statement.query_map([compte_id], |row| row.get(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Fetches an observation only when it belongs to the requested account.
    pub fn get_connector_observation(
        &self,
        compte_id: &str,
        id: &str,
    ) -> Result<Option<ConnectorObservation>, StorageError> {
        let mut statement = self.conn.prepare(
            "SELECT id, compte_id, fournisseur, identifiant_externe, portee, periode, reference_autorisation, collecte_le, provenance_sha256, donnees FROM connector_observations WHERE compte_id = ?1 AND id = ?2",
        )?;
        let mut rows = statement.query(params![compte_id, id])?;
        rows.next()?
            .map(|row| {
                Ok::<_, rusqlite::Error>(ConnectorObservation {
                    id: row.get(0)?,
                    compte_id: row.get(1)?,
                    fournisseur: row.get(2)?,
                    identifiant_externe: row.get(3)?,
                    portee: row.get(4)?,
                    periode: row.get(5)?,
                    reference_autorisation: row.get(6)?,
                    collecte_le: row.get(7)?,
                    provenance_sha256: row.get(8)?,
                    donnees: row.get(9)?,
                })
            })
            .transpose()
            .map_err(Into::into)
    }

    /// Stores `audit` under its own `audit_id` and returns that id (ADR 0009:
    /// one canonical id, no second row id). Saving the same id with the same content again is a no-op;
    /// the same id with different content is a [`StorageError::Conflict`],
    /// never a silent replacement.
    pub fn save_audit(&self, audit: &rgaa_core::AuditResult) -> Result<String, StorageError> {
        if audit.audit_id.trim().is_empty() {
            return Err(StorageError::InvalidAuditId);
        }
        let id = audit.audit_id.clone();
        let data = serde_json::to_string(audit)?;
        let bundle = audit_bundle(audit)?;
        let created_at = chrono::Utc::now().to_rfc3339();
        let tx = self.conn.unchecked_transaction()?;
        let inserted = tx.execute(
            "INSERT INTO audits (id, url, data, taux_global, etat_conformite, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(id) DO NOTHING",
            params![
                id,
                &audit.url,
                &data,
                audit.taux_global,
                &audit.etat_conformite,
                created_at
            ],
        )?;
        if inserted == 0 {
            let existing: String = tx.query_row(
                "SELECT data FROM audits WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )?;
            return if existing == data {
                Ok(id)
            } else {
                Err(StorageError::Conflict(id))
            };
        }
        insert_findings(&tx, &id, &bundle)?;
        tx.commit()?;
        Ok(id)
    }

    /// The stored audit as an `AuditBundle`, through the same mapping as the
    /// Instance (`rgaa_storage::Storage::get_bundle_by_audit_id`).
    pub fn get_bundle(&self, id: &str) -> Result<Option<rgaa_core::AuditBundle>, StorageError> {
        self.get_audit(id)?
            .map(|audit| audit_bundle(&audit))
            .transpose()
    }

    /// The findings rows of `audit_id`, in the bundle's order.
    pub fn list_findings(&self, audit_id: &str) -> Result<Vec<rgaa_core::Finding>, StorageError> {
        let mut statement = self
            .conn
            .prepare("SELECT data FROM findings WHERE audit_id = ?1 ORDER BY rowid")?;
        let rows = statement.query_map(params![audit_id], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }

    pub fn get_audit(&self, id: &str) -> Result<Option<rgaa_core::AuditResult>, StorageError> {
        let mut stmt = self.conn.prepare("SELECT data FROM audits WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            let data: String = row.get(0)?;
            let audit: rgaa_core::AuditResult = serde_json::from_str(&data)?;
            Ok(Some(audit))
        } else {
            Ok(None)
        }
    }

    pub fn list_audits(
        &self,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<AuditSummary>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, url, taux_global, etat_conformite, created_at FROM audits ORDER BY created_at DESC, id DESC LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(
            params![
                limit.clamp(1, 200) as i64,
                offset.min(i64::MAX as usize) as i64
            ],
            |row| {
                let created_str: String = row.get(4)?;
                let created_at = chrono::DateTime::parse_from_rfc3339(&created_str)
                    .map(|dt| dt.with_timezone(&chrono::Utc))
                    .map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            4,
                            rusqlite::types::Type::Text,
                            Box::new(error),
                        )
                    })?;
                Ok(AuditSummary {
                    id: row.get(0)?,
                    url: row.get(1)?,
                    taux_global: row.get(2)?,
                    etat_conformite: row.get(3)?,
                    created_at,
                })
            },
        )?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Appends a review decision on a stored audit; nothing is ever updated.
    pub fn append_review_decision(
        &self,
        audit_id: &str,
        decision: &rgaa_core::ReviewDecision,
    ) -> Result<(), StorageError> {
        if self.get_audit(audit_id)?.is_none() {
            return Err(StorageError::NotFound(audit_id.to_string()));
        }
        self.conn.execute(
            "INSERT INTO review_decisions (audit_id, evidence_digest, decision, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![
                audit_id,
                decision.evidence_digest,
                serde_json::to_string(decision)?,
                chrono::Utc::now().to_rfc3339()
            ],
        )?;
        Ok(())
    }

    /// Review decisions on `audit_id`, in the order they were appended.
    pub fn review_decisions_for_audit(
        &self,
        audit_id: &str,
    ) -> Result<Vec<rgaa_core::ReviewDecision>, StorageError> {
        let mut statement = self
            .conn
            .prepare("SELECT decision FROM review_decisions WHERE audit_id = ?1 ORDER BY seq")?;
        let rows = statement.query_map(params![audit_id], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }

    pub fn delete_audit(&self, id: &str) -> Result<(), StorageError> {
        let tx = self.conn.unchecked_transaction()?;
        let linked: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM dossier_snapshots WHERE audit_id = ?1)",
            params![id],
            |row| row.get(0),
        )?;
        if linked {
            return Err(StorageError::LinkedToDossier(id.to_string()));
        }
        let n = tx.execute("DELETE FROM audits WHERE id = ?1", params![id])?;
        if n == 0 {
            return Err(StorageError::NotFound(id.to_string()));
        }
        tx.execute(
            "DELETE FROM review_decisions WHERE audit_id = ?1",
            params![id],
        )?;
        tx.execute("DELETE FROM findings WHERE audit_id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    // Research plan methods (T1, #824)
    pub fn save_research_plan(&self, plan: &ResearchPlanRow) -> Result<String, StorageError> {
        if plan.id.trim().is_empty() {
            return Err(StorageError::InvalidAuditId);
        }
        let id = plan.id.clone();
        let concurrents = serde_json::to_string(&plan.concurrents)?;
        let seeds = serde_json::to_string(&plan.seeds)?;
        let created_at = plan.created_at.to_rfc3339();
        let completed_at = plan.completed_at.map(|dt| dt.to_rfc3339());

        let inserted = self.conn.execute(
            "INSERT INTO research_plans (id, org_id, compte_id, statut, description, marche, langue, concurrents, seeds, pages_cibles, requetes_ciblees, estimation_cout, cout_reel, created_at, completed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15) ON CONFLICT(id) DO UPDATE SET statut = EXCLUDED.statut, description = EXCLUDED.description, marche = EXCLUDED.marche, langue = EXCLUDED.langue, concurrents = EXCLUDED.concurrents, seeds = EXCLUDED.seeds, pages_cibles = EXCLUDED.pages_cibles, requetes_ciblees = EXCLUDED.requetes_ciblees, estimation_cout = EXCLUDED.estimation_cout, cout_reel = EXCLUDED.cout_reel, completed_at = EXCLUDED.completed_at",
            params![
                id,
                plan.org_id,
                plan.compte_id,
                plan.statut,
                plan.description,
                plan.marche,
                plan.langue,
                concurrents,
                seeds,
                plan.pages_cibles,
                plan.requetes_ciblees,
                plan.estimation_cout,
                plan.cout_reel,
                created_at,
                completed_at,
            ],
        )?;
        if inserted == 0 {
            // Check if existing content matches
            let existing: String = self.conn.query_row(
                "SELECT org_id, compte_id, statut, description, marche, langue, concurrents, seeds, pages_cibles, requetes_ciblees, estimation_cout, cout_reel, created_at, completed_at FROM research_plans WHERE id = ?1",
                params![id],
                |row| {
                    let org_id: String = row.get(0)?;
                    let compte_id: String = row.get(1)?;
                    let statut: String = row.get(2)?;
                    let description: String = row.get(3)?;
                    let marche: String = row.get(4)?;
                    let langue: String = row.get(5)?;
                    let concurrents: String = row.get(6)?;
                    let seeds: String = row.get(7)?;
                    let pages_cibles: i32 = row.get(8)?;
                    let requetes_ciblees: i32 = row.get(9)?;
                    let estimation_cout: f64 = row.get(10)?;
                    let cout_reel: f64 = row.get(11)?;
                    let created_at: String = row.get(12)?;
                    let completed_at: Option<String> = row.get(13)?;
                    Ok(serde_json::to_string(&serde_json::json!({
                        "org_id": org_id, "compte_id": compte_id, "statut": statut,
                        "description": description, "marche": marche, "langue": langue,
                        "concurrents": concurrents, "seeds": seeds, "pages_cibles": pages_cibles,
                        "requetes_ciblees": requetes_ciblees, "estimation_cout": estimation_cout,
                        "cout_reel": cout_reel, "created_at": created_at, "completed_at": completed_at
                    })).unwrap())
                },
            )?;
            // Simple comparison - if same data, OK
            let current_data = serde_json::to_string(&serde_json::json!({
                "org_id": plan.org_id, "compte_id": plan.compte_id, "statut": plan.statut,
                "description": plan.description, "marche": plan.marche, "langue": plan.langue,
                "concurrents": plan.concurrents, "seeds": plan.seeds, "pages_cibles": plan.pages_cibles,
                "requetes_ciblees": plan.requetes_ciblees, "estimation_cout": plan.estimation_cout,
                "cout_reel": plan.cout_reel, "created_at": created_at, "completed_at": completed_at
            })).unwrap();
            if existing == current_data {
                Ok(id)
            } else {
                Err(StorageError::Conflict(id))
            }
        } else {
            Ok(id)
        }
    }

    pub fn get_research_plan(&self, id: &str) -> Result<Option<ResearchPlanRow>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, org_id, compte_id, statut, description, marche, langue, concurrents, seeds, pages_cibles, requetes_ciblees, estimation_cout, cout_reel, created_at, completed_at FROM research_plans WHERE id = ?1"
        )?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            let concurrents: String = row.get(7)?;
            let seeds: String = row.get(8)?;
            let created_str: String = row.get(13)?;
            let completed_str: Option<String> = row.get(14)?;
            let created_at = chrono::DateTime::parse_from_rfc3339(&created_str)
                .map(|dt| dt.with_timezone(&chrono::Utc))
                .map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        13,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?;
            let completed_at = if let Some(cs) = completed_str {
                Some(
                    chrono::DateTime::parse_from_rfc3339(&cs)
                        .map(|dt| dt.with_timezone(&chrono::Utc))
                        .map_err(|error| {
                            rusqlite::Error::FromSqlConversionFailure(
                                14,
                                rusqlite::types::Type::Text,
                                Box::new(error),
                            )
                        })?,
                )
            } else {
                None
            };
            Ok(Some(ResearchPlanRow {
                id: row.get(0)?,
                org_id: row.get(1)?,
                compte_id: row.get(2)?,
                statut: row.get(3)?,
                description: row.get(4)?,
                marche: row.get(5)?,
                langue: row.get(6)?,
                concurrents: liste_json(7, &concurrents)?,
                seeds: liste_json(8, &seeds)?,
                pages_cibles: row.get(9)?,
                requetes_ciblees: row.get(10)?,
                estimation_cout: row.get(11)?,
                cout_reel: row.get(12)?,
                created_at,
                completed_at,
            }))
        } else {
            Ok(None)
        }
    }

    fn map_research_plan_row(row: &rusqlite::Row<'_>) -> Result<ResearchPlanRow, rusqlite::Error> {
        let concurrents: String = row.get(7)?;
        let seeds: String = row.get(8)?;
        let created_str: String = row.get(13)?;
        let completed_str: Option<String> = row.get(14)?;
        let created_at = chrono::DateTime::parse_from_rfc3339(&created_str)
            .map(|dt| dt.with_timezone(&chrono::Utc))
            .map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    13,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?;
        let completed_at = if let Some(cs) = completed_str {
            Some(
                chrono::DateTime::parse_from_rfc3339(&cs)
                    .map(|dt| dt.with_timezone(&chrono::Utc))
                    .map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            14,
                            rusqlite::types::Type::Text,
                            Box::new(error),
                        )
                    })?,
            )
        } else {
            None
        };
        Ok(ResearchPlanRow {
            id: row.get(0)?,
            org_id: row.get(1)?,
            compte_id: row.get(2)?,
            statut: row.get(3)?,
            description: row.get(4)?,
            marche: row.get(5)?,
            langue: row.get(6)?,
            concurrents: liste_json(7, &concurrents)?,
            seeds: liste_json(8, &seeds)?,
            pages_cibles: row.get(9)?,
            requetes_ciblees: row.get(10)?,
            estimation_cout: row.get(11)?,
            cout_reel: row.get(12)?,
            created_at,
            completed_at,
        })
    }

    pub fn list_research_plans(
        &self,
        compte_id: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<ResearchPlanRow>, StorageError> {
        let limit = limit.clamp(1, 200) as i64;
        let offset = offset.min(i64::MAX as usize) as i64;

        if let Some(cid) = compte_id {
            let mut stmt = self.conn.prepare(
                "SELECT id, org_id, compte_id, statut, description, marche, langue, concurrents, seeds, pages_cibles, requetes_ciblees, estimation_cout, cout_reel, created_at, completed_at FROM research_plans WHERE compte_id = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2 OFFSET ?3"
            )?;
            let rows = stmt.query_map(params![cid, limit, offset], Self::map_research_plan_row)?;
            let mut results = Vec::new();
            for row in rows {
                results.push(row?);
            }
            Ok(results)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, org_id, compte_id, statut, description, marche, langue, concurrents, seeds, pages_cibles, requetes_ciblees, estimation_cout, cout_reel, created_at, completed_at FROM research_plans ORDER BY created_at DESC, id DESC LIMIT ?1 OFFSET ?2"
            )?;
            let rows = stmt.query_map(params![limit, offset], Self::map_research_plan_row)?;
            let mut results = Vec::new();
            for row in rows {
                results.push(row?);
            }
            Ok(results)
        }
    }

    pub fn update_research_plan_status(
        &self,
        plan_id: &str,
        new_status: &str,
    ) -> Result<(), StorageError> {
        let completed_at = if new_status == "completed" || new_status == "partially_completed" {
            Some(chrono::Utc::now().to_rfc3339())
        } else {
            None
        };
        let n = self.conn.execute(
            "UPDATE research_plans SET statut = ?1, completed_at = ?2 WHERE id = ?3",
            params![new_status, completed_at, plan_id],
        )?;
        if n == 0 {
            return Err(StorageError::ResearchPlanNotFound(plan_id.to_string()));
        }
        Ok(())
    }

    pub fn save_research_observations(
        &mut self,
        plan_id: &str,
        observations: &[ResearchObservationRow],
    ) -> Result<(), StorageError> {
        if observations.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        for obs in observations {
            tx.execute(
                "INSERT INTO research_observations (id, plan_id, requete, page_url, impressions, clics, position_moyenne, preuve_sha256, tronque, collecte_le, org_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) ON CONFLICT(plan_id, requete, page_url) DO UPDATE SET impressions = EXCLUDED.impressions, clics = EXCLUDED.clics, position_moyenne = EXCLUDED.position_moyenne, preuve_sha256 = EXCLUDED.preuve_sha256, tronque = EXCLUDED.tronque, collecte_le = EXCLUDED.collecte_le",
                params![
                    obs.id, plan_id, obs.requete, obs.page_url, obs.impressions,
                    obs.clics, obs.position_moyenne, obs.preuve_sha256, obs.tronque,
                    obs.collecte_le.to_rfc3339(), obs.org_id,
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_research_observations(
        &self,
        plan_id: &str,
    ) -> Result<Vec<ResearchObservationRow>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, plan_id, requete, page_url, impressions, clics, position_moyenne, preuve_sha256, tronque, collecte_le, org_id FROM research_observations WHERE plan_id = ?1 ORDER BY collecte_le DESC"
        )?;
        let rows = stmt.query_map(params![plan_id], |row| {
            let collecte_str: String = row.get(9)?;
            let collecte_le = chrono::DateTime::parse_from_rfc3339(&collecte_str)
                .map(|dt| dt.with_timezone(&chrono::Utc))
                .map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        9,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?;
            Ok(ResearchObservationRow {
                id: row.get(0)?,
                plan_id: row.get(1)?,
                requete: row.get(2)?,
                page_url: row.get(3)?,
                impressions: row.get(4)?,
                clics: row.get(5)?,
                position_moyenne: row.get(6)?,
                preuve_sha256: row.get(7)?,
                tronque: row.get(8)?,
                collecte_le,
                org_id: row.get(10)?,
            })
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    pub fn save_research_clusters(
        &mut self,
        plan_id: &str,
        clusters: &[ResearchClusterRow],
    ) -> Result<(), StorageError> {
        if clusters.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        for cluster in clusters {
            let requetes = serde_json::to_string(&cluster.requetes)?;
            let pages_communes = serde_json::to_string(&cluster.pages_communes)?;
            let written = tx.execute(
                "INSERT INTO research_clusters (id, plan_id, requete_principale, requetes, pages_communes, impressions, cible, org_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT(id) DO UPDATE SET requete_principale = EXCLUDED.requete_principale, requetes = EXCLUDED.requetes, pages_communes = EXCLUDED.pages_communes, impressions = EXCLUDED.impressions, cible = EXCLUDED.cible WHERE research_clusters.plan_id = EXCLUDED.plan_id",
                params![
                    cluster.id, plan_id, cluster.requete_principale, requetes,
                    pages_communes, cluster.impressions, cluster.cible, cluster.org_id,
                ],
            )?;
            // id already taken by another plan: fail the whole batch.
            if written == 0 {
                return Err(StorageError::NotFound(plan_id.to_string()));
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_research_clusters(
        &self,
        plan_id: &str,
    ) -> Result<Vec<ResearchClusterRow>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, plan_id, requete_principale, requetes, pages_communes, impressions, cible, org_id FROM research_clusters WHERE plan_id = ?1 ORDER BY impressions DESC, requete_principale"
        )?;
        let rows = stmt.query_map(params![plan_id], |row| {
            let requetes: String = row.get(3)?;
            let pages_communes: String = row.get(4)?;
            Ok(ResearchClusterRow {
                id: row.get(0)?,
                plan_id: row.get(1)?,
                requete_principale: row.get(2)?,
                requetes: liste_json(3, &requetes)?,
                pages_communes: liste_json(4, &pages_communes)?,
                impressions: row.get(5)?,
                cible: row.get(6)?,
                org_id: row.get(7)?,
            })
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }
}

/// Record a finished audit in the local database that the TUI History view
/// and `rgaa history` both read.
///
/// Failures are logged, never propagated: the audit itself succeeded, and
/// losing the bookkeeping must not lose the result the caller is holding.
pub async fn record_audit(audit: &rgaa_core::AuditResult) {
    match storage().await {
        Ok(storage) => {
            if let Err(e) = storage.save_audit(audit) {
                tracing::warn!(error = %e, "failed to record audit in local history");
            }
        }
        Err(e) => tracing::warn!(error = %e, "failed to open the local audit database"),
    }
}

/// Applies `mode` to `path` on Unix; a no-op elsewhere.
///
/// Set after creation rather than via the open call because neither
/// `create_dir_all` nor SQLite takes a mode, and both are subject to the
/// umask. The window between creation and this call is not closed, but it
/// narrows the exposure from permanent to momentary.
#[cfg(unix)]
fn restrict_to_owner(path: &Path, mode: u32) -> Result<(), StorageError> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict_to_owner(_path: &Path, _mode: u32) -> Result<(), StorageError> {
    Ok(())
}

/// The audit database under the user's home directory.
///
/// Fails rather than falling back to the current directory. The old fallback
/// wrote `./.rgaa/audits.db` wherever the process happened to be started —
/// a checkout, a shared temp directory, a web root — which is a surprising
/// place to leave full audit results. Callers treat this as non-fatal: an
/// audit that cannot be recorded is still a completed audit.
pub async fn storage() -> Result<Storage, StorageError> {
    Storage::new(&default_db_path()?)
}

/// `~/.rgaa/audits.db`, the one local database every surface shares.
pub fn default_db_path() -> Result<PathBuf, StorageError> {
    Ok(dirs::home_dir()
        .ok_or(StorageError::NoHomeDirectory)?
        .join(".rgaa")
        .join("audits.db"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    /// A database of its own per test, so the suite never touches
    /// `~/.rgaa/audits.db`.
    fn temp_db() -> (tempfile::TempDir, std::path::PathBuf) {
        let directory = tempfile::tempdir().expect("private temporary directory");
        #[cfg(unix)]
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o755))
            .expect("make fixture directory permissive before storage opens it");
        let path = directory.path().join("audits.db");
        (directory, path)
    }

    #[test]
    fn a_batch_survives_reopening_and_is_replaced_by_its_id() {
        let (_directory, path) = temp_db();
        let far = chrono::Utc::now().timestamp() + 3600;
        Storage::new(&path)
            .expect("open")
            .save_batch("b1", "{\"v\":1}", far)
            .expect("save");
        let reopened = Storage::new(&path).expect("reopen");
        assert_eq!(
            reopened.get_batch("b1").expect("get").as_deref(),
            Some("{\"v\":1}")
        );
        reopened
            .save_batch("b1", "{\"v\":2}", far)
            .expect("replace");
        assert_eq!(
            reopened.get_batch("b1").expect("get").as_deref(),
            Some("{\"v\":2}")
        );
        assert_eq!(reopened.get_batch("other").expect("get"), None);
    }

    #[test]
    fn an_expired_batch_is_purged_by_the_next_write() {
        let (_directory, path) = temp_db();
        let storage = Storage::new(&path).expect("open");
        storage.save_batch("old", "{}", 1).expect("save old");
        storage
            .save_batch("new", "{}", chrono::Utc::now().timestamp() + 3600)
            .expect("save new");
        assert_eq!(storage.get_batch("old").expect("get"), None);
        assert!(storage.get_batch("new").expect("get").is_some());
    }

    #[test]
    fn a_corrupt_stored_list_is_an_error_not_an_empty_list() {
        assert_eq!(liste_json(0, r#"["a"]"#).expect("list"), vec!["a"]);
        assert!(liste_json(0, "[").is_err());
    }

    /// A stored audit holds every crawled URL, page titles and the full
    /// evaluation, so the database must not be readable by other local users.
    /// `create_dir_all` and SQLite both honour the umask, which is commonly
    /// 022, so without an explicit chmod this lands world-readable.
    #[cfg(unix)]
    #[test]
    fn the_database_and_its_directory_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;

        let (_directory, path) = temp_db();
        let _storage = Storage::new(&path).expect("open");

        let dir_mode = std::fs::metadata(path.parent().expect("parent"))
            .expect("dir metadata")
            .permissions()
            .mode()
            & 0o777;
        let file_mode = std::fs::metadata(&path)
            .expect("file metadata")
            .permissions()
            .mode()
            & 0o777;

        assert_eq!(
            dir_mode, 0o700,
            "directory must not be group/world readable"
        );
        assert_eq!(
            file_mode, 0o600,
            "database must not be group/world readable"
        );
    }

    fn audit(url: &str, taux: f64) -> rgaa_core::AuditResult {
        rgaa_core::AuditResult {
            echantillon_propose: Vec::new(),
            cost: None,
            audit_run: None,
            // One pipeline id per audit, as the orchestrator assigns.
            audit_id: format!("pipeline-{url}"),
            navigateur_audit: None,
            url: url.to_string(),
            pages: Vec::new(),
            site_criteria: Vec::new(),
            total_criteria: 0,
            passed: 0,
            failed: 0,
            na: 0,
            overall_compliance: taux,
            taux_global: taux,
            coverage_percent: 0.0,
            automatic_verdict_coverage_percent: 0.0,
            test_evidence_coverage_percent: 0.0,
            verified_compliance_percent: 0.0,
            etat_conformite: "partielle".to_string(),
            duration_ms: 12,
            audit_complete: false,
            audit_type: rgaa_core::AuditType::Complet,
            domain_observations: Vec::new(),
            preuves_plugins: Vec::new(),
        }
    }

    /// An audit with one failed criterion, so its bundle has one finding.
    fn audit_with_finding(url: &str) -> rgaa_core::AuditResult {
        let mut audit = audit(url, 0.0);
        audit.pages = vec![rgaa_core::PageResult {
            url: url.to_string(),
            title: Some("Home".into()),
            criteria: vec![rgaa_core::CriterionResult {
                criterion_id: "1.1".into(),
                title: "Image alt".into(),
                classification: rgaa_core::Classification::Deterministe,
                status: rgaa_core::CriterionStatus::Fail,
                violations: vec![rgaa_core::Violation {
                    rule_id: "image-alt".into(),
                    impact: "critical".into(),
                    description: "Missing alt".into(),
                    nodes_affected: 2,
                    nodes: vec![],
                    targets: vec![],
                }],
                confidence: None,
                raw_confidence: None,
                justification: None,
                source: "axe".into(),
                citations: vec![],
                considered_sources: vec![],
                tests: vec![],
                automated_verdict: None,
                verdict_basis: Vec::new(),
                evidence: Vec::new(),
                confidence_calibration_version: None,
                review_required: false,
                review_reason: None,
                verified_status: None,
                review_events: Vec::new(),
            }],
            compliance_rate: 0.0,
            crawl_depth: 0,
        }];
        audit
    }

    #[test]
    fn a_saved_audit_reads_back_as_its_bundle_and_findings() {
        let (_directory, path) = temp_db();
        let storage = Storage::new(&path).expect("open");
        let stored = audit_with_finding("https://e.test/");
        let expected = rgaa_core::AuditBundle::try_from(stored.clone()).expect("bundle");
        assert_eq!(expected.findings.len(), 1);

        let id = storage.save_audit(&stored).expect("save");
        // A repeated identical save is idempotent: no duplicate findings rows.
        storage.save_audit(&stored).expect("save again");
        assert_eq!(
            storage.get_bundle(&id).expect("bundle"),
            Some(expected.clone())
        );
        assert_eq!(
            storage.list_findings(&id).expect("findings"),
            expected.findings
        );

        storage.delete_audit(&id).expect("delete");
        assert!(storage.list_findings(&id).expect("findings").is_empty());
        assert_eq!(storage.get_bundle(&id).expect("bundle"), None);
    }

    #[test]
    fn a_version_0_database_is_migrated_and_its_findings_backfilled() {
        let (_directory, path) = temp_db();
        let stored = audit_with_finding("https://e.test/");
        {
            // The schema every `audits.db` had before SCHEMA_VERSION existed.
            let conn = Connection::open(&path).expect("open raw");
            conn.execute_batch(
                "CREATE TABLE audits (id TEXT PRIMARY KEY, url TEXT NOT NULL, data TEXT NOT NULL,
                 taux_global REAL NOT NULL, etat_conformite TEXT NOT NULL, created_at TEXT NOT NULL);",
            )
            .expect("old schema");
            for (id, data) in [
                (
                    stored.audit_id.as_str(),
                    serde_json::to_string(&stored).unwrap(),
                ),
                ("unreadable", "{}".to_string()),
            ] {
                conn.execute(
                    "INSERT INTO audits VALUES (?1, 'https://e.test/', ?2, 0.0, 'partielle', ?3)",
                    params![id, data, chrono::Utc::now().to_rfc3339()],
                )
                .expect("old row");
            }
        }

        let expected = rgaa_core::AuditBundle::try_from(stored.clone()).expect("bundle");
        for _ in 0..2 {
            // Reopening a migrated file changes nothing.
            let storage = Storage::new(&path).expect("open old database");
            let version: i32 = storage
                .conn
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .expect("version");
            assert_eq!(version, SCHEMA_VERSION);
            assert_eq!(
                storage.get_audit(&stored.audit_id).expect("get"),
                Some(stored.clone())
            );
            assert_eq!(
                storage.list_findings(&stored.audit_id).expect("findings"),
                expected.findings
            );
            assert!(storage
                .list_findings("unreadable")
                .expect("findings")
                .is_empty());
        }
    }

    #[test]
    fn read_only_open_reads_without_creating_or_writing() {
        let (_directory, path) = temp_db();
        assert!(Storage::open_read_only(&path).is_err());
        assert!(!path.exists(), "a missing database is not created");

        let id = Storage::new(&path)
            .expect("open database")
            .save_audit(&audit("https://example.com/", 50.0))
            .expect("save");
        let before = std::fs::read(&path).expect("database bytes");
        let reader = Storage::open_read_only(&path).expect("read-only open");
        assert_eq!(reader.list_audits(10, 0).expect("list").len(), 1);
        assert!(reader.get_audit(&id).expect("get").is_some());
        assert!(reader
            .save_audit(&audit("https://example.com/other", 1.0))
            .is_err());
        assert_eq!(std::fs::read(&path).expect("database bytes"), before);
    }

    #[test]
    fn review_decisions_are_appended_in_order_and_leave_the_audit_untouched() {
        let (_dir, path) = temp_db();
        let storage = Storage::new(&path).expect("open database");
        let mut stored = audit("https://e.test/", 40.0);
        stored.echantillon_propose = vec![rgaa_core::PageProposee {
            id: "P01".into(),
            page_type: "Page obligatoire".into(),
            url: "https://e.test/".into(),
            justification: "accueil".into(),
        }];
        let id = storage.save_audit(&stored).expect("save");
        let decide = |d: &rgaa_core::DecisionEchantillon, par: &str| {
            rgaa_core::decider_echantillon(&stored, d, par, "t").expect("decision")
        };
        let remplacer = rgaa_core::DecisionEchantillon::Remplacer {
            urls: vec!["https://e.test/panier".into()],
            justification: "panier".into(),
        };
        storage
            .append_review_decision(&id, &decide(&remplacer, "A"))
            .expect("append");
        storage
            .append_review_decision(&id, &decide(&rgaa_core::DecisionEchantillon::Accepter, "B"))
            .expect("append");
        let journal = storage.review_decisions_for_audit(&id).expect("list");
        assert_eq!(journal.len(), 2);
        let audit = storage.get_audit(&id).unwrap().unwrap();
        assert_eq!(audit, stored);
        let retenu = rgaa_core::echantillon_retenu(&audit, &journal);
        assert_eq!(retenu.etat, rgaa_core::EtatEchantillon::Valide);
        assert_eq!(retenu.decide_par.as_deref(), Some("B"));
        assert!(matches!(
            storage.append_review_decision("absent", &journal[0]),
            Err(StorageError::NotFound(_))
        ));
        storage.delete_audit(&id).expect("delete");
        assert!(storage.review_decisions_for_audit(&id).unwrap().is_empty());
    }

    #[test]
    fn audit_delete_rolls_back_when_decision_cleanup_fails() {
        let (_dir, path) = temp_db();
        let storage = Storage::new(&path).expect("open database");
        let stored = audit("https://e.test/", 40.0);
        let id = storage.save_audit(&stored).expect("save");
        let decision = rgaa_core::decider_echantillon(
            &stored,
            &rgaa_core::DecisionEchantillon::Remplacer {
                urls: vec!["https://e.test/panier".into()],
                justification: "panier".into(),
            },
            "A",
            "t",
        )
        .expect("decision");
        storage
            .append_review_decision(&id, &decision)
            .expect("append");
        storage
            .conn
            .execute_batch(
                "CREATE TRIGGER fail_review_cleanup BEFORE DELETE ON review_decisions
                 BEGIN SELECT RAISE(ABORT, 'cleanup interrupted'); END;",
            )
            .expect("create failure trigger");

        assert!(storage.delete_audit(&id).is_err());
        assert_eq!(storage.get_audit(&id).unwrap(), Some(stored));
        assert_eq!(storage.review_decisions_for_audit(&id).unwrap().len(), 1);
    }

    #[test]
    fn saved_audits_round_trip() {
        let (_directory, path) = temp_db();
        let storage = Storage::new(&path).expect("open database");

        let first = storage
            .save_audit(&audit("https://example.com/one", 40.0))
            .expect("save first");
        let second = storage
            .save_audit(&audit("https://example.com/two", 90.0))
            .expect("save second");
        assert_ne!(first, second, "each audit gets its own id");

        let listed = storage.list_audits(10, 0).expect("list audits");
        assert_eq!(listed.len(), 2);
        let urls: Vec<&str> = listed.iter().map(|a| a.url.as_str()).collect();
        assert!(urls.contains(&"https://example.com/one"));
        assert!(urls.contains(&"https://example.com/two"));

        let stored = storage.get_audit(&second).expect("get audit");
        assert_eq!(
            stored.map(|a| a.taux_global),
            Some(90.0),
            "the full result round-trips, not just the summary"
        );

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn provenance_survives_a_restart_unchanged() {
        let (_directory, path) = temp_db();
        let mut stored = audit("https://example.com/restart", 55.0);
        stored.audit_run = Some(rgaa_core::AuditRun::from_rgaa_result(
            &stored,
            "org-1",
            "account-1",
        ));
        let expected = stored.audit_run.clone().unwrap().provenance;
        assert_eq!(expected.len(), 1);
        let id = {
            let storage = Storage::new(&path).expect("open database");
            storage.save_audit(&stored).expect("save")
        };
        // The first Storage is dropped: reopen the same file as a restarted process would.
        let reopened = Storage::new(&path).expect("reopen database");
        let reloaded = reopened.get_audit(&id).expect("get").expect("audit kept");
        let run = reloaded.audit_run.expect("audit_run kept");
        assert_eq!(
            run.provenance, expected,
            "provenance is read back identically"
        );
        assert!(run
            .validate_binding("org-1", "account-1", &run.asset_id)
            .is_ok());
        assert_eq!(
            run.validate_binding("org-1", "other-account", &run.asset_id),
            Err(rgaa_core::AuditRunError::ForeignBinding)
        );
        let bundle = rgaa_core::AuditBundle::try_from(reopened.get_audit(&id).unwrap().unwrap())
            .expect("bundle");
        assert_eq!(
            bundle.provenance, expected,
            "exports see the stored provenance"
        );
    }

    #[test]
    fn list_honours_the_limit_and_delete_reports_a_miss() {
        let (_directory, path) = temp_db();
        let storage = Storage::new(&path).expect("open database");
        for i in 0..3 {
            storage
                .save_audit(&audit(&format!("https://example.com/{i}"), 50.0))
                .expect("save");
        }

        assert_eq!(storage.list_audits(2, 0).expect("list").len(), 2);
        assert!(matches!(
            storage.delete_audit("no-such-id"),
            Err(StorageError::NotFound(_))
        ));

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn list_paginates_and_clamps_its_page_size() {
        let (_directory, path) = temp_db();
        let storage = Storage::new(&path).expect("open database");
        for i in 0..3 {
            storage
                .save_audit(&audit(&format!("https://example.com/{i}"), i as f64))
                .expect("save");
        }
        storage
            .conn
            .execute(
                "UPDATE audits SET created_at = '2026-01-01T00:00:00+00:00'",
                [],
            )
            .expect("tie timestamps");
        let first = storage.list_audits(0, 0).expect("zero limit clamps to one");
        let second = storage.list_audits(1, 1).expect("second page");
        assert_eq!(first.len(), 1);
        assert_eq!(second.len(), 1);
        assert_ne!(first[0].id, second[0].id);
        let mut ids = [first[0].id.as_str(), second[0].id.as_str()];
        ids.sort_unstable_by(|a, b| b.cmp(a));
        assert_eq!(
            first[0].id, ids[0],
            "equal timestamps sort by descending id"
        );
        assert_eq!(
            storage
                .list_audits(usize::MAX, 0)
                .expect("large limit clamps")
                .len(),
            3
        );
        assert!(storage
            .list_audits(1, usize::MAX)
            .expect("large offset clamps")
            .is_empty());
    }

    /// ADR 0009: the id the pipeline gave the audit is the id it is stored
    /// and read back under, so `audit_url` can hand it out as relisible.
    #[test]
    fn an_audit_is_stored_under_its_own_id_and_resaving_it_is_idempotent() {
        let (_directory, path) = temp_db();
        let storage = Storage::new(&path).expect("open database");
        let original = audit("https://example.com/", 75.0);

        let id = storage.save_audit(&original).expect("save");
        assert_eq!(id, original.audit_id);
        assert_eq!(
            storage.save_audit(&original).expect("same content again"),
            id
        );
        assert_eq!(storage.list_audits(10, 0).expect("list").len(), 1);
        assert_eq!(
            storage.get_audit(&id).expect("get").map(|a| a.audit_id),
            Some(id.clone())
        );

        let mut changed = original.clone();
        changed.taux_global = 10.0;
        assert!(
            matches!(storage.save_audit(&changed), Err(StorageError::Conflict(ref c)) if *c == id),
            "same id, different content must not replace the stored audit"
        );
        assert_eq!(
            storage.get_audit(&id).expect("get").map(|a| a.taux_global),
            Some(75.0)
        );
    }

    #[test]
    fn an_audit_without_an_id_is_rejected() {
        let (_directory, path) = temp_db();
        let storage = Storage::new(&path).expect("open database");
        let mut anonymous = audit("https://example.com/", 50.0);
        anonymous.audit_id = String::new();

        assert!(matches!(
            storage.save_audit(&anonymous),
            Err(StorageError::InvalidAuditId)
        ));
    }

    fn new_dossier() -> NewDossier {
        NewDossier {
            client: "Mairie de Test".into(),
            site: "https://e.test/".into(),
            perimetre: "Pages publiques du site".into(),
            referentiel_version: "RGAA 4.1.2".into(),
            moteur_version: "0.1.0".into(),
            declared_actor: Some("auditrice".into()),
        }
    }

    fn decision(detail: serde_json::Value) -> NewDecision {
        NewDecision {
            declared_actor: "auditrice".into(),
            reason: "Contraste mesuré sous 4,5:1".into(),
            evidence_ref: "audit-1#contraste".into(),
            detail,
        }
    }

    #[test]
    fn a_dossier_is_resumed_after_reopening_with_its_snapshots_and_events() {
        let (_directory, path) = temp_db();
        let stored = audit_with_finding("https://e.test/");
        let bundle = rgaa_core::AuditBundle::try_from(stored.clone()).expect("bundle");
        let id = {
            let storage = Storage::new(&path).expect("open");
            storage.save_audit(&stored).expect("save audit");
            let dossier = storage.create_dossier(&new_dossier()).expect("create");
            assert_eq!(dossier.etape, EtapeDossier::Cadrage);
            assert_eq!(dossier.schema_version, DOSSIER_SCHEMA_VERSION);
            storage
                .set_etape(&dossier.id, EtapeDossier::CollecteAutomatique, None, None)
                .expect("stage");
            // Same stage again, and the same audit twice: nothing more recorded.
            storage
                .set_etape(&dossier.id, EtapeDossier::CollecteAutomatique, None, None)
                .expect("same stage");
            storage
                .link_snapshot(&dossier.id, &stored.audit_id, "audit_url")
                .expect("link");
            let after_first = storage.get_dossier(&dossier.id).unwrap().unwrap();
            storage
                .link_snapshot(&dossier.id, &stored.audit_id, "audit_url")
                .expect("link again");
            assert_eq!(
                storage.get_dossier(&dossier.id).unwrap().unwrap(),
                after_first
            );
            let seq = storage
                .record_decision(
                    &dossier.id,
                    &decision(serde_json::json!({"critere": "3.2"})),
                )
                .expect("decision");
            let events = storage.list_events(&dossier.id).expect("events");
            assert_eq!(events.last().map(|event| event.seq), Some(seq));
            dossier.id
        };

        let storage = Storage::new(&path).expect("reopen");
        let dossier = storage.get_dossier(&id).expect("get").expect("dossier");
        assert_eq!(dossier.etape, EtapeDossier::CollecteAutomatique);
        assert_eq!(dossier.client, "Mairie de Test");
        assert_eq!(storage.list_dossiers(10).expect("list")[0].id, id);
        assert_eq!(
            storage.list_snapshots(&id).expect("snapshots"),
            vec![DossierSnapshot {
                audit_id: stored.audit_id.clone(),
                source: "audit_url".into(),
                bundle_schema_version: bundle.schema_version,
                linked_at: storage.list_snapshots(&id).expect("again")[0]
                    .linked_at
                    .clone(),
            }]
        );
        let events = storage.list_events(&id).expect("events");
        assert_eq!(
            events.iter().map(|event| event.kind).collect::<Vec<_>>(),
            [
                EvenementKind::Creation,
                EvenementKind::EtapeChangee,
                EvenementKind::SnapshotLie,
                EvenementKind::Decision
            ]
        );
        assert_eq!(
            events[1].detail,
            serde_json::json!({"avant": "cadrage", "apres": "collecte_automatique"})
        );
        assert_eq!(events[3].evidence_ref.as_deref(), Some("audit-1#contraste"));
    }

    #[test]
    fn a_decision_needs_author_reason_and_evidence_and_never_a_secret() {
        let (_directory, path) = temp_db();
        let storage = Storage::new(&path).expect("open");
        let id = storage.create_dossier(&new_dossier()).expect("create").id;

        let mut no_author = decision(serde_json::json!({}));
        no_author.declared_actor = " ".into();
        let mut no_evidence = decision(serde_json::json!({}));
        no_evidence.evidence_ref = String::new();
        let mut no_reason = decision(serde_json::json!({}));
        no_reason.reason = String::new();
        let cookie = decision(serde_json::json!({"headers": {"Set-Cookie": "sid=1"}}));
        let session = decision(serde_json::json!({"sessionId": "abc"}));
        for refused in [no_author, no_evidence, no_reason, cookie, session] {
            assert!(matches!(
                storage.record_decision(&id, &refused),
                Err(StorageError::InvalidDossier(_))
            ));
        }
        assert!(matches!(
            storage.record_decision("absent", &decision(serde_json::json!({}))),
            Err(StorageError::NotFound(_))
        ));
        assert_eq!(storage.list_events(&id).expect("events").len(), 1);
    }

    #[test]
    fn dossier_events_and_snapshots_cannot_be_rewritten_and_a_snapshot_audit_stays() {
        let (_directory, path) = temp_db();
        let storage = Storage::new(&path).expect("open");
        let stored = audit_with_finding("https://e.test/");
        let dossier = storage.create_dossier(&new_dossier()).expect("create");

        assert!(matches!(
            storage.link_snapshot(&dossier.id, &stored.audit_id, "audit_url"),
            Err(StorageError::NotFound(_))
        ));
        storage.save_audit(&stored).expect("save audit");
        storage
            .link_snapshot(&dossier.id, &stored.audit_id, "audit_url")
            .expect("link");

        for statement in [
            "UPDATE dossier_events SET reason = 'x'",
            "DELETE FROM dossier_events",
            "UPDATE dossier_snapshots SET source = 'x'",
            "DELETE FROM dossier_snapshots",
        ] {
            assert!(storage.conn.execute(statement, []).is_err(), "{statement}");
        }
        assert!(matches!(
            storage.delete_audit(&stored.audit_id),
            Err(StorageError::LinkedToDossier(_))
        ));
        assert!(storage.get_audit(&stored.audit_id).expect("get").is_some());
        assert!(matches!(
            storage.set_etape("absent", EtapeDossier::Export, None, None),
            Err(StorageError::NotFound(_))
        ));
        assert!(matches!(
            storage.create_dossier(&NewDossier {
                client: " ".into(),
                ..new_dossier()
            }),
            Err(StorageError::InvalidDossier(_))
        ));
    }
}
