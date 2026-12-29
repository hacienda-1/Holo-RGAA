//! Parcours de remédiation navigateur de bout en bout au contrat MCP (#515).
//!
//! Une fixture locale : un menu révèle un bouton sans nom accessible. Le test
//! enchaîne les vrais outils — `explore` (agent-browser + Obscura), le rejeu
//! `a11y.verify_replay`, `depot.source_map`, `a11y.remediate` — joue le
//! relecteur qui approuve et applique la proposition hors navigateur, puis
//! rejoue le même état. L'image au rôle ambigu reste à revoir, et chaque
//! condition non reproductible (cible ambiguë, empreinte périmée, sortie
//! tronquée, timeout, assertion échouée, auth manquante) reste `unverified`.
//!
//! Câblé dans le job CI `E2E (navigateur)`. En local :
//! `RUN_E2E=1 RGAA_OBSCURA_BIN=$(which obscura) cargo nextest run -p rgaa-mcp
//! --features dev-explore --test remediation_flow` (Obscura 0.2.4 sur le PATH,
//! `npx` pour agent-browser 0.45.0).

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use rgaa_mcp::{
    GuidedService, LazyObscuraBridge, NoOpStorageService, ObscuraAnalyzeService,
    ObscuraGuidedService, OrchestrationService, RemediationServiceImpl, ToolServer,
    VerifyReplayRequest,
};
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{json, Value};

#[cfg(feature = "dev-explore")]
mod browser {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use rgaa_mcp::{GuidedService, McpFailure, ObscuraGuidedService};
    use rgaa_obscura::{GuidedStep, StateReplay, StateReplayRequest};

    type Replay<'a> =
        Pin<Box<dyn std::future::Future<Output = Result<StateReplay, McpFailure>> + Send + 'a>>;

    /// La garde SSRF de `verify_replay` n'a volontairement aucune dérogation : la
    /// fixture servie en loopback porte donc une adresse publique d'emprunt, que
    /// ce service traduit vers le loopback à l'entrée du navigateur et inversement
    /// à la sortie. Tout le reste — Obscura, axe-core, décision — est réel.
    pub(crate) struct FixtureAlias {
        pub(crate) inner: ObscuraGuidedService,
        pub(crate) public: String,
        pub(crate) local: String,
    }

    impl GuidedService for FixtureAlias {
        fn run(
            &self,
            test: rgaa_obscura::GuidedTest,
        ) -> Pin<
            Box<
                dyn std::future::Future<Output = Result<rgaa_obscura::GuidedRunResult, McpFailure>>
                    + Send
                    + '_,
            >,
        > {
            self.inner.run(test)
        }

        fn replay(&self, mut request: StateReplayRequest) -> Replay<'_> {
            Box::pin(async move {
                for step in &mut request.steps {
                    if let GuidedStep::Navigate { url } = step {
                        *url = url.replacen(&self.public, &self.local, 1);
                    }
                }
                let mut replay = self.inner.replay(request).await?;
                replay.final_url = replay
                    .final_url
                    .map(|url| url.replacen(&self.local, &self.public, 1));
                for finding in &mut replay.findings {
                    finding.url = finding.url.replacen(&self.local, &self.public, 1);
                }
                Ok(replay)
            })
        }
    }

    /// Sert les fichiers de `dir` et compte les requêtes : un test qui n'a jamais
    /// joint la fixture ne doit pas pouvoir passer.
    pub(crate) fn serve(dir: PathBuf, hits: Arc<AtomicUsize>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").expect("fixture server");
        let port = listener.local_addr().expect("fixture address").port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                hits.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let name = request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .trim_start_matches('/')
                    .to_owned();
                let body = (!name.contains("..") && !name.contains('/'))
                    .then(|| std::fs::read(dir.join(&name)).ok())
                    .flatten();
                let _ = match body {
                    Some(b) => stream
                        .write_all(
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                             Content-Length: {}\r\nConnection: close\r\n\r\n",
                                b.len()
                            )
                            .as_bytes(),
                        )
                        .and_then(|()| stream.write_all(&b)),
                    None => stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    ),
                };
            }
        });
        port
    }
}

fn server(guided: Arc<dyn GuidedService>) -> ToolServer {
    let analyze = Arc::new(LazyObscuraBridge::new(
        rgaa_obscura::ObscuraBridge::with_binary_path("/nonexistent/obscura-binary".into())
            .with_ephemeral_port()
            .expect("port CDP libre"),
    ));
    ToolServer::new(
        Arc::new(ObscuraAnalyzeService::new(analyze)),
        Arc::new(RemediationServiceImpl::default()),
        guided,
        Arc::new(OrchestrationService::new()),
        Arc::new(NoOpStorageService),
    )
    .with_license(Arc::new(rgaa_license::LicenseGate::unrestricted()))
}

async fn verify(server: &ToolServer, reference: &Value, finding: &Value, page: &[Value]) -> Value {
    verify_with(server, reference, finding, page, None).await
}

async fn verify_with(
    server: &ToolServer,
    reference: &Value,
    finding: &Value,
    page: &[Value],
    timeout_ms: Option<u64>,
) -> Value {
    let request: VerifyReplayRequest = serde_json::from_value(json!({
        "audit_id": "audit-test",
        "account_id": "account-test",
        "reference": reference,
        "reference_finding": finding,
        "reference_findings": page,
        "timeout_ms": timeout_ms,
    }))
    .expect("verify_replay request");
    server
        .verify_replay(Parameters(request))
        .await
        .expect("verify_replay answers")
        .0
}

#[test]
fn verify_replay_requires_audit_and_account_binding() {
    let request = json!({
        "reference": {},
        "reference_finding": {},
    });
    assert!(serde_json::from_value::<VerifyReplayRequest>(request.clone()).is_err());
    assert!(serde_json::from_value::<VerifyReplayRequest>({
        let mut request = request;
        request["audit_id"] = json!("audit-1");
        request
    })
    .is_err());
}

/// #1202 / #514 : la référence ne porte aucune valeur saisie ; chaque rejeu doit la
/// redemander, et la réponse ne la restitue pas.
#[tokio::test]
async fn a_secret_must_be_supplied_again_and_is_never_echoed() {
    let bridge = Arc::new(LazyObscuraBridge::new(
        rgaa_obscura::ObscuraBridge::with_binary_path("/nonexistent/obscura-binary".into())
            .with_ephemeral_port()
            .expect("port CDP libre"),
    ));
    let server = server(Arc::new(ObscuraGuidedService::new(bridge)));
    let url = "http://93.184.216.34/login.html";
    let field = "ax-role=textbox;name=Password";
    let reference = json!({
        "finding_id": "f-login", "final_url": url, "viewport": [1280, 800], "config": {},
        "actions": [{"kind": "fill_ref", "reference": field, "requires_value": true}],
        "test_id": "axe-core:button-name",
        "target": {"selector": "#search", "role": null, "name": null},
        "provenance": ["agent-browser exploration"], "complete": true
    });
    let mut finding = rgaa_core::Finding::new("f-login");
    finding.rule = "button-name".into();
    finding.url = url.into();
    finding.target = "#search".into();
    finding.status = rgaa_core::CriterionStatus::Fail;
    let finding = serde_json::to_value(finding).expect("finding");

    let without = verify(&server, &reference, &finding, &[]).await;
    assert!(
        without["message"]
            .as_str()
            .is_some_and(|m| m.contains("no fill value supplied")),
        "{without}"
    );

    let request: VerifyReplayRequest = serde_json::from_value(json!({
        "audit_id": "audit-test", "account_id": "account-test",
        "reference": reference, "reference_finding": finding,
        "fill_values": {field: "s3cret-sentinel"},
    }))
    .expect("verify_replay request");
    let with = server
        .verify_replay(Parameters(request))
        .await
        .expect("verify_replay answers")
        .0
        .to_string();
    assert!(!with.contains("no fill value supplied"), "{with}");
    assert!(!with.contains("s3cret-sentinel"), "{with}");
}

fn status(verification: &Value) -> (&str, Option<&str>) {
    (
        verification["target"]["status"]
            .as_str()
            .unwrap_or_default(),
        verification["target"]["reason"].as_str(),
    )
}

struct SecretGuided(Arc<Mutex<BTreeMap<String, String>>>);

impl GuidedService for SecretGuided {
    fn run(
        &self,
        _: rgaa_obscura::GuidedTest,
    ) -> Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<rgaa_obscura::GuidedRunResult, rgaa_mcp::McpFailure>,
                > + Send
                + '_,
        >,
    > {
        panic!("verify_replay should call replay directly")
    }

    fn replay(
        &self,
        request: rgaa_obscura::StateReplayRequest,
    ) -> Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<rgaa_obscura::StateReplay, rgaa_mcp::McpFailure>,
                > + Send
                + '_,
        >,
    > {
        let captured = Arc::clone(&self.0);
        Box::pin(async move {
            *captured.lock().expect("captured headers") =
                request.auth_headers.into_iter().collect();
            Ok(rgaa_obscura::StateReplay {
                run: rgaa_obscura::GuidedRunResult {
                    terminated_reason: rgaa_obscura::TerminationReason::Completed,
                    ..Default::default()
                },
                final_url: request.auth_origins.first().cloned(),
                target_matches: 1,
                ..Default::default()
            })
        })
    }
}

fn secret_test_inputs() -> (Value, Value) {
    let url = "http://93.184.216.34/menu.html";
    let reference = json!({
        "finding_id": "secret-finding", "final_url": url, "viewport": [1280, 800],
        "config": {"headers": [{"name": "Authorization", "value": "old-secret"}]},
        "actions": [], "test_id": "axe-core:button-name",
        "target": {"selector": "#logo"}, "provenance": [], "complete": true
    });
    let mut finding = rgaa_core::Finding::new("secret-finding");
    finding.rule = "button-name".into();
    finding.criterion_id = Some("11.9".parse().expect("criterion"));
    finding.url = url.into();
    finding.target = "#logo".into();
    finding.status = rgaa_core::CriterionStatus::Fail;
    finding.source = "axe-core".into();
    (reference, serde_json::to_value(finding).expect("finding"))
}

#[tokio::test]
async fn missing_authentication_secret_is_requested_without_running_the_replay() {
    let (reference, finding) = secret_test_inputs();
    let server = server(Arc::new(SecretGuided(Arc::new(
        Mutex::new(BTreeMap::new()),
    ))));
    let request: VerifyReplayRequest = serde_json::from_value(json!({
        "audit_id": "audit-test", "account_id": "account-test",
        "reference": reference, "reference_finding": finding,
        "secrets": {}
    }))
    .expect("request");
    let response = server
        .verify_replay(Parameters(request))
        .await
        .expect("response")
        .0;
    assert_eq!(status(&response), ("unverified", Some("auth_missing")));
    assert_eq!(response["required_secrets"], json!(["Authorization"]));
}

#[tokio::test]
async fn supplied_authentication_secret_is_injected_but_never_returned() {
    let (reference, finding) = secret_test_inputs();
    let captured = Arc::new(Mutex::new(BTreeMap::new()));
    let server = server(Arc::new(SecretGuided(Arc::clone(&captured))));
    let request: VerifyReplayRequest = serde_json::from_value(json!({
        "audit_id": "audit-test", "account_id": "account-test",
        "reference": reference, "reference_finding": finding,
        "secrets": {"Authorization": "Bearer replay-only-secret"}
    }))
    .expect("request");
    let response = server
        .verify_replay(Parameters(request))
        .await
        .expect("response")
        .0;
    assert_eq!(status(&response).0, "fixed");
    assert_eq!(
        captured
            .lock()
            .expect("captured headers")
            .get("Authorization")
            .map(String::as_str),
        Some("Bearer replay-only-secret")
    );
    assert!(!response.to_string().contains("replay-only-secret"));
}

/// Sans navigateur démarré, le rejeu requis échoue : `unverified` avec sa
/// raison et son message, jamais `fixed`.
#[tokio::test]
async fn a_replay_without_a_started_browser_is_unverified_never_fixed() {
    let bridge = Arc::new(LazyObscuraBridge::new(
        rgaa_obscura::ObscuraBridge::with_binary_path("/nonexistent/obscura-binary".into())
            .with_ephemeral_port()
            .expect("port CDP libre"),
    ));
    let server = server(Arc::new(ObscuraGuidedService::new(bridge)));
    let url = "http://93.184.216.34/menu.html";
    let reference = json!({
        "finding_id": "button-name-search", "final_url": url, "viewport": [1280, 800],
        "config": {}, "actions": [{"kind": "click_ref", "reference": "ax-role=button;name=Menu"}, {"kind": "snapshot"}],
        "test_id": "axe-core:button-name",
        "target": {"selector": "#search", "role": null, "name": null},
        "provenance": ["agent-browser exploration"], "complete": true
    });
    let mut finding = rgaa_core::Finding::new("button-name-search");
    finding.rule = "button-name".into();
    finding.criterion_id = Some("11.9".parse().expect("criterion"));
    finding.url = url.into();
    finding.target = "#search".into();
    finding.status = rgaa_core::CriterionStatus::Fail;
    finding.source = "axe-core".into();
    let finding = serde_json::to_value(finding).expect("finding");
    let verification = verify(
        &server,
        &reference,
        &finding,
        std::slice::from_ref(&finding),
    )
    .await;
    assert_eq!(
        status(&verification),
        ("unverified", Some("replay_failed")),
        "{verification}"
    );
    assert!(
        verification["message"]
            .as_str()
            .is_some_and(|m| !m.is_empty()),
        "the reason the browser did not run must be returned: {verification}"
    );
}

#[cfg(feature = "dev-explore")]
#[tokio::test(flavor = "multi_thread")]
async fn a_menu_button_without_a_name_is_fixed_only_after_the_full_replay() {
    use browser::{serve, FixtureAlias};
    use rgaa_mcp::{ExploreRequest, RemediationOutcomeDto, RemediationRequest, SourceMapRequest};
    use rgaa_obscura::{GuidedStep, StateReplayRequest};
    use rgaa_remediation::{
        ApprovalKey, FindingLifecycle, FindingState, PatchProposal, RemediationError,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    if !rgaa_test_corpus::e2e::enabled("remediation_flow") {
        return;
    }
    rgaa_test_corpus::e2e::allow_private_network();
    assert!(
        std::env::var_os("RGAA_OBSCURA_BIN").is_some(),
        "RGAA_OBSCURA_BIN must name the pinned Obscura binary for `explore`"
    );

    // La racine source est aussi le répertoire servi : appliquer la correction
    // sur disque change ce que le navigateur rejoue.
    let root = tempfile::tempdir().expect("source root");
    let original = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/remediation_flow/menu.html"),
    )
    .expect("fixture");
    let file = root.path().join("menu.html");
    std::fs::write(&file, &original).expect("write fixture");
    std::env::set_var("RGAA_SOURCE_ROOT", root.path());
    std::env::set_var(rgaa_mcp::ALLOWED_ROOTS_ENV, root.path());

    let hits = Arc::new(AtomicUsize::new(0));
    let port = serve(root.path().to_path_buf(), Arc::clone(&hits));
    let local = format!("http://127.0.0.1:{port}");
    let public = format!("http://93.184.216.34:{port}");
    let bridge = rgaa_obscura::ObscuraBridge::new()
        .with_ephemeral_port()
        .expect("port CDP libre");
    let guided = Arc::new(FixtureAlias {
        inner: ObscuraGuidedService::new(Arc::new(LazyObscuraBridge::new(bridge))),
        public: public.clone(),
        local: local.clone(),
    });
    let server = server(guided.clone());

    // 1. Exploration ciblée sur le constat : la trace est rejouable, jamais une preuve d'audit.
    let explore = |max_output: Option<usize>| {
        let request: ExploreRequest = serde_json::from_value(json!({
            "url": format!("{local}/menu.html"),
            "include": ["snapshot"],
            "allow_private_network": true,
            "viewport": [1280, 800],
            "max_output": max_output,
            "finding_id": "button-name-search",
            "target_selector": "#search",
            "actions": [
                {"kind": "click_ref", "reference": "ax-role=button;name=Menu"},
                {"kind": "snapshot"}
            ]
        }))
        .expect("explore request");
        let server = &server;
        async move {
            server
                .explore(Parameters(request))
                .await
                .expect("explore")
                .0
        }
    };
    let trace = explore(None).await;
    assert_eq!(trace["kind"], "replayable_exploration", "{trace}");
    assert_eq!(trace["not_audit_evidence"], true);
    assert!(trace["audit_verdict"].is_null());
    assert_eq!(trace["truncated"], false);
    assert_eq!(trace["complete"], true);
    assert!(
        trace["provenance"]
            .as_array()
            .is_some_and(|p| !p.is_empty()),
        "{trace}"
    );
    assert!(
        hits.load(Ordering::SeqCst) > 0,
        "the exploration never reached the fixture"
    );

    let to_public = |url: &Value| {
        Value::from(
            url.as_str()
                .unwrap_or_default()
                .replacen(&local, &public, 1),
        )
    };
    let reference_from = |trace: &Value, finding_id: &str, rule: &str, selector: &str| {
        json!({
            "finding_id": finding_id,
            "final_url": to_public(&trace["final_url"]),
            "viewport": trace["viewport"],
            "config": {},
            "actions": trace["actions"],
            "test_id": format!("axe-core:{rule}"),
            "target": {"selector": selector, "role": trace["target"]["role"], "name": trace["target"]["name"]},
            "provenance": trace["provenance"],
            "complete": trace["complete"],
        })
    };
    let page_url = to_public(&trace["final_url"]);
    assert_eq!(
        page_url,
        Value::from(format!("{public}/menu.html")),
        "{trace}"
    );

    // 2. L'audit de référence de l'état atteint (menu ouvert), par le même moteur.
    let audit = guided
        .replay(StateReplayRequest {
            steps: vec![
                GuidedStep::Navigate {
                    url: format!("{public}/menu.html"),
                },
                GuidedStep::AccessibilityTree,
                GuidedStep::ClickRef {
                    reference: "ax-role=button;name=Menu".into(),
                },
                GuidedStep::AccessibilityTree,
            ],
            viewport: Some((1280, 800)),
            target_selector: Some("#search".into()),
            target_role: None,
            target_name: None,
            auth_origins: Vec::new(),
            auth_headers: Default::default(),
            timeout: Some(std::time::Duration::from_secs(60)),
        })
        .await
        .expect("reference audit of the opened menu");
    let pick = |rule: &str, target: &str| {
        let finding = audit
            .findings
            .iter()
            .find(|f| f.rule == rule && f.target == target)
            .unwrap_or_else(|| panic!("axe must report {rule} on {target}: {:?}", audit.findings));
        serde_json::to_value(finding).expect("finding")
    };
    let button = pick("button-name", "#search");
    let image = pick("image-alt", "#hero");
    assert!(
        button["html"]
            .as_str()
            .is_some_and(|h| h.contains("id=\"search\""))
            && button["details"].as_str().is_some_and(|d| !d.is_empty()),
        "the reference finding keeps the observed element and axe's reason: {button}"
    );
    let page: Vec<Value> = audit
        .findings
        .iter()
        .map(|f| serde_json::to_value(f).expect("finding"))
        .collect();
    let button_id = button["id"].as_str().expect("finding id").to_owned();
    let reference = reference_from(&trace, &button_id, "button-name", "#search");

    // 3. Confirmé avant correction : le rejeu de l'état retrouve le défaut.
    let before = verify(&server, &reference, &button, &page).await;
    assert_eq!(status(&before), ("persisting", None), "{before}");

    // 4. Ciblage source : correspondance unique, de confiance haute.
    let request: SourceMapRequest = serde_json::from_value(json!({
        "source_root": root.path(),
        "findings": [{"id": button_id, "selector": "#search"}, {"id": image["id"], "selector": "#hero"}]
    }))
    .expect("source_map request");
    let mapped = server
        .source_map(Parameters(request))
        .await
        .expect("source_map")
        .0;
    assert_eq!(mapped.mapped.len(), 2, "{mapped:?}");
    for hit in &mapped.mapped {
        assert_eq!(hit.source_location.file, "menu.html");
        assert_eq!(hit.confidence, rgaa_mcp::MatchConfidence::High, "{hit:?}");
        assert!(!hit.matched_on.is_empty() && !hit.source_location.snippet.is_empty());
    }
    let line_of = |id: &Value| {
        mapped
            .mapped
            .iter()
            .find(|hit| id.as_str() == Some(hit.finding_id.as_str()))
            .map(|hit| hit.source_location.line)
            .expect("mapped line")
    };

    // 5. Propositions : le bouton est applicable ; l'image au rôle ambigu reste à revoir.
    let issue = |finding: &Value, summary: &str| {
        json!({
            "id": finding["id"], "rule": finding["rule"], "element_html": "",
            "page_url": finding["url"],
            "source_locations": [{"file": "menu.html", "line": line_of(&finding["id"])}],
            "summary": summary, "remediation": "", "criteria": []
        })
    };
    let request: RemediationRequest = serde_json::from_value(json!({"issues": [
        issue(&button, "button has no accessible name"),
        issue(&image, "image informative or decorative role is ambiguous"),
    ]}))
    .expect("remediate request");
    let outcomes = server
        .remediate(Parameters(request))
        .expect("remediate")
        .0
        .outcomes;
    let proposal = match &outcomes[0] {
        RemediationOutcomeDto::Ok { proposal, .. } => proposal.clone(),
        other => panic!("the button must get an applicable proposal: {other:?}"),
    };
    let anchor = proposal
        .source_anchor
        .clone()
        .expect("source-anchored proposal");
    assert_eq!(anchor.file, "menu.html");
    assert_eq!(anchor.confidence, "high");
    assert_eq!(anchor.expected, original);
    match &outcomes[1] {
        RemediationOutcomeDto::Error { code, message, .. } => {
            assert_eq!(code, "NeedsReview", "{message}");
        }
        other => panic!("the ambiguous image must stay to review: {other:?}"),
    }
    assert!(
        !outcomes.iter().any(|o| matches!(o, RemediationOutcomeDto::Ok { proposal, .. } if proposal.diff.contains("alt=\"\""))),
        "no generic alt=\"\" may be offered as applicable"
    );

    // 6. Le relecteur détient la clé : une source modifiée entre-temps invalide la proposition.
    let key = ApprovalKey::new(b"reviewer-secret-for-this-test".to_vec());
    let mut patch: PatchProposal =
        serde_json::from_value(serde_json::to_value(&proposal).expect("proposal"))
            .expect("patch proposal");
    let token = patch.approval_token(&key);
    patch.approve("relecteur", &token, &key).expect("approval");
    std::fs::write(
        &file,
        format!("{original}\n<!-- édité après la proposition -->\n"),
    )
    .expect("edit source");
    let stale = std::fs::read_to_string(&file).expect("read source");
    assert!(matches!(
        patch.validate_source(&stale),
        Err(RemediationError::SourceChanged { .. })
    ));
    let mut lifecycle = FindingLifecycle::new(&button_id);
    for (state, reason) in [
        (FindingState::Triaged, "reviewed"),
        (FindingState::FixProposed, "proposal"),
        (FindingState::AwaitingApproval, "awaiting"),
    ] {
        lifecycle
            .transition(state, "auditor", reason)
            .expect("lifecycle transition");
    }
    assert!(matches!(
        lifecycle.apply_approved(&patch, &stale, &key, "relecteur"),
        Err(RemediationError::SourceChanged { .. })
    ));
    assert_eq!(lifecycle.state, FindingState::AwaitingApproval);
    let stale_replay = verify(&server, &reference, &button, &page).await;
    assert_eq!(
        status(&stale_replay),
        ("persisting", None),
        "{stale_replay}"
    );

    // 7. Source rétablie : la proposition approuvée s'applique hors navigateur.
    std::fs::write(&file, &original).expect("restore source");
    let current = std::fs::read_to_string(&file).expect("read source");
    patch
        .validate_source(&current)
        .expect("fingerprint matches");
    patch.ensure_approved(&key).expect("approved");
    std::fs::write(&file, &anchor.replacement).expect("apply the approved proposal");

    // 8. Corrigé seulement après le rejeu complet ; l'image, elle, reste ouverte.
    let after = verify(&server, &reference, &button, &page).await;
    assert_eq!(status(&after), ("fixed", None), "{after}");
    assert_eq!(after["new_findings"], json!([]), "{after}");
    let image_reference = reference_from(
        &trace,
        image["id"].as_str().expect("id"),
        "image-alt",
        "#hero",
    );
    let image_after = verify(&server, &image_reference, &image, &page).await;
    assert_eq!(status(&image_after), ("persisting", None), "{image_after}");

    // 9. Sur la page corrigée, rien de non reproductible ne devient `fixed`.
    let mut ambiguous_finding = button.clone();
    ambiguous_finding["target"] = json!("[id]");
    let ambiguous = verify(
        &server,
        &reference_from(&trace, &button_id, "button-name", "[id]"),
        &ambiguous_finding,
        &page,
    )
    .await;
    assert_eq!(
        status(&ambiguous),
        ("unverified", Some("target_ambiguous")),
        "{ambiguous}"
    );

    let truncated_trace = explore(Some(1)).await;
    assert_eq!(truncated_trace["truncated"], true, "{truncated_trace}");
    assert_eq!(truncated_trace["complete"], false);
    let truncated = verify(
        &server,
        &reference_from(&truncated_trace, &button_id, "button-name", "#search"),
        &button,
        &page,
    )
    .await;
    assert_eq!(
        status(&truncated),
        ("unverified", Some("reference_incomplete")),
        "{truncated}"
    );

    let timed_out = verify_with(&server, &reference, &button, &page, Some(1)).await;
    assert_eq!(
        status(&timed_out),
        ("unverified", Some("timeout")),
        "{timed_out}"
    );

    let mut asserting = reference.clone();
    asserting["actions"]
        .as_array_mut()
        .expect("actions")
        .push(json!({"kind": "assert_state", "expected": {"rgaa-e2e-impossible": true}}));
    let assertion = verify(&server, &asserting, &button, &page).await;
    assert_eq!(
        status(&assertion),
        ("unverified", Some("assertion_failed")),
        "{assertion}"
    );

    let mut authenticated = reference.clone();
    authenticated["required_secrets"] = json!(["cookies"]);
    let auth = verify(&server, &authenticated, &button, &page).await;
    assert_eq!(
        status(&auth),
        ("unverified", Some("auth_missing")),
        "{auth}"
    );
}
