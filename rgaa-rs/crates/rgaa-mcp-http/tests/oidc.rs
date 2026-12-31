//! Mode hébergé OAuth 2.1 / OIDC du MCP HTTP (#1056).
//!
//! Un fournisseur d'identité factice (découverte OIDC + JWKS) tourne sur un
//! port éphémère ; les jetons d'accès sont des JWT RS256 signés par les clés
//! de test de `tests/fixtures/oidc` (jamais utilisées ailleurs). Le parcours
//! rejoué est celui de ChatGPT et de Codex CLI : 401 avec `WWW-Authenticate`,
//! découverte des métadonnées RFC 9728, `tools/list`, audit, résultat, refus.
//!
//! Les variables d'environnement sont process-global : les cas qui y touchent
//! sont sérialisés par un mutex.

use jsonwebtoken::{encode, EncodingKey, Header};
use rgaa_mcp::{
    AnalyzeService, GuidedService, McpFailure, NoOpStorageService, OrchestrationService,
    RemediationServiceImpl, ToolServer,
};
use rgaa_mcp_http::{app_with_oidc, AppState, OidcConfig, OidcVerifier};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

static ENV: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const AUDIENCE: &str = "https://holo.example.eu/mcp";
const ORGANISATION: &str = "agence-a";
const CLE_A: &[u8] = include_bytes!("fixtures/oidc/cle-a.pem");
const CLE_B: &[u8] = include_bytes!("fixtures/oidc/cle-b.pem");
const COMPTE_A: &str = "00000000-0000-0000-0000-0000000000a1";

fn jwk(nom: &str) -> Value {
    let brut = match nom {
        "cle-a" => include_str!("fixtures/oidc/cle-a.jwk.json"),
        _ => include_str!("fixtures/oidc/cle-b.jwk.json"),
    };
    serde_json::from_str(brut).expect("jwk")
}

struct StubAnalyze;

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
        Box::pin(async move {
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

async fn ecouter(app: axum::Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    addr
}

/// Fournisseur factice ; `cles` est le JWKS servi, modifiable pour la rotation.
struct Idp {
    issuer: String,
    cles: Arc<Mutex<Vec<Value>>>,
    delai_jwks_ms: Arc<AtomicU64>,
    requetes_jwks: Arc<AtomicUsize>,
    jwks_indisponible: Arc<AtomicBool>,
}

async fn idp(cles: Vec<Value>) -> Idp {
    let cles = Arc::new(Mutex::new(cles));
    let delai_jwks_ms = Arc::new(AtomicU64::new(0));
    let requetes_jwks = Arc::new(AtomicUsize::new(0));
    let jwks_indisponible = Arc::new(AtomicBool::new(false));
    let issuer = Arc::new(Mutex::new(String::new()));
    let (c, i, d, n, e) = (
        Arc::clone(&cles),
        Arc::clone(&issuer),
        Arc::clone(&delai_jwks_ms),
        Arc::clone(&requetes_jwks),
        Arc::clone(&jwks_indisponible),
    );
    let app = axum::Router::new()
        .route(
            "/.well-known/openid-configuration",
            axum::routing::get(move || {
                let issuer = i.lock().expect("issuer").clone();
                async move {
                    axum::Json(json!({"issuer": issuer, "jwks_uri": format!("{issuer}/jwks")}))
                }
            }),
        )
        .route(
            "/jwks",
            axum::routing::get(move || {
                let delai = d.load(Ordering::Relaxed);
                n.fetch_add(1, Ordering::Relaxed);
                let keys = c.lock().expect("cles").clone();
                let indisponible = e.load(Ordering::Relaxed);
                async move {
                    tokio::time::sleep(std::time::Duration::from_millis(delai)).await;
                    let status = if indisponible {
                        axum::http::StatusCode::SERVICE_UNAVAILABLE
                    } else {
                        axum::http::StatusCode::OK
                    };
                    (status, axum::Json(json!({"keys": keys})))
                }
            }),
        );
    let addr = ecouter(app).await;
    let url = format!("http://{addr}");
    *issuer.lock().expect("issuer") = url.clone();
    Idp {
        issuer: url,
        cles,
        delai_jwks_ms,
        requetes_jwks,
        jwks_indisponible,
    }
}

fn config(issuer: &str) -> OidcConfig {
    OidcConfig {
        issuer: issuer.to_owned(),
        audience: AUDIENCE.to_owned(),
        organisation: ORGANISATION.to_owned(),
        claim_organisation: "organization".to_owned(),
    }
}

async fn holo(issuer: &str) -> SocketAddr {
    ecouter(app_with_oidc(
        AppState::new(test_server()),
        None,
        OidcVerifier::new(config(issuer)),
    ))
    .await
}

fn maintenant() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Revendications d'un jeton valide ; chaque cas en altère une.
fn claims(issuer: &str, scope: &str) -> Value {
    json!({
        "iss": issuer,
        "aud": AUDIENCE,
        "sub": "alice",
        "exp": maintenant() + 300,
        "iat": maintenant(),
        "scope": format!("openid {scope}"),
        "organization": [ORGANISATION],
    })
}

fn signer(cle: &[u8], kid: &str, claims: &Value) -> String {
    let mut header = Header::new(jsonwebtoken::Algorithm::RS256);
    header.kid = Some(kid.to_owned());
    encode(
        &header,
        claims,
        &EncodingKey::from_rsa_pem(cle).expect("pem"),
    )
    .expect("jwt")
}

async fn rpc(
    addr: SocketAddr,
    token: Option<&str>,
    body: Value,
) -> (reqwest::StatusCode, Option<String>, Value) {
    let mut req = reqwest::Client::new()
        .post(format!("http://{addr}/mcp"))
        .json(&body);
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    let resp = req.send().await.expect("post");
    let status = resp.status();
    let www = resp
        .headers()
        .get("www-authenticate")
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    (status, www, resp.json().await.unwrap_or(Value::Null))
}

fn liste() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})
}

fn appel(outil: &str, arguments: Value) -> Value {
    json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name": outil, "arguments": arguments}})
}

fn noms(body: &Value) -> Vec<String> {
    body["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["name"].as_str().map(ToOwned::to_owned))
        .collect()
}

/// Critère « tests tools/list, audit, résultat et refus auth » : le parcours
/// d'installation de ChatGPT et de Codex CLI, de la découverte au résultat.
#[tokio::test]
async fn parcours_client_decouverte_liste_audit_resultat() {
    let _garde = ENV.lock().await;
    let idp = idp(vec![jwk("cle-a")]).await;
    let addr = holo(&idp.issuer).await;

    // 1. Sans jeton : 401 et pointeur vers les métadonnées (RFC 9728 §5.1).
    let (status, www, _) = rpc(addr, None, liste()).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    let www = www.expect("www-authenticate");
    let metadata_url = "https://holo.example.eu/.well-known/oauth-protected-resource/mcp";
    assert!(
        www.contains(&format!(r#"resource_metadata="{metadata_url}""#)),
        "{www}"
    );

    // 2. Les métadonnées nomment l'IdP externe et les scopes de persona.
    let metadata: Value = reqwest::get(format!(
        "http://{addr}/.well-known/oauth-protected-resource/mcp"
    ))
    .await
    .expect("metadata")
    .json()
    .await
    .expect("json");
    assert_eq!(metadata["resource"], AUDIENCE);
    assert_eq!(metadata["authorization_servers"], json!([idp.issuer]));
    assert_eq!(
        metadata["scopes_supported"],
        json!(["holo:auditeur", "holo:agence", "holo:admin"])
    );

    // 3. Initialisation authentifiée du connecteur distant.
    let token = signer(CLE_A, "cle-a", &claims(&idp.issuer, "holo:auditeur"));
    let init = json!({
        "jsonrpc": "2.0", "id": 0, "method": "initialize",
        "params": {"protocolVersion": "2025-03-26", "capabilities": {},
                   "clientInfo": {"name": "test", "version": "1"}}
    });
    let (status, _, body) = rpc(addr, Some(&token), init).await;
    assert_eq!(status, reqwest::StatusCode::OK);
    let result = &body["result"];
    assert_eq!(result["protocolVersion"], "2025-03-26");
    assert_eq!(result["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(result["capabilities"]["tools"].is_object());
    let ready = json!({"jsonrpc":"2.0", "method":"notifications/initialized"});
    let (status, _, _) = rpc(addr, Some(&token), ready).await;
    assert_eq!(status, reqwest::StatusCode::NO_CONTENT);

    // 4. Découverte, audit et résultat structuré.
    let (status, _, body) = rpc(addr, Some(&token), liste()).await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert!(noms(&body).contains(&"a11y.analyze".to_owned()));
    let (status, _, body) = rpc(
        addr,
        Some(&token),
        appel("a11y.analyze", json!({"url": "https://1.1.1.1"})),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(
        body.get("error").is_none() && body["result"].is_object(),
        "{body}"
    );
    assert_eq!(body["result"]["isError"], false);
    let audit = &body["result"]["structuredContent"];
    assert_eq!(audit["url"], "https://1.1.1.1");
    assert_eq!(audit["completed"], true);
    assert_eq!(audit["errors"], json!([]));
}

#[tokio::test]
async fn le_jeton_admin_ne_peut_pas_elargir_le_profil_minimal() {
    let _garde = ENV.lock().await;
    let idp = idp(vec![jwk("cle-a")]).await;
    let server =
        test_server().with_capability_profile(rgaa_mcp::registry::CapabilityProfile::Minimal);
    let addr = ecouter(app_with_oidc(
        AppState::new(server),
        None,
        OidcVerifier::new(config(&idp.issuer)),
    ))
    .await;
    let token = signer(CLE_A, "cle-a", &claims(&idp.issuer, "holo:admin"));
    let (_, _, body) = rpc(addr, Some(&token), liste()).await;
    let outils = noms(&body);
    assert!(outils.iter().any(|n| n == "a11y.analyze"));
    assert!(!outils.iter().any(|n| n == "seo.evaluate"));

    let (_, _, body) = rpc(addr, Some(&token), appel("seo.evaluate", json!({}))).await;
    assert!(
        body["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("capability profile")),
        "{body}"
    );
}

/// Critère « vérification JWT » : signature, émetteur, audience, expiration, algorithme.
#[tokio::test]
async fn les_jetons_invalides_sont_refuses_en_401() {
    let idp = idp(vec![jwk("cle-a")]).await;
    let addr = holo(&idp.issuer).await;
    let valide = claims(&idp.issuer, "holo:auditeur");
    let altere = |cle: &str, valeur: Value| {
        let mut c = valide.clone();
        c[cle] = valeur;
        c
    };
    let cas = [
        (
            "expiré",
            signer(CLE_A, "cle-a", &altere("exp", json!(maintenant() - 3600))),
        ),
        (
            "pas encore valide",
            signer(CLE_A, "cle-a", &altere("nbf", json!(maintenant() + 3600))),
        ),
        (
            "audience",
            signer(
                CLE_A,
                "cle-a",
                &altere("aud", json!("https://autre.example/mcp")),
            ),
        ),
        (
            "émetteur",
            signer(
                CLE_A,
                "cle-a",
                &altere("iss", json!("https://idp.pirate.example")),
            ),
        ),
        // Signé par une autre clé sous le kid de la bonne.
        ("signature", signer(CLE_B, "cle-a", &valide)),
        (
            "HS256",
            encode(
                &Header {
                    kid: Some("cle-a".into()),
                    ..Header::new(jsonwebtoken::Algorithm::HS256)
                },
                &valide,
                &EncodingKey::from_secret(b"secret"),
            )
            .expect("jwt"),
        ),
        ("illisible", "pas-un-jwt".to_owned()),
    ];
    for (nom, token) in cas {
        let (status, www, _) = rpc(addr, Some(&token), liste()).await;
        assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED, "{nom}");
        assert!(
            www.is_some_and(|w| w.contains(r#"error="invalid_token""#)),
            "{nom}"
        );
    }
}

/// Critère « scope organisation » et tests cross-tenant : le jeton valide
/// d'une autre agence n'atteint pas cette instance.
#[tokio::test]
async fn un_jeton_d_une_autre_organisation_est_refuse() {
    let idp = idp(vec![jwk("cle-a")]).await;
    let addr = holo(&idp.issuer).await;
    for organisation in [json!(["agence-b"]), json!("agence-b"), Value::Null] {
        let mut c = claims(&idp.issuer, "holo:admin");
        c["organization"] = organisation.clone();
        let (status, www, _) = rpc(addr, Some(&signer(CLE_A, "cle-a", &c)), liste()).await;
        assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{organisation}");
        assert!(www.is_some_and(|w| w.contains("insufficient_scope")));
    }
}

/// Critère « profils auditeur/agence/développeur/admin » : la persona du
/// scope borne la liste et les appels ; `développeur` n'existe pas en OIDC.
#[tokio::test]
async fn les_personas_bornent_liste_et_appels() {
    let idp = idp(vec![jwk("cle-a")]).await;
    let addr = holo(&idp.issuer).await;
    let jeton = |scope: &str| signer(CLE_A, "cle-a", &claims(&idp.issuer, scope));

    let (_, _, body) = rpc(addr, Some(&jeton("holo:auditeur")), liste()).await;
    let auditeur = noms(&body);
    assert!(
        auditeur.iter().all(|n| !n.starts_with("compte.")),
        "{auditeur:?}"
    );
    let (status, www, _) = rpc(
        addr,
        Some(&jeton("holo:auditeur")),
        appel("compte.list_comptes_clients", json!({})),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN);
    assert!(www.is_some_and(|w| w.contains("insufficient_scope")));

    let (_, _, body) = rpc(addr, Some(&jeton("holo:agence")), liste()).await;
    let agence = noms(&body);
    assert!(agence.contains(&"compte.list_comptes_clients".to_owned()));
    assert!(!agence.contains(&"compte.creer_compte_client".to_owned()));

    let (_, _, body) = rpc(addr, Some(&jeton("holo:admin")), liste()).await;
    assert!(noms(&body).contains(&"compte.creer_compte_client".to_owned()));

    for scope in ["holo:developpeur", ""] {
        let (status, _, _) = rpc(addr, Some(&jeton(scope)), liste()).await;
        assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "scope {scope:?}");
    }
}

/// Critère « rotation et révocation » : une nouvelle clé publiée par l'IdP est
/// suivie sans redémarrage, et la clé retirée cesse d'être acceptée.
#[tokio::test]
async fn la_rotation_des_cles_est_suivie() {
    let idp = idp(vec![jwk("cle-a")]).await;
    let addr = holo(&idp.issuer).await;
    let c = claims(&idp.issuer, "holo:auditeur");
    let ancien = signer(CLE_A, "cle-a", &c);
    assert_eq!(
        rpc(addr, Some(&ancien), liste()).await.0,
        reqwest::StatusCode::OK
    );

    *idp.cles.lock().expect("cles") = vec![jwk("cle-b")];
    tokio::time::sleep(std::time::Duration::from_secs(31)).await;
    let appels_jwks = idp.requetes_jwks.load(Ordering::Relaxed);
    idp.delai_jwks_ms.store(500, Ordering::Relaxed);
    let ancien_refresh = ancien.clone();
    let actualisation =
        tokio::spawn(async move { rpc(addr, Some(&ancien_refresh), liste()).await.0 });
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        while idp.requetes_jwks.load(Ordering::Relaxed) == appels_jwks {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("la récupération JWKS a démarré");
    let debut = std::time::Instant::now();
    assert_eq!(
        rpc(addr, Some(&ancien), liste()).await.0,
        reqwest::StatusCode::OK,
        "une lecture de clé en cache ne bloque pas pendant le rafraîchissement"
    );
    assert!(debut.elapsed() < std::time::Duration::from_millis(400));
    assert_eq!(
        actualisation.await.expect("requête"),
        reqwest::StatusCode::UNAUTHORIZED
    );
    let nouveau = signer(CLE_B, "cle-b", &c);
    assert_eq!(
        rpc(addr, Some(&nouveau), liste()).await.0,
        reqwest::StatusCode::OK
    );
}

#[tokio::test]
async fn un_echec_jwks_est_503_sans_challenge_invalid_token_y_compris_en_cooldown() {
    let idp = idp(vec![]).await;
    let addr = holo(&idp.issuer).await;
    idp.jwks_indisponible.store(true, Ordering::Relaxed);
    let jeton = signer(CLE_A, "cle-a", &claims(&idp.issuer, "holo:auditeur"));
    for _ in 0..2 {
        let (status, www, _) = rpc(addr, Some(&jeton), liste()).await;
        assert_eq!(status, reqwest::StatusCode::SERVICE_UNAVAILABLE);
        assert!(www.is_none());
    }
}

/// Critère « scope compte » : le `sub` du jeton est l'identité des accords
/// clients (#1004) ; sans accord sur le compte, l'appel est refusé.
#[tokio::test]
async fn le_sujet_du_jeton_porte_les_accords_par_compte() {
    let _garde = ENV.lock().await;
    std::env::set_var(
        "RGAA_ACCORDS_CLIENTS",
        format!(r#"[{{"identite":"bob","compte_id":"{COMPTE_A}","role":"revue"}}]"#),
    );
    let idp = idp(vec![jwk("cle-a")]).await;
    let addr = holo(&idp.issuer).await;
    let token = signer(CLE_A, "cle-a", &claims(&idp.issuer, "holo:agence"));
    let (status, _, body) = rpc(
        addr,
        Some(&token),
        appel("compte.get_compte_client", json!({"id": COMPTE_A})),
    )
    .await;
    std::env::remove_var("RGAA_ACCORDS_CLIENTS");
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");
    assert!(
        body.to_string()
            .contains("not authorized for this client account"),
        "{body}"
    );
}

/// Décision 23 : les jetons fixes restent au local ; combinés à OIDC, ou
/// avec un OIDC à moitié configuré, le serveur refuse de démarrer.
#[tokio::test]
async fn jetons_fixes_et_oidc_incomplet_refusent_le_demarrage() {
    let _garde = ENV.lock().await;
    let args = |token: Option<&str>| rgaa_mcp_http::McpServerArgs {
        port: 0,
        host: "0.0.0.0".into(),
        cors_origin: None,
        auth_token: token.map(ToOwned::to_owned),
        stdio: false,
        profile: None,
    };
    std::env::set_var("RGAA_MCP_OIDC_ISSUER", "https://id.example.eu/realms/a");
    std::env::set_var("RGAA_MCP_OIDC_ORGANISATION", ORGANISATION);
    let incomplet = rgaa_mcp_http::run(args(None)).await;
    std::env::set_var("RGAA_MCP_OIDC_AUDIENCE", AUDIENCE);
    let combine = rgaa_mcp_http::run(args(Some("jeton-fixe"))).await;
    for name in [
        "RGAA_MCP_OIDC_ISSUER",
        "RGAA_MCP_OIDC_ORGANISATION",
        "RGAA_MCP_OIDC_AUDIENCE",
    ] {
        std::env::remove_var(name);
    }
    let incomplet = incomplet.expect_err("audience manquante").to_string();
    assert!(incomplet.contains("RGAA_MCP_OIDC_AUDIENCE"), "{incomplet}");
    let combine = combine.expect_err("jeton fixe + OIDC").to_string();
    assert!(combine.contains("cannot be combined"), "{combine}");
}
