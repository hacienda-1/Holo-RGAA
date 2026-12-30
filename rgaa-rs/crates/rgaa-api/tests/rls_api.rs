//! Row Level Security through the HTTP API (migration 022, #1051).
//!
//! The application pool runs as a role **without BYPASSRLS** (`SET ROLE` on
//! every connection), so the policies, not the handlers' `WHERE org_id`, are
//! what the assertions below prove. Requires `DATABASE_URL` pointing at a
//! disposable PostgreSQL database whose user may create roles. Run with
//! `DATABASE_URL=... cargo nextest run -p rgaa-api --test rls_api --run-ignored ignored-only`.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::response::Response;
use axum::Router;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use sqlx::Executor;
use tower::ServiceExt;
use uuid::Uuid;

use rgaa_api::batch::{
    system_clock, BatchRecord, BatchRunner, BatchService, BatchStore, PostgresBatchStore,
};
use rgaa_api::routes::{ApiKeyValidator, AuthContext, COMPTE_SCOPE};
use rgaa_api::{build_app_with_api_keys, AppState};
use rgaa_core::CrawlConfig;
use rgaa_license::LicenseGate;
use rgaa_orchestrator::Orchestrator;
use rgaa_storage::{PostgresStorage, Storage};

struct Keys {
    org_a: Uuid,
    org_b: Uuid,
}

#[async_trait::async_trait]
impl ApiKeyValidator for Keys {
    async fn authenticate(&self, key: &str, required_scope: &str) -> Option<AuthContext> {
        let org_id = match (key, required_scope) {
            ("key-a", COMPTE_SCOPE) => self.org_a,
            ("key-b", COMPTE_SCOPE) => self.org_b,
            _ => return None,
        };
        Some(AuthContext {
            org_id,
            key_id: Uuid::new_v4(),
            scopes: vec![COMPTE_SCOPE.to_string()],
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

async fn send(
    app: &Router,
    method: Method,
    path: &str,
    key: &str,
    body: Option<Value>,
) -> Response {
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {key}"));
    let req = match body {
        Some(value) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(value.to_string())),
        None => req.body(Body::empty()),
    }
    .expect("request");
    app.clone().oneshot(req).await.expect("response")
}

async fn json_body(response: Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("body");
    serde_json::from_slice(&bytes).expect("json")
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn a_role_without_bypassrls_only_reads_its_own_organization_through_the_api() {
    let url = std::env::var("DATABASE_URL").expect("set DATABASE_URL to a disposable database");
    // Owner connection: migrates, creates the restricted role, seeds both tenants.
    let owner = PostgresStorage::new(&url).await.expect("migrate");
    let pool = owner.pool();
    for statement in [
        "DO $$ BEGIN IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'rgaa_rls_app') THEN CREATE ROLE rgaa_rls_app NOLOGIN NOBYPASSRLS; END IF; END $$",
        "GRANT ALL ON ALL TABLES IN SCHEMA public TO rgaa_rls_app",
    ] {
        sqlx::query(statement).execute(pool).await.expect("app role");
    }
    let (org_a, org_b) = (Uuid::new_v4(), Uuid::new_v4());
    for org in [org_a, org_b] {
        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)")
            .bind(org)
            .bind(format!("rls-api-{org}"))
            .execute(pool)
            .await
            .expect("organization");
    }
    let mut seeded = Vec::new();
    for (org, nom) in [(org_a, "compte A"), (org_b, "compte B")] {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO comptes_clients (org_id, nom) VALUES ($1, $2) RETURNING id",
        )
        .bind(org)
        .bind(nom)
        .fetch_one(pool)
        .await
        .expect("compte");
        seeded.push(id);
    }
    let (compte_a, compte_b) = (seeded[0], seeded[1]);

    // The application: same code, but every connection is the restricted role.
    let app_pool = PgPoolOptions::new()
        .max_connections(4)
        .after_connect(|conn, _| {
            Box::pin(async move {
                conn.execute("SET ROLE rgaa_rls_app").await?;
                Ok(())
            })
        })
        .connect(&url)
        .await
        .expect("restricted pool");
    // Sanity: without `app.org_id` the role sees nothing at all.
    let unscoped: i64 = sqlx::query_scalar("SELECT count(*) FROM comptes_clients")
        .fetch_one(&app_pool)
        .await
        .expect("unscoped count");
    assert_eq!(unscoped, 0, "the restricted role must not bypass RLS");

    let storage: Arc<dyn Storage> = Arc::new(PostgresStorage::from_pool(app_pool.clone()));
    let batch_store = Arc::new(PostgresBatchStore::new(app_pool.clone()));
    let state = AppState {
        orchestrator: Arc::new(Orchestrator::with_storage(storage.clone())),
        storage,
        batches: BatchService::new(
            batch_store.clone(),
            Arc::new(IdleRunner),
            system_clock(),
            Arc::new(LicenseGate::unrestricted()),
        ),
        eaa_retention_days: None,
        connector_writes: None,
    };
    let app = build_app_with_api_keys(
        state,
        Arc::new(LicenseGate::unrestricted()),
        Arc::new(Keys { org_a, org_b }),
    )
    .expect("router");

    // Reads: each tenant lists only its own accounts and cannot fetch the other's.
    for (key, own, foreign) in [("key-a", compte_a, compte_b), ("key-b", compte_b, compte_a)] {
        let list = send(&app, Method::GET, "/v1/comptes", key, None).await;
        assert_eq!(list.status(), StatusCode::OK);
        let ids: Vec<String> = json_body(list)
            .await
            .as_array()
            .expect("array")
            .iter()
            .map(|c| c["id"].as_str().expect("id").to_owned())
            .collect();
        assert_eq!(
            ids,
            [own.to_string()],
            "list must show only the own account"
        );
        let own_path = format!("/v1/comptes/{own}");
        let foreign_path = format!("/v1/comptes/{foreign}");
        let seen = send(&app, Method::GET, &own_path, key, None).await;
        assert_eq!(seen.status(), StatusCode::OK);
        let hidden = send(&app, Method::GET, &foreign_path, key, None).await;
        assert_eq!(hidden.status(), StatusCode::NOT_FOUND);
    }

    // Writes still work for the tenant and stay in its organization.
    let created = send(
        &app,
        Method::POST,
        "/v1/comptes",
        "key-a",
        Some(json!({ "nom": "nouveau" })),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let created_id = json_body(created).await["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let owner_org: Uuid =
        sqlx::query_scalar("SELECT org_id FROM comptes_clients WHERE id = $1::uuid")
            .bind(&created_id)
            .fetch_one(pool)
            .await
            .expect("owner");
    assert_eq!(owner_org, org_a);
    let asset = send(
        &app,
        Method::POST,
        &format!("/v1/comptes/{compte_a}/actifs"),
        "key-a",
        Some(json!({ "type_actif": "domaine", "valeur": "rls.invalid" })),
    )
    .await;
    assert_eq!(asset.status(), StatusCode::CREATED);
    let foreign_asset = send(
        &app,
        Method::POST,
        &format!("/v1/comptes/{compte_b}/actifs"),
        "key-a",
        Some(json!({ "type_actif": "domaine", "valeur": "intrus.invalid" })),
    )
    .await;
    assert_eq!(foreign_asset.status(), StatusCode::NOT_FOUND);

    // Batches: the store needs the organization to find a record.
    let mut record = BatchRecord::new(
        Uuid::new_v4().to_string(),
        vec!["https://a.test".to_string()],
        CrawlConfig::default(),
        chrono::Utc::now(),
    );
    record.org_id = org_a;
    batch_store.insert(&record).await.expect("insert batch");
    assert!(batch_store
        .load(org_a, &record.batch_id)
        .await
        .expect("load")
        .is_some());
    assert!(batch_store
        .load(org_b, &record.batch_id)
        .await
        .expect("load")
        .is_none());
}
