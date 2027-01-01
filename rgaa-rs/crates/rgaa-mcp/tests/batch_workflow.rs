//! Workflow MCP multi-audit (#1038) : une campagne se lance en un appel,
//! se relit par son identifiant, survit à un redémarrage, ne sort pas de son
//! compte et ne cache ni un échec ni une couverture incomplète.
//!
//! Les audits sont simulés ; le stockage est le SQLite local réel, rouvert
//! pour simuler un redémarrage.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use rgaa_api::batch::BatchRecord;
use rgaa_core::{AuditType, CrawlConfig};
use rgaa_mcp::server::{
    AuditOrchestrationService, AuditStorageService, LocalAuditStorage, NoOpStorageService,
    RemediationServiceImpl,
};
use rgaa_mcp::{
    BatchRefInput, BatchRunInput, GetAuditInput, LazyObscuraBridge, ObscuraAnalyzeService,
    ObscuraGuidedService, ToolServer,
};
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{json, Value};
use tokio::sync::Notify;

// Adresses publiques littérales : le contrôle d'egress les accepte sans DNS.
const PAGE_A: &str = "https://93.184.216.34/a";
const PAGE_B: &str = "https://93.184.216.34/b";
const PAGE_BROKEN: &str = "https://93.184.216.34/broken";
const COMPTE: &str = "0b2e5a52-6d2c-4b0e-9e0a-7e2b1c1f4a10";
const AUTRE_COMPTE: &str = "7f1d8c3e-1a4b-4c55-8a3e-2d9b6f0e5b77";

fn audit(url: &str, audit_type: AuditType) -> rgaa_core::AuditResult {
    rgaa_core::AuditResult {
        echantillon_propose: Vec::new(),
        cost: None,
        audit_run: None,
        audit_id: format!("audit-{}", url.rsplit('/').next().unwrap_or("x")),
        navigateur_audit: None,
        url: url.to_owned(),
        pages: Vec::new(),
        site_criteria: Vec::new(),
        total_criteria: 0,
        passed: 0,
        failed: 0,
        na: 0,
        overall_compliance: 80.0,
        taux_global: 80.0,
        coverage_percent: 0.0,
        automatic_verdict_coverage_percent: 0.0,
        test_evidence_coverage_percent: 0.0,
        verified_compliance_percent: 0.0,
        etat_conformite: "partielle".to_owned(),
        duration_ms: 1,
        audit_complete: false,
        audit_type,
        domain_observations: Vec::new(),
        preuves_plugins: Vec::new(),
    }
}

/// Audits simulés : `/broken` échoue, les autres réussissent. Si `gate` est
/// donné, les audits attendent qu'on le libère (campagne « en cours »).
struct Simulated {
    gate: Option<Arc<Notify>>,
}

impl AuditOrchestrationService for Simulated {
    fn run_audit(
        &self,
        url: &str,
        _config: &CrawlConfig,
        audit_type: AuditType,
    ) -> Pin<
        Box<dyn std::future::Future<Output = Result<rgaa_core::AuditResult, String>> + Send + '_>,
    > {
        let url = url.to_owned();
        Box::pin(async move {
            if let Some(gate) = &self.gate {
                gate.notified().await;
            }
            if url.ends_with("/broken") {
                Err("navigation failed".to_owned())
            } else {
                Ok(audit(&url, audit_type))
            }
        })
    }
}

fn server(
    audits: Simulated,
    storage: Arc<dyn AuditStorageService>,
    gate: Arc<rgaa_license::LicenseGate>,
) -> ToolServer {
    let bridge = Arc::new(LazyObscuraBridge::new(
        rgaa_obscura::ObscuraBridge::with_binary_path("/nonexistent/obscura-binary".into()),
    ));
    ToolServer::new(
        Arc::new(ObscuraAnalyzeService::new(Arc::clone(&bridge))),
        Arc::new(RemediationServiceImpl::default()),
        Arc::new(ObscuraGuidedService::new(bridge)),
        Arc::new(audits),
        storage,
    )
    .with_license(gate)
}

fn open(path: &std::path::Path) -> ToolServer {
    server(
        Simulated { gate: None },
        Arc::new(LocalAuditStorage::new(path.to_owned())),
        Arc::new(rgaa_license::LicenseGate::unrestricted()),
    )
}

fn run_input(value: Value) -> Parameters<BatchRunInput> {
    Parameters(serde_json::from_value(value).expect("batch_run input"))
}

fn reference(batch_id: &str, compte_id: Option<&str>) -> Parameters<BatchRefInput> {
    Parameters(BatchRefInput {
        batch_id: batch_id.to_owned(),
        compte_id: compte_id.map(str::to_owned),
    })
}

async fn start(server: &ToolServer, value: Value) -> String {
    let response = server
        .audit_batch_run(run_input(value))
        .await
        .expect("batch_run")
        .0;
    assert_eq!(response["execution_mode"], "fan_out");
    response["batch_id"].as_str().expect("batch_id").to_owned()
}

/// Attend que la campagne ne soit plus « running ».
async fn settled(server: &ToolServer, batch_id: &str, compte_id: Option<&str>) -> Value {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let status = server
                .audit_batch_status(reference(batch_id, compte_id))
                .await
                .expect("batch_status")
                .0;
            if status["state"] != "running" {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("campaign settles")
}

#[tokio::test]
async fn one_call_runs_the_campaign_and_a_failed_url_keeps_its_error_and_blocks_the_declaration() {
    let directory = tempfile::tempdir().expect("directory");
    let server = open(&directory.path().join("audits.db"));

    let batch_id = start(&server, json!({"urls": [PAGE_A, PAGE_BROKEN, PAGE_B]})).await;
    let status = settled(&server, &batch_id, None).await;

    assert_eq!(status["state"], "completed");
    assert_eq!(status["completed"], 2);
    assert_eq!(status["failed"], 1);
    let broken = status["urls"]
        .as_array()
        .expect("urls")
        .iter()
        .find(|u| u["url"] == PAGE_BROKEN)
        .expect("failed url stays listed");
    assert_eq!(broken["state"], "failed");
    assert_eq!(broken["error"], "navigation failed");

    let result = server
        .audit_batch_result(reference(&batch_id, None))
        .await
        .expect("batch_result")
        .0;
    assert_eq!(result["campaign_id"], batch_id);
    assert_eq!(result["completion_status"], "incomplete");
    assert_eq!(result["declaration_allowed"], false);
    assert_eq!(result["failed"], 1);
    let coverage = result["coverage_percent"].as_f64().expect("coverage");
    assert!((coverage - 200.0 / 3.0).abs() < 1e-9, "{coverage}");
    // The average covers the audited URLs only, and says so.
    assert_eq!(result["taux_global_moyen_denominator"], 2);
    // MCP exposes the same versioned executive indicator as the API/CLI reports.
    assert_eq!(result["score_executif"]["status"], "partial");
    assert_eq!(result["score_executif"]["score"], Value::Null);
    assert_eq!(result["score_executif"]["evaluated_weight_percent"], 40.0);
    assert_eq!(result["score_executif"]["weights_version"], 1);
    assert_eq!(
        result["score_executif"]["notice"],
        "indicateur interne, pas une déclaration de conformité ; score domaine = 100 × observed / (observed + issue), needs_review, unknown et non applicable exclus"
    );

    // Each audit is readable through the ordinary audit store by its id.
    let stored = server
        .get_audit_result(Parameters(GetAuditInput {
            audit_id: "audit-a".to_owned(),
        }))
        .await
        .expect("get_audit_result")
        .0;
    assert!(stored.is_some());
}

#[tokio::test]
async fn a_fully_audited_campaign_declares_its_sampling_and_exclusions_outside_the_coverage() {
    let directory = tempfile::tempdir().expect("directory");
    let server = open(&directory.path().join("audits.db"));

    let batch_id = start(
        &server,
        json!({
            "urls": [PAGE_A, PAGE_B],
            "sampling": {"method": "parcours représentatifs", "population_size": 40},
            "excluded_pages": [{"url": "https://93.184.216.34/legacy", "reason": "page retirée"}]
        }),
    )
    .await;
    settled(&server, &batch_id, None).await;

    let result = server
        .audit_batch_result(reference(&batch_id, None))
        .await
        .expect("batch_result")
        .0;
    assert_eq!(result["completion_status"], "complete");
    assert_eq!(result["declaration_allowed"], true);
    assert_eq!(result["coverage_percent"], 100.0);
    assert_eq!(result["sampling"]["method"], "parcours représentatifs");
    assert_eq!(result["excluded_pages"][0]["reason"], "page retirée");
    assert_eq!(result["excluded"], 1);
    assert!(result["untested_urls"]
        .as_array()
        .expect("array")
        .is_empty());
}

#[tokio::test]
async fn a_campaign_webhook_is_accepted_and_its_secret_is_never_returned() {
    const SECRET: &str = "s3cr3t-signing-key";
    let directory = tempfile::tempdir().expect("directory");
    // Never released: the campaign stays running, so nothing is delivered.
    let server = server(
        Simulated {
            gate: Some(Arc::new(Notify::new())),
        },
        Arc::new(LocalAuditStorage::new(directory.path().join("audits.db"))),
        Arc::new(rgaa_license::LicenseGate::unrestricted()),
    );
    let input = json!({
        "urls": [PAGE_A],
        "webhook": {"url": "https://93.184.216.34/hook?token=t0k3n", "secret": SECRET}
    });
    assert!(!format!("{:?}", run_input(input.clone()).0).contains(SECRET));

    let response = server
        .audit_batch_run(run_input(input))
        .await
        .expect("batch_run")
        .0;
    let status = server
        .audit_batch_status(reference(response["batch_id"].as_str().expect("id"), None))
        .await
        .expect("status")
        .0;
    for shown in [response.to_string(), status.to_string()] {
        assert!(
            !shown.contains(SECRET) && !shown.contains("t0k3n"),
            "{shown}"
        );
    }
}

#[tokio::test]
async fn a_running_campaign_has_no_final_result() {
    let directory = tempfile::tempdir().expect("directory");
    let release = Arc::new(Notify::new());
    let server = server(
        Simulated {
            gate: Some(Arc::clone(&release)),
        },
        Arc::new(LocalAuditStorage::new(directory.path().join("audits.db"))),
        Arc::new(rgaa_license::LicenseGate::unrestricted()),
    );

    let batch_id = start(&server, json!({"urls": [PAGE_A]})).await;
    let status = server
        .audit_batch_status(reference(&batch_id, None))
        .await
        .expect("status")
        .0;
    assert_eq!(status["state"], "running");
    assert_eq!(status["pending"], 1);

    let refused = server
        .audit_batch_result(reference(&batch_id, None))
        .await
        .map(|_| ())
        .expect_err("a partial result is never final");
    assert!(
        refused.message.contains("audit.batch_status"),
        "{refused:?}"
    );

    release.notify_one();
    assert_eq!(
        settled(&server, &batch_id, None).await["state"],
        "completed"
    );
}

#[tokio::test]
async fn a_campaign_is_readable_after_a_restart() {
    let directory = tempfile::tempdir().expect("directory");
    let path = directory.path().join("audits.db");
    let batch_id = {
        let before = open(&path);
        let id = start(&before, json!({"urls": [PAGE_A, PAGE_BROKEN]})).await;
        settled(&before, &id, None).await;
        id
    };

    let after = open(&path);
    let status = after
        .audit_batch_status(reference(&batch_id, None))
        .await
        .expect("status after restart")
        .0;
    assert_eq!(status["batch_id"], batch_id);
    assert_eq!(status["state"], "completed");
    assert_eq!(status["failed"], 1);
    let result = after
        .audit_batch_result(reference(&batch_id, None))
        .await
        .expect("result after restart")
        .0;
    assert_eq!(result["declaration_allowed"], false);
}

#[tokio::test]
async fn a_campaign_whose_runner_died_is_failed_not_left_running() {
    let directory = tempfile::tempdir().expect("directory");
    let path = directory.path().join("audits.db");
    let storage = LocalAuditStorage::new(path.clone());
    // What a killed server leaves behind: one page done, one never finished,
    // and a lease nobody renews.
    let now = chrono::Utc::now();
    let mut record = BatchRecord::new(
        "orphan".into(),
        vec![PAGE_A.into(), PAGE_B.into()],
        CrawlConfig::default(),
        now,
    );
    record.record_outcome(0, Ok(&audit(PAGE_A, AuditType::Complet)));
    record.runner_lease_until = Some(now - chrono::Duration::seconds(1));
    storage
        .save_batch(
            "orphan",
            serde_json::to_string(&record).expect("json"),
            record.expires_at.timestamp(),
        )
        .await
        .expect("seed");

    let status = open(&path)
        .audit_batch_status(reference("orphan", None))
        .await
        .expect("status")
        .0;
    assert_eq!(status["state"], "failed");
    assert_eq!(status["completed"], 1, "finished work is kept");
    assert_eq!(status["failed"], 1);
    assert!(status["error"]
        .as_str()
        .is_some_and(|e| e.contains("interrupted")));
}

#[tokio::test]
async fn a_campaign_never_leaves_its_account() {
    let directory = tempfile::tempdir().expect("directory");
    let server = open(&directory.path().join("audits.db"));

    let bound = start(&server, json!({"urls": [PAGE_A], "compte_id": COMPTE})).await;
    let free = start(&server, json!({"urls": [PAGE_B]})).await;
    settled(&server, &bound, Some(COMPTE)).await;
    settled(&server, &free, None).await;

    for (batch, compte) in [
        (&bound, None),
        (&bound, Some(AUTRE_COMPTE)),
        (&free, Some(COMPTE)),
    ] {
        server
            .audit_batch_status(reference(batch, compte))
            .await
            .map(|_| ())
            .expect_err("status outside its account");
        server
            .audit_batch_result(reference(batch, compte))
            .await
            .map(|_| ())
            .expect_err("result outside its account");
    }
    let own = server
        .audit_batch_result(reference(&bound, Some(COMPTE)))
        .await
        .expect("own account")
        .0;
    assert_eq!(own["compte_id"], COMPTE);

    let malformed = server
        .audit_batch_status(reference(&bound, Some("not-a-uuid")))
        .await
        .map(|_| ())
        .expect_err("compte_id must be a UUID");
    assert!(malformed.message.contains("UUID"), "{malformed:?}");
}

#[tokio::test]
async fn an_invalid_or_unstorable_campaign_is_refused_before_anything_runs() {
    let directory = tempfile::tempdir().expect("directory");
    let server = open(&directory.path().join("audits.db"));
    for bad in [
        json!({"urls": []}),
        json!({"urls": [PAGE_A, PAGE_A]}),
        json!({"urls": [PAGE_A], "excluded_pages": [{"url": PAGE_A, "reason": "x"}]}),
        json!({"urls": [PAGE_A], "excluded_pages": [{"url": PAGE_B, "reason": "  "}]}),
        json!({"urls": [PAGE_A], "sampling": {"method": ""}}),
        json!({"urls": ["http://127.0.0.1:8080/"]}),
        json!({"urls": [PAGE_A], "compte_id": "nope"}),
        json!({"urls": [PAGE_A], "webhook": {"url": "https://93.184.216.34/h", "secret": "  "}}),
        json!({"urls": [PAGE_A], "webhook": {"url": "http://93.184.216.34/h", "secret": "s"}}),
        json!({"urls": [PAGE_A], "webhook": {"url": "https://127.0.0.1/h", "secret": "s"}}),
        json!({"urls": [PAGE_A], "webhook": {"url": "https://u:p@93.184.216.34/h", "secret": "s"}}),
    ] {
        server
            .audit_batch_run(run_input(bad.clone()))
            .await
            .map(|_| ())
            .expect_err(&format!("{bad} must be refused"));
    }

    // No durable record, no identifier: the id would be a promise nobody keeps.
    let volatile = server_with_no_storage();
    let refused = volatile
        .audit_batch_run(run_input(json!({"urls": [PAGE_A]})))
        .await
        .map(|_| ())
        .expect_err("no batch storage");
    assert!(refused.message.contains("batch not stored"), "{refused:?}");
}

fn server_with_no_storage() -> ToolServer {
    server(
        Simulated { gate: None },
        Arc::new(NoOpStorageService),
        Arc::new(rgaa_license::LicenseGate::unrestricted()),
    )
}

#[tokio::test]
async fn the_free_tier_cannot_start_a_campaign() {
    use rgaa_license::{GateConfig, LicenseGate, LicenseVerifier, ManualClock, UsageCounter};
    let directory = tempfile::tempdir().expect("directory");
    let clock = Arc::new(ManualClock::new(chrono::Utc::now()));
    let free = Arc::new(LicenseGate::new(
        LicenseVerifier::new(vec![]),
        Arc::new(UsageCounter::in_memory()),
        clock,
        GateConfig::default(),
    ));
    let server = server(
        Simulated { gate: None },
        Arc::new(LocalAuditStorage::new(directory.path().join("audits.db"))),
        free,
    );
    let refused = server
        .audit_batch_run(run_input(json!({"urls": [PAGE_A]})))
        .await
        .map(|_| ())
        .expect_err("the batch feature is not in the free tier");
    assert!(refused.message.contains("audit.batch_run"), "{refused:?}");
}
