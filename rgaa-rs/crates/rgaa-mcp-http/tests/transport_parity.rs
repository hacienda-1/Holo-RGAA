//! Parité stdio/HTTP (#1049) : le même `ToolServer` répond de la même façon sur
//! les deux transports, sans socket ni processus.
//!
//! * stdio : le serveur rmcp en process, branché sur un `tokio::io::duplex`,
//!   parlé en JSON-RPC ligne à ligne (la forme exacte du fil, pas une
//!   conversion de client).
//! * HTTP : le router axum appelé directement par `tower::ServiceExt::oneshot`.
//!
//! Divergence voulue, nommée : [`ALIAS_HTTP_SEULEMENT`].

use axum::body::Body;
use axum::http::{header, Request};
use axum::Router;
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
/// reste appelable en HTTP pendant la période de compatibilité, mais n'a
/// jamais été un outil du routeur rmcp, donc stdio ne l'accepte pas.
const ALIAS_HTTP_SEULEMENT: &str = "analyze";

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
                json!({"protocolVersion": "2025-03-26", "capabilities": {},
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
    app_with_auth(AppState::new(server(profile)), None, None)
}

async fn http(router: &Router, method: &str, params: Value) -> Value {
    let request = Request::post("/mcp")
        .header(header::CONTENT_TYPE, "application/json")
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

        // Noms, descriptions, schémas d'entrée et de sortie, annotations : tout le contrat.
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
            let over_http = http(&router, "tools/call", params).await;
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

/// Exception nommée : voir [`ALIAS_HTTP_SEULEMENT`]. Ce test documente la
/// divergence ; si elle disparaît (alias retirés, ou acceptés sur stdio), il
/// doit être supprimé en même temps, pas contourné.
#[tokio::test]
async fn legacy_alias_is_accepted_over_http_only() {
    let profile = CapabilityProfile::Developer;
    let params = json!({"name": ALIAS_HTTP_SEULEMENT, "arguments": {"invalide": true}});
    let over_http = http(&router(profile), "tools/call", params.clone()).await;
    let mut stdio = Stdio::connect(server(profile)).await;
    let over_stdio = stdio.request("tools/call", params).await;

    // HTTP route l'alias vers `a11y.analyze` : ses arguments sont jugés.
    let http_message = over_http["error"]["message"].as_str().unwrap_or_default();
    assert!(
        http_message.contains("failed to deserialize parameters"),
        "l'alias doit atteindre l'outil en HTTP: {over_http}"
    );
    // stdio ne connaît que les noms canoniques du routeur.
    assert!(
        !over_stdio["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("failed to deserialize parameters"),
        "l'alias ne doit pas atteindre l'outil en stdio: {over_stdio}"
    );
}
