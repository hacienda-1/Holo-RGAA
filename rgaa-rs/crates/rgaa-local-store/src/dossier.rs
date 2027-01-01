//! Dossier de mission (#562): the durable, resumable record that links audit
//! snapshots to a workflow and an append-only event log, in the same SQLite
//! file as the audits (ADR 0009).
//!
//! A snapshot is a reference to an `audits` row (the `AuditBundle` itself is
//! never copied), so a re-audit is a second snapshot of the same dossier. Rows
//! of `dossier_events` and `dossier_snapshots` are never updated or deleted:
//! SQLite triggers abort both. Events carry no cookie or session secret.

use crate::{Storage, StorageError};
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Version of the dossier contract, written on every dossier row.
pub const DOSSIER_SCHEMA_VERSION: i32 = 1;

/// The visible workflow, in order. The store records the current stage and
/// every change of it; it does not decide that a stage is complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EtapeDossier {
    Cadrage,
    PiecesEtPerimetre,
    Echantillon,
    CollecteAutomatique,
    TestsGuides,
    RevueHumaine,
    Remediation,
    ReAudit,
    RevueFinale,
    Export,
    Publication,
}

impl EtapeDossier {
    pub const ALL: [Self; 11] = [
        Self::Cadrage,
        Self::PiecesEtPerimetre,
        Self::Echantillon,
        Self::CollecteAutomatique,
        Self::TestsGuides,
        Self::RevueHumaine,
        Self::Remediation,
        Self::ReAudit,
        Self::RevueFinale,
        Self::Export,
        Self::Publication,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cadrage => "cadrage",
            Self::PiecesEtPerimetre => "pieces_et_perimetre",
            Self::Echantillon => "echantillon",
            Self::CollecteAutomatique => "collecte_automatique",
            Self::TestsGuides => "tests_guides",
            Self::RevueHumaine => "revue_humaine",
            Self::Remediation => "remediation",
            Self::ReAudit => "re_audit",
            Self::RevueFinale => "revue_finale",
            Self::Export => "export",
            Self::Publication => "publication",
        }
    }
}

impl FromSql for EtapeDossier {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let text = value.as_str()?;
        Self::ALL
            .into_iter()
            .find(|etape| etape.as_str() == text)
            .ok_or_else(|| FromSqlError::Other(format!("unknown dossier stage: {text}").into()))
    }
}

/// What an event records. `Decision` is the only kind a caller writes
/// directly; the others are written by the operation that causes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvenementKind {
    Creation,
    EtapeChangee,
    SnapshotLie,
    Decision,
    PieceAjoutee,
}

impl EvenementKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Creation => "creation",
            Self::EtapeChangee => "etape_changee",
            Self::SnapshotLie => "snapshot_lie",
            Self::Decision => "decision",
            Self::PieceAjoutee => "piece_ajoutee",
        }
    }
}

impl FromSql for EvenementKind {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let text = value.as_str()?;
        [
            Self::Creation,
            Self::EtapeChangee,
            Self::SnapshotLie,
            Self::Decision,
            Self::PieceAjoutee,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == text)
        .ok_or_else(|| FromSqlError::Other(format!("unknown dossier event: {text}").into()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dossier {
    pub id: String,
    pub schema_version: i32,
    pub client: String,
    pub site: String,
    /// The scope the client authorised.
    pub perimetre: String,
    pub referentiel_version: String,
    pub moteur_version: String,
    pub etape: EtapeDossier,
    /// RFC 3339, UTC.
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct NewDossier {
    pub client: String,
    pub site: String,
    pub perimetre: String,
    pub referentiel_version: String,
    pub moteur_version: String,
    pub declared_actor: Option<String>,
}

/// An audit stored in `audits`, attached to a dossier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DossierSnapshot {
    pub audit_id: String,
    pub source: String,
    /// `AuditBundle.schema_version` at the time of the link.
    pub bundle_schema_version: String,
    pub linked_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DossierEvent {
    pub seq: i64,
    pub dossier_id: String,
    pub kind: EvenementKind,
    /// Who the caller says acted. Free text: it is not an authenticated identity.
    pub declared_actor: Option<String>,
    pub reason: Option<String>,
    pub evidence_ref: Option<String>,
    pub detail: Value,
    pub created_at: String,
}

/// A human decision: all four parts are required.
#[derive(Debug, Clone)]
pub struct NewDecision {
    pub declared_actor: String,
    pub reason: String,
    pub evidence_ref: String,
    pub detail: Value,
}

pub(crate) fn create_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS dossiers (
            id TEXT PRIMARY KEY,
            schema_version INTEGER NOT NULL,
            client TEXT NOT NULL,
            site TEXT NOT NULL,
            perimetre TEXT NOT NULL,
            referentiel_version TEXT NOT NULL,
            moteur_version TEXT NOT NULL,
            etape TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS dossier_snapshots (
            dossier_id TEXT NOT NULL REFERENCES dossiers(id),
            audit_id TEXT NOT NULL,
            source TEXT NOT NULL,
            bundle_schema_version TEXT NOT NULL,
            linked_at TEXT NOT NULL,
            PRIMARY KEY (dossier_id, audit_id)
        );
        CREATE INDEX IF NOT EXISTS dossier_snapshots_audit ON dossier_snapshots (audit_id);
        CREATE TABLE IF NOT EXISTS dossier_events (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            dossier_id TEXT NOT NULL REFERENCES dossiers(id),
            kind TEXT NOT NULL,
            declared_actor TEXT,
            reason TEXT,
            evidence_ref TEXT,
            detail TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS dossier_events_dossier ON dossier_events (dossier_id, seq);
        CREATE TRIGGER IF NOT EXISTS dossier_events_no_update BEFORE UPDATE ON dossier_events
            BEGIN SELECT RAISE(ABORT, 'dossier_events is append-only'); END;
        CREATE TRIGGER IF NOT EXISTS dossier_events_no_delete BEFORE DELETE ON dossier_events
            BEGIN SELECT RAISE(ABORT, 'dossier_events is append-only'); END;
        CREATE TRIGGER IF NOT EXISTS dossier_snapshots_no_update BEFORE UPDATE ON dossier_snapshots
            BEGIN SELECT RAISE(ABORT, 'dossier_snapshots is append-only'); END;
        CREATE TRIGGER IF NOT EXISTS dossier_snapshots_no_delete BEFORE DELETE ON dossier_snapshots
            BEGIN SELECT RAISE(ABORT, 'dossier_snapshots is append-only'); END;",
    )
}

pub(crate) fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
}

pub(crate) fn required(name: &str, value: &str) -> Result<(), StorageError> {
    if value.trim().is_empty() {
        return Err(StorageError::InvalidDossier(format!("{name} is required")));
    }
    Ok(())
}

/// Refuses an event whose detail has a key that names a cookie or a session
/// secret. shortcut: key names only, values are not inspected; widen the list
/// when a new kind of detail is added.
fn reject_secrets(value: &Value) -> Result<(), StorageError> {
    const SECRET_KEYS: [&str; 7] = [
        "cookie",
        "authorization",
        "token",
        "password",
        "secret",
        "apikey",
        "session",
    ];
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                let normalized = key.to_ascii_lowercase().replace(['-', '_'], "");
                if SECRET_KEYS.iter().any(|secret| normalized.contains(secret)) {
                    return Err(StorageError::InvalidDossier(format!(
                        "event detail must not carry a secret: {key}"
                    )));
                }
                reject_secrets(inner)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                reject_secrets(item)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn insert_event(
    conn: &Connection,
    dossier_id: &str,
    kind: EvenementKind,
    declared_actor: Option<&str>,
    reason: Option<&str>,
    evidence_ref: Option<&str>,
    detail: &Value,
) -> Result<i64, StorageError> {
    reject_secrets(detail)?;
    conn.execute(
        "INSERT INTO dossier_events (dossier_id, kind, declared_actor, reason, evidence_ref, detail, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            dossier_id,
            kind.as_str(),
            declared_actor,
            reason,
            evidence_ref,
            serde_json::to_string(detail)?,
            now()
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Bumps `updated_at`; the dossier not existing is the one error.
pub(crate) fn touch(conn: &Connection, dossier_id: &str) -> Result<(), StorageError> {
    let changed = conn.execute(
        "UPDATE dossiers SET updated_at = ?1 WHERE id = ?2",
        params![now(), dossier_id],
    )?;
    if changed == 0 {
        return Err(StorageError::NotFound(dossier_id.to_string()));
    }
    Ok(())
}

const DOSSIER_COLUMNS: &str = "id, schema_version, client, site, perimetre, referentiel_version, moteur_version, etape, created_at, updated_at";

fn dossier_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Dossier> {
    Ok(Dossier {
        id: row.get(0)?,
        schema_version: row.get(1)?,
        client: row.get(2)?,
        site: row.get(3)?,
        perimetre: row.get(4)?,
        referentiel_version: row.get(5)?,
        moteur_version: row.get(6)?,
        etape: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

impl Storage {
    /// Immediate, so two processes sharing the file never interleave a
    /// read-then-write.
    pub(crate) fn immediate(&self) -> Result<Transaction<'_>, StorageError> {
        Ok(Transaction::new_unchecked(
            &self.conn,
            TransactionBehavior::Immediate,
        )?)
    }

    /// Creates a dossier at the `cadrage` stage. Dossier and creation event
    /// are written in one transaction.
    pub fn create_dossier(&self, new: &NewDossier) -> Result<Dossier, StorageError> {
        required("client", &new.client)?;
        required("site", &new.site)?;
        required("perimetre", &new.perimetre)?;
        required("referentiel_version", &new.referentiel_version)?;
        required("moteur_version", &new.moteur_version)?;
        let created_at = now();
        let dossier = Dossier {
            id: uuid::Uuid::new_v4().to_string(),
            schema_version: DOSSIER_SCHEMA_VERSION,
            client: new.client.clone(),
            site: new.site.clone(),
            perimetre: new.perimetre.clone(),
            referentiel_version: new.referentiel_version.clone(),
            moteur_version: new.moteur_version.clone(),
            etape: EtapeDossier::Cadrage,
            updated_at: created_at.clone(),
            created_at,
        };
        let tx = self.immediate()?;
        tx.execute(
            &format!("INSERT INTO dossiers ({DOSSIER_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"),
            params![
                dossier.id,
                dossier.schema_version,
                dossier.client,
                dossier.site,
                dossier.perimetre,
                dossier.referentiel_version,
                dossier.moteur_version,
                dossier.etape.as_str(),
                dossier.created_at,
                dossier.updated_at
            ],
        )?;
        insert_event(
            &tx,
            &dossier.id,
            EvenementKind::Creation,
            new.declared_actor.as_deref(),
            None,
            None,
            &json!({ "etape": dossier.etape.as_str() }),
        )?;
        tx.commit()?;
        Ok(dossier)
    }

    pub fn get_dossier(&self, id: &str) -> Result<Option<Dossier>, StorageError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {DOSSIER_COLUMNS} FROM dossiers WHERE id = ?1"),
                params![id],
                dossier_from_row,
            )
            .optional()?)
    }

    /// The most recently updated dossiers first; `limit` is bounded to 1..=200.
    pub fn list_dossiers(&self, limit: u32) -> Result<Vec<Dossier>, StorageError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {DOSSIER_COLUMNS} FROM dossiers ORDER BY updated_at DESC, id DESC LIMIT ?1"
        ))?;
        let rows =
            statement.query_map(params![i64::from(limit.clamp(1, 200))], dossier_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Moves the dossier to `etape` and records the stage before and after.
    /// Moving to the stage it is already at records nothing.
    pub fn set_etape(
        &self,
        dossier_id: &str,
        etape: EtapeDossier,
        declared_actor: Option<&str>,
        reason: Option<&str>,
    ) -> Result<Dossier, StorageError> {
        let tx = self.immediate()?;
        let before: EtapeDossier = tx
            .query_row(
                "SELECT etape FROM dossiers WHERE id = ?1",
                params![dossier_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| StorageError::NotFound(dossier_id.to_string()))?;
        if before != etape {
            touch(&tx, dossier_id)?;
            tx.execute(
                "UPDATE dossiers SET etape = ?1 WHERE id = ?2",
                params![etape.as_str(), dossier_id],
            )?;
            insert_event(
                &tx,
                dossier_id,
                EvenementKind::EtapeChangee,
                declared_actor,
                reason,
                None,
                &json!({ "avant": before.as_str(), "apres": etape.as_str() }),
            )?;
        }
        tx.commit()?;
        self.get_dossier(dossier_id)?
            .ok_or_else(|| StorageError::NotFound(dossier_id.to_string()))
    }

    /// Attaches the stored audit `audit_id` to the dossier. Linking the same
    /// audit twice changes nothing; an unknown audit is `NotFound`.
    pub fn link_snapshot(
        &self,
        dossier_id: &str,
        audit_id: &str,
        source: &str,
    ) -> Result<(), StorageError> {
        required("source", source)?;
        let tx = self.immediate()?;
        let known: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM dossiers WHERE id = ?1)",
            params![dossier_id],
            |row| row.get(0),
        )?;
        if !known {
            return Err(StorageError::NotFound(dossier_id.to_string()));
        }
        let bundle = self
            .get_bundle(audit_id)?
            .ok_or_else(|| StorageError::NotFound(audit_id.to_string()))?;
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO dossier_snapshots (dossier_id, audit_id, source, bundle_schema_version, linked_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![dossier_id, audit_id, source, bundle.schema_version, now()],
        )?;
        if inserted == 1 {
            touch(&tx, dossier_id)?;
            insert_event(
                &tx,
                dossier_id,
                EvenementKind::SnapshotLie,
                None,
                None,
                None,
                &json!({
                    "audit_id": audit_id,
                    "source": source,
                    "bundle_schema_version": bundle.schema_version
                }),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The dossier's snapshots, in the order they were linked.
    pub fn list_snapshots(&self, dossier_id: &str) -> Result<Vec<DossierSnapshot>, StorageError> {
        let mut statement = self.conn.prepare(
            "SELECT audit_id, source, bundle_schema_version, linked_at FROM dossier_snapshots WHERE dossier_id = ?1 ORDER BY rowid",
        )?;
        let rows = statement.query_map(params![dossier_id], |row| {
            Ok(DossierSnapshot {
                audit_id: row.get(0)?,
                source: row.get(1)?,
                bundle_schema_version: row.get(2)?,
                linked_at: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Records a human decision and returns the `seq` of its event. Author,
    /// justification and evidence are all required: a model never records one
    /// on a person's behalf.
    pub fn record_decision(
        &self,
        dossier_id: &str,
        decision: &NewDecision,
    ) -> Result<i64, StorageError> {
        required("declared_actor", &decision.declared_actor)?;
        required("reason", &decision.reason)?;
        required("evidence_ref", &decision.evidence_ref)?;
        let tx = self.immediate()?;
        touch(&tx, dossier_id)?;
        let seq = insert_event(
            &tx,
            dossier_id,
            EvenementKind::Decision,
            Some(&decision.declared_actor),
            Some(&decision.reason),
            Some(&decision.evidence_ref),
            &decision.detail,
        )?;
        tx.commit()?;
        Ok(seq)
    }

    /// The dossier's events, oldest first.
    pub fn list_events(&self, dossier_id: &str) -> Result<Vec<DossierEvent>, StorageError> {
        let mut statement = self.conn.prepare(
            "SELECT seq, kind, declared_actor, reason, evidence_ref, detail, created_at FROM dossier_events WHERE dossier_id = ?1 ORDER BY seq",
        )?;
        let rows = statement.query_map(params![dossier_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, EvenementKind>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
            ))
        })?;
        rows.map(|row| {
            let (seq, kind, declared_actor, reason, evidence_ref, detail, created_at) = row?;
            Ok(DossierEvent {
                seq,
                dossier_id: dossier_id.to_string(),
                kind,
                declared_actor,
                reason,
                evidence_ref,
                detail: serde_json::from_str(&detail)?,
                created_at,
            })
        })
        .collect()
    }
}
