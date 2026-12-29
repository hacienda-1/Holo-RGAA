//! HTTP transport seams for rgaa-mcp-http (ticket #159):
//! POST /mcp JSON-RPC, GET /mcp/events SSE, CORS.

use futures::StreamExt;
use rgaa_mcp::{
    AnalyzeService, GuidedService, McpFailure, NoOpStorageService, OrchestrationService,
    RemediationServiceImpl, ToolServer,
};
use rgaa_mcp_http::{app, app_with_cors, serve_until, AppState};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

struct StubAnalyze {
    delay: Duration,
    started: Option<Arc<tokio::sync::Notify>>,
}

impl AnalyzeService for StubAnalyze {
    fn analyze(
        &self,
        request: rgaa_obscura::AnalyzeRequest,
    ) -> Pin<
        Box<
            dyn std::future::Future<Output = Result<rgaa_obscura::AnalyzePageResult, McpFailure>>
                + Send
                + '_,
        >,
    > {
        let started = self.started.clone();
        Box::pin(async move {
            if let Some(started) = started {
                started.notify_one();
            }
            tokio::time::sleep(self.delay).await;
            Ok(rgaa_obscura::AnalyzePageResult {
                url: request.url.clone(),
                final_url: Some(request.url),
                findings: Vec::new(),
                evidence: Vec::new(),
                errors: Vec::new(),
                completed: true,
                duration_ms: 1,
                igt: None,
                obscura_version: None,
                network: None,
            })
        })
    }
}

struct StubGuided;

impl GuidedService for StubGuided {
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
        Box::pin(async { Err(McpFailure::unsupported("guided stub")) })
    }
}

fn test_server(delay: Duration) -> ToolServer {
    test_server_with_signal(delay, None)
}

fn test_server_with_signal(
    delay: Duration,
    started: Option<Arc<tokio::sync::Notify>>,
) -> ToolServer {
    ToolServer::new(
        Arc::new(StubAnalyze { delay, started }),
        Arc::new(RemediationServiceImpl::default()),
        Arc::new(StubGuided),
        Arc::new(OrchestrationService::new()),
        Arc::new(NoOpStorageService),
    )
    .with_license(Arc::new(rgaa_license::LicenseGate::unrestricted()))
}

async fn spawn(delay: Duration) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let state = AppState::new(test_server(delay));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app(state)).await;
    });
    (addr, handle)
}

async fn rpc(addr: SocketAddr, body: serde_json::Value) -> serde_json::Value {
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{addr}/mcp"))
        .header("x-rgaa-confirm-write", "true")
        .json(&body)
        .send()
        .await
        .expect("post")
        .error_for_status()
        .expect("status")
        .json::<serde_json::Value>()
        .await
        .expect("json");
    resp
}

#[tokio::test]
async fn tools_list_returns_every_registered_tool() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let resp = rpc(
        addr,
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    )
    .await;
    let tools = resp["result"]["tools"].as_array().expect("tools array");
    let mut names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    names.sort_unstable();
    let mut expected: Vec<&str> = rgaa_mcp::ToolServer::tool_names().to_vec();
    expected.sort_unstable();
    assert_eq!(names, expected);
    // #1035 : only canonical names are discoverable.
    assert!(names.contains(&"a11y.analyze") && !names.contains(&"analyze"));
    for (alias, _) in rgaa_mcp::groups::LEGACY_ALIASES {
        assert!(!names.contains(alias), "alias {alias} listed");
    }
    assert!(tools[0]["inputSchema"].is_object());
}

#[tokio::test]
async fn capability_profile_filters_http_listing_and_calls() {
    let state = AppState::new(
        test_server(Duration::ZERO)
            .with_capability_profile(rgaa_mcp::registry::CapabilityProfile::Minimal),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app(state)).await;
    });

    let listed = rpc(
        addr,
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    )
    .await;
    let names: Vec<_> = listed["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert!(names.contains(&"a11y.analyze"));
    assert!(!names.contains(&"seo.evaluate") && !names.contains(&"compte.creer_compte_client"));

    let refused = rpc(addr, serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"compte.creer_compte_client","arguments":{}}})).await;
    assert!(refused["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .contains("capability profile"));
}

#[tokio::test]
async fn eaa_profile_and_requirement_are_readable_over_http() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let profile = rpc(
        addr,
        serde_json::json!({
            "jsonrpc":"2.0","id":2,"method":"tools/call",
            "params":{"name":"eaa.get_profile","arguments":{}}
        }),
    )
    .await;
    assert_eq!(
        profile["result"]["structuredContent"]["profile"]["status"],
        "draft"
    );
    assert_eq!(
        profile["result"]["structuredContent"]["profile"]["dossier_output_allowed"],
        false
    );
    assert!(profile["result"]["structuredContent"]["sources"].is_array());

    let requirement = rpc(
        addr,
        serde_json::json!({
            "jsonrpc":"2.0","id":3,"method":"tools/call",
            "params":{"name":"eaa.get_requirement","arguments":{"requirement_id":"eaa:annex-i-iii-c"}}
        }),
    )
    .await;
    let structured = &requirement["result"]["structuredContent"];
    assert_eq!(structured["requirement"]["id"], "eaa:annex-i-iii-c");
    assert!(structured["business_controls"].is_array());
    assert_eq!(
        structured["conformity_or_presumption_status"],
        "not_assessed"
    );
}

/// The HTTP transport dispatches tools through a hand-written match, so a tool
/// registered on `ToolServer` is still unreachable here until an arm is added.
/// `tools/list` advertising it is not evidence that calling it works — this test
/// is.
#[tokio::test]
async fn lint_static_is_callable_over_http_and_not_only_listed() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let resp = rpc(
        addr,
        serde_json::json!({
            "jsonrpc":"2.0","id":7,"method":"tools/call",
            "params":{"name":"lint_static","arguments":{
                "profile":"wcag-2.1-aa",
                "sources":[{"path":"widget.tsx","content":"<div><img src={u} /></div>"}]
            }}
        }),
    )
    .await;
    let structured = &resp["result"]["structuredContent"];
    assert_eq!(structured["error_count"], 1);
    let finding = &structured["findings"][0];
    assert_eq!(finding["rule"], "img-alt");
    assert_eq!(finding["file"], "widget.tsx");
    assert_eq!(finding["line"], 1);
    assert_eq!(finding["references"][0]["framework"], "WCAG 2.1 AA");
    assert!(finding["fix_hint"]["suggestion"].is_string());
}

#[tokio::test]
async fn compte_report_integrity_tool_is_dispatched_over_http() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let resp = rpc(addr, serde_json::json!({
        "jsonrpc":"2.0","id":11,"method":"tools/call",
        "params":{"name":"compte.verifier_rapport","arguments":{
            "compte_id":"pas-un-uuid","rapport":"bad","empreinte_attendue":"bad","opportunites":[]
        }}
    })).await;
    assert!(resp["error"].is_object());
    assert!(!resp["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .contains("unknown tool"));
}

#[tokio::test]
async fn lint_static_reports_an_oversized_inline_label_as_invalid_params() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let resp = rpc(
        addr,
        serde_json::json!({
            "jsonrpc":"2.0","id":9,"method":"tools/call",
            "params":{"name":"lint_static","arguments":{
                "sources":[{"path":format!("{}.html", "x".repeat(4096)), "content":"<img>"}]
            }}
        }),
    )
    .await;
    assert_eq!(resp["error"]["code"], -32602);
    assert_eq!(
        resp["error"]["message"],
        "INVALID_INPUT: inline source label exceeds the 4096 byte limit"
    );
    assert!(resp.get("result").is_none());
}

/// An unusable request must come back as a JSON-RPC error, not as an empty
/// report that reads like a clean file.
#[tokio::test]
async fn lint_static_rejects_a_request_with_no_sources() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let resp = rpc(
        addr,
        serde_json::json!({
            "jsonrpc":"2.0","id":8,"method":"tools/call",
            "params":{"name":"lint_static","arguments":{}}
        }),
    )
    .await;
    assert!(resp["error"].is_object(), "{resp}");
}

#[tokio::test]
async fn compte_tool_is_dispatched_over_http_and_rejects_unknown_input() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let resp = rpc(
        addr,
        serde_json::json!({
            "jsonrpc":"2.0","id":9,"method":"tools/call",
            "params":{"name":"compte_create","arguments":{"nom":"Agence","unexpected":true}}
        }),
    )
    .await;
    assert!(
        resp["error"].is_object(),
        "unknown field must fail before network access: {resp}"
    );
}

#[tokio::test]

async fn compte_demander_validation_is_dispatched_over_http() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let resp = rpc(
        addr,
        serde_json::json!({
            "jsonrpc":"2.0","id":10,"method":"tools/call",
            "params":{"name":"compte_demander_validation","arguments":{
                "compte_id":"pas-un-uuid","cible":"c","audit_id":"audit","opportunites":[],"rapport":"r","empreinte_attendue":"e","motif":"m"
            }}
        }),
    )
    .await;
    let message = resp["error"]["message"].as_str().unwrap_or_default();
    assert!(
        resp["error"].is_object() && message.contains("invalid account identifier"),
        "must reach the handler and fail on the account id: {resp}"
    );
}

#[tokio::test]
async fn recherche_tool_rejects_agent_supplied_price_status_and_validation_over_http() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let base = serde_json::json!({
        "compte_id": "00000000-0000-0000-0000-000000000001",
        "description": "site vitrine",
        "marche": "FR",
        "langue": "fr",
        "pages": 10,
        "requetes": 100,
    });
    // #753/D11 : aucun champ prix, statut ou validation fourni par l'agent
    // n'est accepté, y compris sur le transport HTTP (pas seulement au DTO).
    for (champ, valeur) in [
        ("prix", serde_json::json!(1)),
        ("cout_par_page", serde_json::json!(0.5)),
        ("statut", serde_json::json!("approved")),
        ("validation", serde_json::json!(true)),
        ("approuve", serde_json::json!(true)),
    ] {
        let mut arguments = base.clone();
        arguments
            .as_object_mut()
            .expect("objet")
            .insert(champ.into(), valeur);
        let resp = rpc(
            addr,
            serde_json::json!({
                "jsonrpc":"2.0","id":9,"method":"tools/call",
                "params":{"name":"compte_proposer_recherche","arguments":arguments}
            }),
        )
        .await;
        assert!(
            resp["error"].is_object(),
            "le champ {champ} doit être refusé sur le fil : {resp}"
        );
    }
}

#[tokio::test]
async fn validation_request_reaches_the_http_handler() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let response = rpc(addr, serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "compte_demander_validation", "arguments": {
            "compte_id": "00000000-0000-0000-0000-000000000001", "cible": "", "audit_id":"audit", "opportunites":[], "rapport":"report", "empreinte_attendue": "hash", "motif": "test"
        }}
    })).await;
    assert!(
        response["error"]["message"]
            .as_str()
            .unwrap()
            .contains("validation request fields must not be empty"),
        "{response}"
    );
}

#[tokio::test]
async fn call_list_criteria_returns_106_criteria() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let resp = rpc(
        addr,
        serde_json::json!({
            "jsonrpc":"2.0","id":2,"method":"tools/call",
            "params":{"name":"list_criteria","arguments":{}}
        }),
    )
    .await;
    let criteria = resp["result"]["structuredContent"]["criteria"]
        .as_array()
        .expect("criteria");
    assert_eq!(criteria.len(), 106);
    assert_eq!(resp["result"]["isError"], serde_json::json!(false));
}

#[tokio::test]
async fn invalid_json_body_returns_parse_error() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{addr}/mcp"))
        .header("content-type", "application/json")
        .body("{not json")
        .send()
        .await
        .expect("post");
    // HTTP 200 with JSON-RPC error envelope, or 4xx — both acceptable;
    // what matters is a parse-error code surfaces.
    let body: serde_json::Value = resp.json().await.expect("json");
    let code = body["error"]["code"].as_i64().unwrap_or(0);
    assert_eq!(code, -32700, "expected PARSE_ERROR, got {body}");
}

#[tokio::test]
async fn unknown_method_returns_method_not_found() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let resp = rpc(
        addr,
        serde_json::json!({"jsonrpc":"2.0","id":3,"method":"no/such"}),
    )
    .await;
    assert_eq!(resp["error"]["code"], serde_json::json!(-32601));
}

/// With no allowlist configured, an unknown origin gets no CORS grant.
///
/// This used to assert the opposite — that any origin was allowed. That
/// default is what let a page open in the user's browser POST to the MCP
/// endpoint and drive `tools/call`, so the expectation is inverted rather
/// than the behaviour restored.
#[tokio::test]
async fn cors_denies_an_unconfigured_origin() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{addr}/mcp"))
        .header("origin", "https://plugin.example")
        .json(&serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
        .send()
        .await
        .expect("post");
    let acao = resp
        .headers()
        .get("access-control-allow-origin")
        .map(|v| v.to_str().unwrap_or("").to_string());
    assert!(
        acao.is_none(),
        "an unconfigured origin was granted CORS access: {acao:?}"
    );
}

#[tokio::test]
async fn sse_emits_progress_during_analyze() {
    let (addr, _h) = spawn(Duration::from_millis(300)).await;
    let client = reqwest::Client::new();

    let sse = client
        .get(format!("http://{addr}/mcp/events"))
        .header("accept", "text/event-stream")
        .send()
        .await
        .expect("sse connect");
    assert_eq!(sse.status().as_u16(), 200);
    let mut stream = sse.bytes_stream();

    let call = tokio::spawn({
        let body = serde_json::json!({
            "jsonrpc":"2.0","id":9,"method":"tools/call",
            "params":{"name":"analyze","arguments":{"url":"https://1.1.1.1"}}
        });
        async move {
            let client = reqwest::Client::new();
            client
                .post(format!("http://{addr}/mcp"))
                .json(&body)
                .send()
                .await
                .expect("analyze post")
                .json::<serde_json::Value>()
                .await
                .expect("analyze json")
        }
    });

    let mut buf = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !buf.contains("tool_completed") {
        let chunk = tokio::time::timeout_at(deadline, stream.next())
            .await
            .expect("sse timeout")
            .expect("sse stream ended early")
            .expect("sse chunk");
        buf.push_str(&String::from_utf8_lossy(&chunk));
        assert!(
            buf.len() < 64 * 1024,
            "SSE buffer runaway: {}",
            &buf[..buf.len().min(500)]
        );
    }
    assert!(buf.contains("tool_started"), "missing tool_started: {buf}");
    assert!(buf.contains("analyze"), "missing tool name: {buf}");

    let resp = call.await.expect("join");
    assert_eq!(
        resp["result"]["structuredContent"]["url"],
        serde_json::json!("https://1.1.1.1")
    );
}

/// `tools/list` is generated by the macro router but `tools/call` dispatches
/// through a hand-written match, so a tool can be advertised over HTTP and
/// still be unreachable. This exercises the second half for `source_map`.
#[tokio::test]
async fn call_source_map_maps_a_finding_over_http() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let root = format!(
        "{}/../rgaa-mcp/tests/fixtures/source_map/vanilla-site",
        env!("CARGO_MANIFEST_DIR")
    );
    // `source_root` is confined to RGAA_SOURCE_MAP_ROOTS, defaulting to the
    // working directory — which for this test binary is the mcp-http crate,
    // not the sibling crate holding the fixtures. An operator running the
    // server from somewhere other than the project they are auditing has to
    // set this too, so the test configures it the way a deployment would
    // rather than widening the default.
    std::env::set_var("RGAA_SOURCE_MAP_ROOTS", &root);
    let resp = rpc(
        addr,
        serde_json::json!({
            "jsonrpc":"2.0","id":11,"method":"tools/call",
            "params":{"name":"source_map","arguments":{
                "source_root": root,
                "findings":[
                    {"id":"a","html":"<img src=\"/img/logo-mairie.svg\" alt=\"Mairie de Villeneuve\">"},
                    {"id":"b","selector":"body > main > div:nth-child(2) > span"}
                ]
            }}
        }),
    )
    .await;
    let structured = &resp["result"]["structuredContent"];
    assert_eq!(resp["result"]["isError"], serde_json::json!(false));
    assert_eq!(
        structured["mapped"][0]["source_location"]["file"],
        serde_json::json!("index.html")
    );
    assert_eq!(
        structured["mapped"][0]["source_location"]["line"],
        serde_json::json!(9)
    );
    assert_eq!(
        structured["unmappable"][0]["reason"],
        serde_json::json!("no_distinguishing_literal")
    );
}

/// A tool that is only registered on the stdio router is invisible here: the
/// HTTP transport dispatches `tools/call` through its own hand-written
/// `match`, so a new arm is what actually makes it reachable.
#[tokio::test]
async fn verify_fix_is_reachable_over_the_http_transport() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let reference = serde_json::json!({
        "schema_version": "1.0",
        "audit_id": "audit-ref",
        "url": "https://1.1.1.1",
        "config": {"max_pages": 50, "max_depth": 5, "respect_robots": true, "sample_mode": false},
        "pages": [],
        "findings": [{
            "id": "f-alt",
            "rule": "image-alt",
            "criterion_id": "1.1",
            "url": "https://1.1.1.1",
            "target": "#hero img",
            "component_path": null,
            "evidence": [],
            "status": "fail",
            "severity": null,
            "description": null,
            "remediation": null
        }],
        "checkpoints": [],
        "summary": {"total_pages": 0, "completed_pages": 0, "total_findings": 1,
                    "passed": 0, "failed": 1, "needs_review": 0, "na": 0, "errors": 0}
    });
    let resp = rpc(
        addr,
        serde_json::json!({
            "jsonrpc":"2.0","id":9,"method":"tools/call",
            "params":{"name":"verify_fix","arguments":{
                "reference_audit": reference,
                "files": [{"path": "src/Hero.tsx", "url": "https://1.1.1.1"}]
            }}
        }),
    )
    .await;
    assert_eq!(
        resp["result"]["isError"],
        serde_json::json!(false),
        "{resp}"
    );
    let content = &resp["result"]["structuredContent"];
    // The stub analyzer reports nothing, so the reference finding is gone.
    assert_eq!(
        content["fixed"][0]["finding"]["id"],
        serde_json::json!("f-alt"),
        "{content}"
    );
    assert!(content["remaining"].as_array().unwrap().is_empty());
    assert!(content["new"].as_array().unwrap().is_empty());
}

/// Starts the server with a caller-triggered shutdown instead of a signal.
/// Returns the address, the trigger, and the join handle for the serve loop.
async fn spawn_with_shutdown(
    delay: Duration,
) -> (
    SocketAddr,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<std::io::Result<()>>,
    Arc<tokio::sync::Notify>,
) {
    let started = Arc::new(tokio::sync::Notify::new());
    let state = AppState::new(test_server_with_signal(delay, Some(Arc::clone(&started))));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (trigger, wait) = tokio::sync::oneshot::channel::<()>();
    let stopping = state.clone();
    let router = app_with_cors(state, None);
    let handle = tokio::spawn(async move {
        serve_until(listener, router, async move {
            let _ = wait.await;
            stopping.begin_shutdown();
        })
        .await
    });
    (addr, trigger, handle, started)
}

#[tokio::test]
async fn health_reports_a_status_and_the_server_version() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let resp = reqwest::get(format!("http://{addr}/health"))
        .await
        .expect("get /health");
    assert_eq!(resp.status().as_u16(), 200);
    let body: serde_json::Value = resp.json().await.expect("json");
    assert_eq!(body["status"], serde_json::json!("ok"));
    assert_eq!(
        body["version"],
        serde_json::json!(env!("CARGO_PKG_VERSION")),
        "version must be the built binary's, not a hardcoded string"
    );
}

/// An open SSE stream never completes on its own, so before the streams were
/// wired to the shutdown flag a single attached client held the drain — and
/// the process — open indefinitely.
#[tokio::test]
async fn an_attached_sse_client_does_not_block_the_drain() {
    let (addr, trigger, server, _) = spawn_with_shutdown(Duration::ZERO).await;

    let sse = reqwest::Client::new()
        .get(format!("http://{addr}/mcp/events"))
        .header("accept", "text/event-stream")
        .send()
        .await
        .expect("sse connect");
    assert_eq!(sse.status().as_u16(), 200);
    let _stream = sse.bytes_stream();

    trigger.send(()).expect("trigger shutdown");
    let served = tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("an open SSE stream kept the server from shutting down")
        .expect("join server");
    assert!(served.is_ok(), "serve loop errored: {served:?}");
}

/// The drain is the whole point of handling SIGTERM: a plain exit would cut
/// the connection of whoever is mid-audit and lose the result.
#[tokio::test]
async fn shutdown_waits_for_an_in_flight_tool_call_to_answer() {
    let (addr, trigger, server, started) = spawn_with_shutdown(Duration::from_millis(800)).await;

    let call = tokio::spawn(async move {
        rpc(
            addr,
            serde_json::json!({
                "jsonrpc":"2.0","id":11,"method":"tools/call",
                "params":{"name":"analyze","arguments":{"url":"https://8.8.8.8"}}
            }),
        )
        .await
    });

    tokio::time::timeout(Duration::from_secs(5), started.notified())
        .await
        .expect("request reached the delayed analyze handler");
    trigger.send(()).expect("trigger shutdown");
    assert!(
        !server.is_finished(),
        "server returned before the in-flight call could answer"
    );

    let resp = call.await.expect("join call");
    assert_eq!(
        resp["result"]["structuredContent"]["url"],
        serde_json::json!("https://8.8.8.8"),
        "the in-flight call was cut off by shutdown"
    );

    let served = tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("server did not return after the drain")
        .expect("join server");
    assert!(served.is_ok(), "serve loop errored: {served:?}");
}

/// Issue #198: request-side authorization.
///
/// CORS decides what a browser may *read*; it does not decide what the
/// server *runs*. A simple cross-origin `text/plain` POST skips preflight
/// entirely, so before this guard an attacking page could make the server
/// run `analyze` against a URL of its choosing and only lose the response.
mod request_side_authorization {
    use super::{test_server, Duration};
    use rgaa_mcp_http::{app_with_auth, AppState};
    use std::net::SocketAddr;

    /// Starts a server with an explicit allowlist and token, rather than the
    /// environment-derived ones `spawn` uses, so each case states its own
    /// configuration instead of depending on ambient variables.
    pub(super) async fn spawn_guarded(
        origins: Option<&str>,
        token: Option<&str>,
    ) -> (SocketAddr, tokio::task::JoinHandle<()>) {
        let state = AppState::new(test_server(Duration::ZERO));
        let app = app_with_auth(state, origins, token);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (addr, handle)
    }

    /// A `tools/call` for `list_criteria` — the cheapest tool that needs no
    /// arguments, so a refused request is refused by the guard and not by
    /// argument validation.
    fn tools_call() -> serde_json::Value {
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "list_criteria", "arguments": {}}
        })
    }

    /// The attack from the issue, verbatim: a browser-simple POST that needs
    /// no preflight. It must be refused *before* the tool runs.
    #[tokio::test]
    async fn a_simple_text_plain_post_from_an_unknown_origin_does_not_run_the_tool() {
        let (addr, _h) = spawn_guarded(Some("https://plugin.example"), None).await;
        let resp = reqwest::Client::new()
            .post(format!("http://{addr}/mcp"))
            .header("origin", "https://evil.example")
            .header("content-type", "text/plain;charset=UTF-8")
            .body(tools_call().to_string())
            .send()
            .await
            .expect("post");
        assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);
        let body: serde_json::Value = resp.json().await.expect("json body");
        assert!(
            body.get("error").is_some(),
            "a refusal must still be readable as JSON-RPC: {body}"
        );
        assert!(
            body.get("result").is_none(),
            "the tool must not have run: {body}"
        );
    }

    #[tokio::test]
    async fn an_allowlisted_origin_still_reaches_its_tool() {
        let (addr, _h) = spawn_guarded(Some("https://plugin.example"), None).await;
        let resp = reqwest::Client::new()
            .post(format!("http://{addr}/mcp"))
            .header("origin", "https://plugin.example")
            .json(&tools_call())
            .send()
            .await
            .expect("post");
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let body: serde_json::Value = resp.json().await.expect("json body");
        assert!(body["result"]["structuredContent"]["criteria"].is_array());
    }

    /// A direct client (CLI, curl, another service) sends no `Origin`. It
    /// was never constrained by CORS and must keep working when no token is
    /// configured, or this change breaks every existing deployment.
    #[tokio::test]
    async fn a_direct_client_with_no_origin_keeps_working() {
        let (addr, _h) = spawn_guarded(None, None).await;
        let resp = reqwest::Client::new()
            .post(format!("http://{addr}/mcp"))
            .json(&tools_call())
            .send()
            .await
            .expect("post");
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
    }

    #[tokio::test]
    async fn a_configured_token_is_required_and_sufficient() {
        let (addr, _h) = spawn_guarded(None, Some("s3cret")).await;
        let client = reqwest::Client::new();

        let refused = client
            .post(format!("http://{addr}/mcp"))
            .json(&tools_call())
            .send()
            .await
            .expect("post");
        assert_eq!(refused.status(), reqwest::StatusCode::UNAUTHORIZED);

        let wrong = client
            .post(format!("http://{addr}/mcp"))
            .header("authorization", "Bearer nope")
            .json(&tools_call())
            .send()
            .await
            .expect("post");
        assert_eq!(wrong.status(), reqwest::StatusCode::UNAUTHORIZED);

        let accepted = client
            .post(format!("http://{addr}/mcp"))
            .header("authorization", "Bearer s3cret")
            .json(&tools_call())
            .send()
            .await
            .expect("post");
        assert_eq!(accepted.status(), reqwest::StatusCode::OK);
    }

    #[tokio::test]
    async fn audit_history_requires_a_configured_and_verified_token() {
        let client = reqwest::Client::new();
        let cases = [
            (None, None, reqwest::StatusCode::UNAUTHORIZED),
            (Some("   "), Some(""), reqwest::StatusCode::UNAUTHORIZED),
            (Some("s3cret"), None, reqwest::StatusCode::UNAUTHORIZED),
            (
                Some("s3cret"),
                Some("wrong"),
                reqwest::StatusCode::UNAUTHORIZED,
            ),
            (Some("s3cret"), Some("s3cret"), reqwest::StatusCode::OK),
        ];
        for (configured, presented, expected) in cases {
            let (addr, handle) = spawn_guarded(None, configured).await;
            for (name, arguments, lists_history) in [
                ("a11y.list_audits", serde_json::json!({}), true),
                ("list_audits", serde_json::json!({}), true),
                (
                    "a11y.get_audit_result",
                    serde_json::json!({"audit_id": "fixture"}),
                    false,
                ),
                (
                    "get_audit_result",
                    serde_json::json!({"audit_id": "fixture"}),
                    false,
                ),
                // Lit l'historique comme `get_audit_result` (#451).
                (
                    "a11y.reaudit",
                    serde_json::json!({"audit_id": "fixture"}),
                    false,
                ),
            ] {
                let request = client
                    .post(format!("http://{addr}/mcp"))
                    .json(&serde_json::json!({
                        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                        "params": {"name": name, "arguments": arguments}
                    }));
                let request = match presented {
                    Some(token) => request.bearer_auth(token),
                    None => request,
                };
                let response = request.send().await.expect("post");
                assert_eq!(response.status(), expected, "{name}");
                let body: serde_json::Value = response.json().await.expect("json");
                if expected == reqwest::StatusCode::UNAUTHORIZED {
                    assert!(body.get("result").is_none());
                    assert!(body["error"]["message"].is_string());
                } else if lists_history {
                    // NoOpStorageService reports a storage error for list calls.
                    assert!(
                        body["error"]["message"].as_str().is_some_and(|message| {
                            message.contains("no audit storage is configured")
                        }),
                        "{name}: {body}"
                    );
                } else if name == "a11y.reaudit" {
                    assert!(
                        body["error"]["message"]
                            .as_str()
                            .is_some_and(|message| message.contains("audit introuvable")),
                        "{name}: {body}"
                    );
                } else {
                    assert_eq!(
                        body["result"].get("structuredContent"),
                        Some(&serde_json::Value::Null),
                        "{name}: {body}"
                    );
                }
            }
            handle.abort();
        }
    }

    /// Validating the sample appends a decision to an audit: same guard as the history.
    #[tokio::test]
    async fn validating_the_sample_requires_the_token() {
        let (addr, handle) = spawn_guarded(None, Some("s3cret")).await;
        let response = reqwest::Client::new()
            .post(format!("http://{addr}/mcp"))
            .json(&serde_json::json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "a11y.valider_echantillon", "arguments": {
                    "audit_id": "fixture", "decision": "accepter", "auteur": "a"
                }}
            }))
            .send()
            .await
            .expect("post");
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: serde_json::Value = response.json().await.expect("json");
        assert!(body.get("result").is_none(), "{body}");
        handle.abort();
    }

    #[tokio::test]
    async fn validating_the_sample_requires_authentication_without_a_server_token() {
        let (addr, handle) = spawn_guarded(None, None).await;
        let response = reqwest::Client::new()
            .post(format!("http://{addr}/mcp"))
            .json(&serde_json::json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "a11y.valider_echantillon", "arguments": {
                    "audit_id": "fixture", "decision": "accepter", "auteur": "a"
                }}
            }))
            .send()
            .await
            .expect("post");
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        handle.abort();
    }

    /// The SSE stream leaks audit progress, so it is behind the same guard
    /// as the JSON-RPC endpoint rather than open beside it.
    #[tokio::test]
    async fn the_event_stream_is_guarded_too() {
        let (addr, _h) = spawn_guarded(None, Some("s3cret")).await;
        let resp = reqwest::Client::new()
            .get(format!("http://{addr}/mcp/events"))
            .send()
            .await
            .expect("get");
        assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    }

    /// `/health` stays open: a supervisor must be able to tell the process
    /// is alive without being handed a credential.
    #[tokio::test]
    async fn health_stays_reachable_without_a_credential() {
        let (addr, _h) = spawn_guarded(Some("https://plugin.example"), Some("s3cret")).await;
        let resp = reqwest::Client::new()
            .get(format!("http://{addr}/health"))
            .send()
            .await
            .expect("get");
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
    }
}

/// The HTTP tool dispatch is hand-written while `tools/list` comes from the
/// `#[tool_router]` macro, so the two can drift: a tool added to `rgaa-mcp`
/// is advertised over HTTP and then fails when called, with the mismatch
/// visible only to whoever calls it. All nine line up today; this keeps it
/// that way.
#[tokio::test]
async fn every_advertised_tool_has_a_dispatch_arm() {
    let token = "dispatch-test-token";
    let (addr, _h) = request_side_authorization::spawn_guarded(None, Some(token)).await;
    let client = reqwest::Client::new();
    let rpc = |body: serde_json::Value| {
        client
            .post(format!("http://{addr}/mcp"))
            .bearer_auth(token)
            .header("x-rgaa-confirm-write", "true")
            .json(&body)
    };
    let listed: serde_json::Value =
        rpc(serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
            .send()
            .await
            .expect("post")
            .error_for_status()
            .expect("status")
            .json()
            .await
            .expect("json");
    let names: Vec<String> = listed["result"]["tools"]
        .as_array()
        .expect("tools/list must return an array")
        .iter()
        .map(|t| t["name"].as_str().expect("tool name").to_string())
        .collect();
    assert!(!names.is_empty(), "tools/list returned nothing to check");

    for name in names {
        // Empty arguments: most tools reject them, and that is fine. What
        // this asserts is only that the dispatch *recognises* the name —
        // "invalid arguments for X" means the arm exists and ran, whereas
        // "unknown tool: X" means it was advertised and never wired.
        let response: serde_json::Value = rpc(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": name, "arguments": {}}
        }))
        .send()
        .await
        .expect("post")
        .error_for_status()
        .expect("status")
        .json()
        .await
        .expect("json");

        let message = response["error"]["message"].as_str().unwrap_or_default();
        assert!(
            !message.contains("unknown tool"),
            "`{name}` is advertised by tools/list but has no arm in call_tool, \
             so every HTTP caller that believes the tool list gets an error: {message}"
        );
    }
}

/// Les outils d'écriture de compte exigent l'en-tête de confirmation explicite.
#[tokio::test]
async fn account_write_tools_require_the_confirmation_header() {
    let (addr, _h) = spawn(Duration::ZERO).await;
    let body = serde_json::json!({
        "jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"compte_create","arguments":{"nom":"Agence"}}
    });
    let sans = reqwest::Client::new()
        .post(format!("http://{addr}/mcp"))
        .json(&body)
        .send()
        .await
        .expect("post");
    assert_eq!(sans.status(), reqwest::StatusCode::PRECONDITION_REQUIRED);
}
