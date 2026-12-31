//! Identité → comptes clients à la couture HTTP de l'API (#1004).
//!
//! Mode par défaut, local mono-agence : pas de répertoire
//! `RGAA_ACCORDS_CLIENTS`, aucune vérification par compte — les routes
//! `/v1/comptes` gardent exactement le comportement existant (isolation par
//! `org_id` au stockage, portée de clé au middleware).
//!
//! Déploiement hébergé : le répertoire est configuré, et chaque opération
//! sur un compte client est vérifiée contre l'identité de la clé d'API
//! appelante. Refus inter-comptes et inter-rôles : 403 ; répertoire
//! illisible : 500 (échec fermé).
//!
//! Le stockage factice garde un pool paresseux vers une adresse morte : une
//! requête qui passe l'autorisation atteint le handler puis échoue en 500,
//! ce qui distingue « refusé par la frontière » (403) de « autorisé, base
//! injoignable » (500). Le filtrage de `GET /v1/comptes` a lieu après la
//! requête base : il est couvert par les tests unitaires du répertoire
//! (`rgaa-core`) et par la couture MCP (`rgaa-mcp-http`).

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::response::Response;
use axum::Router;
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

use rgaa_api::batch::{system_clock, BatchRunner, BatchService, InMemoryBatchStore};
use rgaa_api::routes::{ApiKeyValidator, AuthContext, ADMIN_SCOPE, AUDIT_SCOPE, COMPTE_SCOPE};
use rgaa_api::{build_app_with_api_keys, AppState};
use rgaa_core::{AuditBundle, AuditResult, CrawlConfig};
use rgaa_license::LicenseGate;
use rgaa_orchestrator::Orchestrator;
use rgaa_storage::{AuditSummary, Storage, StorageError};

const ACCORDS_ENV: &str = "RGAA_ACCORDS_CLIENTS";

/// Sérialise les cas qui touchent à la variable d'environnement.
static ENV: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const ORG: Uuid = Uuid::from_u128(0xA11CE);
/// Identités (identifiants de clé) du répertoire de test.
const CLE_ALICE: Uuid = Uuid::from_u128(1);
const CLE_BOB: Uuid = Uuid::from_u128(2);
const CLE_ALICE_AUDIT: Uuid = Uuid::from_u128(3);
/// Comptes clients de l'organisation.
const COMPTE_A: Uuid = Uuid::from_u128(0xA1);
const COMPTE_B: Uuid = Uuid::from_u128(0xB2);

struct DeadStorage {
    pool: sqlx::postgres::PgPool,
}

impl DeadStorage {
    fn new() -> Self {
        Self {
            // Pool paresseux : aucune connexion au démarrage, échec franc à
            // la première requête.
            pool: sqlx::postgres::PgPoolOptions::new()
                .connect_lazy("postgres://rgaa@127.0.0.1:1/mort")
                .expect("pool paresseux"),
        }
    }
}

#[async_trait::async_trait]
impl Storage for DeadStorage {
    fn pool(&self) -> &sqlx::PgPool {
        &self.pool
    }
    async fn save_audit(&self, audit: &AuditResult) -> Result<String, StorageError> {
        Ok(audit.audit_id.clone())
    }
    async fn get_audit(&self, _id: &str) -> Result<Option<AuditResult>, StorageError> {
        Ok(None)
    }
    async fn list_audits(
        &self,
        _limit: usize,
        _offset: usize,
    ) -> Result<Vec<AuditSummary>, StorageError> {
        Ok(vec![])
    }
    async fn delete_audit(&self, _id: &str) -> Result<(), StorageError> {
        Ok(())
    }
    async fn save_audit_log(
        &self,
        _audit_id: &str,
        _action: &str,
        _details: Option<Value>,
    ) -> Result<String, StorageError> {
        Ok(String::new())
    }
    async fn put_bundle(&self, _bundle: &AuditBundle) -> Result<(), StorageError> {
        Ok(())
    }
    async fn get_bundle_by_audit_id(
        &self,
        _audit_id: &str,
    ) -> Result<Option<AuditBundle>, StorageError> {
        Ok(None)
    }
    async fn save_audit_for_org(
        &self,
        _org_id: Uuid,
        audit: &AuditResult,
    ) -> Result<String, StorageError> {
        Ok(audit.audit_id.clone())
    }
    async fn get_audit_for_org(
        &self,
        _org_id: Uuid,
        _id: &str,
    ) -> Result<Option<AuditResult>, StorageError> {
        Ok(None)
    }
    async fn list_audits_for_org(
        &self,
        _org_id: Uuid,
        _limit: usize,
        _offset: usize,
    ) -> Result<Vec<AuditSummary>, StorageError> {
        Ok(vec![])
    }
    async fn delete_audit_for_org(&self, _org_id: Uuid, _id: &str) -> Result<(), StorageError> {
        Ok(())
    }
    async fn put_bundle_for_org(
        &self,
        _org_id: Uuid,
        _bundle: &AuditBundle,
    ) -> Result<(), StorageError> {
        Ok(())
    }
    async fn get_bundle_for_org(
        &self,
        _org_id: Uuid,
        _audit_id: &str,
    ) -> Result<Option<AuditBundle>, StorageError> {
        Ok(None)
    }
    async fn save_research_plan(
        &self,
        _org_id: Uuid,
        _plan: &rgaa_storage::ResearchPlanRow,
    ) -> Result<String, StorageError> {
        Ok(Uuid::new_v4().to_string())
    }
    async fn get_research_plan(
        &self,
        _org_id: Uuid,
        _plan_id: Uuid,
    ) -> Result<Option<rgaa_storage::ResearchPlanRow>, StorageError> {
        Ok(None)
    }
    async fn list_research_plans(
        &self,
        _org_id: Uuid,
        _compte_id: Option<Uuid>,
        _limit: usize,
        _offset: usize,
    ) -> Result<Vec<rgaa_storage::ResearchPlanRow>, StorageError> {
        Ok(vec![])
    }
    async fn update_research_plan_status(
        &self,
        _org_id: Uuid,
        _plan_id: Uuid,
        _new_status: &str,
    ) -> Result<(), StorageError> {
        Ok(())
    }
    async fn save_research_observations(
        &self,
        _org_id: Uuid,
        _plan_id: Uuid,
        _observations: &[rgaa_storage::ResearchObservationRow],
    ) -> Result<(), StorageError> {
        Ok(())
    }
    async fn get_research_observations(
        &self,
        _org_id: Uuid,
        _plan_id: Uuid,
    ) -> Result<Vec<rgaa_storage::ResearchObservationRow>, StorageError> {
        Ok(vec![])
    }
    async fn save_research_clusters(
        &self,
        _org_id: Uuid,
        _plan_id: Uuid,
        _clusters: &[rgaa_storage::ResearchClusterRow],
    ) -> Result<(), StorageError> {
        Ok(())
    }
    async fn get_research_clusters(
        &self,
        _org_id: Uuid,
        _plan_id: Uuid,
    ) -> Result<Vec<rgaa_storage::ResearchClusterRow>, StorageError> {
        Ok(vec![])
    }
}

/// Clés de test : une clé par personne et par portée, comme en production.
struct TestKeys;

#[async_trait::async_trait]
impl ApiKeyValidator for TestKeys {
    async fn authenticate(&self, key: &str, required_scope: &str) -> Option<AuthContext> {
        let (key_id, scopes): (Uuid, Vec<String>) = match (key, required_scope) {
            ("cle-alice", COMPTE_SCOPE) => (CLE_ALICE, vec![COMPTE_SCOPE.into()]),
            ("cle-bob", COMPTE_SCOPE) => (CLE_BOB, vec![COMPTE_SCOPE.into()]),
            ("cle-alice-audit", AUDIT_SCOPE) => (CLE_ALICE_AUDIT, vec![AUDIT_SCOPE.into()]),
            ("cle-admin", ADMIN_SCOPE | COMPTE_SCOPE) => (Uuid::nil(), vec![ADMIN_SCOPE.into()]),
            _ => return None,
        };
        Some(AuthContext {
            org_id: ORG,
            key_id,
            scopes,
        })
    }
}

struct IdleRunner;

#[async_trait::async_trait]
impl BatchRunner for IdleRunner {
    async fn run(
        &self,
        _org_id: Uuid,
        _compte_id: Option<Uuid>,
        _urls: Vec<String>,
        _config: CrawlConfig,
        _on_url: rgaa_orchestrator::BatchObserver,
    ) -> Result<(), String> {
        Ok(())
    }
}

fn app() -> Router {
    let storage: Arc<dyn Storage> = Arc::new(DeadStorage::new());
    let state = AppState {
        orchestrator: Arc::new(Orchestrator::with_storage(storage.clone())),
        storage,
        batches: BatchService::new(
            Arc::new(InMemoryBatchStore::new()),
            Arc::new(IdleRunner),
            system_clock(),
            Arc::new(LicenseGate::unrestricted()),
        ),
        eaa_retention_days: None,
        connector_writes: None,
    };
    build_app_with_api_keys(
        state,
        Arc::new(LicenseGate::unrestricted()),
        Arc::new(TestKeys),
    )
    .expect("router")
}

fn pose_accords(accords: Value) {
    std::env::set_var(ACCORDS_ENV, accords.to_string());
}

fn retire_accords() {
    std::env::remove_var(ACCORDS_ENV);
}

/// Un accord du répertoire : identité (clé), compte (`*` pour tous), rôle.
fn accord(identite: Value, compte: &str, role: &str) -> Value {
    json!({"identite": identite, "compte_id": compte, "role": role})
}

async fn send(
    router: &Router,
    method: Method,
    path: &str,
    key: &str,
    body: Option<Value>,
) -> StatusCode {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {key}"));
    let request = match body {
        Some(value) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(value.to_string()))
            .expect("request"),
        None => builder.body(Body::empty()).expect("request"),
    };
    let response: Response = router.clone().oneshot(request).await.expect("response");
    response.status()
}

/// Le mode local mono-agence : sans répertoire configuré, les opérations sur
/// les comptes gardent le comportement existant — la requête atteint le
/// handler (500 : base de test injoignable), jamais un 403 d'autorisation.
#[tokio::test]
async fn le_mode_local_laisse_les_operations_de_compte_inchangees() {
    let _garde = ENV.lock().await;
    retire_accords();
    let router = app();
    assert_eq!(
        send(
            &router,
            Method::GET,
            &format!("/v1/comptes/{COMPTE_A}"),
            "cle-alice",
            None
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/actifs"),
            "cle-alice",
            Some(json!({"type_actif": "domaine", "valeur": "example.test"}))
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        send(
            &router,
            Method::POST,
            "/v1/comptes",
            "cle-alice",
            Some(json!({"nom": "Nouveau"}))
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
}

#[tokio::test]
async fn un_repertoire_configure_refuse_les_comptes_sans_accord() {
    let _garde = ENV.lock().await;
    pose_accords(json!([accord(
        json!(CLE_BOB.to_string()),
        &COMPTE_B.to_string(),
        "revue"
    )]));
    let router = app();
    // Alice n'a aucun accord : ni lecture, ni écriture, ni gestion.
    assert_eq!(
        send(
            &router,
            Method::GET,
            &format!("/v1/comptes/{COMPTE_A}"),
            "cle-alice",
            None
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &router,
            Method::GET,
            &format!("/v1/comptes/{COMPTE_A}/actifs"),
            "cle-alice",
            None
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/actifs"),
            "cle-alice",
            Some(json!({"type_actif": "domaine", "valeur": "example.test"}))
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/mandat"),
            "cle-alice",
            Some(json!({"portees": ["login"], "date": "2026-01-01", "signataire": "A", "reference_document": "m.pdf"}))
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/fin-suivi"),
            "cle-alice",
            Some(json!({"date": "2026-01-01"}))
        )
        .await,
        StatusCode::FORBIDDEN
    );
    // Création et import : droit au niveau agence, Alice n'en a aucun.
    assert_eq!(
        send(
            &router,
            Method::POST,
            "/v1/comptes",
            "cle-alice",
            Some(json!({"nom": "Nouveau"}))
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &router,
            Method::POST,
            "/v1/comptes/import",
            "cle-alice",
            Some(json!({"urls": ["https://example.test/"]}))
        )
        .await,
        StatusCode::FORBIDDEN
    );
    retire_accords();
}

/// Lecture accordée, écriture refusée : le rôle `revue` couvre la lecture et
/// la décision de revue, pas la gestion du compte.
#[tokio::test]
async fn un_role_accorde_laisse_passer_lectures_et_refuse_les_ecritures() {
    let _garde = ENV.lock().await;
    pose_accords(json!([accord(
        json!(CLE_ALICE.to_string()),
        &COMPTE_A.to_string(),
        "revue"
    )]));
    let router = app();
    assert_eq!(
        send(
            &router,
            Method::GET,
            &format!("/v1/comptes/{COMPTE_A}"),
            "cle-alice",
            None
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        send(
            &router,
            Method::GET,
            &format!("/v1/comptes/{COMPTE_A}/actifs"),
            "cle-alice",
            None
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    // Écriture sur son propre compte : rôle insuffisant.
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/actifs"),
            "cle-alice",
            Some(json!({"type_actif": "domaine", "valeur": "example.test"}))
        )
        .await,
        StatusCode::FORBIDDEN
    );
    retire_accords();
}

/// Le critère central de #1004 : un rôle porteur sur un compte ne ouvre aucun
/// droit sur un autre compte de la même organisation.
#[tokio::test]
async fn le_compte_etranger_est_refuse_meme_avec_un_role_porteur() {
    let _garde = ENV.lock().await;
    pose_accords(json!([accord(
        json!(CLE_ALICE.to_string()),
        &COMPTE_A.to_string(),
        "administration"
    )]));
    let router = app();
    // Son compte : lecture et écriture passent l'autorisation.
    assert_eq!(
        send(
            &router,
            Method::GET,
            &format!("/v1/comptes/{COMPTE_A}"),
            "cle-alice",
            None
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/actifs"),
            "cle-alice",
            Some(json!({"type_actif": "domaine", "valeur": "example.test"}))
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    // Le compte d'à côté : rien, même avec un rôle maximal ailleurs.
    assert_eq!(
        send(
            &router,
            Method::GET,
            &format!("/v1/comptes/{COMPTE_B}"),
            "cle-alice",
            None
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_B}/actifs"),
            "cle-alice",
            Some(json!({"type_actif": "domaine", "valeur": "example.test"}))
        )
        .await,
        StatusCode::FORBIDDEN
    );
    retire_accords();
}

#[tokio::test]
async fn la_creation_de_compte_exige_un_droit_agence() {
    let _garde = ENV.lock().await;
    let router = app();
    // Revue seulement : pas de création, pas d'import.
    pose_accords(json!([accord(
        json!(CLE_ALICE.to_string()),
        &COMPTE_A.to_string(),
        "revue"
    )]));
    assert_eq!(
        send(
            &router,
            Method::POST,
            "/v1/comptes",
            "cle-alice",
            Some(json!({"nom": "Nouveau"}))
        )
        .await,
        StatusCode::FORBIDDEN
    );
    // Administration sur un compte : la gestion d'agence est couverte.
    pose_accords(json!([accord(
        json!(CLE_ALICE.to_string()),
        &COMPTE_A.to_string(),
        "administration"
    )]));
    assert_eq!(
        send(
            &router,
            Method::POST,
            "/v1/comptes",
            "cle-alice",
            Some(json!({"nom": "Nouveau"}))
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        send(
            &router,
            Method::POST,
            "/v1/comptes/import",
            "cle-alice",
            Some(json!({"urls": ["https://example.test/"]}))
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    retire_accords();
}

#[tokio::test]
async fn un_accord_tous_comptes_couvre_tous_les_comptes() {
    let _garde = ENV.lock().await;
    pose_accords(json!([accord(
        json!(CLE_ALICE.to_string()),
        "*",
        "collecte"
    )]));
    let router = app();
    assert_eq!(
        send(
            &router,
            Method::GET,
            &format!("/v1/comptes/{COMPTE_A}"),
            "cle-alice",
            None
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        send(
            &router,
            Method::GET,
            &format!("/v1/comptes/{COMPTE_B}"),
            "cle-alice",
            None
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    // La collecte ne gère pas les comptes, même partout.
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/actifs"),
            "cle-alice",
            Some(json!({"type_actif": "domaine", "valeur": "example.test"}))
        )
        .await,
        StatusCode::FORBIDDEN
    );
    retire_accords();
}

/// Un répertoire configuré mais illisible est un échec fermé : la requête est
/// refusée (500), jamais servie sans vérification.
#[tokio::test]
async fn un_repertoire_illisible_refuse_la_requete() {
    let _garde = ENV.lock().await;
    std::env::set_var(ACCORDS_ENV, "{pas du JSON");
    let router = app();
    assert_eq!(
        send(
            &router,
            Method::GET,
            &format!("/v1/comptes/{COMPTE_A}"),
            "cle-alice",
            None
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    retire_accords();
}

/// Un audit rattaché à un compte exige le rôle de collecte sur ce compte ; un
/// audit sans rattachement garde la portée agence.
#[tokio::test]
async fn un_audit_rattache_exige_le_role_de_collecte() {
    let _garde = ENV.lock().await;
    let router = app();
    let corps = json!({"url": "file:///interdit", "compte_id": COMPTE_A});
    // Revue seulement : la collecte est refusée avant tout crawl.
    pose_accords(json!([accord(
        json!(CLE_ALICE_AUDIT.to_string()),
        &COMPTE_A.to_string(),
        "revue"
    )]));
    assert_eq!(
        send(
            &router,
            Method::POST,
            "/audit",
            "cle-alice-audit",
            Some(corps.clone())
        )
        .await,
        StatusCode::FORBIDDEN
    );
    // Collecte accordée : la requête passe la frontière puis échoue sur
    // l'URL interdite (400), preuve qu'elle a été distribuée.
    pose_accords(json!([accord(
        json!(CLE_ALICE_AUDIT.to_string()),
        &COMPTE_A.to_string(),
        "collecte"
    )]));
    assert_eq!(
        send(
            &router,
            Method::POST,
            "/audit",
            "cle-alice-audit",
            Some(corps)
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    // Sans rattachement de compte : portée agence, comportement existant.
    retire_accords();
    assert_eq!(
        send(
            &router,
            Method::POST,
            "/audit",
            "cle-alice-audit",
            Some(json!({"url": "file:///interdit"}))
        )
        .await,
        StatusCode::BAD_REQUEST
    );
}

/// La clé de bootstrap (identifiant nil) porte l'identité `bootstrap` : en
/// mode hébergé, elle aussi passe par le répertoire.
#[tokio::test]
async fn la_cle_de_bootstrap_passe_par_le_repertoire() {
    let _garde = ENV.lock().await;
    let router = app();
    // Répertoire configuré, aucun accord pour `bootstrap` : refus.
    pose_accords(json!([]));
    assert_eq!(
        send(
            &router,
            Method::GET,
            &format!("/v1/comptes/{COMPTE_A}"),
            "cle-admin",
            None
        )
        .await,
        StatusCode::FORBIDDEN
    );
    // Accord `bootstrap` sur tous les comptes en administration : accès.
    pose_accords(json!([accord(json!("bootstrap"), "*", "administration")]));
    assert_eq!(
        send(
            &router,
            Method::GET,
            &format!("/v1/comptes/{COMPTE_A}"),
            "cle-admin",
            None
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    retire_accords();
}

/// Les dossiers EAA suivent le même rôle que la gestion du compte.
#[tokio::test]
async fn les_dossiers_eaa_suivent_le_role_du_compte() {
    let _garde = ENV.lock().await;
    let router = app();
    // Revue seulement : refus avant tout le reste (la rétention non
    // configurée n'est même pas atteinte).
    pose_accords(json!([accord(
        json!(CLE_ALICE.to_string()),
        &COMPTE_A.to_string(),
        "revue"
    )]));
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/eaa-dossiers"),
            "cle-alice",
            Some(json!({"archive": "x"}))
        )
        .await,
        StatusCode::FORBIDDEN
    );
    // Administration : la frontière passe, puis la rétention opérateur
    // absente répond 503 — preuve que l'autorisation a été accordée.
    pose_accords(json!([accord(
        json!(CLE_ALICE.to_string()),
        &COMPTE_A.to_string(),
        "administration"
    )]));
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/eaa-dossiers"),
            "cle-alice",
            Some(json!({"archive": "x"}))
        )
        .await,
        StatusCode::SERVICE_UNAVAILABLE
    );
    retire_accords();
}

/// Seul un accord `signataire_eaa` signe : ni l'administration, ni
/// l'approbation de livrables, ni le mode local sans répertoire (#1053).
#[tokio::test]
async fn seul_le_signataire_eaa_decide_un_dossier() {
    let _garde = ENV.lock().await;
    let router = app();
    let path = format!(
        "/v1/comptes/{COMPTE_A}/eaa-dossiers/{}/decision",
        uuid::Uuid::from_u128(9)
    );
    let decision = json!({"decision": "approuve", "dossier_hash": "h"});
    retire_accords();
    assert_eq!(
        send(
            &router,
            Method::POST,
            &path,
            "cle-alice",
            Some(decision.clone())
        )
        .await,
        StatusCode::FORBIDDEN
    );
    for (role, attendu) in [
        ("administration", StatusCode::FORBIDDEN),
        ("approbation", StatusCode::FORBIDDEN),
        // La frontière passe ; le stockage en mémoire n'a pas de dossiers.
        ("signataire_eaa", StatusCode::INTERNAL_SERVER_ERROR),
    ] {
        pose_accords(json!([accord(
            json!(CLE_ALICE.to_string()),
            &COMPTE_A.to_string(),
            role
        )]));
        assert_eq!(
            send(
                &router,
                Method::POST,
                &path,
                "cle-alice",
                Some(decision.clone())
            )
            .await,
            attendu,
            "{role}"
        );
    }
    retire_accords();
}

/// Les actions actives du compte suivent le rôle : `connector` exige la
/// gestion des connecteurs, les autres la gestion du compte.
#[tokio::test]
async fn les_actions_actives_suivent_le_role_du_compte() {
    let _garde = ENV.lock().await;
    let router = app();
    pose_accords(json!([accord(
        json!(CLE_ALICE.to_string()),
        &COMPTE_A.to_string(),
        "connecteurs"
    )]));
    // Gestion des connecteurs accordée : l'action `connector` passe la
    // frontière (puis échoue en base), `login` non.
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/actions/connector"),
            "cle-alice",
            None
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/actions/login"),
            "cle-alice",
            None
        )
        .await,
        StatusCode::FORBIDDEN
    );
    retire_accords();
}

/// Les écritures du cycle d'opportunité exigent le rôle d'approbation.
#[tokio::test]
async fn les_opportunites_suivent_le_role_d_approbation() {
    let _garde = ENV.lock().await;
    let router = app();
    pose_accords(json!([accord(
        json!(CLE_ALICE.to_string()),
        &COMPTE_A.to_string(),
        "revue"
    )]));
    let create = json!({
        "audit_id": "audit-a",
        "regle_id": "regle-a",
        "offre_id": "offre-a",
        "actif": "https://example.test/",
        "levier_id": "levier-a",
        "preuves": ["sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"]
    });
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/opportunites"),
            "cle-alice",
            Some(create.clone())
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/opportunites/{COMPTE_B}/etat"),
            "cle-alice",
            Some(json!({"etat": "presentee", "motif_perte": null}))
        )
        .await,
        StatusCode::FORBIDDEN
    );

    pose_accords(json!([accord(
        json!(CLE_ALICE.to_string()),
        &COMPTE_A.to_string(),
        "approbation"
    )]));
    // Le rôle est accordé : le handler atteint ensuite le stockage factice.
    assert_eq!(
        send(
            &router,
            Method::POST,
            &format!("/v1/comptes/{COMPTE_A}/opportunites"),
            "cle-alice",
            Some(create)
        )
        .await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    retire_accords();
}

/// L'identité de l'appelant dans le répertoire : l'identifiant de la clé, ou
/// `bootstrap` pour le secret de bootstrap.
#[test]
fn identite_depuis_auth() {
    use rgaa_api::autorisation::identite_depuis_auth;
    let auth = AuthContext {
        org_id: ORG,
        key_id: CLE_ALICE,
        scopes: vec![COMPTE_SCOPE.into()],
    };
    assert_eq!(identite_depuis_auth(&auth), CLE_ALICE.to_string());
    let bootstrap = AuthContext {
        key_id: Uuid::nil(),
        ..auth
    };
    assert_eq!(identite_depuis_auth(&bootstrap), "bootstrap");
}

/// #1181 : avec un répertoire configuré, un batch sans `compte_id` serait stocké
/// illisible ; sa création est refusée (403). En mode local, rien ne change.
#[tokio::test]
async fn un_batch_sans_compte_est_refuse_quand_des_accords_sont_configures() {
    let _garde = ENV.lock().await;
    let router = app();
    let corps = json!({"urls": ["http://127.0.0.1:8080/"]});
    pose_accords(json!([accord(
        json!(CLE_ALICE_AUDIT.to_string()),
        "*",
        "collecte"
    )]));
    assert_eq!(
        send(
            &router,
            Method::POST,
            "/v1/batches",
            "cle-alice-audit",
            Some(corps.clone())
        )
        .await,
        StatusCode::FORBIDDEN
    );
    // Mode local : la requête passe et échoue sur l'URL interdite (400).
    retire_accords();
    assert_eq!(
        send(
            &router,
            Method::POST,
            "/v1/batches",
            "cle-alice-audit",
            Some(corps)
        )
        .await,
        StatusCode::BAD_REQUEST
    );
}
