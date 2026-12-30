//! Parité stdio/HTTP (#1049) : le même `ToolServer` répond de la même façon sur
//! les deux transports, sans socket ni processus.
//!
//! * stdio : le serveur rmcp en process, branché sur un `tokio::io::duplex`,
//!   parlé en JSON-RPC ligne à ligne (la forme exacte du fil, pas une
//!   conversion de client).
//! * HTTP : le router axum appelé directement par `tower::ServiceExt::oneshot`.
//!
//! Divergences voulues, nommées : [`JETON_HTTP`], [`CONFIRMATION_HTTP`],
//! [`sans_schema_de_sortie_non_objet`] et [`ALIAS_MARQUE_HTTP_SEULEMENT`].

use axum::body::Body;
use axum::http::{header, Request};
use axum::Router;
use chrono::{TimeZone, Utc};
use rgaa_license::{GateConfig, LicenseGate, LicenseVerifier, ManualClock, UsageCounter};
use rgaa_mcp::registry::{CapabilityProfile, TOOLS};
use rgaa_mcp::{
    AnalyzeService, GuidedService, McpFailure, NoOpStorageService, OrchestrationService,
    RemediationServiceImpl, ToolServer,
};
use rgaa_mcp_http::{app_with_auth, AppState};
use rmcp::ServiceExt;
use serde_json::{json, Value};
use std::pin::Pin;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, ReadHalf, WriteHalf};
use tower::ServiceExt as _;

const PROFILS: [(&str, CapabilityProfile); 5] = [
    ("minimal", CapabilityProfile::Minimal),
    ("a11y", CapabilityProfile::A11y),
    ("seo", CapabilityProfile::Seo),
    ("account", CapabilityProfile::Account),
    ("developer", CapabilityProfile::Developer),
];

/// Divergence voulue (#1035, décision de la map #1034) : un alias historique
/// reste appelable sur les deux transports (route rmcp comprise) sans figurer
/// dans `tools/list`, mais seul HTTP annonce sa dépréciation (`_meta.deprecation`
/// et en-têtes `Deprecation`). Choisi sans effet de bord : outil sans service.
const ALIAS_MARQUE_HTTP_SEULEMENT: &str = "list_criteria";

/// Contrat de schéma : HTTP annonce MCP 2025-03-26, donc doit reprendre le filtre
/// rmcp qui retire les `outputSchema` à racine non objet utilisé par stdio.
/// Divergence voulue : l'historique d'audits (`get_audit_result`, `list_audits`)
/// exige un jeton porteur en HTTP (401 sans jeton, voir `tests/autorisation.rs`) ;
/// stdio est local et n'authentifie rien. Le routeur de ce fichier est donc
/// configuré avec un jeton et chaque requête HTTP le présente : on compare ainsi
/// le comportement des outils, pas le garde d'authentification.
const JETON_HTTP: &str = "jeton-de-parite";

/// Divergence voulue (#1040) : en HTTP, une écriture de compte ou de connecteur
/// exige l'en-tête `x-rgaa-confirm-write: true` (428 sans lui, voir
/// `tests/http_transport.rs`) ; stdio est local et ne demande rien. Chaque
/// requête HTTP de ce fichier l'envoie, comme le jeton, sauf celles du refus
/// hors profil : ce refus passe avant la confirmation, et le test l'épingle.
const CONFIRMATION_HTTP: (&str, &str) = ("x-rgaa-confirm-write", "true");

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

fn server(profile: CapabilityProfile) -> ToolServer {
    ToolServer::new(
        Arc::new(UnusedAnalyze),
        Arc::new(RemediationServiceImpl::default()),
        Arc::new(UnusedGuided),
        Arc::new(OrchestrationService::new()),
        Arc::new(NoOpStorageService),
    )
    .with_license(Arc::new(rgaa_license::LicenseGate::unrestricted()))
    .with_capability_profile(profile)
}

fn free_gate() -> Arc<LicenseGate> {
    Arc::new(LicenseGate::new(
        LicenseVerifier::new(vec![]),
        Arc::new(UsageCounter::in_memory()),
        Arc::new(ManualClock::new(
            Utc.with_ymd_and_hms(2026, 11, 19, 12, 0, 0).unwrap(),
        )),
        GateConfig {
            enforce_quota: true,
            upgrade_url: Some("https://example.test/upgrade".into()),
            ..GateConfig::default()
        },
    ))
}

/// Client JSON-RPC ligne à ligne sur un `tokio::io::duplex`.
struct Stdio {
    write: WriteHalf<tokio::io::DuplexStream>,
    lines: tokio::io::Lines<BufReader<ReadHalf<tokio::io::DuplexStream>>>,
    next_id: u64,
    _serveur: tokio::task::JoinHandle<()>,
}

impl Stdio {
    async fn connect(server: ToolServer) -> Self {
        let (client, server_io) = tokio::io::duplex(1024 * 1024);
        let (server_read, server_write) = tokio::io::split(server_io);
        let serveur = tokio::spawn(async move {
            let service = server
                .serve((server_read, server_write))
                .await
                .expect("serve");
            let _ = service.waiting().await;
        });
        let (read, write) = tokio::io::split(client);
        let mut stdio = Self {
            write,
            lines: BufReader::new(read).lines(),
            next_id: 0,
            _serveur: serveur,
        };
        stdio
            .request(
                "initialize",
                json!({"protocolVersion": "2025-11-25", "capabilities": {},
                       "clientInfo": {"name": "parity", "version": "0"}}),
            )
            .await;
        stdio
            .send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        stdio
    }

    async fn send(&mut self, message: Value) {
        let mut line = message.to_string();
        line.push('\n');
        self.write.write_all(line.as_bytes()).await.expect("write");
    }

    /// Envoie une requête et rend le résultat ou l'erreur JSON-RPC, comme le
    /// fait [`http`].
    async fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        loop {
            let line =
                tokio::time::timeout(std::time::Duration::from_secs(10), self.lines.next_line())
                    .await
                    .expect("réponse dans les temps")
                    .expect("lecture")
                    .expect("flux ouvert");
            let message: Value = serde_json::from_str(&line).expect("ligne JSON");
            if message["id"].as_u64() == Some(id) {
                return outcome(message);
            }
        }
    }
}

fn router(profile: CapabilityProfile) -> Router {
    app_with_auth(AppState::new(server(profile)), None, Some(JETON_HTTP))
}

fn router_free(profile: CapabilityProfile) -> Router {
    app_with_auth(
        AppState::new(server(profile).with_license(free_gate())),
        None,
        Some(JETON_HTTP),
    )
}

async fn http(router: &Router, method: &str, params: Value) -> Value {
    http_confirme(router, method, params, true).await
}

async fn http_confirme(router: &Router, method: &str, params: Value, confirme: bool) -> Value {
    let mut request = Request::post("/mcp")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {JETON_HTTP}"));
    if confirme {
        request = request.header(CONFIRMATION_HTTP.0, CONFIRMATION_HTTP.1);
    }
    let request = request
        .body(Body::from(
            json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string(),
        ))
        .expect("requête");
    let response = router.clone().oneshot(request).await.expect("réponse");
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("corps");
    outcome(serde_json::from_slice(&bytes).expect("JSON-RPC"))
}

async fn http_sans_jeton(router: &Router, method: &str, params: Value) -> axum::http::StatusCode {
    let request = Request::post("/mcp")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string(),
        ))
        .expect("requête");
    router
        .clone()
        .oneshot(request)
        .await
        .expect("réponse")
        .status()
}

/// `{"result": …}` ou `{"error": …}` : la part du message qui doit être
/// identique d'un transport à l'autre (l'enveloppe et l'id ne le sont pas).
fn outcome(message: Value) -> Value {
    match (message.get("result"), message.get("error")) {
        (Some(result), None) => json!({"result": result}),
        (None, Some(error)) => json!({"error": error}),
        _ => panic!("ni result ni error exclusifs: {message}"),
    }
}

fn names(listed: &Value) -> Vec<String> {
    listed["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["name"].as_str().expect("name").to_owned())
        .collect()
}

/// Arguments invalides pour tout outil à paramètres : chaque propriété du
/// schéma reçoit un objet que ni un texte, ni un nombre, ni un booléen, ni un
/// tableau, ni une énumération n'accepte.
fn invalid_arguments(tool: &Value) -> Value {
    let properties = tool["inputSchema"]["properties"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    Value::Object(
        properties
            .keys()
            .map(|key| (key.clone(), json!({"invalide": true})))
            .collect(),
    )
}

#[tokio::test]
async fn tools_list_is_identical_on_both_transports_for_every_profile() {
    for (label, profile) in PROFILS {
        let mut stdio = Stdio::connect(server(profile)).await;
        let stdio_list = stdio.request("tools/list", json!({})).await;
        let http_list = http(&router(profile), "tools/list", json!({})).await;

        assert_eq!(stdio_list, http_list, "tools/list diverge, profil {label}");

        let expected: Vec<&str> = TOOLS
            .iter()
            .filter(|entry| profile.includes(entry))
            .map(|entry| entry.name)
            .collect();
        assert_eq!(
            names(&http_list),
            expected,
            "le catalogue du profil {label} n'est pas celui du registre"
        );
        assert_eq!(
            names(&stdio_list),
            expected,
            "catalogue stdio, profil {label}"
        );
        assert!(!expected.is_empty(), "profil {label} vide");
        for tool in http_list["result"]["tools"].as_array().unwrap() {
            assert!(
                tool["inputSchema"].is_object(),
                "{} sans inputSchema",
                tool["name"]
            );
            assert!(
                !tool["description"].as_str().unwrap_or_default().is_empty(),
                "{} sans description",
                tool["name"]
            );
        }
    }
}

/// HTTP bearer/OIDC auth and OIDC scopes are transport-specific: stdio is a local process
/// boundary and has no bearer-token or persona field. OIDC persona filtering is exercised in
/// `oidc::les_personas_bornent_liste_et_appels`.
#[tokio::test]
async fn bearer_auth_is_required_for_http_list_and_call_but_stdio_uses_its_local_boundary() {
    let mut stdio = Stdio::connect(server(CapabilityProfile::Minimal)).await;
    assert!(stdio.request("tools/list", json!({})).await["result"]["tools"].is_array());

    let router = router(CapabilityProfile::Minimal);
    for (method, params) in [
        ("tools/list", json!({})),
        (
            "tools/call",
            json!({"name": "catalog.search", "arguments": {}}),
        ),
    ] {
        assert_eq!(
            http_sans_jeton(&router, method, params).await,
            axum::http::StatusCode::UNAUTHORIZED,
            "HTTP {method} must require its configured bearer token"
        );
    }
}

#[tokio::test]
async fn the_shared_license_gate_refuses_the_same_call_on_stdio_and_http() {
    let mut stdio =
        Stdio::connect(server(CapabilityProfile::Minimal).with_license(free_gate())).await;
    let params = json!({"name": "a11y.analyze", "arguments": {"url": "https://example.test"}});
    let over_stdio = stdio.request("tools/call", params.clone()).await;
    let over_http = http(
        &router_free(CapabilityProfile::Minimal),
        "tools/call",
        params,
    )
    .await;

    assert_eq!(over_stdio, over_http);
    assert_eq!(over_http["error"]["code"], -32002);
    assert_eq!(over_http["error"]["data"]["code"], "feature_not_in_tier");
}

#[tokio::test]
async fn invalid_arguments_fail_the_same_way_for_every_tool_of_every_profile() {
    for (label, profile) in PROFILS {
        let router = router(profile);
        let mut stdio = Stdio::connect(server(profile)).await;
        let listed = http(&router, "tools/list", json!({})).await;
        for tool in listed["result"]["tools"].as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            let params = json!({"name": name, "arguments": invalid_arguments(tool)});
            let over_stdio = stdio.request("tools/call", params.clone()).await;
            let over_http = http(&router, "tools/call", params).await;
            assert_eq!(
                over_stdio, over_http,
                "tools/call {name} (profil {label}) diverge"
            );
            // Un outil sans paramètre n'a rien à rejeter : seuls ceux qui
            // en déclarent doivent échouer, avec « invalid params ».
            if tool["inputSchema"]["properties"]
                .as_object()
                .is_some_and(|p| !p.is_empty())
            {
                assert_eq!(
                    over_http["error"]["code"], -32602,
                    "{name} (profil {label}) devait refuser ses arguments: {over_http}"
                );
            }
        }
    }
}

#[tokio::test]
async fn tool_outside_the_profile_is_refused_the_same_way() {
    for (label, profile) in PROFILS {
        let router = router(profile);
        let mut stdio = Stdio::connect(server(profile)).await;
        for entry in TOOLS.iter().filter(|entry| !profile.includes(entry)) {
            let params = json!({"name": entry.name, "arguments": {}});
            let over_stdio = stdio.request("tools/call", params.clone()).await;
            let over_http = http_confirme(&router, "tools/call", params, false).await;
            assert_eq!(
                over_stdio, over_http,
                "refus hors profil {label} pour {} diverge",
                entry.name
            );
            assert_eq!(over_http["error"]["code"], -32602);
            assert!(
                over_http["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("capability profile"),
                "{}",
                over_http
            );
        }
    }
}

#[tokio::test]
async fn unknown_tool_is_refused_the_same_way() {
    let profile = CapabilityProfile::Developer;
    let mut stdio = Stdio::connect(server(profile)).await;
    let params = json!({"name": "n_existe_pas", "arguments": {}});
    let over_stdio = stdio.request("tools/call", params.clone()).await;
    let over_http = http(&router(profile), "tools/call", params).await;
    assert_eq!(over_stdio, over_http);
    assert_eq!(over_http["error"]["code"], -32602);
}

/// Un alias historique est appelable sur les deux transports, jugé pareil sur
/// des arguments invalides, et absent des deux `tools/list`.
#[tokio::test]
async fn legacy_alias_is_callable_and_judged_the_same_on_both_transports() {
    let profile = CapabilityProfile::Developer;
    let router = router(profile);
    let mut stdio = Stdio::connect(server(profile)).await;
    let params = json!({"name": "analyze", "arguments": {"invalide": true}});
    let over_stdio = stdio.request("tools/call", params.clone()).await;
    let over_http = http(&router, "tools/call", params).await;
    assert_eq!(over_stdio, over_http);
    assert!(
        over_http["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("missing field `url`")),
        "l'alias doit atteindre l'outil: {over_http}"
    );
    for listed in [
        names(&stdio.request("tools/list", json!({})).await),
        names(&http(&router, "tools/list", json!({})).await),
    ] {
        assert!(!listed.iter().any(|name| name == "analyze"));
    }
}

/// Exception nommée : voir [`ALIAS_MARQUE_HTTP_SEULEMENT`]. Même résultat sur
/// les deux transports, hormis `_meta.deprecation`, propre à HTTP.
#[tokio::test]
async fn legacy_alias_deprecation_is_marked_over_http_only() {
    let alias = ALIAS_MARQUE_HTTP_SEULEMENT;
    let canonique = rgaa_mcp::groups::canonical_for_alias(alias).expect("alias enregistré");
    let profile = CapabilityProfile::Developer;
    let params = json!({"name": alias, "arguments": {}});
    let mut stdio = Stdio::connect(server(profile)).await;
    let over_stdio = stdio.request("tools/call", params.clone()).await;
    let mut over_http = http(&router(profile), "tools/call", params).await;

    assert_eq!(
        over_http["result"]["_meta"]["deprecation"]["use"],
        canonique
    );
    assert!(over_stdio["result"]["_meta"]["deprecation"].is_null());
    over_http["result"].as_object_mut().unwrap().remove("_meta");
    assert_eq!(
        over_stdio["result"]["structuredContent"], over_http["result"]["structuredContent"],
        "le contenu de l'alias diverge"
    );
}
