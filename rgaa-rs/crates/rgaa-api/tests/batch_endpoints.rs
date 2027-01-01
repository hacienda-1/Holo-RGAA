//! Batch REST endpoints (#167): create, poll per-URL status, read the
//! aggregated result, and stop serving a batch once it has expired.
//!
//! Real HTTP against a real `axum::serve` router on an ephemeral port — the
//! routes go through the same extractors, status codes and JSON bodies a
//! client sees. The audits themselves come from a scripted runner: what is
//! under test is the batch state machine and its HTTP surface, not the
//! browser pipeline.

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use reqwest_egress as reqwest;
use rgaa_api::batch::{
    batch_router, BatchRecord, BatchRunner, BatchService, BatchState, BatchStore, BatchStoreError,
    Clock, InMemoryBatchStore, MAX_BATCH_URLS,
};
use rgaa_core::{AuditResult, CrawlConfig};
use rgaa_license::LicenseGate;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn audit(url: &str, taux: f64) -> AuditResult {
    AuditResult {
        echantillon_propose: Vec::new(),
        cost: Some(rgaa_core::types::UrlCost {
            session_ms: 123,
            model_calls: 2,
        }),
        audit_run: None,
        audit_id: format!("audit-for-{url}"),
        navigateur_audit: None,
        url: url.to_string(),
        pages: vec![],
        site_criteria: Vec::new(),
        total_criteria: 106,
        passed: 50,
        failed: 10,
        na: 46,
        overall_compliance: taux,
        taux_global: taux,
        coverage_percent: 56.6,
        automatic_verdict_coverage_percent: 0.0,
        test_evidence_coverage_percent: 0.0,
        verified_compliance_percent: 0.0,
        etat_conformite: "partielle".to_string(),
        duration_ms: 1,
        audit_complete: false,
        audit_type: rgaa_core::AuditType::Complet,
        domain_observations: Vec::new(),
        preuves_plugins: Vec::new(),
    }
}

/// Replays a fixed outcome per URL. When `gate` is present, one outcome is
/// released per message the test sends — which is how a half-finished batch
/// is observed deterministically, without sleeping and hoping.
struct ScriptedRunner {
    outcomes: HashMap<String, Result<AuditResult, String>>,
    gate: Option<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<()>>>,
    run_error: Option<String>,
}

#[async_trait::async_trait]
impl BatchRunner for ScriptedRunner {
    async fn run(
        &self,
        _org_id: uuid::Uuid,
        _compte_id: Option<uuid::Uuid>,
        urls: Vec<String>,
        _config: CrawlConfig,
        on_url: rgaa_orchestrator::BatchObserver,
    ) -> Result<(), String> {
        if let Some(error) = &self.run_error {
            return Err(error.clone());
        }
        for url in urls {
            if let Some(gate) = &self.gate {
                gate.lock().await.recv().await;
            }
            match self.outcomes.get(&url) {
                Some(Ok(result)) => on_url(&url, Ok(result)),
                Some(Err(e)) => on_url(&url, Err(e.as_str())),
                None => on_url(&url, Err("no scripted outcome")),
            }
        }
        Ok(())
    }
}

/// Test clock: readable by the service, movable by the test.
#[derive(Clone)]
struct TestClock(Arc<std::sync::Mutex<DateTime<Utc>>>);

impl TestClock {
    fn new() -> Self {
        Self(Arc::new(std::sync::Mutex::new(Utc::now())))
    }

    fn advance(&self, by: ChronoDuration) {
        let mut now = self.0.lock().unwrap();
        *now += by;
    }

    fn as_clock(&self) -> Clock {
        let inner = Arc::clone(&self.0);
        Arc::new(move || *inner.lock().unwrap())
    }
}

async fn spawn(runner: ScriptedRunner, clock: Clock) -> SocketAddr {
    // Licensing is not under test here (see `license_wiring.rs`): admit all.
    let service = BatchService::new(
        Arc::new(InMemoryBatchStore::new()),
        Arc::new(runner),
        clock,
        Arc::new(LicenseGate::unrestricted()),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, batch_router(service)).await;
    });
    addr
}

async fn create(addr: SocketAddr, urls: &[&str]) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("http://{addr}/v1/batches"))
        .json(&json!({ "urls": urls }))
        .send()
        .await
        .expect("create batch")
}

async fn create_for_account(
    addr: SocketAddr,
    compte_id: uuid::Uuid,
    urls: &[&str],
) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("http://{addr}/v1/batches"))
        .json(&json!({ "urls": urls, "compte_id": compte_id }))
        .send()
        .await
        .expect("create account batch")
}

#[tokio::test]
async fn stale_account_batch_resumes_only_pending_items_and_keeps_checkpoint() {
    let now = Utc::now();
    let compte_id = uuid::Uuid::new_v4();
    let org_id = uuid::Uuid::new_v4();
    let store = Arc::new(InMemoryBatchStore::new());
    let mut record = BatchRecord::new(
        "resumable".into(),
        vec!["https://done.test".into(), "https://pending.test".into()],
        CrawlConfig::default(),
        now,
    );
    record.compte_id = Some(compte_id);
    record.org_id = org_id;
    record.runner_lease_until = Some(now - ChronoDuration::seconds(1));
    let completed = audit("https://done.test", 91.0);
    record.record_outcome(0, Ok(&completed));
    store.insert(&record).await.unwrap();

    let clock: Clock = Arc::new(move || now);
    let runner = ScriptedRunner {
        outcomes: HashMap::from([(
            "https://pending.test".into(),
            Ok(audit("https://pending.test", 80.0)),
        )]),
        gate: None,
        run_error: None,
    };
    let service = BatchService::new(
        store.clone(),
        Arc::new(runner),
        clock,
        Arc::new(LicenseGate::unrestricted()),
    );

    assert_eq!(service.reconcile_stale().await.unwrap(), 1);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let resumed = loop {
        let record = store
            .load(uuid::Uuid::nil(), "resumable")
            .await
            .unwrap()
            .unwrap();
        if record.state == BatchState::Completed {
            break record;
        }
        assert!(std::time::Instant::now() < deadline, "batch did not resume");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(resumed.org_id, org_id);
    assert_eq!(resumed.compte_id, Some(compte_id));
    assert_eq!(
        resumed.urls[0].audit_id.as_deref(),
        Some("audit-for-https://done.test")
    );
    assert_eq!(
        resumed.urls[1].audit_id.as_deref(),
        Some("audit-for-https://pending.test")
    );
}

async fn status(addr: SocketAddr, id: &str) -> reqwest::Response {
    reqwest::get(format!("http://{addr}/v1/batches/{id}"))
        .await
        .expect("get status")
}

async fn results(addr: SocketAddr, id: &str) -> reqwest::Response {
    reqwest::get(format!("http://{addr}/v1/batches/{id}/results"))
        .await
        .expect("get results")
}

/// Polls status until `predicate` holds. The batch runs on a detached task,
/// so a bare read right after a tick is inherently racy; a bounded poll
/// keeps the assertion about the endpoint's eventual answer, and still
/// fails loudly if the state never arrives.
async fn poll_until(
    addr: SocketAddr,
    id: &str,
    compte_id: Option<uuid::Uuid>,
    predicate: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut request = reqwest::Client::new().get(format!("http://{addr}/v1/batches/{id}"));
        if let Some(compte_id) = compte_id {
            request = request.query(&[("compte_id", compte_id)]);
        }
        let body: Value = request
            .send()
            .await
            .expect("get status")
            .json()
            .await
            .expect("status json");
        if predicate(&body) {
            return body;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "batch never reached the expected state; last status: {body}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Fails the first N updates, then behaves like the inner store. Models a
/// transient database write failure in the detached writer: persistence
/// must be reported as a batch failure, not silently logged away.
struct FailFirstUpdatesStore {
    inner: InMemoryBatchStore,
    remaining: AtomicUsize,
}

impl FailFirstUpdatesStore {
    fn new(failures: usize) -> Self {
        Self {
            inner: InMemoryBatchStore::new(),
            remaining: AtomicUsize::new(failures),
        }
    }
}

#[async_trait::async_trait]
impl BatchStore for FailFirstUpdatesStore {
    async fn insert(&self, record: &BatchRecord) -> Result<(), BatchStoreError> {
        self.inner.insert(record).await
    }

    async fn load(
        &self,
        org_id: uuid::Uuid,
        batch_id: &str,
    ) -> Result<Option<BatchRecord>, BatchStoreError> {
        self.inner.load(org_id, batch_id).await
    }

    async fn update(
        &self,
        org_id: uuid::Uuid,
        batch_id: &str,
        mutate: &(dyn for<'r> Fn(&'r mut BatchRecord) + Send + Sync),
    ) -> Result<(), BatchStoreError> {
        if self.remaining.load(Ordering::SeqCst) > 0 {
            self.remaining.fetch_sub(1, Ordering::SeqCst);
            return Err(BatchStoreError("database write failed".to_string()));
        }
        self.inner.update(org_id, batch_id, mutate).await
    }

    async fn list_active(&self) -> Result<Vec<BatchRecord>, BatchStoreError> {
        self.inner.list_active().await
    }

    async fn purge_expired(&self, now: chrono::DateTime<Utc>) -> Result<u64, BatchStoreError> {
        self.inner.purge_expired(now).await
    }
}

/// Counts simultaneous fan-outs and waits for an explicit release, so the
/// global batch gate can be observed without sleeping on real audits.
struct GatedRunner {
    active: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
    started: tokio::sync::mpsc::Sender<()>,
    receiver: tokio::sync::Mutex<tokio::sync::mpsc::Receiver<()>>,
}

#[async_trait::async_trait]
impl BatchRunner for GatedRunner {
    async fn run(
        &self,
        _org_id: uuid::Uuid,
        _compte_id: Option<uuid::Uuid>,
        _urls: Vec<String>,
        _config: CrawlConfig,
        _on_url: rgaa_orchestrator::BatchObserver,
    ) -> Result<(), String> {
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        self.started
            .send(())
            .await
            .map_err(|_| "test stopped receiving runner starts".to_string())?;
        self.receiver.lock().await.recv().await;
        self.active.fetch_sub(1, Ordering::SeqCst);
        Ok(())
    }
}

/// Answers each URL with the audit scripted for the calling account, so a test can
/// tell which account's result a batch persisted.
struct PerAccountRunner(HashMap<uuid::Uuid, AuditResult>);

#[async_trait::async_trait]
impl BatchRunner for PerAccountRunner {
    async fn run(
        &self,
        _org_id: uuid::Uuid,
        compte_id: Option<uuid::Uuid>,
        urls: Vec<String>,
        _config: CrawlConfig,
        on_url: rgaa_orchestrator::BatchObserver,
    ) -> Result<(), String> {
        for url in urls {
            match compte_id.and_then(|id| self.0.get(&id)) {
                Some(result) => on_url(&url, Ok(result)),
                None => on_url(&url, Err("no scripted outcome for account")),
            }
        }
        Ok(())
    }
}

fn scripted(outcomes: Vec<(&str, Result<AuditResult, String>)>) -> ScriptedRunner {
    ScriptedRunner {
        outcomes: outcomes
            .into_iter()
            .map(|(u, o)| (u.to_string(), o))
            .collect(),
        gate: None,
        run_error: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn posting_urls_returns_an_accepted_batch_id() {
    let clock = TestClock::new();
    let addr = spawn(
        scripted(vec![("https://a.test", Ok(audit("https://a.test", 80.0)))]),
        clock.as_clock(),
    )
    .await;

    let response = create(addr, &["https://a.test"]).await;
    assert_eq!(response.status(), 202);

    let body: Value = response.json().await.expect("create json");
    assert!(!body["batch_id"].as_str().expect("batch_id").is_empty());
    assert_eq!(body["url_count"], 1);
    assert_eq!(body["state"], "running");
    assert!(body["expires_at"].is_string());
}

#[tokio::test(flavor = "multi_thread")]
async fn status_reports_per_url_progress_as_each_url_finishes() {
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    let clock = TestClock::new();
    let runner = ScriptedRunner {
        outcomes: [
            (
                "https://a.test".to_string(),
                Ok(audit("https://a.test", 90.0)),
            ),
            (
                "https://b.test".to_string(),
                Ok(audit("https://b.test", 70.0)),
            ),
        ]
        .into_iter()
        .collect(),
        gate: Some(tokio::sync::Mutex::new(rx)),
        run_error: None,
    };
    let addr = spawn(runner, clock.as_clock()).await;

    let body: Value = create(addr, &["https://a.test", "https://b.test"])
        .await
        .json()
        .await
        .expect("create json");
    let id = body["batch_id"].as_str().expect("batch_id").to_string();
    assert_eq!(body["execution_mode"], "fan_out");

    // Nothing released yet: both URLs must still be pending, and the batch
    // must not claim to be finished.
    let initial: Value = status(addr, &id).await.json().await.expect("status json");
    assert_eq!(initial["state"], "running");
    assert_eq!(initial["pending"], 2);
    assert_eq!(initial["total"], 2);

    tx.send(()).await.expect("release first url");
    let half = poll_until(addr, &id, None, |b| b["completed"] == 1).await;
    assert_eq!(half["state"], "running");
    assert_eq!(half["pending"], 1);
    let first = &half["urls"][0];
    assert_eq!(first["url"], "https://a.test");
    assert_eq!(first["state"], "completed");
    assert_eq!(first["audit_id"], "audit-for-https://a.test");
    assert_eq!(first["taux_global"], 90.0);

    tx.send(()).await.expect("release second url");
    let done = poll_until(addr, &id, None, |b| b["state"] == "completed").await;
    assert_eq!(done["completed"], 2);
    assert_eq!(done["pending"], 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn final_results_are_refused_while_the_batch_is_still_running() {
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    let clock = TestClock::new();
    let runner = ScriptedRunner {
        outcomes: [(
            "https://a.test".to_string(),
            Ok(audit("https://a.test", 42.0)),
        )]
        .into_iter()
        .collect(),
        gate: Some(tokio::sync::Mutex::new(rx)),
        run_error: None,
    };
    let addr = spawn(runner, clock.as_clock()).await;

    let body: Value = create(addr, &["https://a.test"])
        .await
        .json()
        .await
        .expect("create json");
    let id = body["batch_id"].as_str().expect("batch_id").to_string();

    // A partial average read as final is the failure mode this guards.
    assert_eq!(results(addr, &id).await.status(), 409);

    tx.send(()).await.expect("release url");
    poll_until(addr, &id, None, |b| b["state"] == "completed").await;
    assert_eq!(results(addr, &id).await.status(), 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn final_results_aggregate_only_the_urls_that_produced_an_audit() {
    let clock = TestClock::new();
    let addr = spawn(
        scripted(vec![
            ("https://a.test", Ok(audit("https://a.test", 80.0))),
            ("https://b.test", Ok(audit("https://b.test", 60.0))),
            ("https://c.test", Err("navigation timed out".to_string())),
        ]),
        clock.as_clock(),
    )
    .await;

    let body: Value = create(
        addr,
        &["https://a.test", "https://b.test", "https://c.test"],
    )
    .await
    .json()
    .await
    .expect("create json");
    let id = body["batch_id"].as_str().expect("batch_id").to_string();
    poll_until(addr, &id, None, |b| b["state"] == "completed").await;
    let settled: Value = status(addr, &id).await.json().await.expect("status json");
    assert_eq!(settled["execution_mode"], "fan_out");
    assert_eq!(settled["error"], Value::Null);

    let aggregated: Value = results(addr, &id).await.json().await.expect("results json");
    assert_eq!(aggregated["execution_mode"], "fan_out");
    let html = report(addr, &id).await.text().await.unwrap();
    assert!(html.contains("Campagne incomplète"));
    assert!(html.contains("Campagne incomplète — rapport partiel"));
    assert!(html.contains("ne vaut pas déclaration de conformité"));
    assert!(html.contains("https://c.test"));
    assert_eq!(aggregated["audited"], 2);
    assert_eq!(aggregated["taux_global_moyen_denominator"], 2);
    assert_eq!(aggregated["failed"], 1);
    assert_eq!(aggregated["completion_status"], "incomplete");
    assert_eq!(aggregated["coverage_percent"], 200.0 / 3.0);
    assert_eq!(aggregated["pending"], 0);
    assert_eq!(aggregated["untested_urls"], serde_json::json!([]));
    // The failed URL must not be averaged in as a zero.
    assert_eq!(aggregated["taux_global_moyen"], 70.0);
    let failed = aggregated["urls"]
        .as_array()
        .expect("urls")
        .iter()
        .find(|u| u["url"] == "https://c.test")
        .expect("failed url present");
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["error"], "navigation timed out");
}

/// An audit carrying one page-level finding, one transverse finding, one
/// site-level criterion and one SEO observation with an opaque provenance.
fn audit_with_evidence(url: &str, taux: f64) -> AuditResult {
    let criterion = |id: &str, source: &str, rule: Option<&str>| -> rgaa_core::CriterionResult {
        serde_json::from_value(json!({
            "criterion_id": id, "title": "t", "classification": "Deterministe",
            "status": "fail", "confidence": null, "justification": null, "source": source,
            "violations": rule.map(|r| json!([{
                "rule_id": r, "impact": "serious", "description": "d", "nodes_affected": 2
            }])).unwrap_or(json!([])),
        }))
        .expect("criterion")
    };
    let page = |page_url: &str, c: rgaa_core::CriterionResult| rgaa_core::PageResult {
        url: page_url.to_string(),
        title: None,
        criteria: vec![c],
        compliance_rate: 0.0,
        crawl_depth: 0,
    };
    let mut result = audit(url, taux);
    result.pages = vec![
        page(url, criterion("1.1", "axe-core", Some("image-alt"))),
        page(
            rgaa_core::TRANSVERSE_PAGE_URL,
            criterion("12.6", "axe-core", Some("region")),
        ),
    ];
    result.site_criteria = vec![criterion("12.1", "site", None)];
    result.domain_observations = vec![serde_json::from_value(json!({
        "domain": "seo", "subject_url": url, "source": "collecteur", "state": "issue",
        "detail": {"provenance": {"collector": "c1"}}, "observed_at": "2026-12-23",
        "complete": true, "evidence_sha256": null,
    }))
    .expect("observation")];
    result
}

#[tokio::test(flavor = "multi_thread")]
async fn campaign_results_group_findings_once_per_site_and_keep_seo_out_of_the_score() {
    let addr = spawn(
        scripted(vec![
            (
                "https://a.test/x",
                Ok(audit_with_evidence("https://a.test/x", 80.0)),
            ),
            (
                "https://a.test/y",
                Ok(audit_with_evidence("https://a.test/y", 60.0)),
            ),
        ]),
        TestClock::new().as_clock(),
    )
    .await;
    let body: Value = create(addr, &["https://a.test/x", "https://a.test/y"])
        .await
        .json()
        .await
        .expect("create json");
    let id = body["batch_id"].as_str().expect("batch_id").to_string();
    poll_until(addr, &id, None, |b| b["state"] == "completed").await;
    let r: Value = results(addr, &id).await.json().await.expect("results json");

    let groups = r["grouped_findings"].as_array().expect("grouped_findings");
    assert_eq!(
        groups.len(),
        2,
        "page finding + one transverse finding for the site"
    );
    let page_group = groups.iter().find(|g| g["rule_id"] == "image-alt").unwrap();
    assert_eq!(page_group["occurrences"], 4);
    assert_eq!(
        page_group["urls"],
        json!(["https://a.test/x", "https://a.test/y"])
    );
    let transverse = groups.iter().find(|g| g["rule_id"] == "region").unwrap();
    assert_eq!(transverse["site"], "a.test");
    assert_eq!(
        transverse["occurrences"], 2,
        "same block seen twice counts once"
    );

    let site = r["transverse_criteria"]
        .as_array()
        .expect("transverse_criteria");
    assert_eq!(site.len(), 1, "a site criterion is decided once per site");
    assert_eq!(site[0]["source_urls"].as_array().unwrap().len(), 2);

    let observations = r["domain_observations"]
        .as_array()
        .expect("domain_observations");
    assert_eq!(observations.len(), 2);
    assert_eq!(observations[0]["asset"], "https://a.test/x");
    assert_eq!(observations[0]["provenance"], json!({"collector": "c1"}));
    assert!(observations[0].get("compte_id").is_some());
    assert_eq!(
        r["taux_global_moyen"], 70.0,
        "SEO observations never move the RGAA score"
    );
    assert_eq!(r["score_executif"]["status"], "partial");
    assert_eq!(r["score_executif"]["score"], Value::Null);
    // RGAA 40 % + SEO/AEO 15 % (une observation `issue` par URL) : sous le seuil de 60 %.
    assert_eq!(r["score_executif"]["evaluated_weight_percent"], 55.0);
    assert_eq!(r["score_executif"]["domain_scores"]["rgaa"], 70.0);
    assert_eq!(r["score_executif"]["domain_scores"]["seo_aeo"], 0.0);
    assert_eq!(
        r["score_executif"]["domain_scores"]["securite"],
        Value::Null
    );
    assert_eq!(r["score_executif"]["domain_weights_percent"]["rgaa"], 40.0);
    assert_eq!(
        r["score_executif"]["notice"],
        "indicateur interne, pas une déclaration de conformité ; score domaine = 100 × observed / (observed + issue), needs_review, unknown et non applicable exclus"
    );
    assert_eq!(r["campaign_id"], id);
    assert_eq!(r["contract_version"], 2);
    assert_eq!(r["results_sha256"].as_str().map(str::len), Some(64));
}

#[tokio::test(flavor = "multi_thread")]
async fn excluded_pages_leave_the_perimeter_and_the_declared_sampling_is_echoed() {
    let post = |addr: SocketAddr, body: Value| async move {
        reqwest::Client::new()
            .post(format!("http://{addr}/v1/batches"))
            .json(&body)
            .send()
            .await
            .expect("create batch")
    };
    let addr = spawn(
        scripted(vec![
            ("https://a.test", Ok(audit("https://a.test", 80.0))),
            ("https://b.test", Err("navigation timed out".to_string())),
        ]),
        TestClock::new().as_clock(),
    )
    .await;
    let body = json!({
        "urls": ["https://a.test", "https://b.test"],
        "sampling": {"method": "pages représentatives", "population_size": 40},
        "excluded_pages": [{"url": "https://a.test/admin", "reason": "espace privé"}],
    });
    let created: Value = post(addr, body).await.json().await.expect("create json");
    let id = created["batch_id"].as_str().expect("batch_id").to_string();
    poll_until(addr, &id, None, |b| b["state"] == "completed").await;

    let r: Value = results(addr, &id).await.json().await.expect("results json");
    assert_eq!(r["excluded"], 1);
    assert_eq!(
        r["excluded_pages"],
        json!([{"url": "https://a.test/admin", "reason": "espace privé"}])
    );
    assert_eq!(
        r["coverage_percent"], 50.0,
        "excluded pages are not in the denominator"
    );
    assert_eq!(r["completion_status"], "incomplete");
    assert_eq!(r["declaration_allowed"], false);
    assert_eq!(r["sampling"]["method"], "pages représentatives");
    assert_eq!(r["sampling"]["population_size"], 40);
    let st: Value = status(addr, &id).await.json().await.expect("status json");
    assert_eq!(st["excluded"], 1);

    // Same campaign shape with every in-scope URL audited: complete, declarable.
    let addr = spawn(
        scripted(vec![("https://a.test", Ok(audit("https://a.test", 80.0)))]),
        TestClock::new().as_clock(),
    )
    .await;
    let created: Value = post(
        addr,
        json!({
            "urls": ["https://a.test"],
            "excluded_pages": [{"url": "https://a.test/admin", "reason": "espace privé"}],
        }),
    )
    .await
    .json()
    .await
    .expect("create json");
    let id = created["batch_id"].as_str().expect("batch_id").to_string();
    poll_until(addr, &id, None, |b| b["state"] == "completed").await;
    let r: Value = results(addr, &id).await.json().await.expect("results json");
    assert_eq!(r["completion_status"], "complete");
    assert_eq!(r["declaration_allowed"], true);
    assert_eq!(r["coverage_percent"], 100.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_campaign_declaration_must_be_well_formed() {
    let addr = spawn(scripted(vec![]), TestClock::new().as_clock()).await;
    for body in [
        json!({"urls": ["https://a.test"], "excluded_pages": [{"url": "https://b.test", "reason": " "}]}),
        json!({"urls": ["https://a.test"], "excluded_pages": [{"url": "https://a.test", "reason": "x"}]}),
        json!({"urls": ["https://a.test"], "sampling": {"method": ""}}),
    ] {
        let response = reqwest::Client::new()
            .post(format!("http://{addr}/v1/batches"))
            .json(&body)
            .send()
            .await
            .expect("create batch");
        assert_eq!(response.status(), 400, "{body}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn final_results_report_complete_only_when_every_url_succeeded() {
    let addr = spawn(
        scripted(vec![
            ("https://a.test", Ok(audit("https://a.test", 80.0))),
            ("https://b.test", Ok(audit("https://b.test", 60.0))),
        ]),
        TestClock::new().as_clock(),
    )
    .await;
    let body: Value = create(addr, &["https://a.test", "https://b.test"])
        .await
        .json()
        .await
        .expect("create json");
    let id = body["batch_id"].as_str().expect("batch_id").to_string();
    poll_until(addr, &id, None, |b| b["state"] == "completed").await;
    let aggregated: Value = results(addr, &id).await.json().await.expect("results json");
    assert_eq!(aggregated["completion_status"], "complete");
    assert_eq!(aggregated["coverage_percent"], 100.0);
    assert_eq!(aggregated["pending"], 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_stops_being_readable_24_hours_after_creation() {
    let clock = TestClock::new();
    let addr = spawn(
        scripted(vec![("https://a.test", Ok(audit("https://a.test", 80.0)))]),
        clock.as_clock(),
    )
    .await;

    let body: Value = create(addr, &["https://a.test"])
        .await
        .json()
        .await
        .expect("create json");
    let id = body["batch_id"].as_str().expect("batch_id").to_string();
    poll_until(addr, &id, None, |b| b["state"] == "completed").await;

    clock.advance(ChronoDuration::hours(23));
    assert_eq!(status(addr, &id).await.status(), 200);
    assert_eq!(results(addr, &id).await.status(), 200);

    clock.advance(ChronoDuration::hours(1));
    assert_eq!(status(addr, &id).await.status(), 410);
    assert_eq!(results(addr, &id).await.status(), 410);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_fails_before_fan_out_settles_the_batch_instead_of_hanging() {
    let clock = TestClock::new();
    let runner = ScriptedRunner {
        outcomes: HashMap::new(),
        gate: None,
        run_error: Some("obscura server failed to start".to_string()),
    };
    let addr = spawn(runner, clock.as_clock()).await;

    let body: Value = create(addr, &["https://a.test"])
        .await
        .json()
        .await
        .expect("create json");
    let id = body["batch_id"].as_str().expect("batch_id").to_string();

    let done = poll_until(addr, &id, None, |b| b["state"] == "failed").await;
    assert_eq!(done["failed"], 1);
    assert_eq!(done["urls"][0]["error"], "obscura server failed to start");

    assert_eq!(results(addr, &id).await.status(), 409);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_batch_id_is_a_not_found_rather_than_an_error() {
    let clock = TestClock::new();
    let addr = spawn(scripted(vec![]), clock.as_clock()).await;
    assert_eq!(status(addr, "no-such-batch").await.status(), 404);
    assert_eq!(results(addr, "no-such-batch").await.status(), 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_with_no_urls_or_too_many_urls_is_rejected() {
    let clock = TestClock::new();
    let addr = spawn(scripted(vec![]), clock.as_clock()).await;

    assert_eq!(create(addr, &[]).await.status(), 400);

    let too_many: Vec<String> = (0..=MAX_BATCH_URLS)
        .map(|i| format!("https://{i}.test"))
        .collect();
    let response = reqwest::Client::new()
        .post(format!("http://{addr}/v1/batches"))
        .json(&json!({ "urls": too_many }))
        .send()
        .await
        .expect("create batch");
    assert_eq!(response.status(), 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn duplicate_urls_are_rejected_before_a_batch_is_created() {
    let clock = TestClock::new();
    let addr = spawn(scripted(vec![]), clock.as_clock()).await;

    let response = create(addr, &["https://a.test", "https://a.test"]).await;
    assert_eq!(response.status(), 400);
    let body: Value = response.json().await.expect("error json");
    assert!(body["error"].as_str().unwrap().contains("duplicate url"));

    // A successful create still works, so the rejection is specific.
    assert_eq!(
        create(addr, &["https://a.test", "https://b.test"])
            .await
            .status(),
        202
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_progress_write_settles_the_batch_as_failed() {
    let clock = TestClock::new();
    let store = Arc::new(FailFirstUpdatesStore::new(1));
    let service = BatchService::new(
        store,
        Arc::new(scripted(vec![(
            "https://a.test",
            Ok(audit("https://a.test", 80.0)),
        )])),
        clock.as_clock(),
        Arc::new(LicenseGate::unrestricted()),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, batch_router(service)).await;
    });

    let body: Value = create(addr, &["https://a.test"])
        .await
        .json()
        .await
        .expect("create json");
    let id = body["batch_id"].as_str().expect("batch_id").to_string();
    let done = poll_until(addr, &id, None, |b| b["state"] == "failed").await;
    assert!(done["error"].as_str().unwrap().contains("persist"));
    // A failed batch must never serve an aggregated result.
    assert_eq!(results(addr, &id).await.status(), 409);
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciliation_resumes_batches_left_running_by_a_restart() {
    let clock = TestClock::new();
    let store = Arc::new(InMemoryBatchStore::new());
    let stale = BatchRecord::new(
        "stale".to_string(),
        vec!["https://a.test".to_string()],
        CrawlConfig::default(),
        Utc::now(),
    );
    store.insert(&stale).await.expect("insert stale");
    let mut settled = BatchRecord::new(
        "already-done".to_string(),
        vec!["https://b.test".to_string()],
        CrawlConfig::default(),
        Utc::now(),
    );
    settled.state = BatchState::Completed;
    store.insert(&settled).await.expect("insert settled");
    let service = BatchService::new(
        store.clone(),
        Arc::new(scripted(vec![(
            "https://a.test",
            Ok(audit("https://a.test", 80.0)),
        )])),
        clock.as_clock(),
        Arc::new(LicenseGate::unrestricted()),
    );

    assert_eq!(service.reconcile_stale().await.expect("reconcile"), 1);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let stale = loop {
        let stale = store
            .load(uuid::Uuid::nil(), "stale")
            .await
            .expect("load")
            .expect("present");
        if stale.state == BatchState::Completed {
            break stale;
        }
        assert!(std::time::Instant::now() < deadline, "batch did not resume");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(stale.state, BatchState::Completed);
    assert!(stale.error.is_none());
    assert_eq!(stale.urls[0].state, rgaa_api::batch::UrlState::Completed);
    let settled = store
        .load(uuid::Uuid::nil(), "already-done")
        .await
        .expect("load")
        .expect("present");
    assert_eq!(settled.state, BatchState::Completed); // a settled batch is left alone
    assert_eq!(service.reconcile_stale().await.expect("reconcile again"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_global_gate_keeps_two_batches_from_fanning_out_together() {
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    let (started_tx, mut started_rx) = tokio::sync::mpsc::channel(2);
    let service = BatchService::new(
        Arc::new(InMemoryBatchStore::new()),
        Arc::new(GatedRunner {
            active: Arc::clone(&active),
            peak: Arc::clone(&peak),
            started: started_tx,
            receiver: tokio::sync::Mutex::new(rx),
        }),
        TestClock::new().as_clock(),
        Arc::new(LicenseGate::unrestricted()),
    )
    // The production default is one slot; make the bound explicit here.
    .with_concurrent_batches(1);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, batch_router(service)).await;
    });

    assert_eq!(create(addr, &["https://a.test"]).await.status(), 202);
    assert_eq!(create(addr, &["https://b.test"]).await.status(), 202);
    tokio::time::timeout(Duration::from_secs(1), started_rx.recv())
        .await
        .expect("first runner should start")
        .expect("first runner start signal");
    assert!(
        tokio::time::timeout(Duration::from_millis(50), started_rx.recv())
            .await
            .is_err(),
        "second runner must wait for the first slot"
    );
    assert_eq!(peak.load(Ordering::SeqCst), 1);
    assert_eq!(active.load(Ordering::SeqCst), 1);
    tx.send(()).await.expect("release first");
    tokio::time::timeout(Duration::from_secs(1), started_rx.recv())
        .await
        .expect("second runner should start after release")
        .expect("second runner start signal");
    assert_eq!(peak.load(Ordering::SeqCst), 1);
    assert_eq!(active.load(Ordering::SeqCst), 1);
    tx.send(()).await.expect("release second");
}

/// Accepts exactly one account id; everything else is "not in your org".
struct OneAccountStore {
    inner: InMemoryBatchStore,
    owned: uuid::Uuid,
}

#[async_trait::async_trait]
impl BatchStore for OneAccountStore {
    async fn account_belongs_to_org(
        &self,
        _org_id: uuid::Uuid,
        compte_id: uuid::Uuid,
    ) -> Result<bool, BatchStoreError> {
        Ok(compte_id == self.owned)
    }

    async fn insert(&self, record: &BatchRecord) -> Result<(), BatchStoreError> {
        self.inner.insert(record).await
    }

    async fn load(
        &self,
        org_id: uuid::Uuid,
        batch_id: &str,
    ) -> Result<Option<BatchRecord>, BatchStoreError> {
        self.inner.load(org_id, batch_id).await
    }

    async fn update(
        &self,
        org_id: uuid::Uuid,
        batch_id: &str,
        mutate: &(dyn for<'r> Fn(&'r mut BatchRecord) + Send + Sync),
    ) -> Result<(), BatchStoreError> {
        self.inner.update(org_id, batch_id, mutate).await
    }

    async fn list_active(&self) -> Result<Vec<BatchRecord>, BatchStoreError> {
        self.inner.list_active().await
    }

    async fn purge_expired(&self, now: chrono::DateTime<Utc>) -> Result<u64, BatchStoreError> {
        self.inner.purge_expired(now).await
    }
}

/// Reports the account id each run was given.
struct AccountEchoRunner(tokio::sync::mpsc::UnboundedSender<Option<uuid::Uuid>>);

#[async_trait::async_trait]
impl BatchRunner for AccountEchoRunner {
    async fn run(
        &self,
        _org_id: uuid::Uuid,
        compte_id: Option<uuid::Uuid>,
        _urls: Vec<String>,
        _config: CrawlConfig,
        _on_url: rgaa_orchestrator::BatchObserver,
    ) -> Result<(), String> {
        let _ = self.0.send(compte_id);
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn batch_refuses_an_account_outside_the_org_and_forwards_an_owned_one() {
    let owned = uuid::Uuid::new_v4();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let service = BatchService::new(
        Arc::new(OneAccountStore {
            inner: InMemoryBatchStore::new(),
            owned,
        }),
        Arc::new(AccountEchoRunner(tx)),
        TestClock::new().as_clock(),
        Arc::new(LicenseGate::unrestricted()),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, batch_router(service)).await;
    });
    let post = |compte_id: uuid::Uuid| {
        reqwest::Client::new()
            .post(format!("http://{addr}/v1/batches"))
            .json(&json!({ "urls": ["https://a.test"], "compte_id": compte_id }))
            .send()
    };

    let foreign = post(uuid::Uuid::new_v4()).await.expect("foreign");
    assert_eq!(foreign.status(), 404);
    assert!(rx.try_recv().is_err(), "no run for a refused account");

    let accepted = post(owned).await.expect("owned");
    assert_eq!(accepted.status(), 202);
    assert_eq!(rx.recv().await, Some(Some(owned)));
}

#[tokio::test(flavor = "multi_thread")]
async fn scheduled_batches_keep_two_account_scopes_and_results_across_restart() {
    let store = Arc::new(InMemoryBatchStore::new());
    let account_a = uuid::Uuid::new_v4();
    let account_b = uuid::Uuid::new_v4();
    let url = "https://shared-client-domain.test";
    let mut first = audit(url, 0.42);
    first.audit_id = "audit-account-a".into();
    let mut second = audit(url, 0.84);
    second.audit_id = "audit-account-b".into();
    let runner = PerAccountRunner(HashMap::from([(account_a, first), (account_b, second)]));
    let clock = TestClock::new();
    let service = BatchService::new(
        store.clone(),
        Arc::new(runner),
        clock.as_clock(),
        Arc::new(LicenseGate::unrestricted()),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, batch_router(service)).await;
    });

    let mut ids = Vec::new();
    for compte_id in [account_a, account_b] {
        let response = create_for_account(addr, compte_id, &[url]).await;
        assert_eq!(response.status(), 202);
        ids.push(
            response.json::<Value>().await.expect("batch response")["batch_id"]
                .as_str()
                .expect("batch id")
                .to_owned(),
        );
    }
    assert_ne!(ids[0], ids[1]);
    for (id, compte_id) in ids.iter().zip([account_a, account_b]) {
        poll_until(addr, id, Some(compte_id), |body| {
            body["state"] == "completed"
        })
        .await;
    }

    // Rebuild the service over the same durable-store seam as a process restart.
    let restarted = BatchService::new(
        store,
        Arc::new(scripted(vec![])),
        clock.as_clock(),
        Arc::new(LicenseGate::unrestricted()),
    );
    let app = batch_router(restarted);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind restarted API");
    let restarted_addr = listener.local_addr().expect("restarted addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    for (id, compte_id) in ids.iter().zip([account_a, account_b]) {
        let scoped_status_url =
            format!("http://{restarted_addr}/v1/batches/{id}?compte_id={compte_id}");
        let status_body: Value = reqwest::get(scoped_status_url)
            .await
            .expect("get scoped status")
            .json()
            .await
            .expect("persisted status");
        assert_eq!(status_body["compte_id"], compte_id.to_string());
        let (expected_audit, expected_taux) = if compte_id == account_a {
            ("audit-account-a", 0.42)
        } else {
            ("audit-account-b", 0.84)
        };
        assert_eq!(status_body["urls"][0]["audit_id"], expected_audit);
        assert_eq!(status_body["urls"][0]["taux_global"], expected_taux);
        let scoped_results_url =
            format!("http://{restarted_addr}/v1/batches/{id}/results?compte_id={compte_id}");
        let results_body: Value = reqwest::get(scoped_results_url)
            .await
            .expect("get scoped results")
            .json()
            .await
            .expect("persisted results");
        assert_eq!(results_body["compte_id"], compte_id.to_string());
        assert_eq!(results_body["audited"], 1);
        assert_eq!(results_body["urls"][0]["taux_global"], expected_taux);
        assert_eq!(results_body["urls"][0]["cost"]["session_ms"], 123);
        assert_eq!(results_body["urls"][0]["cost"]["model_calls"], 2);
        assert_eq!(
            results_body["urls"][0]["audit_id"],
            status_body["urls"][0]["audit_id"]
        );
        assert_eq!(
            status(restarted_addr, id).await.status(),
            200,
            "legacy batch-id-only handle remains readable"
        );
    }

    for (id, foreign_compte_id) in ids.iter().zip([account_b, account_a]) {
        let report = reqwest::get(format!(
            "http://{restarted_addr}/v1/batches/{id}/report?compte_id={foreign_compte_id}"
        ))
        .await
        .expect("report");
        assert_eq!(report.status(), 404);
        let response = reqwest::get(format!(
            "http://{restarted_addr}/v1/batches/{id}?compte_id={foreign_compte_id}"
        ))
        .await
        .expect("foreign account status");
        assert_eq!(response.status(), 404);
        let response = reqwest::get(format!(
            "http://{restarted_addr}/v1/batches/{id}/results?compte_id={foreign_compte_id}"
        ))
        .await
        .expect("foreign account results");
        assert_eq!(response.status(), 404);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn retrying_scheduled_batch_id_does_not_start_duplicate_work() {
    let account = uuid::Uuid::new_v4();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let service = BatchService::new(
        Arc::new(InMemoryBatchStore::new()),
        Arc::new(AccountEchoRunner(tx)),
        TestClock::new().as_clock(),
        Arc::new(LicenseGate::unrestricted()),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, batch_router(service)).await;
    });
    let request = || {
        reqwest::Client::new().post(format!("http://{addr}/v1/batches"))
        .json(&json!({"batch_id":"veille-retry-key", "compte_id":account, "urls":["https://a.test"]})).send()
    };
    assert_eq!(request().await.expect("first request").status(), 202);
    assert_eq!(rx.recv().await, Some(Some(account)));
    assert_eq!(request().await.expect("retry").status(), 202);
    assert!(
        rx.try_recv().is_err(),
        "idempotent retry does not launch a second batch"
    );
}

/// First call is the former runner: it holds until released, then reports a
/// failure and itself fails. Every later call is the current runner and
/// completes the item at once. `former_started` tells the test the first call
/// has happened: until then, "first call" could be the reclaiming runner.
struct TakeoverRunner {
    calls: AtomicUsize,
    former_started: tokio::sync::Notify,
    release_former: tokio::sync::Notify,
    former_done: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl BatchRunner for TakeoverRunner {
    async fn run(
        &self,
        _org_id: uuid::Uuid,
        _compte_id: Option<uuid::Uuid>,
        urls: Vec<String>,
        _config: CrawlConfig,
        on_url: rgaa_orchestrator::BatchObserver,
    ) -> Result<(), String> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            self.former_started.notify_one();
            self.release_former.notified().await;
            on_url(&urls[0], Err("former runner result"));
            self.former_done.notify_one();
            return Err("former runner crashed".to_string());
        }
        on_url(&urls[0], Ok(&audit(&urls[0], 90.0)));
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reclaimed_batch_rejects_the_former_runner_checkpoint_and_settlement() {
    let clock = TestClock::new();
    let store = Arc::new(InMemoryBatchStore::new());
    let mut record = BatchRecord::new(
        "takeover".into(),
        vec!["https://a.test".into()],
        CrawlConfig::default(),
        Utc::now(),
    );
    record.runner_lease_until = Some(Utc::now() - ChronoDuration::seconds(1));
    let record_org = record.org_id;
    store.insert(&record).await.unwrap();
    let runner = Arc::new(TakeoverRunner {
        calls: AtomicUsize::new(0),
        former_started: tokio::sync::Notify::new(),
        release_former: tokio::sync::Notify::new(),
        former_done: tokio::sync::Notify::new(),
    });
    let service = BatchService::new(
        store.clone(),
        runner.clone(),
        clock.as_clock(),
        Arc::new(LicenseGate::unrestricted()),
    )
    .with_concurrent_batches(2);

    // The former runner claims the batch, then stalls past its lease.
    assert_eq!(service.reconcile_stale().await.unwrap(), 1);
    assert_eq!(
        store
            .load(record_org, "takeover")
            .await
            .unwrap()
            .unwrap()
            .runner_generation,
        1
    );
    // `reconcile_stale` only spawns the runner. Reclaiming before it reaches
    // `run` let the reclaiming runner make the first call and stall as the
    // "former" one, while the real former completed under a stale generation:
    // nothing could ever settle (the CI failure of #1110 and master).
    runner.former_started.notified().await;
    clock.advance(ChronoDuration::seconds(300));
    // A second instance reclaims it; its runner completes the batch.
    assert_eq!(service.reconcile_stale().await.unwrap(), 1);
    // Generous: on a saturated CI runner the reclaiming runner can take
    // seconds to be scheduled; locally this settles in well under 1 s.
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while store
        .load(record_org, "takeover")
        .await
        .unwrap()
        .unwrap()
        .state
        != BatchState::Completed
    {
        assert!(
            std::time::Instant::now() < deadline,
            "current runner did not settle"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // The former runner wakes up: its checkpoint and its forced failure
    // settlement must both be rejected.
    runner.release_former.notify_one();
    runner.former_done.notified().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let record = store.load(record_org, "takeover").await.unwrap().unwrap();
    assert_eq!(record.runner_generation, 2);
    assert_eq!(record.state, BatchState::Completed);
    assert_eq!(record.error, None);
    assert_eq!(record.urls[0].state, rgaa_api::batch::UrlState::Completed);
    assert_eq!(
        record.urls[0].audit_id.as_deref(),
        Some("audit-for-https://a.test")
    );
}

async fn report(addr: SocketAddr, id: &str) -> reqwest::Response {
    reqwest::get(format!("http://{addr}/v1/batches/{id}/report"))
        .await
        .expect("get report")
}

#[tokio::test(flavor = "multi_thread")]
async fn campaign_html_at_the_batch_limit_lists_every_audit() {
    let urls: Vec<_> = (0..MAX_BATCH_URLS)
        .map(|i| format!("https://example.test/{i}"))
        .collect();
    let urls: Vec<_> = urls.iter().map(String::as_str).collect();
    let runner = scripted(
        urls.iter()
            .map(|&url| (url, Ok(audit(url, 80.0))))
            .collect(),
    );
    let addr = spawn(runner, TestClock::new().as_clock()).await;
    let body: Value = create(addr, &urls).await.json().await.expect("create");
    let id = body["batch_id"].as_str().expect("batch id");
    poll_until(addr, id, None, |b| b["state"] == "completed").await;
    let response = report(addr, id).await;
    assert_eq!(response.status(), 200);
    assert!(response.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/html"));
    let html = response.text().await.unwrap();
    assert!(html.contains("Campagne complète"));
    assert_eq!(html.matches("Audit terminé").count(), MAX_BATCH_URLS);
}

// --- #168: SSE stream and signed completion webhook -------------------------

/// What a fake receiver saw: the signature header and the raw body bytes.
type Deliveries = Arc<std::sync::Mutex<Vec<(Option<String>, Vec<u8>)>>>;

/// Local stand-in for a tenant's webhook receiver; no real network involved.
async fn fake_receiver(status: u16) -> (String, Deliveries) {
    let deliveries: Deliveries = Arc::default();
    let seen = Arc::clone(&deliveries);
    let app = axum::Router::new().route(
        "/hook",
        axum::routing::post(
            move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                let seen = Arc::clone(&seen);
                async move {
                    let signature = headers
                        .get(rgaa_api::webhook::SIGNATURE_HEADER)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned);
                    seen.lock().unwrap().push((signature, body.to_vec()));
                    axum::http::StatusCode::from_u16(status).unwrap()
                }
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind receiver");
    let addr = listener.local_addr().expect("receiver addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}/hook"), deliveries)
}

async fn wait_for_deliveries(deliveries: &Deliveries, count: usize) {
    for _ in 0..200 {
        if deliveries.lock().unwrap().len() >= count {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!(
        "expected {count} deliveries, saw {}",
        deliveries.lock().unwrap().len()
    );
}

/// Serves the batch routes with `store`, delivering webhooks to local
/// receivers. A request carrying `x-test-org: <uuid>` is authenticated as
/// that tenant, as the real auth layer would.
async fn spawn_tenants(runner: ScriptedRunner, store: InMemoryBatchStore) -> SocketAddr {
    spawn_tenants_shared(runner, Arc::new(store)).await
}

/// [`spawn_tenants`] with a store the test keeps a handle on.
async fn spawn_tenants_shared(
    runner: ScriptedRunner,
    store: Arc<InMemoryBatchStore>,
) -> SocketAddr {
    let service = BatchService::new(
        store,
        Arc::new(runner),
        TestClock::new().as_clock(),
        Arc::new(LicenseGate::unrestricted()),
    )
    .with_webhook_transport(reqwest::Client::new(), Duration::from_millis(10));
    let app = batch_router(service).layer(axum::middleware::from_fn(
        |mut request: axum::extract::Request, next: axum::middleware::Next| async move {
            let org = request
                .headers()
                .get("x-test-org")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<uuid::Uuid>().ok());
            if let Some(org_id) = org {
                request
                    .extensions_mut()
                    .insert(rgaa_api::routes::AuthContext {
                        org_id,
                        key_id: uuid::Uuid::nil(),
                        scopes: vec!["*".to_string()],
                    });
            }
            next.run(request).await
        },
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    addr
}

async fn create_as(addr: SocketAddr, org: uuid::Uuid, urls: &[&str]) -> Value {
    reqwest::Client::new()
        .post(format!("http://{addr}/v1/batches"))
        .header("x-test-org", org.to_string())
        .json(&json!({ "urls": urls }))
        .send()
        .await
        .expect("create batch")
        .json()
        .await
        .expect("create json")
}

async fn events_as(addr: SocketAddr, org: uuid::Uuid, id: &str) -> reqwest::Response {
    reqwest::Client::new()
        .get(format!("http://{addr}/v1/batches/{id}/events"))
        .header("x-test-org", org.to_string())
        .send()
        .await
        .expect("open event stream")
}

async fn read_until(response: &mut reqwest::Response, seen: &mut String, needle: &str) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while !seen.contains(needle) {
            let chunk = response
                .chunk()
                .await
                .expect("stream chunk")
                .expect("stream ended before the expected event");
            seen.push_str(&String::from_utf8_lossy(&chunk));
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {needle:?}; saw {seen}"));
}

const URL_A: &str = "http://93.184.216.34/a";
const URL_B: &str = "http://93.184.216.34/b";

#[tokio::test(flavor = "multi_thread")]
async fn sse_follows_a_batch_then_the_signed_webhook_arrives() {
    let org = uuid::Uuid::new_v4();
    let secret = b"secret-du-locataire";
    let (hook_url, deliveries) = fake_receiver(200).await;
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    let runner = ScriptedRunner {
        outcomes: [
            (URL_A.to_string(), Ok(audit(URL_A, 90.0))),
            (URL_B.to_string(), Ok(audit(URL_B, 70.0))),
        ]
        .into_iter()
        .collect(),
        gate: Some(tokio::sync::Mutex::new(rx)),
        run_error: None,
    };
    let store = InMemoryBatchStore::new().with_webhook(org, &hook_url, secret);
    let addr = spawn_tenants(runner, store).await;

    let created = create_as(addr, org, &[URL_A, URL_B]).await;
    let id = created["batch_id"].as_str().expect("batch id").to_string();
    let mut stream = events_as(addr, org, &id).await;
    assert_eq!(stream.status(), 200);
    assert!(stream.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/event-stream"));

    let mut seen = String::new();
    read_until(&mut stream, &mut seen, "event: progress").await;
    assert!(!seen.contains("url_completed"), "nothing finished yet");
    // The webhook is for the end of the batch, not for its start.
    assert!(deliveries.lock().unwrap().is_empty());

    tx.send(()).await.expect("release first url");
    read_until(&mut stream, &mut seen, "event: url_completed").await;
    assert!(seen.contains(&format!("audit-for-{URL_A}")));

    tx.send(()).await.expect("release second url");
    read_until(&mut stream, &mut seen, "event: batch_completed").await;
    // The stream closes by itself once the batch is settled.
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(5), stream.chunk())
        .await
        .expect("stream must close after batch_completed")
        .expect("stream chunk")
    {
        seen.push_str(&String::from_utf8_lossy(&chunk));
    }
    assert_eq!(seen.matches("event: url_completed").count(), 2);
    assert_eq!(seen.matches("event: batch_completed").count(), 1);

    wait_for_deliveries(&deliveries, 1).await;
    let delivered = deliveries.lock().unwrap().clone();
    assert_eq!(delivered.len(), 1);
    let (signature, body) = &delivered[0];
    let now = chrono::Utc::now().timestamp().unsigned_abs();
    rgaa_api::webhook::verify(secret, signature.as_deref(), body, now)
        .expect("signature must verify against the raw body");
    let body: Value = serde_json::from_slice(body).expect("webhook json");
    assert_eq!(body["event"], "batch.completed");
    assert_eq!(body["batch_id"], id.as_str());
    assert_eq!(body["org_id"], org.to_string());
    assert_eq!(body["state"], "completed");
    assert_eq!(body["completed"], 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tenant_never_receives_or_streams_another_tenants_batch() {
    let (org_a, org_b) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let (secret_a, secret_b) = (b"secret-a".as_slice(), b"secret-b".as_slice());
    let (url_a, got_a) = fake_receiver(200).await;
    let (url_b, got_b) = fake_receiver(200).await;
    let store = InMemoryBatchStore::new()
        .with_webhook(org_a, &url_a, secret_a)
        .with_webhook(org_b, &url_b, secret_b);
    let runner = scripted(vec![(URL_A, Ok(audit(URL_A, 80.0)))]);
    let addr = spawn_tenants(runner, store).await;

    let batch_a = create_as(addr, org_a, &[URL_A]).await["batch_id"]
        .as_str()
        .expect("batch id")
        .to_string();
    wait_for_deliveries(&got_a, 1).await;

    // B cannot even open A's stream.
    assert_eq!(events_as(addr, org_b, &batch_a).await.status(), 404);

    let batch_b = create_as(addr, org_b, &[URL_A]).await["batch_id"]
        .as_str()
        .expect("batch id")
        .to_string();
    wait_for_deliveries(&got_b, 1).await;
    // Let any stray extra delivery show up before counting.
    tokio::time::sleep(Duration::from_millis(300)).await;

    let now = chrono::Utc::now().timestamp().unsigned_abs();
    for (deliveries, own_secret, other_secret, org, batch) in [
        (&got_a, secret_a, secret_b, org_a, &batch_a),
        (&got_b, secret_b, secret_a, org_b, &batch_b),
    ] {
        let delivered = deliveries.lock().unwrap().clone();
        assert_eq!(delivered.len(), 1, "exactly one delivery per tenant");
        let (signature, body) = &delivered[0];
        assert!(rgaa_api::webhook::verify(own_secret, signature.as_deref(), body, now).is_ok());
        assert!(
            rgaa_api::webhook::verify(other_secret, signature.as_deref(), body, now).is_err(),
            "the other tenant's secret must not validate this delivery"
        );
        let body: Value = serde_json::from_slice(body).expect("webhook json");
        assert_eq!(body["org_id"], org.to_string());
        assert_eq!(body["batch_id"], batch.as_str());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failing_receiver_gets_three_attempts_and_the_batch_still_settles() {
    let org = rgaa_storage::legacy_org_id();
    let (hook_url, deliveries) = fake_receiver(500).await;
    let store = InMemoryBatchStore::new().with_webhook(org, &hook_url, b"secret");
    let addr = spawn_tenants(scripted(vec![(URL_A, Ok(audit(URL_A, 80.0)))]), store).await;

    let created: Value = create(addr, &[URL_A]).await.json().await.expect("create");
    let id = created["batch_id"].as_str().expect("batch id");
    poll_until(addr, id, None, |b| b["state"] == "completed").await;

    wait_for_deliveries(&deliveries, 3).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(deliveries.lock().unwrap().len(), 3, "retries are bounded");
}

async fn create_body(addr: SocketAddr, body: Value) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("http://{addr}/v1/batches"))
        .json(&body)
        .send()
        .await
        .expect("create batch")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_webhook_in_the_creation_body_is_signed_with_its_own_secret() {
    let org = rgaa_storage::legacy_org_id();
    let (batch_url, batch_hook) = fake_receiver(200).await;
    let (org_url, org_hook) = fake_receiver(200).await;
    let secret = "secret-propre-au-lot";
    let store = Arc::new(InMemoryBatchStore::new().with_webhook(org, &org_url, b"secret-org"));
    let addr = spawn_tenants_shared(
        scripted(vec![(URL_A, Ok(audit(URL_A, 80.0)))]),
        Arc::clone(&store),
    )
    .await;

    let created = create_body(
        addr,
        json!({ "urls": [URL_A], "webhook": { "url": batch_url, "secret": secret } }),
    )
    .await;
    assert_eq!(created.status(), 202);
    let created = created.text().await.expect("create body");
    let id = serde_json::from_str::<Value>(&created).expect("create json")["batch_id"]
        .as_str()
        .expect("batch id")
        .to_string();
    let status = poll_until(addr, &id, None, |b| b["state"] == "completed").await;
    wait_for_deliveries(&batch_hook, 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;

    // The batch's receiver is signed with the batch's secret; the
    // organization's own webhook is not also fired.
    let delivered = batch_hook.lock().unwrap().clone();
    assert_eq!(delivered.len(), 1);
    let (signature, body) = &delivered[0];
    let now = chrono::Utc::now().timestamp().unsigned_abs();
    assert!(rgaa_api::webhook::verify(secret.as_bytes(), signature.as_deref(), body, now).is_ok());
    assert!(rgaa_api::webhook::verify(b"secret-org", signature.as_deref(), body, now).is_err());
    assert!(org_hook.lock().unwrap().is_empty());
    let body: Value = serde_json::from_slice(body).expect("webhook json");
    assert_eq!(body["event"], "batch.completed");
    assert_eq!(body["batch_id"], id.as_str());

    // The secret is in no response, and not kept once the delivery was attempted.
    let results = reqwest::Client::new()
        .get(format!("http://{addr}/v1/batches/{id}/results"))
        .send()
        .await
        .expect("results")
        .text()
        .await
        .expect("results body");
    for text in [created, status.to_string(), results] {
        assert!(!text.contains(secret), "secret leaked in a response");
    }
    let stored = store.load(org, &id).await.expect("load").expect("record");
    assert!(
        stored.webhook.is_none(),
        "secret must be erased after delivery"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_webhook_that_is_not_a_public_https_target_is_refused_without_echoing_it() {
    let secret = "secret-a-ne-pas-renvoyer";
    // With the test transport a loopback receiver is allowed; nothing else is.
    let addr = spawn_tenants(scripted(vec![]), InMemoryBatchStore::new()).await;
    for (url, hook_secret) in [
        ("http://example.com/hook?jeton=abc", secret),
        ("https://10.0.0.5/hook", secret),
        ("https://user:pw@example.com/hook", secret),
        ("ftp://example.com/hook", secret),
        ("not a url", secret),
        ("https://example.com/hook", ""),
    ] {
        let response = create_body(
            addr,
            json!({ "urls": [URL_A], "webhook": { "url": url, "secret": hook_secret } }),
        )
        .await;
        assert_eq!(response.status(), 400, "{url:?} must be refused");
        let text = response.text().await.expect("error body");
        assert!(
            !text.contains(secret) && !text.contains("jeton"),
            "echoed: {text}"
        );
    }

    // Production wiring has no test transport: loopback is refused too.
    let production = spawn(scripted(vec![]), TestClock::new().as_clock()).await;
    let response = create_body(
        production,
        json!({ "urls": [URL_A], "webhook": { "url": "http://127.0.0.1:9/hook", "secret": secret } }),
    )
    .await;
    assert_eq!(response.status(), 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_without_webhook_field_still_uses_the_organization_webhook() {
    let org = rgaa_storage::legacy_org_id();
    let (org_url, org_hook) = fake_receiver(200).await;
    let store = InMemoryBatchStore::new().with_webhook(org, &org_url, b"secret-org");
    let addr = spawn_tenants(scripted(vec![(URL_A, Ok(audit(URL_A, 80.0)))]), store).await;
    assert_eq!(create(addr, &[URL_A]).await.status(), 202);
    wait_for_deliveries(&org_hook, 1).await;
}
