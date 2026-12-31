//! Contract tests for the unique MCP tool registry and its invariants (#1036).

use std::collections::HashSet;
use std::pin::Pin;
use std::sync::Arc;

use rgaa_mcp::groups::{gating_group, group_of_tool, AllGroups, GroupGate, GROUPS};
use rgaa_mcp::registry::{
    entry, Availability, CapabilityProfile, ToolEntry, ALIASES, CANONICAL_NAMES, TOOLS,
};
use rgaa_mcp::{
    tool_license, AnalyzeService, GuidedService, McpFailure, NoOpStorageService,
    OrchestrationService, RemediationServiceImpl, ToolServer,
};
use rmcp::{ServerHandler, ServiceExt};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

struct UnusedAnalyze;
impl AnalyzeService for UnusedAnalyze {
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
        Box::pin(async { Err(McpFailure::execution("unused")) })
    }
}

struct UnusedGuided;
impl GuidedService for UnusedGuided {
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
        Box::pin(async { Err(McpFailure::execution("unused")) })
    }
}

fn server(gate: Arc<dyn GroupGate>) -> ToolServer {
    ToolServer::new(
        Arc::new(UnusedAnalyze),
        Arc::new(RemediationServiceImpl::default()),
        Arc::new(UnusedGuided),
        Arc::new(OrchestrationService::new()),
        Arc::new(NoOpStorageService),
    )
    .with_group_gate(gate)
}

/// Acceptance criterion 1: a canonical name appears exactly once, and aliases
/// are distinct from canonical names.
#[test]
fn canonical_names_are_unique() {
    let names: HashSet<_> = TOOLS.iter().map(|entry| entry.name).collect();
    assert_eq!(names.len(), TOOLS.len(), "duplicate canonical name");
    assert_eq!(CANONICAL_NAMES, ToolServer::tool_names());
    assert_eq!(CANONICAL_NAMES.len(), names.len());

    let aliases: HashSet<_> = ALIASES.iter().map(|(alias, _)| *alias).collect();
    assert_eq!(aliases.len(), ALIASES.len(), "duplicate alias");
    assert!(aliases.is_disjoint(&names), "an alias is also canonical");
    for (_, canonical) in ALIASES {
        assert!(names.contains(canonical), "unknown canonical for alias");
    }
}

#[test]
fn capability_profiles_filter_discovery_and_dispatch() {
    let minimal = server(Arc::new(AllGroups)).with_capability_profile(CapabilityProfile::Minimal);
    let names = minimal.available_tool_names();
    assert_eq!(
        names,
        vec![
            "a11y.analyze",
            "a11y.audit_url",
            "audit.batch_run",
            "audit.batch_status",
            "audit.batch_result",
            "a11y.get_audit_result",
            "a11y.list_audits",
            "catalog.search"
        ]
    );
    assert_eq!(names.len(), 8, "target of the MCP surface map");
    assert!(server(Arc::new(AllGroups))
        .with_capability_profile(CapabilityProfile::A11y)
        .available_tool_names()
        .contains(&"a11y.remediate"));
    // The sample is validated from the A11y profile: Minimal stays at its 8-tool target.
    assert!(server(Arc::new(AllGroups))
        .with_capability_profile(CapabilityProfile::A11y)
        .available_tool_names()
        .contains(&"a11y.valider_echantillon"));
    assert!(minimal.get_tool("a11y.remediate").is_none());
    assert!(!names
        .iter()
        .any(|name| name.starts_with("compte.") || name == &"explore"));
    assert!(minimal.get_tool("compte.creer_compte_client").is_none());
    assert!(minimal.get_tool("explore").is_none());

    let a11y = server(Arc::new(AllGroups)).with_capability_profile(CapabilityProfile::A11y);
    assert!(a11y.available_tool_names().contains(&"a11y.analyze"));
    assert!(!a11y.available_tool_names().contains(&"seo.evaluate"));
    assert!(a11y.get_tool("seo.evaluate").is_none());

    let account = server(Arc::new(AllGroups)).with_capability_profile(CapabilityProfile::Account);
    assert!(account.get_tool("compte.get_compte_client").is_some());
    for name in [
        "compte.creer_compte_client",
        "compte.ajouter_actif",
        "compte.importer_comptes_clients",
        "compte.connecteur_connecter",
        "compte.connecteur_importer",
        "compte.connecteur_revoquer",
        "compte.importer_piece",
    ] {
        assert!(account.get_tool(name).is_none(), "{name} must be isolated");
    }

    let developer =
        server(Arc::new(AllGroups)).with_capability_profile(CapabilityProfile::Developer);
    assert_eq!(developer.available_tool_names(), ToolServer::tool_names());
    for (name, expected) in [
        ("minimal", Some(CapabilityProfile::Minimal)),
        ("a11y", Some(CapabilityProfile::A11y)),
        ("seo", Some(CapabilityProfile::Seo)),
        ("account", Some(CapabilityProfile::Account)),
        ("developer", Some(CapabilityProfile::Developer)),
        ("unknown", None),
    ] {
        assert_eq!(CapabilityProfile::parse(name), expected);
    }
}

#[test]
fn generated_registry_matches_published_reference() {
    assert_eq!(
        rgaa_mcp::registry::markdown_reference(),
        include_str!("../../../../docs/reference/mcp-tool-registry.md")
    );
}

#[test]
fn catalog_search_is_versioned_filtered_and_paginated() {
    let server = server(Arc::new(AllGroups));
    let page = server
        .catalog_search(rgaa_mcp::CatalogSearchInput {
            referentiel: "rgaa".into(),
            type_resultat: "criteres".into(),
            critere: None,
            moteur: Some("AxeCore".into()),
            version: Some("4.1.2".into()),
            limit: Some(1),
            offset: Some(0),
        })
        .expect("catalog page");
    assert_eq!(page["version"], "4.1.2");
    assert_eq!(page["total"], 3);
    assert_eq!(page["items"].as_array().expect("items").len(), 1);
    assert_eq!(page["items"][0]["moteur"], "AxeCore");

    let next = server
        .catalog_search(rgaa_mcp::CatalogSearchInput {
            referentiel: "rgaa".into(),
            type_resultat: "criteres".into(),
            critere: None,
            moteur: Some("AxeCore".into()),
            version: None,
            limit: Some(1),
            offset: Some(1),
        })
        .expect("next page");
    assert_ne!(page["items"][0]["id"], next["items"][0]["id"]);
}

/// Acceptance criteria 2 and 3, plus the guard that a newly added `#[tool]`
/// route without a registry contract (group, licence, handler, schema) fails.
#[test]
fn every_registered_route_has_a_registry_contract() {
    let contract: HashSet<&str> = TOOLS
        .iter()
        .map(|entry| entry.name)
        .chain(ALIASES.iter().map(|(alias, _)| *alias))
        .collect();
    let routes: Vec<String> = ToolServer::tool_router()
        .list_all()
        .into_iter()
        .map(|tool| tool.name.to_string())
        .collect();
    let route_set: HashSet<&str> = routes.iter().map(String::as_str).collect();

    assert_eq!(routes.len(), route_set.len(), "duplicate route registered");
    assert_eq!(
        route_set, contract,
        "a route is registered without a group/licence/handler contract, or a \
         registry entry has no #[tool] handler"
    );

    let router = ToolServer::tool_router();
    for entry in TOOLS {
        assert!(!entry.name.is_empty() && !entry.group.is_empty() && !entry.handler.is_empty());
        assert!(
            GROUPS.contains(&entry.group),
            "unknown group for {}",
            entry.name
        );
        assert_eq!(group_of_tool(entry.name), Some(entry.group));
        assert_eq!(tool_license(entry.name), Some(entry.license));
        let expected_gate = (entry.availability == Availability::Gated).then_some(entry.group);
        assert_eq!(gating_group(entry.name), expected_gate);
        let route = entry.route_in(&router).expect("registered handler route");
        let schema = serde_json::Value::Object((*route.input_schema).clone());
        assert_eq!(schema["type"], "object", "schema for {}", entry.name);
        assert!(
            !route.description.as_deref().unwrap_or_default().is_empty(),
            "description for {}",
            entry.name
        );
    }

    for (alias, canonical) in ALIASES {
        let aliased = entry(alias).expect("alias is registered");
        assert_eq!(aliased.name, *canonical);
        assert_eq!(tool_license(alias), tool_license(canonical));
        assert_eq!(group_of_tool(alias), group_of_tool(canonical));
        assert_eq!(gating_group(alias), gating_group(canonical));
        assert!(
            ToolServer::tool_router().get(alias).is_some(),
            "{alias} lost its handler"
        );
    }
}

/// Acceptance criterion 4: compatibility aliases do not inflate discovery counts.
#[test]
fn aliases_are_not_counted_as_distinct_tools() {
    let server = server(Arc::new(AllGroups));
    let tools = server.available_tools();
    let names = server.available_tool_names();
    assert_eq!(tools.len(), TOOLS.len());
    assert_eq!(names.len(), TOOLS.len());
    assert_eq!(tools.len(), ToolServer::tool_names().len());
    assert_ne!(tools.len(), ToolServer::tool_router().list_all().len());

    for (alias, canonical) in ALIASES {
        assert!(
            !tools.iter().any(|tool| tool.name.as_ref() == *alias),
            "{alias} listed"
        );
        assert!(!names.contains(alias), "{alias} in available_tool_names");
        assert!(
            tools.iter().any(|tool| tool.name.as_ref() == *canonical),
            "{canonical} missing"
        );
    }
}

/// Acceptance criterion 6: `tools/list` and `available_tools()` stay consistent,
/// both with all groups enabled and with a restricted group gate.
#[tokio::test]
async fn tools_list_and_available_tools_stay_consistent() {
    struct OnlyA11y;
    impl GroupGate for OnlyA11y {
        fn enabled(&self, group: &str) -> bool {
            group == "a11y"
        }
    }

    let router = ToolServer::tool_router();
    for gate in [
        Arc::new(AllGroups) as Arc<dyn GroupGate>,
        Arc::new(OnlyA11y),
    ] {
        let server = server(Arc::clone(&gate));
        let expected: Vec<ToolEntry> = TOOLS
            .iter()
            .copied()
            .filter(|entry| entry.is_available(gate.as_ref()))
            .collect();
        let available = server.available_tools();
        let names = server.available_tool_names();

        assert_eq!(names, expected.iter().map(|e| e.name).collect::<Vec<_>>());
        assert_eq!(
            available
                .iter()
                .map(|t| t.name.as_ref())
                .collect::<Vec<_>>(),
            expected.iter().map(|e| e.name).collect::<Vec<_>>()
        );
        for (tool, entry) in available.iter().zip(&expected) {
            let route = entry.route_in(&router).expect("registered route");
            assert_eq!(
                tool.input_schema, route.input_schema,
                "schema for {}",
                entry.name
            );
        }

        // stdio `tools/list` is generated by the same `#[tool_handler]` path.
        let (client, server_io) = tokio::io::duplex(256 * 1024);
        let (server_read, server_write) = tokio::io::split(server_io);
        let running = tokio::spawn(async move {
            let service = server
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
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        ] {
            client_write
                .write_all(send(msg).as_bytes())
                .await
                .expect("write");
        }
        let mut listed = None;
        while listed.is_none() {
            let line = tokio::time::timeout(std::time::Duration::from_secs(10), lines.next_line())
                .await
                .expect("tools/list answered in time")
                .expect("read")
                .expect("stream open");
            let msg: Value = serde_json::from_str(&line).expect("json line");
            if msg["id"].as_u64() == Some(2) {
                listed = Some(msg);
            }
        }
        let listed = listed.expect("tools/list response");
        let wire = listed["result"]["tools"].as_array().expect("tools array");
        assert_eq!(
            wire.iter()
                .map(|t| t["name"].as_str().expect("name"))
                .collect::<Vec<_>>(),
            expected.iter().map(|e| e.name).collect::<Vec<_>>()
        );
        for tool in wire {
            assert!(
                tool["inputSchema"].is_object(),
                "missing schema on tools/list"
            );
        }

        drop(client_write);
        running.abort();
    }
}
