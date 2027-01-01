//! Per-tool licence check on the stdio path (#87): the tool server itself
//! refuses, with no HTTP layer involved. Every gate is built here with an
//! injected clock and in-memory counter: no env, no files, no network.

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use rgaa_license::{
    Denial, Feature, GateConfig, LicenseClaims, LicenseFile, LicenseGate, LicenseIssuer,
    LicenseVerifier, ManualClock, Tier, UsageCounter,
};
use rgaa_mcp::{
    tool_license, AnalyzeRequest, AnalyzeService, GuidedService, McpFailure, NoOpStorageService,
    OrchestrationService, RemediationServiceImpl, ToolLicense, ToolServer,
};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::ServiceExt;
use serde_json::{json, Value};
use std::pin::Pin;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

struct PanickingAnalyze;

impl AnalyzeService for PanickingAnalyze {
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
        panic!("a refused call must not reach the analyzer")
    }
}

struct PanickingGuided;

impl GuidedService for PanickingGuided {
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
        panic!("a refused call must not reach the guided runner")
    }
}

/// An unlicensed (Free) gate. `enforce_quota` as given.
fn free_gate(enforce_quota: bool) -> Arc<LicenseGate> {
    let clock = Arc::new(ManualClock::new(
        Utc.with_ymd_and_hms(2026, 11, 19, 12, 0, 0).unwrap(),
    ));
    Arc::new(LicenseGate::new(
        LicenseVerifier::new(vec![]),
        Arc::new(UsageCounter::in_memory()),
        clock,
        GateConfig {
            enforce_quota,
            upgrade_url: Some("https://example.test/upgrade".into()),
            ..GateConfig::default()
        },
    ))
}

fn server(gate: Arc<LicenseGate>) -> ToolServer {
    ToolServer::new(
        Arc::new(PanickingAnalyze),
        Arc::new(RemediationServiceImpl::default()),
        Arc::new(PanickingGuided),
        Arc::new(OrchestrationService::new()),
        Arc::new(NoOpStorageService),
    )
    .with_license(gate)
}

#[test]
fn default_group_discovery_uses_the_license() {
    let server = server(free_gate(false));
    let names = server.available_tool_names();
    assert!(names.contains(&"a11y.analyze"));
    assert!(!names.contains(&"compte.auditer_compte_client"));
}

fn lint_request() -> rgaa_mcp::LintStaticRequest {
    serde_json::from_value(json!({
        "sources": [{"path": "a.html", "content": "<img src=x>"}]
    }))
    .unwrap()
}

/// The denial the gate would give for `feature`, for comparing against.
fn expected_denial(feature: Feature) -> Box<Denial> {
    free_gate(false).check(feature, 1).unwrap_err()
}

#[test]
fn every_registered_tool_has_a_licence_class() {
    for name in ToolServer::tool_names() {
        assert!(
            tool_license(name).is_some(),
            "`{name}` has no licence class"
        );
    }
    assert_eq!(tool_license("list_criteria"), Some(ToolLicense::Exempt));
    assert_eq!(tool_license("initialize"), Some(ToolLicense::Exempt));
    assert_eq!(tool_license("tools/list"), Some(ToolLicense::Exempt));
    assert_eq!(
        tool_license("get_audit_result"),
        Some(ToolLicense::Access(Feature::FullAudit))
    );
    assert_eq!(
        tool_license("lint_static"),
        Some(ToolLicense::Metered(Feature::StaticLint, 1))
    );
    for name in ["analyze", "audit_url"] {
        assert_eq!(
            tool_license(name),
            Some(ToolLicense::Metered(Feature::FullAudit, 1))
        );
    }
    assert_eq!(
        tool_license("igt"),
        Some(ToolLicense::Metered(Feature::Igt, 1))
    );
    for name in [
        "remediate",
        "source_map",
        "verify_fix",
        "a11y.verify_replay",
    ] {
        assert_eq!(
            tool_license(name),
            Some(ToolLicense::Metered(Feature::Remediation, 1))
        );
    }
    assert_eq!(tool_license("no_such_tool"), None);
}

#[test]
fn eaa_catalogue_tools_require_the_eaa_dossier_feature_without_metering() {
    for name in ["eaa.get_profile", "eaa.get_requirement"] {
        assert_eq!(
            tool_license(name),
            Some(ToolLicense::Access(Feature::EaaDossier))
        );
        assert_eq!(rgaa_mcp::groups::group_of_tool(name), Some("eaa"));
    }
    assert!(!Tier::Free.allows(Feature::EaaDossier));
    assert!(Tier::Professional.allows(Feature::EaaDossier));
}

#[test]
fn free_tier_cannot_read_the_eaa_profile() {
    let server = server(free_gate(false));
    assert!(server.eaa_get_profile().is_err());
}

/// A gate holding a signed licence of `tier`, valid at the injected clock.
fn licensed_gate(tier: Tier) -> Arc<LicenseGate> {
    let now = Utc.with_ymd_and_hms(2026, 11, 19, 12, 0, 0).unwrap();
    let issuer = LicenseIssuer::generate().expect("issuer");
    let gate = Arc::new(LicenseGate::new(
        issuer.verifier(),
        Arc::new(UsageCounter::in_memory()),
        Arc::new(ManualClock::new(now)),
        GateConfig::default(),
    ));
    let token = issuer
        .sign(&LicenseClaims {
            sub: "org-1".into(),
            tier,
            iat: now - chrono::Duration::days(1),
            exp: now + chrono::Duration::days(365),
            nbf: None,
            quota: None,
        })
        .expect("sign");
    gate.install(Some(&LicenseFile {
        token,
        last_validated: now,
    }));
    gate
}

/// #820: the `eaa` group follows the real licence end to end, and what it
/// lists can only be read: no tool takes more than a requirement identifier.
#[test]
fn eaa_group_is_listed_only_with_the_eaa_dossier_feature_and_is_read_only() {
    let eaa = |server: &ToolServer| -> Vec<rmcp::model::Tool> {
        server
            .available_tools()
            .into_iter()
            .filter(|tool| rgaa_mcp::groups::group_of_tool(&tool.name) == Some("eaa"))
            .collect()
    };

    let free = server(free_gate(false));
    assert!(eaa(&free).is_empty(), "Free must list no eaa tool");
    assert!(!free
        .available_tool_names()
        .iter()
        .any(|name| name.starts_with("eaa.")));

    let professional = server(licensed_gate(Tier::Professional));
    let tools = eaa(&professional);
    let mut names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    names.sort_unstable();
    assert_eq!(names, ["eaa.get_profile", "eaa.get_requirement"]);
    for tool in &tools {
        assert!(
            tool.name.starts_with("eaa.get_"),
            "{} is not a read",
            tool.name
        );
        let inputs: Vec<&String> = tool
            .input_schema
            .get("properties")
            .and_then(Value::as_object)
            .map(|properties| properties.keys().collect())
            .unwrap_or_default();
        assert!(
            inputs.iter().all(|key| key.as_str() == "requirement_id"),
            "{} accepts more than an identifier: {inputs:?}",
            tool.name
        );
    }
    assert!(professional.eaa_get_profile().is_ok());
}

#[tokio::test]
async fn free_tier_refusal_is_the_denials_jsonrpc_error() {
    let server = server(free_gate(false));
    let error = server
        .analyze(Parameters(
            AnalyzeRequest::malformed("https://example.test").unwrap(),
        ))
        .await
        .err()
        .expect("analyze must be refused on Free");
    let expected = expected_denial(Feature::FullAudit).jsonrpc_error();
    assert_eq!(error.code.0, -32002);
    assert_eq!(json!(error.code.0), expected["code"]);
    assert!(error.message.starts_with("tool `a11y.analyze`:"));
    assert!(error
        .message
        .ends_with(expected["message"].as_str().unwrap()));
    assert_eq!(error.data.as_ref(), Some(&expected["data"]));
    let data = error.data.unwrap();
    assert_eq!(data["code"], "feature_not_in_tier");
    assert_eq!(data["required_tier"], "professional");
    assert_eq!(data["upgrade_url"], "https://example.test/upgrade");

    // Free still lints, and the catalogue is never gated.
    assert!(server.lint_static(Parameters(lint_request())).is_ok());
    assert!(server.list_criteria().is_ok());
}

/// #627: a `seo` domain the licence does not open refuses the whole call,
/// before the tool's own check and the crawl, rather than being dropped.
#[tokio::test]
async fn audit_url_refuses_a_seo_domain_the_licence_does_not_open() {
    let server = server(free_gate(false));
    let input: rgaa_mcp::AuditUrlInput = serde_json::from_value(json!({
        "url": "https://example.test/",
        "config": { "domains": ["a11y", "seo"] }
    }))
    .unwrap();
    let error = server
        .audit_url(Parameters(input))
        .await
        .err()
        .expect("a seo domain must be refused without Feature::Seo");

    assert!(
        error.message.contains("a11y.audit_url"),
        "{}",
        error.message
    );
    assert_eq!(error.data.as_ref().unwrap()["feature"], "seo");
}

#[tokio::test]
async fn source_map_license_refusal_names_the_tool_and_feature() {
    let server = server(free_gate(false));
    let error = server
        .source_map(Parameters(rgaa_mcp::SourceMapRequest {
            source_root: Some(".".into()),
            source_files: vec![],
            findings: vec![],
        }))
        .await
        .err()
        .expect("source_map must be refused on Free");

    assert!(error.message.contains("source_map"), "{}", error.message);
    assert!(
        error
            .message
            .contains("`remediation` requires the professional tier"),
        "{}",
        error.message
    );
    assert_eq!(error.data.as_ref().unwrap()["feature"], "remediation");
}

#[tokio::test]
async fn quota_refusal_is_minus_32003_and_refusals_consume_nothing() {
    let gate = free_gate(true);
    let server = server(Arc::clone(&gate));
    // Refused tier calls first: they must not eat into the 10 free units.
    for _ in 0..5 {
        let e = server
            .remediate(Parameters(
                serde_json::from_value(json!({"issues": []})).unwrap(),
            ))
            .err()
            .expect("remediation is not in Free");
        assert_eq!(e.code.0, -32002);
    }
    for i in 0..10 {
        assert!(
            server.lint_static(Parameters(lint_request())).is_ok(),
            "call {i} of the 10 free units was refused"
        );
    }
    let e = server
        .lint_static(Parameters(lint_request()))
        .err()
        .expect("the 11th call is over quota");
    assert_eq!(e.code.0, -32003);
    let data = e.data.expect("quota data");
    assert_eq!(data["code"], "quota_exceeded");
    assert_eq!(data["remaining"], 0);
    assert!(data["retry_after"].as_u64().is_some_and(|s| s > 0));
}

/// Through rmcp's own stdio dispatch (`#[tool_router]`), over an in-memory
/// pipe: the refusal must reach the client as the licence error, not as a
/// generic execution failure.
#[tokio::test]
async fn stdio_dispatch_carries_the_licence_error() {
    let (client, server_io) = tokio::io::duplex(64 * 1024);
    let (server_read, server_write) = tokio::io::split(server_io);
    let running = tokio::spawn(async move {
        let service = server(free_gate(false))
            .serve((server_read, server_write))
            .await
            .expect("serve");
        let _ = service.waiting().await;
    });

    let (client_read, mut client_write) = tokio::io::split(client);
    let mut lines = BufReader::new(client_read).lines();
    let send = |msg: Value| {
        let mut line = msg.to_string();
        line.push('\n');
        line
    };
    for msg in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-03-26","capabilities":{},
            "clientInfo":{"name":"test","version":"0"}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{
            "name":"analyze","arguments":{"url":"https://example.test"}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
            "name":"lint_static","arguments":{"sources":[{"path":"a.html","content":"<img src=x>"}]}}}),
    ] {
        client_write
            .write_all(send(msg).as_bytes())
            .await
            .expect("write");
    }

    let mut analyze = None;
    let mut lint = None;
    while analyze.is_none() || lint.is_none() {
        let line = tokio::time::timeout(std::time::Duration::from_secs(10), lines.next_line())
            .await
            .expect("stdio server answered in time")
            .expect("read")
            .expect("stream open");
        let msg: Value = serde_json::from_str(&line).expect("json line");
        match msg["id"].as_u64() {
            Some(2) => analyze = Some(msg),
            Some(3) => lint = Some(msg),
            _ => {}
        }
    }
    let analyze = analyze.unwrap();
    let expected = expected_denial(Feature::FullAudit).jsonrpc_error();
    assert_eq!(analyze["error"]["code"], expected["code"], "{analyze}");
    assert_eq!(analyze["error"]["data"], expected["data"], "{analyze}");
    assert_eq!(
        analyze["error"]["message"],
        format!(
            "tool `a11y.analyze`: {}",
            expected["message"].as_str().expect("denial message")
        ),
        "{analyze}"
    );
    let lint = lint.unwrap();
    assert!(lint["error"].is_null(), "{lint}");
    assert!(lint["result"].is_object(), "{lint}");

    drop(client_write);
    running.abort();
}

#[tokio::test]
async fn invalid_account_audit_id_does_not_change_monthly_count() {
    let gate = free_gate(false);
    let server = server(Arc::clone(&gate));
    let result = server
        .auditer_compte_client(Parameters(rgaa_mcp::tools::AuditerCompteClientInput {
            compte_id: "invalid".into(),
            groupes: vec![],
        }))
        .await;
    let error = result.err().expect("invalid account ID must be rejected");
    assert!(error.message.ends_with("invalid account identifier"));

    let seen = gate
        .track_followed_account("deadbeef-0000-0000-0000-000000000001")
        .unwrap();
    assert_eq!(seen.followed, 1);
}

#[test]
fn seo_audit_is_free_and_performance_collection_needs_the_seo_feature() {
    for name in [
        "seo.evaluate",
        "seo.collect_performance",
        "seo.list_controls",
    ] {
        assert_eq!(rgaa_mcp::groups::group_of_tool(name), Some("seo"));
    }
    assert_eq!(tool_license("seo.evaluate"), Some(ToolLicense::Exempt));
    assert_eq!(tool_license("seo.list_controls"), Some(ToolLicense::Exempt));
    assert_eq!(
        tool_license("seo.collect_performance"),
        Some(ToolLicense::Metered(Feature::Seo, 1))
    );
    assert_eq!(Feature::from_group("seo"), Some(Feature::Seo));
    assert!(!Tier::Free.allows(Feature::Seo));
    // Auto Research garde sa propre fonctionnalité.
    assert_eq!(
        tool_license("compte_proposer_recherche"),
        Some(ToolLicense::Metered(Feature::Research, 1))
    );
}

#[tokio::test]
async fn free_tier_evaluates_a_seo_snapshot_but_not_collect_performance() {
    let server = server(free_gate(false));
    let input = rgaa_mcp::EvaluateSeoInput {
        snapshot: serde_json::json!({ "date": "2026-12-01", "site": "https://ex.fr/" }),
        familles: Vec::new(),
        ecarts_seulement: false,
    };
    assert!(server
        .seo_evaluate(rmcp::handler::server::wrapper::Parameters(input))
        .await
        .is_ok());
    let names = server.available_tool_names();
    assert!(names.contains(&"seo.evaluate"));
    assert!(names.contains(&"seo.list_controls"));
    assert!(!names.contains(&"seo.collect_performance"));
}
