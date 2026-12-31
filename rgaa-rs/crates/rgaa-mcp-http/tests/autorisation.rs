//! Identité → comptes clients à la couture HTTP du MCP (#1004).
//!
//! Mode local mono-agence : inchangé (jeton partagé, aucune vérification par
//! compte). Mode hébergé : `RGAA_MCP_IDENTITES` établit l'identité du porteur
//! du jeton, `RGAA_ACCORDS_CLIENTS` dit quel rôle elle porte sur quel compte
//! client — et la frontière refuse avant distribution.
//!
//! Les variables d'environnement sont process-global : les cas sont sérialisés
//! par un mutex (et `cargo nextest`, un processus par test, les isole de toute
//! façon).

use rgaa_mcp::{
    AnalyzeService, GuidedService, McpFailure, NoOpStorageService, OrchestrationService,
    RemediationServiceImpl, ToolServer,
};
use rgaa_mcp_http::{app_with_auth_complete, AppState, IDENTITES_ENV};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;

const ACCORDS_ENV: &str = "RGAA_ACCORDS_CLIENTS";
const COMPTE_BASE_ENV: &str = "RGAA_COMPTE_BASE_URL";
const COMPTE_KEY_ENV: &str = "RGAA_COMPTE_API_KEY";

/// Sérialise les cas qui touchent aux variables d'environnement.
static ENV: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const JETON_ALICE: &str = "jeton-alice";
const JETON_BOB: &str = "jeton-bob";
const IDENTITES: &str = r#"{"jeton-alice":"alice","jeton-bob":"bob"}"#;

const COMPTE_A: &str = "00000000-0000-0000-0000-0000000000a1";
const COMPTE_B: &str = "00000000-0000-0000-0000-0000000000b2";

struct StubAnalyze;

impl AnalyzeService for StubAnalyze {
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
        Box::pin(async { Err(McpFailure::unsupported("stub")) })
    }
}

fn test_server() -> ToolServer {
    ToolServer::new(
        Arc::new(StubAnalyze),
        Arc::new(RemediationServiceImpl::default()),
        Arc::new(StubGuided),
        Arc::new(OrchestrationService::new()),
        Arc::new(NoOpStorageService),
    )
    .with_license(Arc::new(rgaa_license::LicenseGate::unrestricted()))
}

fn reset_env() {
    std::env::remove_var(IDENTITES_ENV);
    std::env::remove_var(ACCORDS_ENV);
    std::env::remove_var(COMPTE_BASE_ENV);
    std::env::remove_var(COMPTE_KEY_ENV);
}

/// Serveur MCP sur un port éphémère, avec jeton et/ou table d'identités.
async fn spawn_serveur(
    token: Option<&str>,
    identites: Option<&str>,
) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    spawn_serveur_avec(test_server(), token, identites).await
}

async fn spawn_serveur_avec(
    server: ToolServer,
    token: Option<&str>,
    identites: Option<&str>,
) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let app = app_with_auth_complete(AppState::new(server), None, token, identites);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (addr, handle)
}

/// Instance « compte » factice : sert la liste des comptes à `compte_list`.
async fn spawn_instance(comptes: Value) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let app = axum::Router::new().route(
        "/v1/comptes",
        axum::routing::get(move || async move { axum::Json(comptes.clone()) }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (addr, handle)
}

async fn tools_call(
    addr: SocketAddr,
    token: &str,
    name: &str,
    arguments: Value,
) -> (reqwest::StatusCode, Value) {
    let response = reqwest::Client::new()
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(token)
        // Ces tests portent sur l'autorisation de compte, pas sur la confirmation d'écriture.
        .header("x-rgaa-confirm-write", "true")
        .json(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}
        }))
        .send()
        .await
        .expect("post");
    let status = response.status();
    let body: Value = response.json().await.expect("json body");
    (status, body)
}

/// Un appel distribué mais sans instance « compte » configurée : l'erreur
/// propre à l'outil prouve que la frontière d'autorisation l'a laissé passer.
fn distribue_sans_instance(body: &Value) -> bool {
    body["error"]["message"]
        .as_str()
        .is_some_and(|message| message.contains("RGAA_COMPTE_BASE_URL"))
}

fn refuse(body: &Value, attendu: &str) -> bool {
    body["error"]["message"]
        .as_str()
        .is_some_and(|message| message.contains(attendu))
}

/// Le mode local mono-agence (jeton partagé) ne vérifie rien, même avec un
/// répertoire d'accords configuré : la vérification par compte exige des
/// identités, pas seulement un jeton.
#[tokio::test]
async fn le_mode_jeton_partage_ne_verifie_rien() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(
        ACCORDS_ENV,
        format!(r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"revue"}}]"#),
    );
    // Jeton partagé classique, pas de table d'identités : mode mono-agence.
    let (addr, handle) = spawn_serveur(Some("s3cret"), None).await;
    let (status, body) = tools_call(
        addr,
        "s3cret",
        "cartographier_compte_client",
        json!({"compte_id": COMPTE_B}),
    )
    .await;
    // Le compte B n'a aucun accord, mais sans identité il n'y a rien à
    // vérifier : l'appel est distribué (puis échoue faute d'instance).
    assert_eq!(status, reqwest::StatusCode::OK);
    assert!(distribue_sans_instance(&body), "{body}");
    handle.abort();
    reset_env();
}

/// Refus de démarrer : un répertoire d'accords sans source d'identité ne peut
/// pas décider pour qui.
#[tokio::test]
async fn des_accords_sans_identites_refusent_le_demarrage() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(ACCORDS_ENV, "[]");
    let error = rgaa_mcp_http::run(rgaa_mcp_http::McpServerArgs {
        host: "127.0.0.1".to_owned(),
        port: 0,
        cors_origin: None,
        auth_token: Some("s3cret".to_owned()),
        stdio: false,
        profile: None,
    })
    .await
    .unwrap_err();
    assert!(matches!(
        error,
        rgaa_mcp_http::ServeError::AccordsSansIdentites
    ));
    reset_env();
}

#[tokio::test]
async fn un_jeton_hors_de_la_table_est_refuse() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(IDENTITES_ENV, IDENTITES);
    let (addr, handle) = spawn_serveur(None, Some(IDENTITES)).await;
    // Révocation côté MCP : le jeton sorti de la table n'est plus personne.
    let (status, body) = tools_call(addr, "jeton-revoque", "list_criteria", json!({})).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    assert!(body.get("result").is_none());
    handle.abort();
    reset_env();
}

#[tokio::test]
async fn rotation_et_retrait_d_un_jeton_revoquent_l_ancienne_identite() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(
        ACCORDS_ENV,
        format!(r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"collecte"}}]"#),
    );

    let (old_addr, old_handle) = spawn_serveur(None, Some(r#"{"ancien":"alice"}"#)).await;
    let (status, _) = tools_call(
        old_addr,
        "ancien",
        "cartographier_compte_client",
        json!({"compte_id": COMPTE_A}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);
    old_handle.abort();

    // Recharger la table lors du redémarrage retire l'ancien jeton et active
    // le nouveau : c'est la procédure de rotation/révocation supportée.
    let (new_addr, new_handle) = spawn_serveur(None, Some(r#"{"nouveau":"alice"}"#)).await;
    let (status, _) = tools_call(
        new_addr,
        "ancien",
        "cartographier_compte_client",
        json!({"compte_id": COMPTE_A}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    let (status, body) = tools_call(
        new_addr,
        "nouveau",
        "cartographier_compte_client",
        json!({"compte_id": COMPTE_A}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert!(distribue_sans_instance(&body), "{body}");

    new_handle.abort();
    reset_env();
}

#[tokio::test]
async fn une_identite_sans_droit_est_refusee_avant_distribution() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(IDENTITES_ENV, IDENTITES);
    std::env::set_var(
        ACCORDS_ENV,
        format!(r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"revue"}}]"#),
    );
    let (addr, handle) = spawn_serveur(None, Some(IDENTITES)).await;

    // Alice revoit le compte A : elle ne collecte pas (rôle insuffisant)…
    let (status, body) = tools_call(
        addr,
        JETON_ALICE,
        "auditer_compte_client",
        json!({"compte_id": COMPTE_A}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN);
    assert!(refuse(&body, "not authorized for this client account"));

    // …et le compte B n'est pas à elle (aucun accord).
    let (status, body) = tools_call(
        addr,
        JETON_ALICE,
        "auditer_compte_client",
        json!({"compte_id": COMPTE_B}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN);
    assert!(refuse(&body, "not authorized for this client account"));

    // Bob n'a aucun accord : même la lecture est refusée.
    let (status, body) = tools_call(
        addr,
        JETON_BOB,
        "get_compte_client",
        json!({"id": COMPTE_A}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN);
    assert!(refuse(&body, "not authorized for this client account"));
    handle.abort();
    reset_env();
}

#[tokio::test]
async fn un_role_accorde_atteint_l_outil() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(IDENTITES_ENV, IDENTITES);
    std::env::set_var(
        ACCORDS_ENV,
        format!(r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"collecte"}}]"#),
    );
    let (addr, handle) = spawn_serveur(None, Some(IDENTITES)).await;

    // Lecture et collecte couvertes par le rôle collecte…
    for (outil, arguments) in [
        (
            "cartographier_compte_client",
            json!({"compte_id": COMPTE_A}),
        ),
        ("auditer_compte_client", json!({"compte_id": COMPTE_A})),
    ] {
        let (status, body) = tools_call(addr, JETON_ALICE, outil, arguments).await;
        assert_eq!(status, reqwest::StatusCode::OK, "{outil}");
        assert!(distribue_sans_instance(&body), "{outil}: {body}");
    }
    // Un compte sans accord reste refusé, rôle ailleurs.
    let (status, _) = tools_call(
        addr,
        JETON_ALICE,
        "cartographier_compte_client",
        json!({"compte_id": COMPTE_B}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN);
    handle.abort();
    reset_env();
}

#[tokio::test]
async fn la_gestion_des_comptes_exige_un_droit_agence() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(IDENTITES_ENV, IDENTITES);
    std::env::set_var(
        ACCORDS_ENV,
        format!(r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"revue"}}]"#),
    );
    let (addr, handle) = spawn_serveur(None, Some(IDENTITES)).await;

    // Revue seulement : pas de création de compte.
    let (status, body) = tools_call(
        addr,
        JETON_ALICE,
        "creer_compte_client",
        json!({"nom": "Nouveau compte"}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN);
    assert!(refuse(&body, "not authorized to manage client accounts"));

    // Administration sur un compte : la gestion d'agence est couverte.
    std::env::set_var(
        ACCORDS_ENV,
        format!(r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"administration"}}]"#),
    );
    let (status, body) = tools_call(
        addr,
        JETON_ALICE,
        "creer_compte_client",
        json!({"nom": "Nouveau compte"}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert!(distribue_sans_instance(&body), "{body}");
    handle.abort();
    reset_env();
}

#[tokio::test]
async fn la_liste_des_comptes_ne_montre_que_les_comptes_accordes() {
    let _garde = ENV.lock().await;
    reset_env();
    let (instance, instance_handle) = spawn_instance(json!([
        {"id": COMPTE_A, "nom": "Compte A"},
        {"id": COMPTE_B, "nom": "Compte B"},
    ]))
    .await;
    std::env::set_var(IDENTITES_ENV, IDENTITES);
    std::env::set_var(COMPTE_BASE_ENV, format!("http://{instance}"));
    std::env::set_var(COMPTE_KEY_ENV, "jeton-instance");
    std::env::set_var(
        ACCORDS_ENV,
        format!(r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"revue"}}]"#),
    );
    let (addr, handle) = spawn_serveur(None, Some(IDENTITES)).await;

    // Alice ne voit que le compte A.
    let (status, body) = tools_call(addr, JETON_ALICE, "list_comptes_clients", json!({})).await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert_eq!(
        body["result"]["structuredContent"],
        json!([{"id": COMPTE_A, "nom": "Compte A"}])
    );

    // Bob, sans accord, ne voit aucun compte.
    let (status, body) = tools_call(addr, JETON_BOB, "list_comptes_clients", json!({})).await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert_eq!(body["result"]["structuredContent"], json!([]));

    // Un accord `*` : toute la liste de l'agence.
    std::env::set_var(
        ACCORDS_ENV,
        r#"[{"identite":"bob","compte_id":"*","role":"collecte"}]"#,
    );
    let (status, body) = tools_call(addr, JETON_BOB, "list_comptes_clients", json!({})).await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert_eq!(
        body["result"]["structuredContent"].as_array().map(Vec::len),
        Some(2)
    );

    handle.abort();
    instance_handle.abort();
    reset_env();
}

/// Le mode local (stdio) n'a pas d'identité à vérifier : le serveur MCP local
/// d'une agence mono-client continue de fonctionner sans configuration.
#[tokio::test]
async fn le_mode_local_sans_configuration_est_inchange() {
    let _garde = ENV.lock().await;
    reset_env();
    // Sans `RGAA_MCP_IDENTITES`, aucune identité n'est résolue : le jeton
    // partagé reste anonyme et la construction du contexte ne porte rien.
    let policy = rgaa_mcp_http::AuthPolicy::complete(None, Some("s3cret"), None);
    let mut h = axum::http::HeaderMap::new();
    h.insert(
        axum::http::header::AUTHORIZATION,
        axum::http::HeaderValue::from_str("Bearer s3cret").unwrap(),
    );
    assert!(policy.identite(&h).is_none());
    assert_eq!(policy.check(&h), Ok(()));
    reset_env();
}

/// #1038 : une campagne rattachée à un compte se lance et se relit sous le
/// même contrôle d'accès que les outils de compte — refus avant distribution.
#[tokio::test]
async fn une_campagne_ne_se_lance_que_sur_un_compte_accorde() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(
        ACCORDS_ENV,
        format!(r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"collecte"}}]"#),
    );
    let (addr, handle) = spawn_serveur(None, Some(IDENTITES)).await;
    let urls = json!(["https://93.184.216.34/a"]);

    let (status, body) = tools_call(
        addr,
        JETON_ALICE,
        "audit.batch_run",
        json!({"urls": urls, "compte_id": COMPTE_B}),
    )
    .await;
    assert_ne!(status, reqwest::StatusCode::OK, "{body}");
    assert!(body.get("result").is_none(), "{body}");
    for outil in ["audit.batch_status", "audit.batch_result"] {
        let (status, body) = tools_call(
            addr,
            JETON_ALICE,
            outil,
            json!({"batch_id": "x", "compte_id": COMPTE_B}),
        )
        .await;
        assert_ne!(status, reqwest::StatusCode::OK, "{outil}: {body}");
    }

    // Sur son propre compte, l'appel franchit la frontière et atteint l'outil
    // (ici sans stockage : l'outil le dit, la frontière ne s'y oppose plus).
    let (status, body) = tools_call(
        addr,
        JETON_ALICE,
        "audit.batch_run",
        json!({"urls": urls, "compte_id": COMPTE_A}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert!(
        body["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("batch not stored")),
        "{body}"
    );

    handle.abort();
    reset_env();
}

/// Un audit stocké, rattaché au compte `compte` par son `audit_run`, ou sans rattachement.
fn audit_stocke(id: &str, url: &str, compte: Option<&str>) -> rgaa_core::AuditResult {
    let mut audit: rgaa_core::AuditResult = serde_json::from_value(json!({
        "audit_id": id, "url": url, "pages": [],
        "total_criteria": 0, "passed": 0, "failed": 0, "na": 0,
        "overall_compliance": 0.0, "taux_global": 0.0, "coverage_percent": 0.0,
        "automatic_verdict_coverage_percent": 0.0, "test_evidence_coverage_percent": 0.0,
        "verified_compliance_percent": 0.0, "etat_conformite": "non_conforme",
        "duration_ms": 1, "audit_complete": true, "audit_type": "complet",
        "domain_observations": []
    }))
    .expect("fixture AuditResult");
    audit.audit_run =
        compte.map(|compte| rgaa_core::AuditRun::from_rgaa_result(&audit, "org-1", compte));
    audit
}

/// Serveur dont l'historique contient `audits`.
async fn serveur_avec_audits(audits: &[rgaa_core::AuditResult]) -> (tempfile::TempDir, ToolServer) {
    use rgaa_mcp::server::{AuditStorageService, LocalAuditStorage};
    let dossier = tempfile::tempdir().expect("temporary directory");
    let storage = Arc::new(LocalAuditStorage::new(dossier.path().join("audits.db")));
    for audit in audits {
        storage.save_audit(audit).await.expect("save audit");
    }
    let server = ToolServer::new(
        Arc::new(StubAnalyze),
        Arc::new(RemediationServiceImpl::default()),
        Arc::new(StubGuided),
        Arc::new(OrchestrationService::new()),
        storage,
    )
    .with_license(Arc::new(rgaa_license::LicenseGate::unrestricted()));
    (dossier, server)
}

/// #1160 : un `audit_id` n'est pas une autorisation. La frontière résout le compte de l'audit
/// stocké et exige un accord du porteur sur ce compte, comme pour un `compte_id` direct.
#[tokio::test]
async fn un_audit_stocke_n_est_lu_que_sur_un_compte_accorde() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(
        ACCORDS_ENV,
        format!(r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"revue"}}]"#),
    );
    let (_dossier, server) = serveur_avec_audits(&[
        audit_stocke("audit-b", "https://b.example/", Some(COMPTE_B)),
        audit_stocke("audit-a1", "https://a.example/", Some(COMPTE_A)),
        audit_stocke("audit-a2", "https://a.example/", Some(COMPTE_A)),
        audit_stocke("audit-libre", "https://libre.example/", None),
    ])
    .await;
    let (addr, handle) = spawn_serveur_avec(server, None, Some(IDENTITES)).await;

    // Grant accordé : l'audit du compte A est servi.
    let (status, body) = tools_call(
        addr,
        JETON_ALICE,
        "a11y.get_audit_result",
        json!({"audit_id": "audit-a1"}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(body.get("error").is_none(), "{body}");

    // Sans grant : l'audit du compte B, ou celui de A pour bob, est refusé avant distribution.
    for (jeton, audit) in [(JETON_ALICE, "audit-b"), (JETON_BOB, "audit-a1")] {
        let (status, body) = tools_call(
            addr,
            jeton,
            "a11y.get_audit_result",
            json!({"audit_id": audit}),
        )
        .await;
        assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{audit}: {body}");
        assert!(refuse(&body, "not authorized"), "{body}");
    }

    // Un audit sans rattachement, ou inconnu, est refusé tant qu'un contrôle par compte est
    // configuré : aucune décision n'a porté sur ce qu'un enregistrement ultérieur servirait.
    for audit in ["audit-libre", "audit-inconnu"] {
        let (status, body) = tools_call(
            addr,
            JETON_ALICE,
            "a11y.get_audit_result",
            json!({"audit_id": audit}),
        )
        .await;
        assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{audit}: {body}");
        assert!(refuse(&body, "not bound to a client account"), "{body}");
    }

    // Le réaudit vérifie chaque audit lu : la référence explicite sur B est refusée…
    let (status, body) = tools_call(
        addr,
        JETON_ALICE,
        "a11y.reaudit",
        json!({"audit_id": "audit-a2", "reference_audit_id": "audit-b"}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");
    // … et la référence implicite (l'audit précédent de la même URL, sur A) passe.
    let (status, body) = tools_call(
        addr,
        JETON_ALICE,
        "a11y.reaudit",
        json!({"audit_id": "audit-a2"}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(body.get("error").is_none(), "{body}");

    handle.abort();
    reset_env();
}

/// #1160 : hors mode identité (jeton partagé), un audit sans rattachement reste lisible.
#[tokio::test]
async fn hors_mode_identite_un_audit_stocke_reste_lisible() {
    let _garde = ENV.lock().await;
    reset_env();
    let (_dossier, server) =
        serveur_avec_audits(&[audit_stocke("audit-libre", "https://libre.example/", None)]).await;
    let (addr, handle) = spawn_serveur_avec(server, Some("s3cret"), None).await;
    let (status, body) = tools_call(
        addr,
        "s3cret",
        "a11y.get_audit_result",
        json!({"audit_id": "audit-libre"}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(body.get("error").is_none(), "{body}");
    assert!(body["result"].to_string().contains("audit-libre"), "{body}");
    handle.abort();
    reset_env();
}

/// #1202 : le rejeu nomme son audit et son compte. La référence est volontairement vide :
/// l'erreur de l'outil prouve que la frontière a laissé passer l'appel.
fn rejeu(audit_id: &str, account_id: &str) -> Value {
    json!({
        "audit_id": audit_id, "account_id": account_id,
        "reference": {}, "reference_finding": {}
    })
}

#[tokio::test]
async fn un_rejeu_exige_un_accord_sur_le_compte_de_son_audit() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(
        ACCORDS_ENV,
        format!(
            r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"revue"}},
                {{"identite":"alice","compte_id":"{COMPTE_B}","role":"revue"}}]"#
        ),
    );
    let (_dossier, server) = serveur_avec_audits(&[
        audit_stocke("audit-a", "https://a.example/", Some(COMPTE_A)),
        audit_stocke("audit-libre", "https://libre.example/", None),
    ])
    .await;
    let (addr, handle) = spawn_serveur_avec(server, None, Some(IDENTITES)).await;

    for outil in ["a11y.verify_replay", "verify_replay"] {
        // Accordé : l'appel atteint l'outil.
        let (_, body) = tools_call(addr, JETON_ALICE, outil, rejeu("audit-a", COMPTE_A)).await;
        assert!(refuse(&body, "not a ReplayReference"), "{outil}: {body}");

        // Sans accord.
        let (status, body) = tools_call(addr, JETON_BOB, outil, rejeu("audit-a", COMPTE_A)).await;
        assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{outil}: {body}");
        assert!(refuse(&body, "not authorized"), "{body}");

        // Audit d'un autre compte que le compte déclaré (même avec les deux accords),
        // non rattaché ou inconnu.
        for (audit, compte) in [
            ("audit-a", COMPTE_B),
            ("audit-libre", COMPTE_A),
            ("audit-inconnu", COMPTE_A),
        ] {
            let (status, body) = tools_call(addr, JETON_ALICE, outil, rejeu(audit, compte)).await;
            assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{audit}: {body}");
            assert!(refuse(&body, "not bound to a client account"), "{body}");
        }

        // Un identifiant vide n'atteint pas le rejeu.
        for (audit, compte) in [(" ", COMPTE_A), ("audit-a", " ")] {
            let (_, body) = tools_call(addr, JETON_ALICE, outil, rejeu(audit, compte)).await;
            assert!(body.get("error").is_some(), "{body}");
            assert!(!refuse(&body, "not a ReplayReference"), "{body}");
        }
    }

    handle.abort();
    reset_env();
}

/// #1202 : jeton partagé ou aucun jeton, aucun contrôle par compte ni par audit stocké.
#[tokio::test]
async fn hors_mode_identite_un_rejeu_n_est_pas_controle_par_compte() {
    let _garde = ENV.lock().await;
    reset_env();
    for token in [Some("s3cret"), None] {
        let (addr, handle) = spawn_serveur(token, None).await;
        let (_, body) = tools_call(
            addr,
            token.unwrap_or_default(),
            "a11y.verify_replay",
            rejeu("audit-inconnu", COMPTE_B),
        )
        .await;
        assert!(refuse(&body, "not a ReplayReference"), "{token:?}: {body}");
        handle.abort();
    }
    reset_env();
}

/// Tient lieu du crawl : rend `audit_stocke` sans rattachement, un identifiant par appel.
struct AuditFactice(std::sync::atomic::AtomicUsize);

impl rgaa_mcp::server::AuditOrchestrationService for AuditFactice {
    fn run_audit(
        &self,
        url: &str,
        _config: &rgaa_core::CrawlConfig,
        _audit_type: rgaa_core::AuditType,
    ) -> Pin<
        Box<dyn std::future::Future<Output = Result<rgaa_core::AuditResult, String>> + Send + '_>,
    > {
        let rang = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let audit = audit_stocke(&format!("audit-url-{rang}"), url, None);
        Box::pin(async move { Ok(audit) })
    }
}

/// Serveur dont `audit_url` enregistre réellement ses audits, sans crawl.
fn serveur_audit_url() -> (tempfile::TempDir, ToolServer) {
    let dossier = tempfile::tempdir().expect("temporary directory");
    let storage = Arc::new(rgaa_mcp::server::LocalAuditStorage::new(
        dossier.path().join("audits.db"),
    ));
    let server = ToolServer::new(
        Arc::new(StubAnalyze),
        Arc::new(RemediationServiceImpl::default()),
        Arc::new(StubGuided),
        Arc::new(AuditFactice(std::sync::atomic::AtomicUsize::new(0))),
        storage,
    )
    .with_license(Arc::new(rgaa_license::LicenseGate::unrestricted()));
    (dossier, server)
}

/// #1167 : en mode identité, `audit_url` rattache l'audit au compte que la frontière a
/// autorisé, si bien que son porteur le relit et qu'un porteur sans accord en est refusé.
#[tokio::test]
async fn audit_url_rattache_l_audit_au_compte_autorise() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(
        ACCORDS_ENV,
        format!(r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"collecte"}}]"#),
    );
    let (_dossier, server) = serveur_audit_url();
    let (addr, handle) = spawn_serveur_avec(server, None, Some(IDENTITES)).await;

    let (status, body) = tools_call(
        addr,
        JETON_ALICE,
        "a11y.audit_url",
        json!({"url": "https://a.example/", "compte_id": COMPTE_A.to_uppercase()}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let resume = &body["result"]["structuredContent"];
    assert_eq!(resume["stored"], true, "{body}");
    let audit_id = resume["audit_id"].as_str().expect("audit_id").to_owned();

    // Le même porteur relit l'audit, rattaché au compte sous sa forme canonique.
    let (status, body) = tools_call(
        addr,
        JETON_ALICE,
        "a11y.get_audit_result",
        json!({"audit_id": audit_id}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(
        body["result"]["structuredContent"]["audit_run"]["account_id"], COMPTE_A,
        "{body}"
    );

    // Un autre porteur, sans accord sur le compte, ne relit ni ne lance.
    let (status, body) = tools_call(
        addr,
        JETON_BOB,
        "a11y.get_audit_result",
        json!({"audit_id": audit_id}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");
    let (status, body) = tools_call(
        addr,
        JETON_BOB,
        "a11y.audit_url",
        json!({"url": "https://a.example/", "compte_id": COMPTE_A}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");

    // Sans compte_id, l'audit serait stocké illisible : refusé avant de lancer quoi que ce soit.
    for alias in ["a11y.audit_url", "audit_url"] {
        let (status, body) = tools_call(
            addr,
            JETON_ALICE,
            alias,
            json!({"url": "https://a.example/"}),
        )
        .await;
        assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{alias}: {body}");
        assert!(refuse(&body, "requires compte_id"), "{body}");
    }

    handle.abort();
    reset_env();
}

/// #1167 : hors mode identité, `audit_url` sans compte_id reste accepté et relisible.
#[tokio::test]
async fn hors_mode_identite_audit_url_reste_sans_compte() {
    let _garde = ENV.lock().await;
    reset_env();
    let (_dossier, server) = serveur_audit_url();
    let (addr, handle) = spawn_serveur_avec(server, Some("s3cret"), None).await;
    let (status, body) = tools_call(
        addr,
        "s3cret",
        "a11y.audit_url",
        json!({"url": "https://libre.example/"}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let audit_id = body["result"]["structuredContent"]["audit_id"]
        .as_str()
        .expect("audit_id")
        .to_owned();
    let (status, body) = tools_call(
        addr,
        "s3cret",
        "a11y.get_audit_result",
        json!({"audit_id": audit_id}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(
        body["result"]["structuredContent"]["audit_run"].is_null(),
        "{body}"
    );
    handle.abort();
    reset_env();
}

fn ids_listes(body: &Value) -> Vec<String> {
    body["result"]["structuredContent"]
        .as_array()
        .unwrap_or_else(|| panic!("liste d'audits : {body}"))
        .iter()
        .map(|resume| resume["id"].as_str().expect("id").to_owned())
        .collect()
}

/// #1160 : en mode identité, `a11y.list_audits` ne liste que les audits des comptes que le
/// porteur peut lire ; la pagination compte ces seuls audits, les audits sans compte sont tus.
#[tokio::test]
async fn list_audits_ne_liste_que_les_comptes_accordes() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(
        ACCORDS_ENV,
        format!(r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"revue"}}]"#),
    );
    let (_dossier, server) = serveur_avec_audits(&[
        audit_stocke("audit-b", "https://b.example/", Some(COMPTE_B)),
        audit_stocke("audit-a1", "https://a.example/", Some(COMPTE_A)),
        audit_stocke("audit-a2", "https://a.example/", Some(COMPTE_A)),
        audit_stocke("audit-libre", "https://libre.example/", None),
    ])
    .await;
    let (addr, handle) = spawn_serveur_avec(server, None, Some(IDENTITES)).await;

    let (status, body) = tools_call(addr, JETON_ALICE, "a11y.list_audits", json!({})).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let mut tous = ids_listes(&body);
    tous.sort();
    assert_eq!(tous, ["audit-a1", "audit-a2"], "{body}");

    // limit et offset ne comptent que les audits visibles.
    let (_, premier) = tools_call(addr, JETON_ALICE, "a11y.list_audits", json!({"limit": 1})).await;
    let (_, second) = tools_call(
        addr,
        JETON_ALICE,
        "a11y.list_audits",
        json!({"limit": 1, "offset": 1}),
    )
    .await;
    let mut pages = [ids_listes(&premier), ids_listes(&second)].concat();
    pages.sort();
    assert_eq!(pages, ["audit-a1", "audit-a2"]);

    // Sans aucun accord, rien n'est listé.
    let (status, body) = tools_call(addr, JETON_BOB, "list_audits", json!({})).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(ids_listes(&body).is_empty(), "{body}");

    handle.abort();
    reset_env();
}

/// #1160 : hors mode identité, `a11y.list_audits` liste tout, audits sans compte compris.
#[tokio::test]
async fn hors_mode_identite_list_audits_liste_tout() {
    let _garde = ENV.lock().await;
    reset_env();
    let (_dossier, server) = serveur_avec_audits(&[
        audit_stocke("audit-b", "https://b.example/", Some(COMPTE_B)),
        audit_stocke("audit-libre", "https://libre.example/", None),
    ])
    .await;
    let (addr, handle) = spawn_serveur_avec(server, Some("s3cret"), None).await;
    let (status, body) = tools_call(addr, "s3cret", "a11y.list_audits", json!({})).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let mut ids = ids_listes(&body);
    ids.sort();
    assert_eq!(ids, ["audit-b", "audit-libre"], "{body}");
    handle.abort();
    reset_env();
}

/// Attend la fin d'une campagne et rend l'`audit_id` de sa première page.
async fn audit_du_lot(addr: SocketAddr, jeton: &str, arguments: Value) -> String {
    let (status, body) = tools_call(addr, jeton, "audit.batch_run", arguments.clone()).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(body.get("error").is_none(), "{body}");
    let lot = &body["result"]["structuredContent"];
    let mut statut = json!({"batch_id": lot["batch_id"]});
    if let Some(compte) = arguments.get("compte_id") {
        statut["compte_id"] = compte.clone();
    }
    for _ in 0..100 {
        let (_, body) = tools_call(addr, jeton, "audit.batch_status", statut.clone()).await;
        let etat = &body["result"]["structuredContent"];
        if etat["state"] != "running" {
            return etat["urls"][0]["audit_id"]
                .as_str()
                .unwrap_or_else(|| panic!("audit_id : {body}"))
                .to_owned();
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("la campagne ne s'est pas terminée");
}

/// #1160 : `audit.batch_run` rattache chaque audit au compte de la campagne, si bien qu'il est
/// relisible en mode identité par le porteur de l'accord, et seulement par lui.
#[tokio::test]
async fn batch_run_rattache_ses_audits_au_compte() {
    let _garde = ENV.lock().await;
    reset_env();
    std::env::set_var(
        ACCORDS_ENV,
        format!(r#"[{{"identite":"alice","compte_id":"{COMPTE_A}","role":"collecte"}}]"#),
    );
    let (_dossier, server) = serveur_audit_url();
    let (addr, handle) = spawn_serveur_avec(server, None, Some(IDENTITES)).await;

    let audit_id = audit_du_lot(
        addr,
        JETON_ALICE,
        // Une IP publique littérale : la garde SSRF du lot ne résout aucun DNS.
        json!({"urls": ["https://93.184.216.34/a"], "compte_id": COMPTE_A.to_uppercase()}),
    )
    .await;
    let (status, body) = tools_call(
        addr,
        JETON_ALICE,
        "a11y.get_audit_result",
        json!({"audit_id": audit_id}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(
        body["result"]["structuredContent"]["audit_run"]["account_id"], COMPTE_A,
        "{body}"
    );
    let (status, body) = tools_call(
        addr,
        JETON_BOB,
        "a11y.get_audit_result",
        json!({"audit_id": audit_id}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");

    handle.abort();
    reset_env();
}

/// #1160 : hors mode identité, une campagne sans compte stocke ses audits sans rattachement.
#[tokio::test]
async fn hors_mode_identite_batch_run_reste_sans_compte() {
    let _garde = ENV.lock().await;
    reset_env();
    let (_dossier, server) = serveur_audit_url();
    let (addr, handle) = spawn_serveur_avec(server, Some("s3cret"), None).await;
    let audit_id = audit_du_lot(
        addr,
        "s3cret",
        json!({"urls": ["https://93.184.216.34/libre"]}),
    )
    .await;
    let (status, body) = tools_call(
        addr,
        "s3cret",
        "a11y.get_audit_result",
        json!({"audit_id": audit_id}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(
        body["result"]["structuredContent"]["audit_run"].is_null(),
        "{body}"
    );
    handle.abort();
    reset_env();
}
