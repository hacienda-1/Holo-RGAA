//! Followed client accounts per calendar month (O-7).
//!
//! A *followed account* is a client account, prospect or mandate that had at
//! least one pass in the calendar month (`GLOSSARY.md`). The first `cap` distinct
//! accounts of the month are included in the plan; every further one is
//! *resold watch* (veille revendue, O-9). Resold accounts are **counted, never
//! blocked**: nothing in this module refuses a request.
//!
//! The counter is local state, like the daily quota: it is not a security
//! boundary and bills nobody by itself.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::cache::load_toml;
use crate::error::LicenseError;

pub const FOLLOWED_FILE: &str = "followed.toml";
/// Plan ceiling of followed accounts per month: a hypothesis (PRD O-7, N = 30),
/// overridable through [`crate::GateConfig::followed_accounts_cap`].
pub const DEFAULT_FOLLOWED_ACCOUNTS_CAP: u32 = 30;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowedFile {
    /// First day of the calendar month (UTC) the list belongs to.
    pub month: NaiveDate,
    /// Opaque account ids in order of first pass; position `>= cap` is resold.
    pub accounts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowedOutcome {
    Included,
    /// Beyond the cap: counted as resold watch, still served.
    Resold,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowedAccount {
    pub outcome: FollowedOutcome,
    /// Distinct followed accounts this month, this one included.
    pub followed: u32,
    /// Of those, how many are resold watch.
    pub resold: u32,
    pub cap: u32,
}

pub struct FollowedAccounts {
    db: Mutex<Option<Connection>>,
    legacy_path: Option<PathBuf>,
}

fn month_start(at: DateTime<Utc>) -> NaiveDate {
    at.date_naive().with_day(1).unwrap_or(NaiveDate::MIN)
}

// A UUID's 16 bytes are independent of its input case. Preserve older opaque
// IDs for this month's count without carrying their unbounded text forward.
fn account_key(account: &str) -> Vec<u8> {
    if account.len() == 36 {
        if let Ok(id) = Uuid::try_parse(account) {
            return id.as_bytes().to_vec();
        }
    }
    Sha256::digest(account).to_vec()
}

fn state(tx: &Transaction<'_>) -> rusqlite::Result<Option<(i32, u32)>> {
    tx.query_row(
        "SELECT month, followed FROM tally WHERE id = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

impl FollowedAccounts {
    pub fn in_memory() -> Self {
        Self {
            db: Mutex::new(None),
            legacy_path: None,
        }
    }

    /// Stores counts in a SQLite database next to the legacy TOML file. The
    /// first writer imports the current month in the same transaction that
    /// initializes the count. Old servers must be stopped before upgrading.
    pub fn persistent(path: PathBuf) -> Self {
        Self {
            db: Mutex::new(None),
            legacy_path: Some(path),
        }
    }

    fn open(legacy_path: Option<&Path>) -> Result<Connection, LicenseError> {
        let db = match legacy_path {
            Some(path) => {
                if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent).map_err(storage_error)?;
                }
                let mut db_path = path.as_os_str().to_os_string();
                db_path.push(".sqlite3");
                let db_path = PathBuf::from(db_path);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    std::fs::OpenOptions::new()
                        .write(true)
                        .create(true)
                        .truncate(false)
                        .mode(0o600)
                        .open(&db_path)
                        .map_err(storage_error)?;
                }
                Connection::open(db_path)
            }
            None => Connection::open_in_memory(),
        }
        .map_err(storage_error)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS tally (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                month INTEGER NOT NULL,
                followed INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS accounts (
                key BLOB PRIMARY KEY,
                rank INTEGER NOT NULL
            ) WITHOUT ROWID;",
        )
        .map_err(storage_error)?;
        Ok(db)
    }

    /// Records a pass for `account` in the month of `now`. Idempotent within the
    /// month. An error means only that the count could not be saved; the
    /// caller must still serve the account.
    pub fn track(
        &self,
        account: &str,
        cap: u32,
        now: DateTime<Utc>,
    ) -> Result<FollowedAccount, LicenseError> {
        let mut db = self.db.lock().unwrap_or_else(|p| p.into_inner());
        if db.is_none() {
            *db = Some(Self::open(self.legacy_path.as_deref())?);
        }
        self.track_in_db(db.as_mut().expect("database was opened"), account, cap, now)
    }

    fn track_in_db(
        &self,
        db: &mut Connection,
        account: &str,
        cap: u32,
        now: DateTime<Utc>,
    ) -> Result<FollowedAccount, LicenseError> {
        // An immediate transaction serializes the rank allocation across
        // processes sharing the same file.
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage_error)?;
        let current_month = month_start(now);
        let month = month_key(current_month);
        let (month, mut followed) = match state(&tx).map_err(storage_error)? {
            Some((saved_month, followed)) if saved_month >= month => (saved_month, followed),
            Some(_) => {
                tx.execute("DELETE FROM accounts", [])
                    .map_err(storage_error)?;
                (month, 0)
            }
            // The tally row doubles as the import marker. A failed commit
            // rolls back both the imported keys and the marker.
            None => self.import_legacy(&tx, current_month)?,
        };
        let key = account_key(account);
        let rank = tx
            .query_row("SELECT rank FROM accounts WHERE key = ?1", [&key], |row| {
                row.get::<_, u32>(0)
            })
            .optional()
            .map_err(storage_error)?;
        let rank = match rank {
            Some(rank) => rank,
            None => {
                tx.execute(
                    "INSERT INTO accounts (key, rank) VALUES (?1, ?2)",
                    params![key, followed],
                )
                .map_err(storage_error)?;
                let rank = followed;
                followed = followed
                    .checked_add(1)
                    .ok_or_else(|| storage_error("followed account count overflow"))?;
                save_tally(&tx, month, followed)?;
                rank
            }
        };
        tx.commit().map_err(storage_error)?;
        Ok(FollowedAccount {
            outcome: if rank < cap {
                FollowedOutcome::Included
            } else {
                FollowedOutcome::Resold
            },
            followed,
            resold: followed.saturating_sub(cap),
            cap,
        })
    }
    fn import_legacy(
        &self,
        tx: &Transaction<'_>,
        current_month: NaiveDate,
    ) -> Result<(i32, u32), LicenseError> {
        let file =
            self.legacy_path
                .as_deref()
                .and_then(|path| match load_toml::<FollowedFile>(path) {
                    Ok(file) => file.filter(|file| file.month >= current_month),
                    Err(error) => {
                        tracing::warn!(%error, "ignoring unreadable followed accounts file");
                        None
                    }
                });
        let Some(file) = file else {
            return Ok((month_key(current_month), 0));
        };

        let month = month_key(file.month);
        let mut followed = 0u32;
        let mut insert = tx
            .prepare(
                "INSERT INTO accounts (key, rank) VALUES (?1, ?2) ON CONFLICT (key) DO NOTHING",
            )
            .map_err(storage_error)?;
        for id in file.accounts {
            if insert
                .execute(params![account_key(&id), followed])
                .map_err(storage_error)?
                != 0
            {
                followed += 1;
            }
        }
        save_tally(tx, month, followed)?;
        Ok((month, followed))
    }
}

fn month_key(date: NaiveDate) -> i32 {
    date.year() * 12 + date.month0() as i32
}

fn save_tally(tx: &Transaction<'_>, month: i32, followed: u32) -> Result<(), LicenseError> {
    tx.execute(
        "INSERT INTO tally (id, month, followed) VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET month = excluded.month, followed = excluded.followed",
        params![month, followed],
    )
    .map_err(storage_error)?;
    Ok(())
}

fn storage_error(error: impl std::fmt::Display) -> LicenseError {
    LicenseError::UsageStorage(error.to_string())
}
