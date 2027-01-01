use rgaa_api::batch::{
    system_clock, BatchService, BatchStore, OrchestratorRunner, PostgresBatchStore,
};
use rgaa_api::batch_sqlite::SqliteBatchStore;
use rgaa_api::{build_app, AppState};
use rgaa_license::LicenseGate;
use rgaa_orchestrator::Orchestrator;
use rgaa_storage::PostgresStorage;
use std::sync::Arc;
use tracing::Level;
use tracing_subscriber::FmtSubscriber;

const HELP: &str = "\
rgaa-api - Axum HTTP API for RGAA audit operations

USAGE:
    rgaa-api [OPTIONS]

OPTIONS:
    -h, --help       Print this help and exit
    -V, --version    Print version and exit

ENVIRONMENT:
    DATABASE_URL     Postgres connection string (default: postgres://localhost/rgaa)
    LISTEN_ADDR      Address to bind the HTTP server on (default: 127.0.0.1:3000)
    RGAA_LICENSE_KEY Licence token (else ~/.config/rgaa/license.toml; none = Free tier)
    RGAA_UPGRADE_URL URL returned in 402 responses as `upgrade_url`
    RGAA_BOOTSTRAP_SECRET One-shot admin secret, accepted only until the first
                     admin key is issued; unset disables bootstrap (no default)
    RGAA_API_REQUEST_TIMEOUT_SECS Outbound audit deadline, capped at 600s

Runs until stopped (Ctrl-C or SIGTERM); does not exit on its own once serving.";

const DEFAULT_LISTEN_ADDR: &str = "127.0.0.1:3000";

fn listen_addr(configured: Option<String>) -> String {
    configured.unwrap_or_else(|| DEFAULT_LISTEN_ADDR.into())
}

fn main() -> anyhow::Result<()> {
    // Handled before any I/O (DB connect, socket bind) so `--help`/`--version`
    // return immediately instead of falling through to the server startup
    // path, which never returns on its own.
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("rgaa-api {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            _ => {}
        }
    }

    // Decide from the launch environment and finish importing before Tokio starts workers.
    if std::env::var("RGAA_TRUST_PROJECT_ENV").as_deref() == Ok("1") {
        let _ = dotenvy::dotenv();
    }

    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run())
}

/// Daily data-retention purge (#1051, décision 34): the entry point of
/// `PostgresStorage::purge_retention`. Every run is journaled per organization
/// in `retention_purges`.
///
/// shortcut: the declarations table (#1058) does not exist, so the predicate
/// answers "valid declaration" for every audit, log and dossier and only
/// batches older than 12 months are purged; swap in a real lookup when #1058
/// lands.
fn spawn_retention_job(storage: Arc<PostgresStorage>) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(24 * 3600));
        loop {
            interval.tick().await;
            if let Err(error) = storage
                .purge_retention(
                    chrono::Utc::now(),
                    &rgaa_storage::declaration_valide_par_precaution,
                )
                .await
            {
                tracing::error!(error = %error, "daily retention purge failed");
            }
        }
    });
}

#[derive(Debug, PartialEq, Eq)]
enum BatchBackend {
    Postgres,
    Sqlite,
}

/// `RGAA_BATCH_STORE`: `postgres` (default) or `sqlite`. An unknown value is an
/// error, not a silent fallback: a typo must not put batches in another store.
fn batch_backend(value: Option<&str>) -> anyhow::Result<BatchBackend> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None | Some("postgres") => Ok(BatchBackend::Postgres),
        Some("sqlite") => Ok(BatchBackend::Sqlite),
        Some(other) => anyhow::bail!("RGAA_BATCH_STORE inconnu : {other} (postgres ou sqlite)"),
    }
}

async fn run() -> anyhow::Result<()> {
    let subscriber = FmtSubscriber::builder()
        .with_max_level(Level::INFO)
        .finish();
    let _ = tracing::subscriber::set_global_default(subscriber);

    let database_url =
        std::env::var("DATABASE_URL").unwrap_or_else(|_| "postgres://localhost/rgaa".into());

    let postgres = Arc::new(PostgresStorage::new(&database_url).await?);
    let storage: Arc<dyn rgaa_storage::Storage> = postgres.clone();
    // API requests persist through tenant-scoped storage after evaluation.
    let orchestrator = Arc::new(Orchestrator::new());
    let batch_orchestrator = Arc::new(Orchestrator::with_storage(storage.clone()));

    // Licence (#87): quota enforced (a server counter is not user-editable,
    // unlike the CLI's). Never fails at startup; invalid tokens are reported
    // per request as 401, tier/expiry refusals as 402, and quota as 429.
    let upgrade_url = std::env::var("RGAA_UPGRADE_URL")
        .ok()
        .filter(|u| !u.trim().is_empty());
    let license = Arc::new(LicenseGate::from_env(true, upgrade_url));
    let snapshot = license.snapshot();
    tracing::info!(
        tier = snapshot.tier.as_str(),
        status = snapshot.status.as_str(),
        "licence loaded"
    );

    // Durable, not in-memory: a batch is readable for 24h and the API process
    // is restarted far more often than that, so in-memory state would hand
    // clients a batch id that stops resolving after a deploy.
    let batch_store: Arc<dyn BatchStore> =
        match batch_backend(std::env::var("RGAA_BATCH_STORE").ok().as_deref())? {
            BatchBackend::Postgres => Arc::new(PostgresBatchStore::new(storage.pool().clone())),
            BatchBackend::Sqlite => {
                let path = std::env::var("RGAA_BATCH_SQLITE_PATH")
                    .unwrap_or_else(|_| "rgaa-batches.db".into());
                Arc::new(
                    SqliteBatchStore::open(&path)?
                        .with_postgres(PostgresBatchStore::new(storage.pool().clone())),
                )
            }
        };
    let batches = BatchService::new(
        batch_store,
        Arc::new(OrchestratorRunner::new(batch_orchestrator)),
        system_clock(),
        license.clone(),
    );
    batches.reconcile_stale().await?;
    let reconciler = batches.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        loop {
            interval.tick().await;
            if let Err(error) = reconciler.reconcile_stale().await {
                tracing::error!(error = %error, "batch reconciliation failed");
            }
        }
    });

    let eaa_retention_days = rgaa_api::configured_eaa_retention_days();
    let state = AppState {
        orchestrator,
        storage,
        batches,
        eaa_retention_days,
        connector_writes: None,
    };

    spawn_retention_job(postgres);

    let app = build_app(state, license)?;

    let addr = listen_addr(std::env::var("LISTEN_ADDR").ok());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("Listening on {}", addr);
    axum::serve(listener, app).await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_backend_defaults_to_postgres_and_rejects_unknown_values() {
        assert_eq!(batch_backend(None).expect("défaut"), BatchBackend::Postgres);
        assert_eq!(
            batch_backend(Some(" ")).expect("vide"),
            BatchBackend::Postgres
        );
        assert_eq!(
            batch_backend(Some("sqlite")).expect("sqlite"),
            BatchBackend::Sqlite
        );
        assert!(batch_backend(Some("sqlit")).is_err());
    }

    #[test]
    fn listen_address_defaults_to_loopback_and_honors_explicit_override() {
        assert_eq!(listen_addr(None), "127.0.0.1:3000");
        assert_eq!(listen_addr(Some("0.0.0.0:8080".into())), "0.0.0.0:8080");
    }
}
