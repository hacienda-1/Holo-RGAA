//! Quotas par organisation et `/metrics` (#1051, décisions 35 et 36), en HTTP
//! réel sur un routeur local. Les audits viennent d'un runner scripté.

use reqwest_egress as reqwest;
use rgaa_api::batch::{
    batch_router, BatchRecord, BatchRunner, BatchService, BatchStore, BatchStoreError, Clock,
    InMemoryBatchStore,
};
use rgaa_api::metrics::{metrics, MetricsState, METRICS};
use rgaa_api::quota::{OrgQuotaUsage, QuotaLimits};
use rgaa_core::CrawlConfig;
use rgaa_license::LicenseGate;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::Notify;

/// Rend la main seulement quand le test libère le runner : le batch reste
/// « en cours » le temps de tenter d'en créer un autre.
struct HeldRunner {
    release: Arc<Notify>,
}

#[async_trait::async_trait]
impl BatchRunner for HeldRunner {
    async fn run(
        &self,
        _org_id: uuid::Uuid,
        _compte_id: Option<uuid::Uuid>,
        urls: Vec<String>,
        _config: CrawlConfig,
        on_url: rgaa_orchestrator::BatchObserver,
    ) -> Result<(), String> {
        self.release.notified().await;
        for url in urls {
            on_url(&url, Err("scripted failure"));
        }
        Ok(())
    }
}

struct Server {
    addr: SocketAddr,
    release: Arc<Notify>,
    service: BatchService,
}

async fn spawn(limits: QuotaLimits) -> Server {
    let release = Arc::new(Notify::new());
    let clock: Clock = Arc::new(chrono::Utc::now);
    let service = BatchService::new(
        Arc::new(InMemoryBatchStore::new().with_quota_limits(limits)),
        Arc::new(HeldRunner {
            release: Arc::clone(&release),
        }),
        clock,
        Arc::new(LicenseGate::unrestricted()),
    )
    .with_concurrent_batches(4);
    let app = batch_router(service.clone()).merge(
        axum::Router::new()
            .route("/metrics", axum::routing::get(metrics))
            .with_state(MetricsState {
                service: service.clone(),
                token: Some("secret".to_string()),
            }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Server {
        addr,
        release,
        service,
    }
}

async fn create(server: &Server, urls: &[&str]) -> (reqwest::StatusCode, Option<String>, Value) {
    let response = reqwest::Client::new()
        .post(format!("http://{}/v1/batches", server.addr))
        .json(&json!({ "urls": urls }))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let retry_after = response
        .headers()
        .get("retry-after")
        .map(|v| v.to_str().unwrap().to_string());
    (
        status,
        retry_after,
        response.json().await.unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn the_monthly_url_quota_refuses_the_batch_that_would_exceed_it() {
    let server = spawn(QuotaLimits {
        urls_mensuel: Some(3),
        batches_simultanes: None,
    })
    .await;

    assert_eq!(
        create(&server, &["https://a.example", "https://b.example"])
            .await
            .0,
        202
    );

    let (status, retry_after, body) =
        create(&server, &["https://c.example", "https://d.example"]).await;
    assert_eq!(status, 429);
    assert!(retry_after.is_some(), "waiting for the next month fixes it");
    assert_eq!(body["code"], "quota_exceeded");
    assert_eq!(body["quota"], "urls_mensuel");
    assert_eq!(body["limit"], 3);
    assert_eq!(body["used"], 2);
    assert_eq!(body["requested"], 2);
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("monthly URL quota"));

    // The refused batch consumed nothing: the last unit is still available.
    assert_eq!(create(&server, &["https://e.example"]).await.0, 202);
    server.release.notify_one();
}

#[tokio::test]
async fn a_running_batch_is_never_cut_by_the_simultaneous_batch_quota() {
    let server = spawn(QuotaLimits {
        urls_mensuel: None,
        batches_simultanes: Some(1),
    })
    .await;

    let (status, _, first) = create(&server, &["https://a.example"]).await;
    assert_eq!(status, 202);
    let batch_id = first["batch_id"].as_str().unwrap().to_string();

    let (status, retry_after, body) = create(&server, &["https://b.example"]).await;
    assert_eq!(status, 429);
    assert!(retry_after.is_none());
    assert_eq!(body["quota"], "batches_simultanes");
    assert_eq!(body["limit"], 1);
    assert_eq!(body["used"], 1);

    // The first batch is untouched by the refusal and settles normally.
    server.release.notify_one();
    let client = reqwest::Client::new();
    let mut state = Value::Null;
    for _ in 0..100 {
        let status: Value = client
            .get(format!("http://{}/v1/batches/{batch_id}", server.addr))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        state = status["state"].clone();
        if state != "running" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_ne!(state, "running", "the batch must settle");
    assert_ne!(state, "cancelled");

    // Once it has finished, the slot is free again.
    assert_eq!(create(&server, &["https://c.example"]).await.0, 202);
    server.release.notify_one();
}

#[tokio::test]
async fn metrics_need_the_token_and_expose_quota_consumption() {
    let server = spawn(QuotaLimits {
        urls_mensuel: Some(10),
        batches_simultanes: None,
    })
    .await;
    assert_eq!(create(&server, &["https://a.example"; 1]).await.0, 202);
    let client = reqwest::Client::new();
    let url = format!("http://{}/metrics", server.addr);

    assert_eq!(client.get(&url).send().await.unwrap().status(), 401);
    assert_eq!(
        client
            .get(&url)
            .bearer_auth("wrong")
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let response = client.get(&url).bearer_auth("secret").send().await.unwrap();
    assert_eq!(response.status(), 200);
    let text = response.text().await.unwrap();
    assert!(text.contains("rgaa_batches_created_total"));
    assert!(text.contains("rgaa_quota_used{org_id=\""));
    assert!(text.contains("quota=\"urls_mensuel\"} 1\n"));
    assert!(text.contains("quota=\"urls_mensuel\"} 10\n"));

    let samples = server.service.quota_samples().await.unwrap();
    assert_eq!(samples.len(), 1);
    server.release.notify_one();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_creations_cannot_overshoot_the_simultaneous_batch_quota() {
    let server = Arc::new(
        spawn(QuotaLimits {
            urls_mensuel: None,
            batches_simultanes: Some(1),
        })
        .await,
    );
    let attempts: Vec<_> = (0..12)
        .map(|i| {
            let server = Arc::clone(&server);
            tokio::spawn(async move { create(&server, &[&format!("https://{i}.example")]).await.0 })
        })
        .collect();
    let mut accepted = 0;
    for attempt in attempts {
        match attempt.await.unwrap().as_u16() {
            202 => accepted += 1,
            429 => {}
            other => panic!("unexpected status {other}"),
        }
    }
    assert_eq!(accepted, 1, "the limit is one running batch");
    server.release.notify_one();
}

/// Store dont la lecture de consommation échoue : la base est injoignable.
struct UnreachableUsage;

#[async_trait::async_trait]
impl BatchStore for UnreachableUsage {
    async fn insert(&self, _: &BatchRecord) -> Result<(), BatchStoreError> {
        Ok(())
    }
    async fn load(&self, _: uuid::Uuid, _: &str) -> Result<Option<BatchRecord>, BatchStoreError> {
        Ok(None)
    }
    async fn update(
        &self,
        _: uuid::Uuid,
        _: &str,
        _: &(dyn for<'r> Fn(&'r mut BatchRecord) + Send + Sync),
    ) -> Result<(), BatchStoreError> {
        Ok(())
    }
    async fn list_active(&self) -> Result<Vec<BatchRecord>, BatchStoreError> {
        Ok(Vec::new())
    }
    async fn purge_expired(
        &self,
        _: chrono::DateTime<chrono::Utc>,
    ) -> Result<u64, BatchStoreError> {
        Ok(0)
    }
    async fn quota_usage(
        &self,
        _: chrono::NaiveDate,
    ) -> Result<Vec<OrgQuotaUsage>, BatchStoreError> {
        Err(BatchStoreError("database unreachable".to_string()))
    }
}

#[tokio::test]
async fn metrics_fail_the_scrape_when_quota_consumption_cannot_be_read() {
    let service = BatchService::new(
        Arc::new(UnreachableUsage),
        Arc::new(HeldRunner {
            release: Arc::new(Notify::new()),
        }),
        Arc::new(chrono::Utc::now),
        Arc::new(LicenseGate::unrestricted()),
    );
    let app = axum::Router::new()
        .route("/metrics", axum::routing::get(metrics))
        .with_state(MetricsState {
            service,
            token: Some("secret".to_string()),
        });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let response = reqwest::Client::new()
        .get(format!("http://{addr}/metrics"))
        .bearer_auth("secret")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 503, "Prometheus must see `up` drop");
}

#[test]
fn the_alert_rules_only_use_metrics_the_endpoint_exposes() {
    let rules = include_str!("../../../../deploy/prometheus/rgaa-alerts.yml");
    assert!(
        rules.contains(">= 0.8") && rules.contains(">= 0.9"),
        "80 % and 90 % thresholds"
    );
    let exposed = METRICS.render(&[]);
    let mut seen = 0;
    for word in rules.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if word.starts_with("rgaa_") {
            seen += 1;
            assert!(exposed.contains(word), "{word} is not exposed by /metrics");
        }
    }
    assert!(seen > 0);
}
