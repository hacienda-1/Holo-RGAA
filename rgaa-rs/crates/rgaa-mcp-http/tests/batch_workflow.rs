//! #1038 sur le transport HTTP : la campagne se lance, se suit et se relit par
//! ses trois outils, avec les mêmes données que les appels directs de
//! `rgaa-mcp/tests/batch_workflow.rs` (le transport stdio appelle les mêmes
//! méthodes), et les lectures exigent le jeton comme l'historique d'audits.

use rgaa_mcp::server::{AuditOrchestrationService, LocalAuditStorage};
use rgaa_mcp::{AnalyzeService, GuidedService, McpFailure, RemediationServiceImpl, ToolServer};
use rgaa_mcp_http::{app_with_auth, AppState};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

const TOKEN: &str = "s3cret";
const PAGE_A: &str = "https://93.184.216.34/a";
const PAGE_BROKEN: &str = "https://93.184.216.34/broken";

struct NoAnalyze;

impl AnalyzeService for NoAnalyze {
    fn analyze(
        &self,
        _request: rgaa_obscura::AnalyzeRequest,
    ) -> Pin<
        Box<
            dyn std::future::Future<Output = Result<rgaa_obscura::AnalyzePageResult, McpFailure>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async { Err(McpFailure::unsupported("stub")) })
    }
}

struct NoGuided;

impl GuidedService for NoGuided {
    fn run(
        &self,
        _test: rgaa_obscura::GuidedTest,
    ) -> Pin<
        Box<
            dyn std::future::Future<Output = Result<rgaa_obscura::GuidedRunResult, McpFailure>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async { Err(McpFailure::unsupported("stub")) })
    }
}

/// `/broken` échoue, le reste réussit.
struct Simulated;

impl AuditOrchestrationService for Simulated {
    fn run_audit(
        &self,
        url: &str,
        _config: &rgaa_core::CrawlConfig,
        audit_type: rgaa_core::AuditType,
    ) -> Pin<
        Box<dyn std::future::Future<Output = Result<rgaa_core::AuditResult, String>> + Send + '_>,
    > {
        let url = url.to_owned();
        Box::pin(async move {
            if url.ends_with("/broken") {
                return Err("navigation failed".to_owned());
            }
            let mut audit: rgaa_core::AuditResult = serde_json::from_value(json!({
                "audit_id": "http-audit", "url": url, "navigateur_audit": null,
                "pages": [], "site_criteria": [], "total_criteria": 0, "passed": 0,
                "failed": 0, "na": 0, "overall_compliance": 80.0, "taux_global": 80.0,
                "coverage_percent": 0.0, "automatic_verdict_coverage_percent": 0.0,
                "test_evidence_coverage_percent": 0.0, "verified_compliance_percent": 0.0,
                "etat_conformite": "partielle", "duration_ms": 1, "audit_complete": false,
                "audit_type": "complet", "domain_observations": []
            }))
            .map_err(|e| e.to_string())?;
            audit.audit_type = audit_type;
            Ok(audit)
        })
    }
}

fn tool_server(directory: &std::path::Path) -> ToolServer {
    ToolServer::new(
        Arc::new(NoAnalyze),
        Arc::new(RemediationServiceImpl::default()),
        Arc::new(NoGuided),
        Arc::new(Simulated),
        Arc::new(LocalAuditStorage::new(directory.join("audits.db"))),
    )
    .with_license(Arc::new(rgaa_license::LicenseGate::unrestricted()))
}

async fn spawn(directory: &std::path::Path) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let app = app_with_auth(AppState::new(tool_server(directory)), None, Some(TOKEN));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (addr, handle)
}

async fn call(
    addr: SocketAddr,
    token: Option<&str>,
    name: &str,
    arguments: Value,
) -> (reqwest::StatusCode, Value) {
    let request = reqwest::Client::new()
        .post(format!("http://{addr}/mcp"))
        .json(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}
        }));
    let request = match token {
        Some(token) => request.bearer_auth(token),
        None => request,
    };
    let response = request.send().await.expect("post");
    let status = response.status();
    (status, response.json().await.expect("json"))
}

#[tokio::test]
async fn a_campaign_is_run_followed_and_read_over_http() {
    let directory = tempfile::tempdir().expect("directory");
    let (addr, handle) = spawn(directory.path()).await;

    let (status, run) = call(
        addr,
        Some(TOKEN),
        "audit.batch_run",
        json!({"urls": [PAGE_A, PAGE_BROKEN]}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{run}");
    let batch_id = run["result"]["structuredContent"]["batch_id"]
        .as_str()
        .expect("stable id")
        .to_owned();

    let mut state = Value::Null;
    for _ in 0..500 {
        let (_, status) = call(
            addr,
            Some(TOKEN),
            "audit.batch_status",
            json!({"batch_id": batch_id}),
        )
        .await;
        state = status["result"]["structuredContent"].clone();
        if state["state"] != "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(state["state"], "completed", "{state}");
    assert_eq!(state["failed"], 1);

    let (_, result) = call(
        addr,
        Some(TOKEN),
        "audit.batch_result",
        json!({"batch_id": batch_id}),
    )
    .await;
    let result = &result["result"]["structuredContent"];
    assert_eq!(result["campaign_id"], batch_id);
    assert_eq!(result["declaration_allowed"], false);
    assert_eq!(result["completion_status"], "incomplete");

    // stdio dispatches to these very methods: a second server over the same
    // store answers byte for byte what HTTP answered.
    let stdio = tool_server(directory.path());
    let reference = |compte_id| {
        rmcp::handler::server::wrapper::Parameters(rgaa_mcp::BatchRefInput {
            batch_id: batch_id.clone(),
            compte_id,
        })
    };
    assert_eq!(
        stdio
            .audit_batch_result(reference(None))
            .await
            .expect("stdio result")
            .0,
        *result
    );
    assert_eq!(
        stdio
            .audit_batch_status(reference(None))
            .await
            .expect("stdio status")
            .0,
        state
    );

    handle.abort();
}

#[tokio::test]
async fn reading_a_campaign_requires_the_token_and_the_tools_are_discoverable() {
    let directory = tempfile::tempdir().expect("directory");
    let (addr, handle) = spawn(directory.path()).await;

    for name in ["audit.batch_status", "audit.batch_result"] {
        let (status, body) = call(addr, None, name, json!({"batch_id": "x"})).await;
        assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED, "{name}");
        assert!(body.get("result").is_none());
    }

    let listed: Value = reqwest::Client::new()
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(TOKEN)
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .send()
        .await
        .expect("post")
        .json()
        .await
        .expect("json");
    let tools = listed["result"]["tools"].as_array().expect("tools");
    for name in [
        "audit.batch_run",
        "audit.batch_status",
        "audit.batch_result",
    ] {
        let tool = tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("{name} not listed"));
        assert!(tool["inputSchema"]["properties"].is_object(), "{name}");
    }
    handle.abort();
}
