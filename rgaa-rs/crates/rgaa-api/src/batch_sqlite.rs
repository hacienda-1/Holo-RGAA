//! SQLite backend of [`BatchStore`] (#91) for a local, single-process
//! deployment: batch state survives a restart without a Postgres server
//! dedicated to it.
//!
//! Same storage shape as [`crate::batch::PostgresBatchStore`]: the whole record
//! is one JSON document, with the few fields the store queries on lifted into
//! columns, so a new progress field never needs a migration.
//!
//! Scope: this replaces the persistence of the batch *records* only. Account
//! ownership, plan quotas and the organization webhook live in Postgres tables
//! that the API requires anyway; [`SqliteBatchStore::with_postgres`] delegates
//! them there so a local batch store never skips a check. Without it (tests)
//! they keep the trait defaults.
//!
//! shortcut: one connection behind a mutex, used synchronously from async
//! methods. Each call is a single short statement on a local file, so it never
//! holds a worker for long; move to `spawn_blocking` plus a pool if the batch
//! write rate ever makes that visible.

use crate::batch::{BatchRecord, BatchStore, BatchStoreError, PostgresBatchStore, WebhookConfig};
use crate::quota::{OrgQuotaUsage, QuotaLimits};
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use uuid::Uuid;

fn store_err(e: impl std::fmt::Display) -> BatchStoreError {
    BatchStoreError(e.to_string())
}

pub struct SqliteBatchStore {
    conn: Mutex<Connection>,
    postgres: Option<PostgresBatchStore>,
}

impl SqliteBatchStore {
    /// Opens (creating it if needed) the database file at `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, BatchStoreError> {
        let conn = Connection::open(path).map_err(store_err)?;
        // WAL: readers (status polling) do not block the runner's writes.
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(store_err)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(store_err)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS audit_batches (
                 batch_id   TEXT PRIMARY KEY,
                 org_id     TEXT NOT NULL,
                 record     TEXT NOT NULL,
                 expires_at INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS audit_batches_org ON audit_batches (org_id);",
        )
        .map_err(store_err)?;
        Ok(Self {
            conn: Mutex::new(conn),
            postgres: None,
        })
    }

    /// Delegates account ownership, quotas and the organization webhook to
    /// Postgres, where those tables live.
    #[must_use]
    pub fn with_postgres(mut self, postgres: PostgresBatchStore) -> Self {
        self.postgres = Some(postgres);
        self
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        // A panic inside a mutator must not take every later batch request down.
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn decode(json: &str) -> Result<BatchRecord, BatchStoreError> {
    serde_json::from_str(json).map_err(store_err)
}

#[async_trait]
impl BatchStore for SqliteBatchStore {
    async fn account_belongs_to_org(
        &self,
        org_id: Uuid,
        compte_id: Uuid,
    ) -> Result<bool, BatchStoreError> {
        match &self.postgres {
            Some(pg) => pg.account_belongs_to_org(org_id, compte_id).await,
            None => Ok(true),
        }
    }

    async fn insert(&self, record: &BatchRecord) -> Result<(), BatchStoreError> {
        let json = serde_json::to_string(record).map_err(store_err)?;
        self.conn()
            .execute(
                "INSERT INTO audit_batches (batch_id, org_id, record, expires_at) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    record.batch_id,
                    record.org_id.to_string(),
                    json,
                    record.expires_at.timestamp_micros()
                ],
            )
            .map_err(store_err)?;
        Ok(())
    }

    async fn load(
        &self,
        org_id: Uuid,
        batch_id: &str,
    ) -> Result<Option<BatchRecord>, BatchStoreError> {
        let json: Option<String> = self
            .conn()
            .query_row(
                "SELECT record FROM audit_batches WHERE batch_id = ?1 AND org_id = ?2",
                params![batch_id, org_id.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map_err(store_err)?;
        json.as_deref().map(decode).transpose()
    }

    async fn update(
        &self,
        org_id: Uuid,
        batch_id: &str,
        mutate: &(dyn for<'r> Fn(&'r mut BatchRecord) + Send + Sync),
    ) -> Result<(), BatchStoreError> {
        // The connection mutex serializes writers inside this process; the
        // IMMEDIATE transaction does the same across processes.
        let mut conn = self.conn();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(store_err)?;
        let json: Option<String> = tx
            .query_row(
                "SELECT record FROM audit_batches WHERE batch_id = ?1 AND org_id = ?2",
                params![batch_id, org_id.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map_err(store_err)?;
        let Some(json) = json else {
            return Err(BatchStoreError(format!("unknown batch {batch_id}")));
        };
        let mut record = decode(&json)?;
        mutate(&mut record);
        tx.execute(
            "UPDATE audit_batches SET record = ?3 WHERE batch_id = ?1 AND org_id = ?2",
            params![
                batch_id,
                org_id.to_string(),
                serde_json::to_string(&record).map_err(store_err)?
            ],
        )
        .map_err(store_err)?;
        tx.commit().map_err(store_err)
    }

    async fn list_active(&self) -> Result<Vec<BatchRecord>, BatchStoreError> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT record FROM audit_batches WHERE json_extract(record, '$.state') = 'running'")
            .map_err(store_err)?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(store_err)?;
        rows.map(|row| decode(&row.map_err(store_err)?)).collect()
    }

    async fn purge_expired(&self, now: DateTime<Utc>) -> Result<u64, BatchStoreError> {
        let purged = self
            .conn()
            .execute(
                "DELETE FROM audit_batches WHERE expires_at <= ?1",
                params![now.timestamp_micros()],
            )
            .map_err(store_err)?;
        Ok(purged as u64)
    }

    async fn quota_limits(&self, org_id: Uuid) -> Result<QuotaLimits, BatchStoreError> {
        match &self.postgres {
            Some(pg) => pg.quota_limits(org_id).await,
            None => Ok(QuotaLimits::default()),
        }
    }

    async fn consume_urls(
        &self,
        org_id: Uuid,
        month: NaiveDate,
        urls: u64,
        limit: Option<u64>,
    ) -> Result<Result<(), u64>, BatchStoreError> {
        match &self.postgres {
            Some(pg) => pg.consume_urls(org_id, month, urls, limit).await,
            None => Ok(Ok(())),
        }
    }

    async fn refund_urls(
        &self,
        org_id: Uuid,
        month: NaiveDate,
        urls: u64,
    ) -> Result<(), BatchStoreError> {
        match &self.postgres {
            Some(pg) => pg.refund_urls(org_id, month, urls).await,
            None => Ok(()),
        }
    }

    async fn quota_usage(&self, month: NaiveDate) -> Result<Vec<OrgQuotaUsage>, BatchStoreError> {
        match &self.postgres {
            Some(pg) => pg.quota_usage(month).await,
            None => Ok(Vec::new()),
        }
    }

    async fn webhook_config(&self, org_id: Uuid) -> Result<Option<WebhookConfig>, BatchStoreError> {
        match &self.postgres {
            Some(pg) => pg.webhook_config(org_id).await,
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch::BatchState;
    use chrono::Duration;
    use rgaa_core::CrawlConfig;

    fn record(id: &str, org_id: Uuid, now: DateTime<Utc>) -> BatchRecord {
        let mut record = BatchRecord::new(
            id.to_string(),
            vec!["https://a.test".to_string()],
            CrawlConfig::default(),
            now,
        );
        record.org_id = org_id;
        record
    }

    #[tokio::test]
    async fn create_then_read_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SqliteBatchStore::open(dir.path().join("batches.db")).expect("open");
        let org = Uuid::new_v4();
        store
            .insert(&record("b1", org, Utc::now()))
            .await
            .expect("insert");

        let loaded = store.load(org, "b1").await.expect("load").expect("found");
        assert_eq!(loaded.batch_id, "b1");
        assert_eq!(loaded.urls.len(), 1);
        assert!(store.load(org, "absent").await.expect("load").is_none());
    }

    #[tokio::test]
    async fn state_survives_reopening_the_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("batches.db");
        let org = Uuid::new_v4();
        {
            let store = SqliteBatchStore::open(&path).expect("open");
            store
                .insert(&record("b1", org, Utc::now()))
                .await
                .expect("insert");
            store
                .update(org, "b1", &|r| r.error = Some("interrompu".into()))
                .await
                .expect("update");
        }

        let reopened = SqliteBatchStore::open(&path).expect("reopen");
        let loaded = reopened.load(org, "b1").await.expect("load").expect("kept");
        assert_eq!(loaded.error.as_deref(), Some("interrompu"));
        assert_eq!(reopened.list_active().await.expect("active").len(), 1);
    }

    #[tokio::test]
    async fn one_organization_cannot_read_or_update_anothers_batch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SqliteBatchStore::open(dir.path().join("batches.db")).expect("open");
        let (owner, other) = (Uuid::new_v4(), Uuid::new_v4());
        store
            .insert(&record("b1", owner, Utc::now()))
            .await
            .expect("insert");

        assert!(store.load(other, "b1").await.expect("load").is_none());
        assert!(store.update(other, "b1", &|_| {}).await.is_err());
    }

    #[tokio::test]
    async fn purge_drops_only_expired_batches_and_active_lists_running_ones() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SqliteBatchStore::open(dir.path().join("batches.db")).expect("open");
        let org = Uuid::new_v4();
        let now = Utc::now();
        store
            .insert(&record("old", org, now - Duration::hours(48)))
            .await
            .expect("insert old");
        store
            .insert(&record("fresh", org, now))
            .await
            .expect("insert fresh");
        store
            .update(org, "fresh", &|r| r.state = BatchState::Completed)
            .await
            .expect("complete");

        assert_eq!(store.purge_expired(now).await.expect("purge"), 1);
        assert!(store.load(org, "old").await.expect("load").is_none());
        assert!(store.load(org, "fresh").await.expect("load").is_some());
        assert!(store.list_active().await.expect("active").is_empty());
    }
}
