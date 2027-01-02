//! Multi-URL batch audits over REST (#167): create a batch, poll its
//! per-URL progress, read the aggregated result.
//!
//! A batch outlives the request that created it — a 1000-URL batch takes
//! hours, far past any HTTP timeout — so creation only records the batch
//! and returns its id; the audits run on a detached task that reports each
//! URL's outcome back into the store as it lands.
//!
//! The fan-out itself is [`rgaa_orchestrator::Orchestrator::run_batch_observed`],
//! not a second scheduler living here: this module owns batch *state*, the
//! orchestrator owns batch *execution* and its concurrency bound.

use async_trait::async_trait;
use axum::{
    extract::{Extension, Path, State},
    http::{HeaderName, HeaderValue, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use chrono::{DateTime, Duration as ChronoDuration, NaiveDate, Utc};
use rgaa_storage::begin_tenant;
use serde::{Deserialize, Serialize};
use sha2::Digest;
use sqlx::PgPool;
use std::collections::{HashMap, HashSet, VecDeque};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use tokio::sync::Semaphore;

use crate::campaign::{
    aggregate, executive_score, observation_domain_scores, CampaignAggregate, CampaignConfig,
    ExcludedPage, ExecutiveScore, SamplingDeclaration, UrlDigest, CAMPAIGN_CONTRACT_VERSION,
};
use rgaa_core::{AuditResult, AuditType, CrawlConfig};
use rgaa_license::{Feature, LicenseGate};
use rgaa_orchestrator::Orchestrator;
use uuid::Uuid;

use crate::metrics::METRICS;
use crate::quota::{month_start, OrgQuotaUsage, QuotaDenial, QuotaKind, QuotaLimits, QuotaSample};

/// How long a batch stays readable after creation. Batch records hold every
/// audit summary in the lot, so they are kept bounded by age rather than
/// forever; 24h is the window the API contract promises (#167).
pub const BATCH_TTL_HOURS: i64 = 24;

/// Refused above this many URLs in one batch. Matches the pipeline's own
/// documented operating point (#42: 1000-audit batches) — a request for
/// more would be accepted and then never finish inside its own TTL.
pub const MAX_BATCH_URLS: usize = 1000;

/// Upper bound on outcomes waiting for the store writer. One result is
/// emitted per submitted URL, so this retains even a full batch during a
/// temporary store stall.
pub const BATCH_RESULT_CHANNEL_CAPACITY: usize = MAX_BATCH_URLS;
pub const BATCH_RUNNER_LEASE: ChronoDuration = ChronoDuration::seconds(90);

/// Supplies "now". Injected rather than calling [`Utc::now`] directly so
/// expiry can be tested by moving the clock instead of sleeping 24 hours.
pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// Real wall clock, used everywhere outside tests.
#[must_use]
pub fn system_clock() -> Clock {
    Arc::new(Utc::now)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UrlState {
    Pending,
    Completed,
    Failed,
    /// Declared out of scope at creation (with a reason). Never run, and left
    /// out of the denominator of coverage and of the completeness gate.
    Excluded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchState {
    Running,
    Completed,
    /// The batch could not be settled reliably — a store write failed, the
    /// result queue saturated, or a restart stranded it. `Failed` is never
    /// mistaken for a successful aggregation by the results endpoint.
    Failed,
}

/// One URL's slot in a batch. `audit_id` is the handle into the ordinary
/// audit storage, so a client can fetch the full `AuditResult` through the
/// existing endpoints without the batch record duplicating it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UrlProgress {
    /// Stable identity assigned from the URL's position in the submitted
    /// list. Outcomes are recorded against this, never against a URL string
    /// that a runner might normalise or repeat.
    #[serde(default)]
    pub item_id: usize,
    pub url: String,
    pub state: UrlState,
    pub audit_id: Option<String>,
    pub taux_global: Option<f64>,
    /// Measured session cost, absent for older records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<rgaa_core::types::UrlCost>,
    pub etat_conformite: Option<String>,
    pub error: Option<String>,
    /// Declared reason, set only on `Excluded` slots.
    #[serde(default)]
    pub exclusion_reason: Option<String>,
}

/// The whole persisted state of a batch. Deliberately one self-contained
/// serializable value: the store only has to round-trip it, and a
/// subscriber (#168's SSE stream / webhook) can diff two snapshots of it to
/// derive progress events without this module growing an event log.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchRecord {
    pub batch_id: String,
    /// Owner of the batch. Defaulted for records written before tenancy;
    /// every request through the real router overwrites it with the
    /// authenticated caller's organization.
    #[serde(default = "rgaa_storage::legacy_org_id")]
    pub org_id: uuid::Uuid,
    #[serde(default)]
    pub compte_id: Option<uuid::Uuid>,
    pub state: BatchState,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub config: CrawlConfig,
    pub urls: Vec<UrlProgress>,
    /// Set when the batch itself could not be settled (persistence failure,
    /// saturated result queue, restart reconciliation). Absent on healthy
    /// batches, including legacy records written before this field existed.
    #[serde(default)]
    pub error: Option<String>,
    /// Refreshed while a runner is alive so a rolling restart preserves it.
    #[serde(default)]
    pub runner_lease_until: Option<DateTime<Utc>>,
    /// Versioned campaign contract (#1042); the campaign id is `batch_id`.
    #[serde(default)]
    pub campaign: CampaignConfig,
    /// What each successful audit contributes to the campaign aggregate.
    /// Kept apart from `urls` so status polling stays light.
    #[serde(default)]
    pub digests: Vec<UrlDigest>,
    /// Bumped each time a stale lease is reclaimed. A runner only writes
    /// while the record still carries the generation it was started with, so
    /// a former runner cannot renew, checkpoint or settle after a takeover.
    #[serde(default)]
    pub runner_generation: u64,
    /// Completion webhook asked for at creation. It takes precedence over the
    /// organization's registered one. Never part of a response (status and
    /// results are built from dedicated structs), and erased once delivery
    /// has been attempted: the secret only has to outlive the batch's run.
    #[serde(default)]
    pub webhook: Option<BatchWebhook>,
    /// Set once the completion webhook has been accepted by the receiver
    /// (2xx). A delivered webhook is never sent again, whatever restarts.
    #[serde(default)]
    pub webhook_delivered_at: Option<DateTime<Utc>>,
}

/// Where and how to sign the completion webhook of one batch. The secret must
/// stay readable to sign the delivery, so it is stored with the record;
/// `Debug` hides it so it cannot reach a log line.
#[derive(Clone, Serialize, Deserialize)]
pub struct BatchWebhook {
    pub url: String,
    pub secret: String,
}

impl std::fmt::Debug for BatchWebhook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BatchWebhook")
            .field("url", &"<redacted>")
            .field("secret", &"<redacted>")
            .finish()
    }
}

const MAX_WEBHOOK_URL_BYTES: usize = 2048;

/// Longest secret accepted: a signing key, not a document.
const MAX_WEBHOOK_SECRET_BYTES: usize = 256;

/// Production rule for a webhook target: at most 2048 bytes, `https://`, public
/// host, no credentials. Shared by `POST /v1/batches` and the MCP `audit.batch_run`.
pub fn is_public_webhook_url(raw: &str) -> bool {
    raw.len() <= MAX_WEBHOOK_URL_BYTES
        && raw.starts_with("https://")
        && rgaa_spider::public_http_url(raw)
}

/// What the batch keeps of one successful audit.
struct Summary {
    cost: Option<rgaa_core::types::UrlCost>,
    audit_id: String,
    taux_global: f64,
    etat_conformite: String,
    digest: UrlDigest,
}

impl Summary {
    fn of(audit: &AuditResult) -> Self {
        Self {
            audit_id: audit.audit_id.clone(),
            cost: audit.cost,
            taux_global: audit.taux_global,
            etat_conformite: audit.etat_conformite.clone(),
            digest: UrlDigest::of(audit),
        }
    }
}

impl BatchRecord {
    /// Builds a fresh record with every URL pending and `expires_at` set
    /// from `now`, so the TTL is anchored to the injected clock rather than
    /// to wall time.
    #[must_use]
    pub fn new(
        batch_id: String,
        urls: Vec<String>,
        config: CrawlConfig,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            batch_id,
            org_id: rgaa_storage::legacy_org_id(),
            compte_id: None,
            state: BatchState::Running,
            created_at: now,
            expires_at: now + ChronoDuration::hours(BATCH_TTL_HOURS),
            config,
            urls: urls
                .into_iter()
                .enumerate()
                .map(|(item_id, url)| UrlProgress {
                    item_id,
                    url,
                    state: UrlState::Pending,
                    audit_id: None,
                    cost: None,
                    taux_global: None,
                    etat_conformite: None,
                    error: None,
                    exclusion_reason: None,
                })
                .collect(),
            error: None,
            runner_lease_until: None,
            campaign: CampaignConfig::default(),
            digests: Vec::new(),
            runner_generation: 0,
            webhook: None,
            webhook_delivered_at: None,
        }
    }

    /// Identifier of this batch's completion delivery, sent in the
    /// `x-rgaa-delivery-id` header and in the signed body. Derived from the
    /// batch id only, so every attempt and every restart carries the same one:
    /// the receiver deduplicates on it. A client-supplied batch id may hold
    /// bytes a header refuses, so everything outside `[A-Za-z0-9._-]` is
    /// percent-encoded (injective, so two batches never share an id).
    #[must_use]
    pub fn webhook_delivery_id(&self) -> String {
        let mut id = String::from("batch.completed:");
        for byte in self.batch_id.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
                id.push(char::from(byte));
            } else {
                id.push_str(&format!("%{byte:02X}"));
            }
        }
        id
    }

    /// Appends pages declared out of scope. They get item ids after the run
    /// slots and are never submitted to the runner.
    pub fn exclude(&mut self, pages: Vec<ExcludedPage>) {
        let first = self.urls.len();
        self.urls
            .extend(pages.into_iter().enumerate().map(|(i, page)| UrlProgress {
                item_id: first + i,
                url: page.url,
                state: UrlState::Excluded,
                audit_id: None,
                cost: None,
                taux_global: None,
                etat_conformite: None,
                error: None,
                exclusion_reason: Some(page.reason),
            }));
    }

    #[must_use]
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now >= self.expires_at
    }

    /// Records one item's outcome against its stable `item_id`. Applied inside
    /// the store's update so two audits finishing at the same time cannot lose
    /// each other's write. The id, rather than the URL text, is the identity:
    /// a runner that normalises a URL still updates the right slot. Batch
    /// settlement happens only after the runner returns.
    pub fn record_outcome(&mut self, item_id: usize, outcome: Result<&AuditResult, &str>) {
        let outcome = outcome.map(Summary::of);
        self.record_summary(item_id, outcome.as_ref().map_err(|e| *e));
    }

    fn record_summary(&mut self, item_id: usize, outcome: Result<&Summary, &str>) {
        if let Some(slot) = self
            .urls
            .iter_mut()
            .find(|u| u.item_id == item_id && u.state != UrlState::Excluded)
        {
            match outcome {
                Ok(summary) => {
                    slot.state = UrlState::Completed;
                    slot.audit_id = Some(summary.audit_id.clone());
                    slot.cost = summary.cost;
                    slot.taux_global = Some(summary.taux_global);
                    slot.etat_conformite = Some(summary.etat_conformite.clone());
                    // A re-recorded item replaces its digest, never doubles it.
                    self.digests.retain(|d| d.item_id != item_id);
                    self.digests.push(UrlDigest {
                        item_id,
                        ..summary.digest.clone()
                    });
                }
                Err(e) => {
                    slot.state = UrlState::Failed;
                    slot.error = Some(e.to_string());
                }
            }
        }
    }

    /// Marks every still-pending URL failed and settles the batch. Needed
    /// because the orchestrator can fail before it ever reaches the per-URL
    /// fan-out (no browser, bad agent config): without this the batch would
    /// sit in `Running` until it expired, with no way for a client to tell it
    /// from a slow audit. Infrastructure failures pass `BatchState::Failed`;
    /// ordinary run failures pass `BatchState::Completed`.
    pub fn fail_pending_as(&mut self, error: &str, state: BatchState) {
        for slot in self
            .urls
            .iter_mut()
            .filter(|u| u.state == UrlState::Pending)
        {
            slot.state = UrlState::Failed;
            slot.error = Some(error.to_string());
        }
        self.state = state;
        self.error = Some(error.to_string());
        self.runner_lease_until = None;
    }

    /// Claims a batch whose runner lease expired, preserving completed URL
    /// checkpoints so restart recovery only resubmits unfinished work.
    fn claim_after_restart(&mut self, now: DateTime<Utc>) -> bool {
        if self.state != BatchState::Running
            || self.runner_lease_until.is_some_and(|lease| lease > now)
        {
            return false;
        }
        self.runner_lease_until = Some(now + BATCH_RUNNER_LEASE);
        self.runner_generation += 1;
        true
    }

    /// Applies `write` only if `generation` is still the current runner's.
    /// Returns whether it was applied; `false` means the runner was fenced.
    fn write_as_runner(&mut self, generation: u64, write: impl FnOnce(&mut Self)) -> bool {
        if self.runner_generation != generation {
            return false;
        }
        write(self);
        true
    }
}

/// [`BatchStore::update`] restricted to runner `generation`: the mutation is
/// applied inside the store's own atomic update only if the record still
/// carries that generation. `Ok(false)` means the runner was fenced off.
async fn update_as_runner(
    store: &dyn BatchStore,
    org_id: Uuid,
    batch_id: &str,
    generation: u64,
    write: &(dyn for<'r> Fn(&'r mut BatchRecord) + Send + Sync),
) -> Result<bool, BatchStoreError> {
    let applied = std::sync::atomic::AtomicBool::new(false);
    store
        .update(org_id, batch_id, &|record| {
            applied.store(
                record.write_as_runner(generation, write),
                std::sync::atomic::Ordering::Relaxed,
            );
        })
        .await?;
    Ok(applied.load(std::sync::atomic::Ordering::Relaxed))
}

/// Where a tenant wants its batch-completion webhook, and the secret that
/// signs it. No `Debug`: the secret must never reach a log line.
#[derive(Clone)]
pub struct WebhookConfig {
    pub url: String,
    pub secret: Vec<u8>,
}

#[derive(Debug)]
pub struct BatchStoreError(pub String);

impl std::fmt::Display for BatchStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for BatchStoreError {}

/// Persistence seam for batch state.
///
/// `update` takes a mutator rather than a whole record so the backend can
/// serialize concurrent writes itself (the Postgres impl reads the row
/// `FOR UPDATE`); a read-then-write from the caller would drop outcomes
/// whenever two URLs of the same batch finished together.
#[async_trait]
// `for<'r>` on `mutate` is not decoration. Without it, `async_trait`'s
// desugaring ties the closure's `&mut BatchRecord` to the method's own
// `'async_trait` lifetime instead of making it higher-ranked, and the
// Postgres impl then cannot borrow the record again after calling
// `mutate` — "cannot borrow `record` as immutable because it is also
// borrowed as mutable", on code that is plainly sequential.
pub trait BatchStore: Send + Sync {
    /// Validates account ownership before quota is charged or work is queued.
    async fn account_belongs_to_org(
        &self,
        org_id: Uuid,
        compte_id: Uuid,
    ) -> Result<bool, BatchStoreError> {
        let _ = (org_id, compte_id);
        Ok(true)
    }
    async fn insert(&self, record: &BatchRecord) -> Result<(), BatchStoreError>;
    /// `org_id` is the tenant the batch belongs to: Postgres row-level security
    /// hides every other organization's batches, so it cannot be looked up
    /// by `batch_id` alone.
    async fn load(
        &self,
        org_id: Uuid,
        batch_id: &str,
    ) -> Result<Option<BatchRecord>, BatchStoreError>;
    async fn update(
        &self,
        org_id: Uuid,
        batch_id: &str,
        mutate: &(dyn for<'r> Fn(&'r mut BatchRecord) + Send + Sync),
    ) -> Result<(), BatchStoreError>;
    /// All batches still marked `Running`. Used by the lease reconciler to
    /// resume work whose detached runner disappeared.
    async fn list_active(&self) -> Result<Vec<BatchRecord>, BatchStoreError>;
    /// Drops records whose `expires_at` has passed. Reclaims storage; it is
    /// not what enforces expiry — [`BatchRecord::is_expired`] is, on every
    /// read, so a batch is unreadable at T+24h whether or not a purge ran.
    async fn purge_expired(&self, now: DateTime<Utc>) -> Result<u64, BatchStoreError>;

    /// Batches of one organization still marked `Running` (quota of
    /// simultaneous batches). The default filters [`Self::list_active`].
    async fn running_batches(&self, org_id: Uuid) -> Result<usize, BatchStoreError> {
        Ok(self
            .list_active()
            .await?
            .iter()
            .filter(|record| record.org_id == org_id)
            .count())
    }
    /// Limits fixed by the organization's plan. The default is unlimited, so
    /// a store without plans never refuses a batch.
    async fn quota_limits(&self, org_id: Uuid) -> Result<QuotaLimits, BatchStoreError> {
        let _ = org_id;
        Ok(QuotaLimits::default())
    }
    /// Atomically adds `urls` to the organization's counter for `month`.
    /// `Ok(Err(used))` means the limit would be exceeded: nothing is consumed.
    async fn consume_urls(
        &self,
        org_id: Uuid,
        month: NaiveDate,
        urls: u64,
        limit: Option<u64>,
    ) -> Result<Result<(), u64>, BatchStoreError> {
        let _ = (org_id, month, urls, limit);
        Ok(Ok(()))
    }
    /// Gives back units consumed for a batch that was then refused elsewhere.
    async fn refund_urls(
        &self,
        org_id: Uuid,
        month: NaiveDate,
        urls: u64,
    ) -> Result<(), BatchStoreError> {
        let _ = (org_id, month, urls);
        Ok(())
    }
    /// Consumption of every organization that has a limit, for `/metrics`.
    async fn quota_usage(&self, month: NaiveDate) -> Result<Vec<OrgQuotaUsage>, BatchStoreError> {
        let _ = month;
        Ok(Vec::new())
    }
    /// The organization's batch-completion webhook. Keyed on the batch's own
    /// `org_id`, never on a request value, so one tenant's URL and secret can
    /// only ever serve that tenant's batches. Default: no webhook.
    async fn webhook_config(&self, org_id: Uuid) -> Result<Option<WebhookConfig>, BatchStoreError> {
        let _ = org_id;
        Ok(None)
    }
}

/// Process-local store. Used by tests and by any deployment run without a
/// database; batch state does not survive a restart here, so production
/// wiring uses [`PostgresBatchStore`].
#[derive(Default)]
pub struct InMemoryBatchStore {
    records: Mutex<HashMap<String, BatchRecord>>,
    /// Same limits for every organization: tests do not model plans.
    limits: QuotaLimits,
    usage: Mutex<HashMap<(Uuid, NaiveDate), u64>>,
    webhooks: Mutex<HashMap<Uuid, WebhookConfig>>,
}

impl InMemoryBatchStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `org_id`'s completion webhook.
    #[must_use]
    pub fn with_webhook(self, org_id: Uuid, url: &str, secret: &[u8]) -> Self {
        self.webhooks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                org_id,
                WebhookConfig {
                    url: url.to_owned(),
                    secret: secret.to_vec(),
                },
            );
        self
    }

    #[must_use]
    pub fn with_quota_limits(mut self, limits: QuotaLimits) -> Self {
        self.limits = limits;
        self
    }

    fn usage(&self) -> std::sync::MutexGuard<'_, HashMap<(Uuid, NaiveDate), u64>> {
        self.usage.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, BatchRecord>> {
        // A panic inside a mutator would otherwise poison the map and take
        // down every later batch request; the map itself stays consistent
        // because mutators only ever edit one record they already hold.
        self.records.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[async_trait]
impl BatchStore for InMemoryBatchStore {
    async fn insert(&self, record: &BatchRecord) -> Result<(), BatchStoreError> {
        self.lock().insert(record.batch_id.clone(), record.clone());
        Ok(())
    }

    async fn load(
        &self,
        _org_id: Uuid,
        batch_id: &str,
    ) -> Result<Option<BatchRecord>, BatchStoreError> {
        Ok(self.lock().get(batch_id).cloned())
    }

    async fn update(
        &self,
        _org_id: Uuid,
        batch_id: &str,
        mutate: &(dyn for<'r> Fn(&'r mut BatchRecord) + Send + Sync),
    ) -> Result<(), BatchStoreError> {
        match self.lock().get_mut(batch_id) {
            Some(record) => {
                mutate(record);
                Ok(())
            }
            None => Err(BatchStoreError(format!("unknown batch {batch_id}"))),
        }
    }

    async fn list_active(&self) -> Result<Vec<BatchRecord>, BatchStoreError> {
        Ok(self
            .lock()
            .values()
            .filter(|r| r.state == BatchState::Running)
            .cloned()
            .collect())
    }

    async fn purge_expired(&self, now: DateTime<Utc>) -> Result<u64, BatchStoreError> {
        let mut records = self.lock();
        let before = records.len();
        records.retain(|_, r| !r.is_expired(now));
        Ok((before - records.len()) as u64)
    }

    async fn quota_limits(&self, _org_id: Uuid) -> Result<QuotaLimits, BatchStoreError> {
        Ok(self.limits)
    }

    async fn webhook_config(&self, org_id: Uuid) -> Result<Option<WebhookConfig>, BatchStoreError> {
        Ok(self
            .webhooks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&org_id)
            .cloned())
    }

    async fn consume_urls(
        &self,
        org_id: Uuid,
        month: NaiveDate,
        urls: u64,
        limit: Option<u64>,
    ) -> Result<Result<(), u64>, BatchStoreError> {
        let mut usage = self.usage();
        let used = usage.entry((org_id, month)).or_default();
        if limit.is_some_and(|limit| *used + urls > limit) {
            return Ok(Err(*used));
        }
        *used += urls;
        Ok(Ok(()))
    }

    async fn refund_urls(
        &self,
        org_id: Uuid,
        month: NaiveDate,
        urls: u64,
    ) -> Result<(), BatchStoreError> {
        let mut usage = self.usage();
        let used = usage.entry((org_id, month)).or_default();
        *used = used.saturating_sub(urls);
        Ok(())
    }

    async fn quota_usage(&self, month: NaiveDate) -> Result<Vec<OrgQuotaUsage>, BatchStoreError> {
        Ok(self
            .usage()
            .iter()
            .filter(|((_, m), _)| *m == month)
            .map(|((org_id, _), urls)| OrgQuotaUsage {
                org_id: *org_id,
                urls_used: *urls,
                limits: self.limits,
            })
            .collect())
    }
}

/// Postgres-backed store: the whole record as one JSONB document, with the
/// two fields the server queries on (`batch_id`, `expires_at`) lifted into
/// columns. The record's shape is owned by this module and read by nothing
/// else in SQL, so a column-per-field schema would only add migrations
/// every time a progress field is added.
pub struct PostgresBatchStore {
    pool: PgPool,
}

impl PostgresBatchStore {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl PostgresBatchStore {
    /// `organizations` is not under row-level security.
    async fn org_ids(&self) -> Result<Vec<Uuid>, BatchStoreError> {
        sqlx::query_scalar("SELECT id FROM organizations")
            .fetch_all(&self.pool)
            .await
            .map_err(store_err)
    }
}

fn store_err(e: impl std::fmt::Display) -> BatchStoreError {
    BatchStoreError(e.to_string())
}

#[async_trait]
impl BatchStore for PostgresBatchStore {
    async fn account_belongs_to_org(
        &self,
        org_id: Uuid,
        compte_id: Uuid,
    ) -> Result<bool, BatchStoreError> {
        let mut tx = begin_tenant(&self.pool, org_id).await.map_err(store_err)?;
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM comptes_clients WHERE org_id = $1 AND id = $2)",
        )
        .bind(org_id)
        .bind(compte_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(store_err)
    }

    async fn insert(&self, record: &BatchRecord) -> Result<(), BatchStoreError> {
        let json = serde_json::to_value(record).map_err(store_err)?;
        let mut tx = begin_tenant(&self.pool, record.org_id)
            .await
            .map_err(store_err)?;
        sqlx::query(
            "INSERT INTO audit_batches (batch_id, record, org_id, compte_id, created_at, expires_at) \
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&record.batch_id)
        .bind(json)
        .bind(record.org_id)
        .bind(record.compte_id)
        .bind(record.created_at)
        .bind(record.expires_at)
        .execute(&mut *tx)
        .await
        .map_err(store_err)?;
        tx.commit().await.map_err(store_err)?;
        Ok(())
    }

    async fn load(
        &self,
        org_id: Uuid,
        batch_id: &str,
    ) -> Result<Option<BatchRecord>, BatchStoreError> {
        let mut tx = begin_tenant(&self.pool, org_id).await.map_err(store_err)?;
        let row: Option<(sqlx::types::Json<BatchRecord>,)> =
            sqlx::query_as("SELECT record FROM audit_batches WHERE batch_id = $1")
                .bind(batch_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(store_err)?;
        Ok(row.map(|(r,)| r.0))
    }

    async fn update(
        &self,
        org_id: Uuid,
        batch_id: &str,
        mutate: &(dyn for<'r> Fn(&'r mut BatchRecord) + Send + Sync),
    ) -> Result<(), BatchStoreError> {
        // `FOR UPDATE` inside the transaction: two URLs of the same batch
        // finishing concurrently would otherwise both read the pre-update
        // document and the second write would erase the first's progress.
        let mut tx = begin_tenant(&self.pool, org_id).await.map_err(store_err)?;
        let row: Option<(sqlx::types::Json<BatchRecord>,)> =
            sqlx::query_as("SELECT record FROM audit_batches WHERE batch_id = $1 FOR UPDATE")
                .bind(batch_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(store_err)?;
        let Some((record,)) = row else {
            return Err(BatchStoreError(format!("unknown batch {batch_id}")));
        };
        let mut record = record.0;
        mutate(&mut record);
        let json = serde_json::to_value(&record).map_err(store_err)?;
        sqlx::query("UPDATE audit_batches SET record = $2 WHERE batch_id = $1")
            .bind(batch_id)
            .bind(json)
            .execute(&mut *tx)
            .await
            .map_err(store_err)?;
        tx.commit().await.map_err(store_err)?;
        Ok(())
    }

    async fn list_active(&self) -> Result<Vec<BatchRecord>, BatchStoreError> {
        // Query the JSONB document, not a gossip column: `state` lives only
        // inside `record`, and adding a synchronised column would need a
        // migration every time the record shape changed.
        // Cross-organization maintenance: row-level security shows one
        // organization per transaction, so visit each in turn.
        let mut active = Vec::new();
        for org_id in self.org_ids().await? {
            let mut tx = begin_tenant(&self.pool, org_id).await.map_err(store_err)?;
            let rows: Vec<(sqlx::types::Json<BatchRecord>,)> = sqlx::query_as(
                "SELECT record FROM audit_batches WHERE record->>'state' = 'running'",
            )
            .fetch_all(&mut *tx)
            .await
            .map_err(store_err)?;
            active.extend(rows.into_iter().map(|(r,)| r.0));
        }
        Ok(active)
    }

    async fn running_batches(&self, org_id: Uuid) -> Result<usize, BatchStoreError> {
        let mut tx = begin_tenant(&self.pool, org_id).await.map_err(store_err)?;
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_batches WHERE record->>'state' = 'running'",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(store_err)?;
        Ok(usize::try_from(count).unwrap_or(usize::MAX))
    }

    async fn quota_limits(&self, org_id: Uuid) -> Result<QuotaLimits, BatchStoreError> {
        let row: Option<(Option<i64>, Option<i32>)> = sqlx::query_as(
            "SELECT quota_urls_mensuel, quota_batches_simultanes FROM organizations WHERE id = $1",
        )
        .bind(org_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(store_err)?;
        Ok(
            row.map_or_else(QuotaLimits::default, |(urls, batches)| QuotaLimits {
                urls_mensuel: urls.and_then(|urls| u64::try_from(urls).ok()),
                batches_simultanes: batches.and_then(|batches| u32::try_from(batches).ok()),
            }),
        )
    }

    async fn webhook_config(&self, org_id: Uuid) -> Result<Option<WebhookConfig>, BatchStoreError> {
        let row: Option<(Option<String>, Option<String>)> =
            sqlx::query_as("SELECT webhook_url, webhook_secret FROM organizations WHERE id = $1")
                .bind(org_id)
                .fetch_optional(&self.pool)
                .await
                .map_err(store_err)?;
        Ok(row.and_then(|(url, secret)| {
            Some(WebhookConfig {
                url: url?,
                secret: secret?.into_bytes(),
            })
        }))
    }

    async fn consume_urls(
        &self,
        org_id: Uuid,
        month: NaiveDate,
        urls: u64,
        limit: Option<u64>,
    ) -> Result<Result<(), u64>, BatchStoreError> {
        let urls = i64::try_from(urls).unwrap_or(i64::MAX);
        let limit = limit.map(|limit| i64::try_from(limit).unwrap_or(i64::MAX));
        let mut tx = begin_tenant(&self.pool, org_id).await.map_err(store_err)?;
        // The insert path of an upsert ignores the `WHERE`, so a first batch
        // larger than the limit is refused before touching the counter.
        let refused_outright = limit.is_some_and(|limit| urls > limit);
        let consumed: Option<i64> = if refused_outright {
            None
        } else {
            sqlx::query_scalar(
                r"INSERT INTO quota_usage (org_id, mois, urls) VALUES ($1, $2, $3)
                 ON CONFLICT (org_id, mois) DO UPDATE SET urls = quota_usage.urls + EXCLUDED.urls
                 WHERE $4::bigint IS NULL OR quota_usage.urls + EXCLUDED.urls <= $4
                 RETURNING urls",
            )
            .bind(org_id)
            .bind(month)
            .bind(urls)
            .bind(limit)
            .fetch_optional(&mut *tx)
            .await
            .map_err(store_err)?
        };
        if consumed.is_some() {
            tx.commit().await.map_err(store_err)?;
            return Ok(Ok(()));
        }
        let used: Option<i64> =
            sqlx::query_scalar("SELECT urls FROM quota_usage WHERE org_id = $1 AND mois = $2")
                .bind(org_id)
                .bind(month)
                .fetch_optional(&mut *tx)
                .await
                .map_err(store_err)?;
        Ok(Err(u64::try_from(used.unwrap_or(0)).unwrap_or(0)))
    }

    async fn refund_urls(
        &self,
        org_id: Uuid,
        month: NaiveDate,
        urls: u64,
    ) -> Result<(), BatchStoreError> {
        let mut tx = begin_tenant(&self.pool, org_id).await.map_err(store_err)?;
        sqlx::query(
            "UPDATE quota_usage SET urls = GREATEST(urls - $3, 0) WHERE org_id = $1 AND mois = $2",
        )
        .bind(org_id)
        .bind(month)
        .bind(i64::try_from(urls).unwrap_or(i64::MAX))
        .execute(&mut *tx)
        .await
        .map_err(store_err)?;
        tx.commit().await.map_err(store_err)?;
        Ok(())
    }

    async fn quota_usage(&self, month: NaiveDate) -> Result<Vec<OrgQuotaUsage>, BatchStoreError> {
        let mut out = Vec::new();
        for org_id in self.org_ids().await? {
            let limits = self.quota_limits(org_id).await?;
            if limits == QuotaLimits::default() {
                continue;
            }
            let mut tx = begin_tenant(&self.pool, org_id).await.map_err(store_err)?;
            let used: Option<i64> =
                sqlx::query_scalar("SELECT urls FROM quota_usage WHERE org_id = $1 AND mois = $2")
                    .bind(org_id)
                    .bind(month)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(store_err)?;
            out.push(OrgQuotaUsage {
                org_id,
                urls_used: u64::try_from(used.unwrap_or(0)).unwrap_or(0),
                limits,
            });
        }
        Ok(out)
    }

    async fn purge_expired(&self, now: DateTime<Utc>) -> Result<u64, BatchStoreError> {
        let mut purged = 0;
        for org_id in self.org_ids().await? {
            let mut tx = begin_tenant(&self.pool, org_id).await.map_err(store_err)?;
            purged += sqlx::query("DELETE FROM audit_batches WHERE expires_at <= $1")
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(store_err)?
                .rows_affected();
            tx.commit().await.map_err(store_err)?;
        }
        Ok(purged)
    }
}

/// Executes the audits for a batch, reporting each URL's outcome as it
/// lands. A trait, not the concrete [`Orchestrator`], so the HTTP layer can
/// be tested end-to-end without a browser, an LLM, or a database.
#[async_trait]
pub trait BatchRunner: Send + Sync {
    async fn run(
        &self,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        urls: Vec<String>,
        config: CrawlConfig,
        on_url: rgaa_orchestrator::BatchObserver,
    ) -> Result<(), String>;

    /// [`BatchRunner::run`] for a persisted batch. A runner that stores
    /// audits should key each one on `batch_id` and URL, so a replay after a
    /// crash between the audit commit and the batch checkpoint keeps one
    /// audit per item. Runners that store nothing need not override it.
    async fn run_batch(
        &self,
        batch_id: &str,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        urls: Vec<String>,
        config: CrawlConfig,
        on_url: rgaa_orchestrator::BatchObserver,
    ) -> Result<(), String> {
        let _ = batch_id;
        self.run(org_id, compte_id, urls, config, on_url).await
    }
}

/// Production runner: delegates straight to the existing batch pipeline and
/// its concurrency bound.
pub struct OrchestratorRunner {
    orchestrator: Arc<Orchestrator>,
}

impl OrchestratorRunner {
    #[must_use]
    pub fn new(orchestrator: Arc<Orchestrator>) -> Self {
        Self { orchestrator }
    }
}

#[async_trait]
impl BatchRunner for OrchestratorRunner {
    async fn run(
        &self,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        urls: Vec<String>,
        config: CrawlConfig,
        on_url: rgaa_orchestrator::BatchObserver,
    ) -> Result<(), String> {
        self.orchestrator
            .run_batch_observed_for_org_and_compte(org_id, compte_id, &urls, &config, on_url)
            .await
            .map(|_| ())
    }

    async fn run_batch(
        &self,
        batch_id: &str,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        urls: Vec<String>,
        config: CrawlConfig,
        on_url: rgaa_orchestrator::BatchObserver,
    ) -> Result<(), String> {
        self.orchestrator
            .run_batch_observed_for_batch(batch_id, org_id, compte_id, &urls, &config, on_url)
            .await
    }
}

/// Everything the batch endpoints need, independent of [`crate::AppState`]
/// so the batch router can be built and served on its own.
#[derive(Clone)]
pub struct BatchService {
    store: Arc<dyn BatchStore>,
    runner: Arc<dyn BatchRunner>,
    clock: Clock,
    /// Meters `POST /v1/batches` at one unit per URL (#87). The route-level
    /// licence layer only checks access, because it cannot see the body.
    license: Arc<LicenseGate>,
    /// One permit = one whole batch fan-out. The orchestrator creates a fresh
    /// semaphore per batch, so without this shared gate two concurrent
    /// batches would each get the full audit budget and double the global
    /// load. Holding a permit for the batch's lifetime keeps total in-flight
    /// audits at the pipeline's own bound.
    run_slots: Arc<Semaphore>,
    /// Serializes "count the running batches, then insert the new one" for
    /// organizations with a simultaneous-batch quota; see [`Self::admit_quota`].
    admission: Arc<tokio::sync::Mutex<()>>,
    /// Overrides how completion webhooks are sent; see
    /// [`Self::with_webhook_transport`]. `None` in production.
    webhook_transport: Option<WebhookTransport>,
}

/// Test seam for webhook delivery: a plain client reaches a local fake
/// receiver, which the production guard (public HTTPS only) would refuse.
#[derive(Clone)]
struct WebhookTransport {
    client: reqwest_egress::Client,
    pause: std::time::Duration,
}

impl BatchService {
    /// `license` is required rather than defaulted: a service built without
    /// one would silently run batches unmetered. Tests that are not about
    /// licensing pass `Arc::new(LicenseGate::unrestricted())`.
    #[must_use]
    pub fn new(
        store: Arc<dyn BatchStore>,
        runner: Arc<dyn BatchRunner>,
        clock: Clock,
        license: Arc<LicenseGate>,
    ) -> Self {
        Self {
            store,
            runner,
            clock,
            license,
            admission: Arc::new(tokio::sync::Mutex::new(())),
            webhook_transport: None,
            run_slots: Arc::new(Semaphore::new(
                std::env::var("RGAA_BATCH_MAX_CONCURRENT_BATCHES")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .filter(|&v| v > 0 && v <= Semaphore::MAX_PERMITS)
                    .unwrap_or(1),
            )),
        }
    }

    /// Replaces the licence gate, so [`crate::build_app`] can guarantee the
    /// batch handler meters against the same gate as the route layer.
    #[must_use]
    pub fn with_license(mut self, license: Arc<LicenseGate>) -> Self {
        self.license = license;
        self
    }

    /// Overrides the number of simultaneous batch fan-outs. Primarily for
    /// tests that need to observe the gate; production uses the env-driven
    /// default of one, which keeps total audits within the pipeline bound.
    #[must_use]
    pub fn with_concurrent_batches(mut self, slots: usize) -> Self {
        self.run_slots = Arc::new(Semaphore::new(slots.clamp(1, Semaphore::MAX_PERMITS)));
        self
    }

    /// Tests only: sends completion webhooks with `client` to whatever URL the
    /// tenant registered (a local fake receiver), waiting `pause` between
    /// attempts. Production never calls this, so its webhooks stay limited to
    /// public HTTPS targets.
    #[must_use]
    pub fn with_webhook_transport(
        mut self,
        client: reqwest_egress::Client,
        pause: std::time::Duration,
    ) -> Self {
        self.webhook_transport = Some(WebhookTransport { client, pause });
        self
    }

    fn now(&self) -> DateTime<Utc> {
        (self.clock)()
    }

    /// Same target rule as delivery (public HTTPS), checked at creation so a
    /// batch never starts with a webhook that could not be sent. With the test
    /// transport, a loopback host is also accepted, since the fake receiver is
    /// local. The message never echoes the URL, which often carries a token.
    fn webhook_url_allowed(&self, raw: &str) -> bool {
        if self.webhook_transport.is_some() && raw.len() <= MAX_WEBHOOK_URL_BYTES {
            if let Ok(url) = url::Url::parse(raw) {
                let loopback = match url.host() {
                    Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
                    Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
                    Some(url::Host::Domain(name)) => name == "localhost",
                    None => false,
                };
                if loopback && matches!(url.scheme(), "http" | "https") {
                    return true;
                }
            }
        }
        is_public_webhook_url(raw)
    }

    /// Admits a batch of `urls` URLs against the organization's quotas, or
    /// returns the refusal. Refuses only a *new* batch: a running one is never
    /// cut. When the plan limits simultaneous batches, the returned guard must
    /// be held until the batch record is inserted: the count and the insert
    /// are otherwise a check-then-act and N racing creations all pass.
    /// shortcut: the guard is process-local, so several API replicas can still
    /// overshoot; move it to a Postgres advisory lock if that is deployed.
    async fn admit_quota(
        &self,
        org_id: Uuid,
        urls: u64,
    ) -> Result<Option<tokio::sync::OwnedMutexGuard<()>>, Box<Response>> {
        let now = self.now();
        let internal = |error: BatchStoreError| {
            tracing::error!(%error, "quota check failed");
            Box::new(StatusCode::INTERNAL_SERVER_ERROR.into_response())
        };
        let limits = self.store.quota_limits(org_id).await.map_err(internal)?;
        let mut admission = None;
        if let Some(max) = limits.batches_simultanes {
            admission = Some(Arc::clone(&self.admission).lock_owned().await);
            let running = self.store.running_batches(org_id).await.map_err(internal)?;
            if running >= max as usize {
                METRICS.quota_refused(QuotaKind::BatchesSimultanes);
                return Err(Box::new(
                    QuotaDenial {
                        kind: QuotaKind::BatchesSimultanes,
                        limit: u64::from(max),
                        used: running as u64,
                        requested: 1,
                        now,
                    }
                    .into_response(),
                ));
            }
        }
        match self
            .store
            .consume_urls(org_id, month_start(now), urls, limits.urls_mensuel)
            .await
            .map_err(internal)?
        {
            Ok(()) => Ok(admission),
            Err(used) => {
                METRICS.quota_refused(QuotaKind::UrlsMensuel);
                Err(Box::new(
                    QuotaDenial {
                        kind: QuotaKind::UrlsMensuel,
                        limit: limits.urls_mensuel.unwrap_or(0),
                        used,
                        requested: urls,
                        now,
                    }
                    .into_response(),
                ))
            }
        }
    }

    /// `used / limit` of every limited quota, for `/metrics`.
    pub async fn quota_samples(&self) -> Result<Vec<QuotaSample>, BatchStoreError> {
        let mut samples = Vec::new();
        for usage in self.store.quota_usage(month_start(self.now())).await? {
            if let Some(limit) = usage.limits.urls_mensuel {
                samples.push(QuotaSample {
                    org_id: usage.org_id,
                    kind: QuotaKind::UrlsMensuel,
                    used: usage.urls_used,
                    limit,
                });
            }
            if let Some(limit) = usage.limits.batches_simultanes {
                samples.push(QuotaSample {
                    org_id: usage.org_id,
                    kind: QuotaKind::BatchesSimultanes,
                    used: self.store.running_batches(usage.org_id).await? as u64,
                    limit: u64::from(limit),
                });
            }
        }
        Ok(samples)
    }

    /// Health probe for persisted batch scheduling; returns no batch details.
    pub async fn active_batch_count(&self) -> Result<usize, BatchStoreError> {
        self.store.list_active().await.map(|batches| batches.len())
    }

    /// Non-secret license state for operational diagnostics.
    #[must_use]
    pub fn license_status(&self) -> (&'static str, &'static str) {
        let snapshot = self.license.snapshot();
        let tier = match snapshot.tier {
            rgaa_license::Tier::Free => "free",
            rgaa_license::Tier::Professional => "professional",
            rgaa_license::Tier::Team => "team",
        };
        (snapshot.status.as_str(), tier)
    }

    /// Loads a batch, treating an expired one as absent.
    ///
    /// Expiry is enforced here rather than by a sweeper task: a sweeper that
    /// has not run yet (or died) would keep serving a batch past its
    /// advertised `expires_at`, and the 24h guarantee would then depend on
    /// the sweeper's liveness instead of on the record itself.
    async fn load_live(
        &self,
        batch_id: &str,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        auth: Option<&crate::routes::AuthContext>,
    ) -> Result<BatchRecord, StatusCode> {
        let record = self
            .store
            .load(org_id, batch_id)
            .await
            .map_err(|e| {
                tracing::error!(batch_id, error = %e, "batch store read failed");
                StatusCode::INTERNAL_SERVER_ERROR
            })?
            .ok_or(StatusCode::NOT_FOUND)?;

        if record.org_id != org_id || compte_id.is_some_and(|scope| record.compte_id != Some(scope))
        {
            return Err(StatusCode::NOT_FOUND);
        }
        if crate::autorisation::accords_clients_configures()? {
            let Some(compte_id) = record.compte_id else {
                return Err(StatusCode::NOT_FOUND);
            };
            if auth.is_none_or(|auth| {
                crate::autorisation::ensure_compte_autorise(
                    auth,
                    compte_id,
                    rgaa_core::autorisation::Action::Lire,
                )
                .is_err()
            }) {
                return Err(StatusCode::NOT_FOUND);
            }
        }
        if record.is_expired(self.now()) {
            // 410, not 404: the id was valid and the client's own poll loop
            // should stop rather than retry a batch that will never return.
            return Err(StatusCode::GONE);
        }
        Ok(record)
    }

    /// Resumes batches whose runner lease expired, preserving persisted URL
    /// results and their organization and client account scope.
    pub async fn reconcile_stale(&self) -> Result<usize, BatchStoreError> {
        let now = self.now();
        let mut reconciled = 0;
        let mut failures = Vec::new();
        for record in self.store.list_active().await? {
            if record.is_expired(now) || record.runner_lease_until.is_some_and(|lease| lease > now)
            {
                continue;
            }
            let batch_id = record.batch_id.clone();
            // 0 = not claimed: a claimed generation is always at least 1.
            let claimed = std::sync::atomic::AtomicU64::new(0);
            match self
                .store
                .update(record.org_id, &batch_id, &|r| {
                    if r.claim_after_restart(now) {
                        claimed.store(r.runner_generation, std::sync::atomic::Ordering::Relaxed);
                    }
                })
                .await
            {
                Ok(()) => {
                    let generation = claimed.load(std::sync::atomic::Ordering::Relaxed);
                    if generation != 0 {
                        if let Some(resumed) = self.store.load(record.org_id, &batch_id).await? {
                            // Another instance may have reclaimed it again since:
                            // only the runner of the latest claim may start.
                            if resumed.state == BatchState::Running
                                && resumed.runner_generation == generation
                            {
                                reconciled += 1;
                                spawn_batch(self.clone(), resumed, generation);
                            }
                        }
                    }
                }
                Err(e) => {
                    tracing::error!(batch_id, error = %e, "failed to reconcile stale batch");
                    failures.push(format!("{batch_id}: {e}"));
                }
            }
        }
        if !failures.is_empty() {
            return Err(BatchStoreError(format!(
                "failed to reconcile {} stale batches: {}",
                failures.len(),
                failures.join(", ")
            )));
        }
        Ok(reconciled)
    }
}

#[derive(Deserialize)]
pub struct CreateBatchRequest {
    #[serde(default)]
    pub batch_id: Option<String>,
    pub urls: Vec<String>,
    #[serde(default)]
    pub compte_id: Option<Uuid>,
    /// Scope for every URL in the batch; overrides `config.audit_type`.
    #[serde(default)]
    pub audit_type: Option<AuditType>,
    #[serde(default)]
    pub config: Option<CrawlConfig>,
    /// How the pages were chosen; echoed on the results, never inferred.
    #[serde(default)]
    pub sampling: Option<SamplingDeclaration>,
    /// Pages left out on purpose, each with its reason. Never audited.
    #[serde(default)]
    pub excluded_pages: Vec<ExcludedPage>,
    /// Signed completion webhook for this batch only (`url` + `secret`).
    #[serde(default)]
    pub webhook: Option<BatchWebhook>,
}

impl CreateBatchRequest {
    /// Shape checks shared by `POST /v1/batches` and the MCP `audit.batch_run`
    /// tool, so both refuse the same requests with the same message.
    pub fn validate(&self) -> Result<(), String> {
        if self.urls.is_empty() {
            return Err("urls must not be empty".into());
        }
        if self.urls.len() > MAX_BATCH_URLS {
            return Err(format!("at most {MAX_BATCH_URLS} urls per batch"));
        }
        if self.excluded_pages.len() > MAX_BATCH_URLS {
            return Err(format!("at most {MAX_BATCH_URLS} excluded pages"));
        }
        if self
            .excluded_pages
            .iter()
            .any(|page| page.reason.trim().is_empty())
        {
            return Err("an excluded page needs a reason".into());
        }
        if self
            .sampling
            .as_ref()
            .is_some_and(|s| s.method.trim().is_empty())
        {
            return Err("a sampling declaration needs a method".into());
        }
        if let Some(webhook) = &self.webhook {
            if webhook.secret.trim().is_empty() || webhook.secret.len() > MAX_WEBHOOK_SECRET_BYTES {
                return Err(format!(
                    "webhook secret must be 1 to {MAX_WEBHOOK_SECRET_BYTES} bytes"
                ));
            }
        }
        // An excluded page may not also be audited, nor listed twice.
        let declared: Vec<String> = self
            .urls
            .iter()
            .cloned()
            .chain(self.excluded_pages.iter().map(|p| p.url.clone()))
            .collect();
        if let Some(duplicate) = first_duplicate(&declared) {
            return Err(format!("duplicate url: {duplicate}"));
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct CreateBatchResponse {
    pub execution_mode: &'static str,
    pub batch_id: String,
    pub state: BatchState,
    pub url_count: usize,
    pub expires_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct BatchStatusResponse {
    pub execution_mode: &'static str,
    pub batch_id: String,
    pub compte_id: Option<Uuid>,
    pub state: BatchState,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub total: usize,
    pub completed: usize,
    pub failed: usize,
    pub pending: usize,
    pub excluded: usize,
    /// Present when the batch infrastructure failed (store write, saturated
    /// queue, restart reconciliation), as opposed to individual audit errors.
    pub error: Option<String>,
    pub urls: Vec<UrlProgress>,
}

#[derive(Serialize)]
pub struct BatchResultsResponse {
    pub execution_mode: &'static str,
    pub batch_id: String,
    pub compte_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub audited: usize,
    /// Denominator used by `taux_global_moyen` (the successfully audited URLs).
    pub taux_global_moyen_denominator: usize,
    pub failed: usize,
    /// A batch with any failed or pending URL is never reported complete.
    pub completion_status: BatchCompletionStatus,
    /// False unless `completion_status` is `complete`: an incomplete sample
    /// never supports a conformity declaration.
    pub declaration_allowed: bool,
    /// Audited share of the URLs actually in scope (excluded pages are not
    /// in the denominator).
    pub coverage_percent: f64,
    pub pending: usize,
    pub excluded: usize,
    pub excluded_pages: Vec<ExcludedPage>,
    /// Campaign id: same as `batch_id`.
    pub campaign_id: String,
    pub contract_version: u32,
    pub sampling: Option<SamplingDeclaration>,
    #[serde(flatten)]
    pub campaign: CampaignAggregate,
    pub untested_urls: Vec<String>,
    /// Mean `taux_global` over the URLs that produced a result. `None` when
    /// every URL failed — an average of nothing is not zero conformity.
    pub taux_global_moyen: Option<f64>,
    /// Internal weighted indicator; missing domain scores are excluded.
    pub score_executif: ExecutiveScore,
    pub error: Option<String>,
    pub urls: Vec<UrlProgress>,
    /// SHA-256 (hex) of the result content (#1059, story 11), so a later rerun is
    /// compared to it, not to memory. Run identity (`batch_id`, `campaign_id`,
    /// dates, per-URL `audit_id` and `cost`) and `domain_observations` (which carry
    /// their own evidence hashes) are left out: the same findings hash the same.
    /// Empty only if the result could not be serialized, never a hash of nothing.
    pub results_sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchCompletionStatus {
    Complete,
    Incomplete,
}

/// Public because it appears in a public handler's return type; clients
/// only ever see it as `{"error": "..."}`.
#[derive(Serialize)]
pub struct ErrorBody {
    pub error: String,
}

#[derive(Deserialize)]
pub struct BatchReadScope {
    #[serde(default)]
    pub compte_id: Option<Uuid>,
}

fn bad_request(message: &str) -> (StatusCode, Json<ErrorBody>) {
    (
        StatusCode::BAD_REQUEST,
        Json(ErrorBody {
            error: message.to_string(),
        }),
    )
}

/// First repeated URL in submission order, so the client is told which entry
/// to remove instead of just "there is a duplicate somewhere".
fn first_duplicate(urls: &[String]) -> Option<&str> {
    let mut seen = HashSet::with_capacity(urls.len());
    urls.iter()
        .find(|url| !seen.insert(url.as_str()))
        .map(String::as_str)
}

/// Organization of the caller, or the legacy organization when the batch
/// router is served standalone (as the state-machine tests do). Through the
/// real app the `AuthContext` is always present.
fn batch_org(auth: &Option<Extension<crate::routes::AuthContext>>) -> uuid::Uuid {
    auth.as_ref()
        .map(|Extension(ctx)| ctx.org_id)
        .unwrap_or_else(rgaa_storage::legacy_org_id)
}

/// Licence headers computed by a handler that metered its own request.
///
/// The route-level licence layer runs before the handler and writes its own
/// (pre-consumption) `X-RateLimit-*` values over the response afterwards, so
/// a handler that consumes quota stashes the fresh values here and
/// [`restore_handler_license_headers`], layered outside the licence layer,
/// puts them back.
#[derive(Clone)]
struct HandlerLicenseHeaders(Vec<(&'static str, String)>);

fn set_license_headers(response: &mut Response, pairs: Vec<(&'static str, String)>) {
    for (name, value) in &pairs {
        if let Ok(value) = HeaderValue::from_str(value) {
            response
                .headers_mut()
                .insert(HeaderName::from_static(name), value);
        }
    }
    response
        .extensions_mut()
        .insert(HandlerLicenseHeaders(pairs));
}

/// Middleware: re-applies the licence headers a handler computed after
/// metering (see [`HandlerLicenseHeaders`]). Must sit *outside* the licence
/// layer, i.e. be added with `route_layer` after it.
pub async fn restore_handler_license_headers(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let mut response = next.run(request).await;
    if let Some(HandlerLicenseHeaders(pairs)) = response.extensions_mut().remove() {
        set_license_headers(&mut response, pairs);
    }
    response
}

/// DNS lookups run in parallel (`CONCURRENCY` at a time) under one
/// deadline: sequential, a slow resolver made the request last minutes.
/// Fails closed: one bad URL, a panicked check or the deadline refuses the batch.
pub async fn all_urls_allowed(urls: &[String]) -> bool {
    const CONCURRENCY: usize = 16;
    const DEADLINE: std::time::Duration = std::time::Duration::from_secs(15);
    let check = async {
        for chunk in urls.chunks(CONCURRENCY) {
            let mut set = tokio::task::JoinSet::new();
            for url in chunk {
                let url = url.clone();
                set.spawn(async move { crate::routes::validate_audit_url(&url).await.is_ok() });
            }
            while let Some(done) = set.join_next().await {
                match done {
                    Ok(true) => {}
                    Ok(false) => return false,
                    Err(e) => {
                        tracing::error!(error = %e, "URL validation task failed; refusing the batch");
                        return false;
                    }
                }
            }
        }
        true
    };
    tokio::time::timeout(DEADLINE, check).await.unwrap_or(false)
}

pub async fn create_batch(
    State(service): State<BatchService>,
    auth: Option<Extension<crate::routes::AuthContext>>,
    Json(payload): Json<CreateBatchRequest>,
) -> Response {
    // URL validation runs on the wired (authenticated) router. Serving this
    // router standalone is a test seam for the state machine, not a public
    // listener, so it needs neither auth nor DNS-based SSRF checks.
    if let Err(message) = payload.validate() {
        return bad_request(&message).into_response();
    }
    if payload
        .webhook
        .as_ref()
        .is_some_and(|hook| !service.webhook_url_allowed(&hook.url))
    {
        return bad_request("webhook url must be a public https url").into_response();
    }
    // #1181: without an account, the batch would be stored unreadable (`load` refuses it).
    if payload.compte_id.is_none() {
        match crate::autorisation::accords_clients_configures() {
            Ok(false) => {}
            Ok(true) => return StatusCode::FORBIDDEN.into_response(),
            Err(status) => return status.into_response(),
        }
    }
    if auth.is_some() && !all_urls_allowed(&payload.urls).await {
        return bad_request("url is not an allowed audit target").into_response();
    }
    if let Some(compte_id) = payload.compte_id {
        if let Some(Extension(auth)) = &auth {
            if let Err(status) = crate::autorisation::ensure_compte_autorise(
                auth,
                compte_id,
                rgaa_core::autorisation::Action::Collecter,
            ) {
                return status.into_response();
            }
        }
        match service
            .store
            .account_belongs_to_org(batch_org(&auth), compte_id)
            .await
        {
            Ok(true) => {}
            Ok(false) => return StatusCode::NOT_FOUND.into_response(),
            Err(error) => {
                tracing::error!(%error, "batch account validation failed");
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        }
    }
    if let Some(batch_id) = payload.batch_id.as_deref() {
        match service.store.load(batch_org(&auth), batch_id).await {
            Ok(Some(existing))
                if existing.org_id == batch_org(&auth)
                    && existing.compte_id == payload.compte_id =>
            {
                return (
                    StatusCode::ACCEPTED,
                    Json(CreateBatchResponse {
                        execution_mode: "fan_out",
                        batch_id: existing.batch_id,
                        state: existing.state,
                        url_count: existing.urls.len(),
                        expires_at: existing.expires_at,
                    }),
                )
                    .into_response();
            }
            Ok(Some(_)) => return StatusCode::NOT_FOUND.into_response(),
            Ok(None) => {}
            Err(error) => {
                tracing::error!(%error, "idempotent batch lookup failed");
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        }
    }
    // Two identical URLs would compete for one slot: the second outcome
    // would overwrite the first and the batch could never tell them apart.
    // Refuse the whole request rather than silently dropping half the work.

    // One unit per URL, all or nothing: a batch the quota cannot cover is
    // refused whole and consumes nothing, rather than half-run. Checked after
    // validation so a malformed request costs nothing, and before the insert
    // so a refused batch never exists.
    let cost = u32::try_from(payload.urls.len()).unwrap_or(u32::MAX);
    // Plan quotas come first: a refused batch consumes nothing, and the
    // licence units below are only spent once the quota has admitted it.
    let _admission = match service
        .admit_quota(batch_org(&auth), payload.urls.len() as u64)
        .await
    {
        Ok(admission) => admission,
        Err(response) => return *response,
    };
    let admission = match service
        .license
        .clone()
        .check_async(Feature::Batch, cost)
        .await
    {
        Ok(admission) => admission,
        // The denial carries its own status, headers (`Retry-After`,
        // `X-RateLimit-*`) and body. Install them as handler headers so the
        // outer `restore_handler_license_headers` overwrites the licence
        // layer's pre-consumption (cost=0) headers with these accurate ones.
        Err(denial) => {
            if let Err(error) = service
                .store
                .refund_urls(
                    batch_org(&auth),
                    month_start(service.now()),
                    u64::from(cost),
                )
                .await
            {
                tracing::warn!(%error, "quota refund failed after a licence refusal");
            }
            let headers = denial.headers();
            let mut response = (*denial).into_response();
            set_license_headers(&mut response, headers);
            return response;
        }
    };

    let now = service.now();

    // Opportunistic, on the create path rather than on a timer: it is the
    // only path that grows the table, and piggybacking keeps the server free
    // of a background task whose failure would be invisible.
    if let Err(e) = service.store.purge_expired(now).await {
        tracing::warn!(error = %e, "expired batch purge failed; expiry still enforced on read");
    }

    let mut config = payload.config.unwrap_or_default();
    if let Some(audit_type) = payload.audit_type {
        config.audit_type = audit_type;
    }
    let idempotent = payload.batch_id.is_some();
    let mut record = BatchRecord::new(
        payload
            .batch_id
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        payload.urls.clone(),
        config,
        now,
    );
    record.org_id = batch_org(&auth);
    record.compte_id = payload.compte_id;
    record.webhook = payload.webhook;
    record.runner_lease_until = Some(now + BATCH_RUNNER_LEASE);
    record.campaign = CampaignConfig {
        contract_version: CAMPAIGN_CONTRACT_VERSION,
        sampling: payload.sampling,
    };
    record.exclude(payload.excluded_pages);

    // Units admitted above stay consumed if the insert fails (documented in
    // docs/plugin-integration.md): usage is never refunded, so a reported
    // event never has to be withdrawn.
    if let Err(e) = service.store.insert(&record).await {
        if idempotent {
            if let Ok(Some(existing)) = service.store.load(record.org_id, &record.batch_id).await {
                if existing.org_id == record.org_id && existing.compte_id == record.compte_id {
                    return (
                        StatusCode::ACCEPTED,
                        Json(CreateBatchResponse {
                            execution_mode: "fan_out",
                            batch_id: existing.batch_id,
                            state: existing.state,
                            url_count: existing.urls.len(),
                            expires_at: existing.expires_at,
                        }),
                    )
                        .into_response();
                }
                return StatusCode::NOT_FOUND.into_response();
            }
        }
        tracing::error!(error = %e, "batch store insert failed");
        let mut response = (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorBody {
                error: "failed to persist batch".to_string(),
            }),
        )
            .into_response();
        set_license_headers(&mut response, admission.headers());
        return response;
    }

    let response = CreateBatchResponse {
        execution_mode: "fan_out",
        batch_id: record.batch_id.clone(),
        state: record.state,
        url_count: record.urls.len(),
        expires_at: record.expires_at,
    };

    METRICS.batch_created();
    let generation = record.runner_generation;
    spawn_batch(service.clone(), record, generation);

    // 202: the batch is recorded and will run, but nothing has been audited
    // yet — a 201 would imply the results resource is already readable.
    let mut response = (StatusCode::ACCEPTED, Json(response)).into_response();
    set_license_headers(&mut response, admission.headers());
    response
}

/// Detaches the audit work from the creating request. The task owns only
/// `Arc`s, so it keeps running (and keeps reporting progress into the
/// store) after the HTTP response has been sent.
///
/// `generation` is the runner generation this task owns; every store write it
/// makes goes through [`update_as_runner`], so once the batch is reclaimed the
/// task can no longer renew the lease, checkpoint an item or settle the batch.
fn spawn_batch(service: BatchService, record: BatchRecord, generation: u64) {
    let pending: Vec<_> = record
        .urls
        .iter()
        .filter(|url| url.state == UrlState::Pending)
        .collect();
    let urls: Vec<String> = pending.iter().map(|u| u.url.clone()).collect();
    // Identity is captured once, from the submitted list. The observer can
    // only hand back a URL string; looking it up here binds it to the slot
    // allocated at creation, so a normalised or repeated URL cannot write
    // into the wrong item.
    let item_ids: HashMap<String, usize> = record
        .urls
        .iter()
        .filter(|slot| slot.state == UrlState::Pending)
        .map(|slot| (slot.url.clone(), slot.item_id))
        .collect();
    let batch_id = record.batch_id.clone();
    let org_id = record.org_id;
    let compte_id = record.compte_id;
    let config = record.config.clone();
    let run_slots = Arc::clone(&service.run_slots);
    let lease_store = Arc::clone(&service.store);
    let lease_batch_id = batch_id.clone();
    let lease_clock = Arc::clone(&service.clock);

    tokio::spawn(async move {
        let heartbeat = tokio::spawn(async move {
            let heartbeat_period = std::time::Duration::from_secs(30);
            let mut interval = tokio::time::interval_at(
                tokio::time::Instant::now() + heartbeat_period,
                heartbeat_period,
            );
            loop {
                interval.tick().await;
                let now = lease_clock();
                match update_as_runner(
                    &*lease_store,
                    org_id,
                    &lease_batch_id,
                    generation,
                    &|record| {
                        record.runner_lease_until = Some(now + BATCH_RUNNER_LEASE);
                    },
                )
                .await
                {
                    Ok(true) => METRICS.lease_renewal(true),
                    Ok(false) => {
                        tracing::warn!(
                            batch_id = lease_batch_id,
                            generation,
                            "batch reclaimed by a newer runner; heartbeat stops"
                        );
                        break;
                    }
                    Err(error) => {
                        METRICS.lease_renewal(false);
                        tracing::warn!(batch_id = lease_batch_id, error = %error, "failed to renew batch runner lease");
                    }
                }
            }
        });

        // Keep the number of active batches bounded. A queued batch stays
        // Pending and readable until a slot frees.
        let mut gauge = METRICS.batch_queued();
        let slot = run_slots
            .acquire()
            .await
            .expect("batch run slots are never closed");
        gauge.started();
        let started = std::time::Instant::now();

        // The orchestrator's observer is synchronous while a store write is
        // not. Outcomes go over a bounded channel to one writer task instead
        // of a detached write per outcome: a detached write could still be
        // in flight when the run returns. Queue only the fields used by batch
        // progress, rather than cloning a full audit for each URL.
        type Outcome = (usize, Result<Summary, String>);
        let channel_capacity = urls.len().clamp(1, BATCH_RESULT_CHANNEL_CAPACITY);
        let (tx, mut rx) = tokio::sync::mpsc::channel::<Outcome>(channel_capacity);
        let infrastructure_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let writer_store = Arc::clone(&service.store);
        let writer_batch_id = batch_id.clone();
        let writer_org_id = org_id;
        let writer_error = Arc::clone(&infrastructure_error);
        let writer = tokio::spawn(async move {
            while let Some((item_id, outcome)) = rx.recv().await {
                let update = update_as_runner(
                    &*writer_store,
                    writer_org_id,
                    &writer_batch_id,
                    generation,
                    &move |record: &mut BatchRecord| {
                        record.record_summary(item_id, outcome.as_ref().map_err(String::as_str));
                    },
                )
                .await;
                if matches!(update, Ok(false)) {
                    tracing::warn!(
                        batch_id = writer_batch_id,
                        generation,
                        "batch reclaimed by a newer runner; checkpoints stop"
                    );
                    break;
                }
                if let Err(e) = update {
                    tracing::error!(batch_id = writer_batch_id, error = %e, "failed to record batch progress");
                    let mut guard = writer_error.lock().unwrap_or_else(|e| e.into_inner());
                    if guard.is_none() {
                        *guard = Some(format!("failed to persist batch progress: {e}"));
                    }
                }
            }
        });

        let observer_items = item_ids;
        let observer_tx = tx.clone();
        let observer_error = Arc::clone(&infrastructure_error);
        let observer: rgaa_orchestrator::BatchObserver =
            Arc::new(move |url: &str, outcome: Result<&AuditResult, &str>| {
                let Some(&item_id) = observer_items.get(url) else {
                    tracing::warn!(url, "batch runner reported an unknown url");
                    let mut guard = observer_error.lock().unwrap_or_else(|e| e.into_inner());
                    if guard.is_none() {
                        *guard = Some(format!("batch runner reported an unknown url: {url}"));
                    }
                    return;
                };
                METRICS.url_outcome(outcome.is_ok());
                let item = (item_id, outcome.map(Summary::of).map_err(str::to_string));
                match observer_tx.try_send(item) {
                    Ok(()) => {}
                    Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                        let mut guard = observer_error.lock().unwrap_or_else(|e| e.into_inner());
                        if guard.is_none() {
                            *guard = Some(
                                "batch runner reported more outcomes than submitted URLs"
                                    .to_string(),
                            );
                        }
                    }
                    Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                        tracing::warn!(url, "batch writer is gone; outcome dropped");
                        let mut guard = observer_error.lock().unwrap_or_else(|e| e.into_inner());
                        if guard.is_none() {
                            *guard = Some("batch writer stopped before progress was saved".into());
                        }
                    }
                }
            });

        if generation > 0 {
            METRICS.resubmitted(urls.len());
        }
        let run = service
            .runner
            .run_batch(&batch_id, org_id, compte_id, urls, config, observer)
            .await;

        drop(tx);
        if let Err(e) = writer.await {
            let mut guard = infrastructure_error
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if guard.is_none() {
                *guard = Some(format!("batch writer stopped: {e}"));
            }
        }

        let infrastructure_error = infrastructure_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let run_error = match run {
            Ok(()) => None,
            Err(e) => {
                tracing::error!(batch_id, error = %e, "batch run failed");
                Some(e)
            }
        };

        // Store or runner failures make the batch incomplete. Individual URL
        // failures are already recorded by the observer and can still settle.
        let (reason, state, force) = match infrastructure_error {
            Some(e) => (e, BatchState::Failed, true),
            None => match run_error {
                Some(e) => (e, BatchState::Failed, true),
                None => (
                    "audit produced no result".to_string(),
                    BatchState::Completed,
                    false,
                ),
            },
        };
        heartbeat.abort();
        gauge.finished(state == BatchState::Failed, started.elapsed());
        let mut settled = false;
        for attempt in 0..3 {
            if attempt > 0 {
                METRICS.persistence_retry();
            }
            match update_as_runner(&*service.store, org_id, &batch_id, generation, &|record| {
                if force || record.state != BatchState::Completed {
                    record.fail_pending_as(&reason, state);
                    if !force {
                        record.error = None;
                    }
                }
                record.runner_lease_until = None;
            })
            .await
            {
                Ok(true) => {
                    settled = true;
                    break;
                }
                Ok(false) => {
                    tracing::warn!(
                        batch_id,
                        generation,
                        "batch reclaimed by a newer runner; settlement skipped"
                    );
                    break;
                }
                Err(error) => {
                    tracing::warn!(batch_id, attempt = attempt + 1, error = %error, "failed to settle batch");
                    if attempt < 2 {
                        tokio::time::sleep(std::time::Duration::from_millis(100 * (attempt + 1)))
                            .await;
                    }
                }
            }
        }
        // A fenced runner or an unsettled record is not "the batch finished":
        // announcing it would tell a third party something the store denies.
        // The slot is released first: delivery retries must not hold up the
        // next batch.
        drop(slot);
        if settled {
            notify_batch_completed(&service, org_id, &batch_id).await;
        }
    });
}

/// Counts of a batch, shared by the SSE events and the webhook body.
#[derive(Serialize)]
struct BatchSummary {
    batch_id: String,
    state: BatchState,
    total: usize,
    completed: usize,
    failed: usize,
    pending: usize,
    excluded: usize,
    error: Option<String>,
}

impl BatchRecord {
    fn summary(&self) -> BatchSummary {
        BatchSummary {
            batch_id: self.batch_id.clone(),
            state: self.state,
            total: self.urls.len(),
            completed: count_state(self, UrlState::Completed),
            failed: count_state(self, UrlState::Failed),
            pending: count_state(self, UrlState::Pending),
            excluded: count_state(self, UrlState::Excluded),
            error: self.error.clone(),
        }
    }
}

/// Body of the end-of-batch webhook. `org_id` is inside the signed bytes so a
/// delivery meant for one tenant cannot be replayed to another's receiver.
#[derive(Serialize)]
struct BatchWebhookBody<'a> {
    event: &'static str,
    delivery_id: &'a str,
    org_id: Uuid,
    #[serde(flatten)]
    batch: &'a BatchSummary,
}

/// Sends one signed completion body: through the test transport when there is
/// one, otherwise only to a public HTTPS target (`alertes::client_pour`).
async fn post_completion(
    transport: Option<&WebhookTransport>,
    config: &WebhookConfig,
    body: &[u8],
    delivery_id: &str,
) -> Result<(), crate::alertes::LivraisonError> {
    match transport {
        Some(transport) => {
            crate::alertes::livrer_corps(
                &transport.client,
                &config.url,
                &config.secret,
                body,
                Some(delivery_id),
                transport.pause,
            )
            .await
        }
        None => match crate::alertes::client_pour(&config.url) {
            Ok(client) => {
                crate::alertes::livrer_corps(
                    client,
                    &config.url,
                    &config.secret,
                    body,
                    Some(delivery_id),
                    std::time::Duration::from_secs(1),
                )
                .await
            }
            Err(error) => Err(error),
        },
    }
}

/// Delivers `record`'s own completion webhook (`hook`) for a batch that does
/// not run behind [`BatchService`] (the local MCP runner). Same body, signature
/// and attempt rule as the REST path; the error never echoes the URL.
pub async fn deliver_completion_webhook(
    record: &BatchRecord,
    hook: &BatchWebhook,
) -> Result<(), String> {
    deliver_with(None, record, hook).await
}

/// Tests only: [`deliver_completion_webhook`] through a plain client, so a
/// local fake receiver can stand in for the public HTTPS target.
#[doc(hidden)]
pub async fn deliver_completion_webhook_to_local_receiver(
    record: &BatchRecord,
    hook: &BatchWebhook,
) -> Result<(), String> {
    let transport = WebhookTransport {
        client: reqwest_egress::Client::new(),
        pause: std::time::Duration::from_millis(10),
    };
    deliver_with(Some(&transport), record, hook).await
}

async fn deliver_with(
    transport: Option<&WebhookTransport>,
    record: &BatchRecord,
    hook: &BatchWebhook,
) -> Result<(), String> {
    let summary = record.summary();
    let delivery_id = record.webhook_delivery_id();
    let body = serde_json::to_vec(&BatchWebhookBody {
        event: "batch.completed",
        delivery_id: &delivery_id,
        org_id: record.org_id,
        batch: &summary,
    })
    .map_err(|e| e.to_string())?;
    let config = WebhookConfig {
        url: hook.url.clone(),
        secret: hook.secret.clone().into_bytes(),
    };
    post_completion(transport, &config, &body, &delivery_id)
        .await
        .map_err(|e| e.to_string())
}

/// Posts the signed "batch finished" webhook to the batch owner's registered
/// URL, if any. Best effort: at most two attempts (see
/// `alertes::livrer_corps`), no persistent queue, and a failure is logged
/// without the URL, which often carries a token.
async fn notify_batch_completed(service: &BatchService, org_id: Uuid, batch_id: &str) {
    let record = match service.store.load(org_id, batch_id).await {
        Ok(Some(record)) if record.org_id == org_id => record,
        _ => {
            tracing::warn!(batch_id, "settled batch unreadable; webhook not sent");
            return;
        }
    };
    // The batch's own webhook wins over the organization's.
    let mut batch_secret = false;
    let config = match record.webhook.clone() {
        Some(hook) => {
            batch_secret = true;
            WebhookConfig {
                url: hook.url,
                secret: hook.secret.into_bytes(),
            }
        }
        None => match service.store.webhook_config(org_id).await {
            Ok(Some(config)) => config,
            Ok(None) => return,
            Err(error) => {
                tracing::warn!(batch_id, %error, "batch webhook config unreadable");
                return;
            }
        },
    };
    let summary = record.summary();
    let delivery_id = record.webhook_delivery_id();
    let body = match serde_json::to_vec(&BatchWebhookBody {
        event: "batch.completed",
        delivery_id: &delivery_id,
        org_id,
        batch: &summary,
    }) {
        Ok(body) => body,
        Err(error) => {
            tracing::error!(batch_id, %error, "batch webhook body not serializable");
            return;
        }
    };
    let sent = post_completion(
        service.webhook_transport.as_ref(),
        &config,
        &body,
        &delivery_id,
    )
    .await;
    if let Err(error) = sent {
        tracing::warn!(batch_id, %error, "batch completion webhook not delivered");
    }
    // Delivery is never re-attempted, so the batch's own secret is no longer
    // needed, whatever the outcome. Erased after sending, and retried: a
    // failed erasure must not leave it until the batch expires if avoidable.
    if batch_secret {
        for attempt in 0..3u64 {
            match service
                .store
                .update(org_id, batch_id, &|r| r.webhook = None)
                .await
            {
                Ok(()) => return,
                Err(error) => {
                    tracing::warn!(batch_id, attempt = attempt + 1, %error, "batch webhook secret not erased");
                    tokio::time::sleep(std::time::Duration::from_millis(100 * (attempt + 1))).await;
                }
            }
        }
    }
}

/// How often the SSE stream re-reads the batch. The store is the source of
/// truth (no in-process event bus), so the stream works across API replicas
/// and after a restart; a second of latency is invisible on audits that take
/// minutes.
const EVENTS_POLL: std::time::Duration = std::time::Duration::from_secs(1);

/// Events a snapshot adds over what the connection already sent. Pure so the
/// diff is testable without a clock or a socket. A new connection starts from
/// nothing sent, so it first replays every settled URL: reconnecting never
/// loses an event, and `Last-Event-ID` is not needed.
fn new_events(
    record: &BatchRecord,
    sent: &mut HashSet<usize>,
    last_progress: &mut Option<(usize, usize, usize)>,
) -> Vec<(&'static str, serde_json::Value)> {
    let mut events = Vec::new();
    for url in record
        .urls
        .iter()
        .filter(|u| matches!(u.state, UrlState::Completed | UrlState::Failed))
    {
        if sent.insert(url.item_id) {
            events.push(("url_completed", json_of(url)));
        }
    }
    let summary = record.summary();
    let progress = (summary.completed, summary.failed, summary.pending);
    if record.state == BatchState::Running {
        if *last_progress != Some(progress) {
            *last_progress = Some(progress);
            events.push(("progress", json_of(&summary)));
        }
    } else {
        events.push(("batch_completed", json_of(&summary)));
    }
    events
}

fn json_of(value: &impl Serialize) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or(serde_json::Value::Null)
}

/// `GET /v1/batches/:id/events`: `progress`, `url_completed` and
/// `batch_completed` server-sent events, then the stream closes. Access is
/// checked on every read, so an expired batch or a revoked account ends it.
pub async fn get_batch_events(
    State(service): State<BatchService>,
    auth: Option<Extension<crate::routes::AuthContext>>,
    axum::extract::Query(scope): axum::extract::Query<BatchReadScope>,
    Path(batch_id): Path<String>,
) -> Result<Sse<impl futures::Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    let org_id = batch_org(&auth);
    let auth = auth.map(|Extension(auth)| auth);
    // Refused (404/410) before any byte is streamed.
    let first = service
        .load_live(&batch_id, org_id, scope.compte_id, auth.as_ref())
        .await?;
    struct Cursor {
        service: BatchService,
        batch_id: String,
        org_id: Uuid,
        compte_id: Option<Uuid>,
        auth: Option<crate::routes::AuthContext>,
        first: Option<BatchRecord>,
        queue: VecDeque<(&'static str, serde_json::Value)>,
        sent: HashSet<usize>,
        last_progress: Option<(usize, usize, usize)>,
        done: bool,
    }
    let cursor = Cursor {
        service,
        batch_id,
        org_id,
        compte_id: scope.compte_id,
        auth,
        first: Some(first),
        queue: VecDeque::new(),
        sent: HashSet::new(),
        last_progress: None,
        done: false,
    };
    let stream = futures::stream::unfold(cursor, |mut c| async move {
        loop {
            if let Some((name, data)) = c.queue.pop_front() {
                let event = Event::default().event(name).data(data.to_string());
                return Some((Ok(event), c));
            }
            if c.done {
                return None;
            }
            let record = match c.first.take() {
                Some(record) => record,
                None => {
                    tokio::time::sleep(EVENTS_POLL).await;
                    // A read failure ends the stream; the client reconnects
                    // and replays from the stored state.
                    c.service
                        .load_live(&c.batch_id, c.org_id, c.compte_id, c.auth.as_ref())
                        .await
                        .ok()?
                }
            };
            c.done = record.state != BatchState::Running;
            c.queue
                .extend(new_events(&record, &mut c.sent, &mut c.last_progress));
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

pub async fn get_batch_status(
    State(service): State<BatchService>,
    auth: Option<Extension<crate::routes::AuthContext>>,
    axum::extract::Query(scope): axum::extract::Query<BatchReadScope>,
    Path(batch_id): Path<String>,
) -> Result<Json<BatchStatusResponse>, StatusCode> {
    let record = service
        .load_live(
            &batch_id,
            batch_org(&auth),
            scope.compte_id,
            auth.as_ref().map(|Extension(auth)| auth),
        )
        .await?;
    Ok(Json(record.status_response()))
}

async fn get_batch_report(
    service: State<BatchService>,
    auth: Option<Extension<crate::routes::AuthContext>>,
    scope: axum::extract::Query<BatchReadScope>,
    id: Path<String>,
) -> Result<axum::response::Html<String>, StatusCode> {
    let Json(results) = get_batch_results(service, auth, scope, id).await?;
    let completion = match results.completion_status {
        BatchCompletionStatus::Complete => "complète",
        BatchCompletionStatus::Incomplete => "incomplète",
    };
    let pages = results.urls.iter().map(|page| {
        let (state, reason) = match page.state {
            UrlState::Completed => ("Audit terminé", None),
            UrlState::Failed => ("Échec", page.error.as_deref()),
            UrlState::Pending => ("Non testée", None),
            UrlState::Excluded => ("Exclue", page.exclusion_reason.as_deref()),
        };
        (page.url.as_str(), state, reason.unwrap_or_default())
    });
    Ok(axum::response::Html(
        rgaa_report::report::html::generate_campaign_html(
            &results.campaign_id,
            completion,
            results.declaration_allowed,
            results.coverage_percent,
            rgaa_report::report::html::CampaignScore {
                score: results.score_executif.score,
                evaluated_weight_percent: results.score_executif.evaluated_weight_percent,
                domain_scores: results.score_executif.domain_scores,
                effective_weights_percent: results.score_executif.effective_weights_percent,
            },
            pages,
        ),
    ))
}

pub async fn get_batch_results(
    State(service): State<BatchService>,
    auth: Option<Extension<crate::routes::AuthContext>>,
    axum::extract::Query(scope): axum::extract::Query<BatchReadScope>,
    Path(batch_id): Path<String>,
) -> Result<Json<BatchResultsResponse>, StatusCode> {
    let record = service
        .load_live(
            &batch_id,
            batch_org(&auth),
            scope.compte_id,
            auth.as_ref().map(|Extension(auth)| auth),
        )
        .await?;

    // 409, not an empty 200: these are the *final* aggregated results, and a
    // partial average silently read as final is the failure mode worth
    // refusing. Progress lives on the status endpoint. A `Failed` batch stays
    // refused forever — no aggregation can be trusted.
    if record.state != BatchState::Completed {
        return Err(StatusCode::CONFLICT);
    }
    Ok(Json(record.results_response()))
}

fn count_state(record: &BatchRecord, state: UrlState) -> usize {
    record.urls.iter().filter(|u| u.state == state).count()
}

impl BatchRecord {
    /// Progress view of the batch (consumes the record: callers drop it right
    /// after, so the URL list moves instead of being cloned), shared by the REST status route and the
    /// MCP `audit.batch_status` tool.
    #[must_use]
    pub fn status_response(self) -> BatchStatusResponse {
        let (completed, failed, pending, excluded) = (
            count_state(&self, UrlState::Completed),
            count_state(&self, UrlState::Failed),
            count_state(&self, UrlState::Pending),
            count_state(&self, UrlState::Excluded),
        );
        BatchStatusResponse {
            execution_mode: "fan_out",
            batch_id: self.batch_id,
            compte_id: self.compte_id,
            state: self.state,
            created_at: self.created_at,
            expires_at: self.expires_at,
            total: self.urls.len(),
            completed,
            failed,
            pending,
            excluded,
            error: self.error,
            urls: self.urls,
        }
    }

    /// Final aggregated view. The caller must have checked that the batch is
    /// [`BatchState::Completed`]: a running or failed batch has no final
    /// result, and both transports refuse it rather than show a partial one.
    #[must_use]
    pub fn results_response(self) -> BatchResultsResponse {
        let scores: Vec<f64> = self.urls.iter().filter_map(|u| u.taux_global).collect();
        let taux_global_moyen = if scores.is_empty() {
            None
        } else {
            Some(scores.iter().sum::<f64>() / scores.len() as f64)
        };
        let mut scores = observation_domain_scores(&self.digests);
        if let Some(score) = taux_global_moyen {
            scores.insert("rgaa".to_owned(), score);
        }
        let score_executif = executive_score(&scores);

        let audited = count_state(&self, UrlState::Completed);
        let failed = count_state(&self, UrlState::Failed);
        let pending = count_state(&self, UrlState::Pending);
        let excluded = count_state(&self, UrlState::Excluded);
        // Coverage and the gate are measured on the perimeter actually in scope.
        let in_scope = self.urls.len() - excluded;
        let audited_urls: Vec<(usize, &str)> = self
            .urls
            .iter()
            .filter(|u| u.state == UrlState::Completed)
            .map(|u| (u.item_id, u.url.as_str()))
            .collect();
        let campaign = aggregate(
            &audited_urls,
            &self.digests,
            self.compte_id,
            self.campaign.contract_version,
        );
        let complete = failed == 0 && pending == 0 && in_scope > 0 && audited == in_scope;
        let mut response = BatchResultsResponse {
            execution_mode: "fan_out",
            batch_id: self.batch_id.clone(),
            compte_id: self.compte_id,
            created_at: self.created_at,
            expires_at: self.expires_at,
            audited,
            taux_global_moyen_denominator: audited,
            failed,
            completion_status: if complete {
                BatchCompletionStatus::Complete
            } else {
                BatchCompletionStatus::Incomplete
            },
            declaration_allowed: complete,
            coverage_percent: if in_scope == 0 {
                0.0
            } else {
                audited as f64 * 100.0 / in_scope as f64
            },
            pending,
            excluded,
            excluded_pages: self
                .urls
                .iter()
                .filter(|u| u.state == UrlState::Excluded)
                .map(|u| ExcludedPage {
                    url: u.url.clone(),
                    reason: u.exclusion_reason.clone().unwrap_or_default(),
                })
                .collect(),
            campaign_id: self.batch_id.clone(),
            contract_version: self.campaign.contract_version,
            sampling: self.campaign.sampling.clone(),
            campaign,
            untested_urls: self
                .urls
                .iter()
                .filter(|u| u.state == UrlState::Pending)
                .map(|u| u.url.clone())
                .collect(),
            taux_global_moyen,
            score_executif,
            error: self.error,
            urls: self.urls,
            results_sha256: String::new(),
        };
        if let Ok(mut content) = serde_json::to_value(&response) {
            if let Some(fields) = content.as_object_mut() {
                for run_identity in [
                    "batch_id",
                    "campaign_id",
                    "created_at",
                    "expires_at",
                    "domain_observations",
                    "results_sha256",
                ] {
                    fields.remove(run_identity);
                }
                for url in fields
                    .get_mut("urls")
                    .and_then(serde_json::Value::as_array_mut)
                    .into_iter()
                    .flatten()
                    .filter_map(serde_json::Value::as_object_mut)
                {
                    url.remove("audit_id");
                    url.remove("cost");
                }
            }
            if let Ok(body) = serde_json::to_vec(&content) {
                response.results_sha256 = format!("{:x}", sha2::Sha256::digest(&body));
            }
        }
        response
    }
}

/// The three batch routes, already bound to their own state.
///
/// Returns a stateless `Router` so callers can merge it into a larger app
/// (and wrap it in auth) without [`BatchService`] leaking into that app's
/// state type — and so tests can serve exactly these routes.
pub fn batch_router(service: BatchService) -> Router {
    Router::new()
        .route("/v1/batches", post(create_batch))
        .route("/v1/batches/:id", get(get_batch_status))
        .route("/v1/batches/:id/events", get(get_batch_events))
        .route("/v1/batches/:id/results", get(get_batch_results))
        .route("/v1/batches/:id/report", get(get_batch_report))
        .with_state(service)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tenant `BatchRecord::new` assigns.
    fn org() -> Uuid {
        rgaa_storage::legacy_org_id()
    }

    async fn reclaimed_store() -> (InMemoryBatchStore, u64, u64) {
        let now = Utc::now();
        let store = InMemoryBatchStore::new();
        store
            .insert(&BatchRecord::new(
                "b".into(),
                vec!["https://a.test".into()],
                CrawlConfig::default(),
                now,
            ))
            .await
            .unwrap();
        // Lease expired: two successive claims, as after two restarts.
        let mut generations = Vec::new();
        for step in 1..=2 {
            let at = now + ChronoDuration::seconds(1000 * step);
            let g = std::sync::atomic::AtomicU64::new(0);
            store
                .update(org(), "b", &|r| {
                    r.claim_after_restart(at);
                    g.store(r.runner_generation, std::sync::atomic::Ordering::Relaxed);
                })
                .await
                .unwrap();
            generations.push(g.into_inner());
        }
        (store, generations[0], generations[1])
    }

    #[tokio::test]
    async fn a_former_runner_cannot_heartbeat_checkpoint_or_settle() {
        let (store, former, current) = reclaimed_store().await;
        assert_eq!((former, current), (1, 2));
        let before = store.load(org(), "b").await.unwrap().unwrap();

        let heartbeat = update_as_runner(&store, org(), "b", former, &|r| {
            r.runner_lease_until = Some(Utc::now() + BATCH_RUNNER_LEASE);
        });
        let checkpoint = update_as_runner(&store, org(), "b", former, &|r| {
            r.record_summary(0, Err("late"));
        });
        let settlement = update_as_runner(&store, org(), "b", former, &|r| {
            r.fail_pending_as("late", BatchState::Failed);
        });
        assert!(!heartbeat.await.unwrap());
        assert!(!checkpoint.await.unwrap());
        assert!(!settlement.await.unwrap());

        let after = store.load(org(), "b").await.unwrap().unwrap();
        assert_eq!(after.state, BatchState::Running);
        assert_eq!(after.runner_lease_until, before.runner_lease_until);
        assert_eq!(after.urls[0].state, UrlState::Pending);
        assert!(after.error.is_none());
    }

    #[tokio::test]
    async fn the_current_runner_still_writes() {
        let (store, _, current) = reclaimed_store().await;
        assert!(update_as_runner(&store, org(), "b", current, &|r| {
            r.record_summary(0, Err("ok"));
        })
        .await
        .unwrap());
        assert_eq!(
            store.load(org(), "b").await.unwrap().unwrap().urls[0].state,
            UrlState::Failed
        );
    }

    #[tokio::test]
    #[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL database"]
    async fn postgres_batch_store_persists_and_cascades_account_scope() {
        let database_url =
            std::env::var("DATABASE_URL").expect("set DATABASE_URL to a disposable database");
        let storage = rgaa_storage::PostgresStorage::new(&database_url)
            .await
            .expect("connect and migrate schema");
        let repository = rgaa_storage::Repository::new(storage.pool());
        let org = repository
            .create_organization("batch-account-scope", "free")
            .await
            .expect("organization");
        let compte_id = Uuid::new_v4();
        let foreign_compte_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO comptes_clients (id, org_id, nom, statut) VALUES ($1, $2, 'client', 'client')",
        )
        .bind(compte_id)
        .bind(org.id)
        .execute(storage.pool())
        .await
        .expect("account");
        let batch_store = PostgresBatchStore::new(storage.pool().clone());
        assert!(batch_store
            .account_belongs_to_org(org.id, compte_id)
            .await
            .expect("validate owned account"));
        assert!(!batch_store
            .account_belongs_to_org(org.id, foreign_compte_id)
            .await
            .expect("validate unknown account"));

        let mut record = record_at(Utc::now());
        record.org_id = org.id;
        record.compte_id = Some(compte_id);
        batch_store
            .insert(&record)
            .await
            .expect("insert account-scoped batch");
        let stored_compte: Option<Uuid> =
            sqlx::query_scalar("SELECT compte_id FROM audit_batches WHERE batch_id = $1")
                .bind(&record.batch_id)
                .fetch_one(storage.pool())
                .await
                .expect("stored account id");
        assert_eq!(stored_compte, Some(compte_id));

        sqlx::query("DELETE FROM comptes_clients WHERE id = $1")
            .bind(compte_id)
            .execute(storage.pool())
            .await
            .expect("delete account");
        let remaining: i64 =
            sqlx::query_scalar("SELECT count(*) FROM audit_batches WHERE batch_id = $1")
                .bind(&record.batch_id)
                .fetch_one(storage.pool())
                .await
                .expect("check cascade");
        assert_eq!(remaining, 0);
        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(org.id)
            .execute(storage.pool())
            .await
            .expect("cleanup organization");
    }

    #[tokio::test]
    async fn one_private_url_among_many_refuses_the_whole_batch() {
        // IP literals: no DNS, so the test stays offline.
        let mut urls: Vec<String> = (1..=40)
            .map(|i| format!("http://93.184.216.{i}/"))
            .collect();
        assert!(all_urls_allowed(&urls).await);
        urls[37] = "http://127.0.0.1/".to_string();
        assert!(!all_urls_allowed(&urls).await);
    }

    fn record_at(now: DateTime<Utc>) -> BatchRecord {
        BatchRecord::new(
            "b1".to_string(),
            vec!["https://a.test".to_string(), "https://b.test".to_string()],
            CrawlConfig::default(),
            now,
        )
    }

    #[test]
    fn the_delivery_id_is_stable_and_always_a_valid_header_value() {
        let record = |id: &str| {
            BatchRecord::new(
                id.to_string(),
                Vec::new(),
                CrawlConfig::default(),
                Utc::now(),
            )
        };
        assert_eq!(
            record("b-1.x_y").webhook_delivery_id(),
            "batch.completed:b-1.x_y"
        );
        let odd = record("a\r\nb é:%").webhook_delivery_id();
        assert_eq!(odd, "batch.completed:a%0D%0Ab%20%C3%A9%3A%25");
        assert!(reqwest_egress::header::HeaderValue::from_str(&odd).is_ok());
        assert_ne!(
            record("a b").webhook_delivery_id(),
            record("a%20b").webhook_delivery_id()
        );
    }

    #[test]
    fn sse_events_send_each_settled_url_once_and_close_with_batch_completed() {
        let names = |events: Vec<(&'static str, serde_json::Value)>| {
            events.into_iter().map(|(name, _)| name).collect::<Vec<_>>()
        };
        let mut record = record_at(Utc::now());
        let (mut sent, mut last) = (HashSet::new(), None);
        assert_eq!(
            names(new_events(&record, &mut sent, &mut last)),
            ["progress"]
        );
        // Nothing changed: a poll must not repeat itself.
        assert!(new_events(&record, &mut sent, &mut last).is_empty());

        record.record_outcome(0, Err("boom"));
        assert_eq!(
            names(new_events(&record, &mut sent, &mut last)),
            ["url_completed", "progress"]
        );
        record.record_outcome(1, Err("boom"));
        record.state = BatchState::Completed;
        assert_eq!(
            names(new_events(&record, &mut sent, &mut last)),
            ["url_completed", "batch_completed"]
        );
    }

    #[test]
    fn the_campaign_result_hash_ignores_run_identity_and_follows_content() {
        let rerun = |id: &str, at: DateTime<Utc>, second: &str| {
            let mut record = BatchRecord::new(
                id.to_string(),
                vec!["https://a.test".to_string(), "https://b.test".to_string()],
                CrawlConfig::default(),
                at,
            );
            record.record_outcome(0, Err("boom"));
            record.record_outcome(1, Err(second));
            record.results_response().results_sha256
        };
        let now = Utc::now();
        let first = rerun("b1", now, "boom");
        assert_eq!(first.len(), 64);
        assert!(first.bytes().all(|b| b.is_ascii_hexdigit()));
        // A rerun: other batch id and date, same findings, same hash.
        assert_eq!(first, rerun("b2", now + ChronoDuration::hours(5), "boom"));
        // Another outcome, another hash.
        assert_ne!(first, rerun("b1", now, "other"));
    }

    #[test]
    fn a_batch_expires_exactly_24_hours_after_creation() {
        let now = Utc::now();
        let record = record_at(now);
        assert!(!record.is_expired(now + ChronoDuration::hours(23)));
        assert!(record.is_expired(now + ChronoDuration::hours(24)));
    }

    #[test]
    fn per_url_outcomes_do_not_settle_the_batch() {
        let mut record = record_at(Utc::now());
        record.record_outcome(0, Err("boom"));
        assert_eq!(record.state, BatchState::Running);
        record.record_outcome(1, Err("boom"));
        assert_eq!(record.state, BatchState::Running);
        assert!(record.urls.iter().all(|url| url.state == UrlState::Failed));
    }

    #[test]
    fn outcomes_are_recorded_against_item_identity_not_url_text() {
        let mut record = record_at(Utc::now());
        // Deliberately out of order: the second item lands first.
        record.record_outcome(1, Err("second failed"));
        assert_eq!(record.urls[0].state, UrlState::Pending);
        assert_eq!(record.urls[1].state, UrlState::Failed);
        assert_eq!(record.urls[1].error.as_deref(), Some("second failed"));
        record.record_outcome(0, Err("first failed"));
        assert_eq!(record.state, BatchState::Running);
    }

    #[test]
    fn duplicate_urls_are_detected_in_submission_order() {
        let urls = vec![
            "https://a.test".to_string(),
            "https://b.test".to_string(),
            "https://a.test".to_string(),
        ];
        assert_eq!(first_duplicate(&urls), Some("https://a.test"));
        assert_eq!(first_duplicate(&urls[..2]), None);
    }

    #[test]
    fn a_runner_failure_before_fan_out_fails_the_pending_urls() {
        let mut record = record_at(Utc::now());
        record.fail_pending_as("no browser", BatchState::Completed);
        assert_eq!(record.state, BatchState::Completed);
        assert!(record.urls.iter().all(|u| u.state == UrlState::Failed));
    }

    #[test]
    fn restart_claim_preserves_checkpoints_and_only_pending_slots_resume() {
        let now = Utc::now();
        let mut record = record_at(now);
        record.runner_lease_until = Some(now - ChronoDuration::seconds(1));
        let summary = Summary {
            cost: None,
            audit_id: "audit-1".into(),
            taux_global: 95.0,
            etat_conformite: "conforme".into(),
            digest: UrlDigest::default(),
        };
        record.record_summary(0, Ok(&summary));
        assert!(record.claim_after_restart(now));
        assert_eq!(record.state, BatchState::Running);
        assert_eq!(record.urls[0].audit_id.as_deref(), Some("audit-1"));
        assert_eq!(record.urls[1].state, UrlState::Pending);
        assert!(!record.claim_after_restart(now));
    }

    #[test]
    fn restart_reconciliation_preserves_a_batch_with_a_live_runner_lease() {
        let now = Utc::now();
        let mut record = record_at(now);
        record.runner_lease_until = Some(now + ChronoDuration::seconds(30));
        assert!(!record.claim_after_restart(now));
        assert_eq!(record.state, BatchState::Running);
    }

    #[test]
    fn records_written_before_item_ids_and_error_exist_still_deserialize() {
        let legacy = serde_json::json!({
            "batch_id": "old",
            "state": "completed",
            "created_at": "2026-01-01T00:00:00Z",
            "expires_at": "2026-01-02T00:00:00Z",
            "config": CrawlConfig::default(),
            "urls": [{
                "url": "https://a.test",
                "state": "completed",
                "audit_id": "a",
                "taux_global": 80.0,
                "etat_conformite": "partielle",
                "error": null
            }]
        });
        let record: BatchRecord = serde_json::from_value(legacy).expect("legacy record");
        assert_eq!(record.urls[0].item_id, 0);
        assert!(record.error.is_none());
    }
}
