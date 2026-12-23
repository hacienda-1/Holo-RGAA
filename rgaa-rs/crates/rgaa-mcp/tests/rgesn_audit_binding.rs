//! `a11y.rgesn_audit` only attaches evidence to a run that trusted storage binds to the caller,
//! and to an asset registered for that caller's account.

use rgaa_core::{AuditType, CrawlConfig};
use rgaa_mcp::{
    server::{AuditOrchestrationService, RemediationServiceImpl},
    AssetKind, AssetRecord, LazyObscuraBridge, ObscuraAnalyzeService, ObscuraGuidedService,
    RgesnAuditInput, SeoImport, SeoImportProvider, SeoRunBinding, ToolServer,
};
use rmcp::handler::server::wrapper::Parameters;
use std::sync::Arc;

struct FixedAudit;
impl AuditOrchestrationService for FixedAudit {
    fn run_audit(
        &self,
        _url: &str,
        _config: &CrawlConfig,
        _audit_type: AuditType,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<rgaa_core::AuditResult, String>> + Send + '_>,
    > {
        Box::pin(async { Err("not used by this seam".into()) })
    }
}

/// Storage that knows `run-1` (account-1) and `run-2` (account-2), both pointing at `asset-1`,
/// which is registered for account-1 only.
struct OneRun;
impl SeoImportProvider for OneRun {
    fn resolve_binding<'a>(
        &'a self,
        run_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<SeoRunBinding>, String>> + Send + 'a>,
    > {
        Box::pin(async move {
            Ok(match run_id {
                "run-1" | "run-2" => Some(SeoRunBinding {
                    run_id: run_id.into(),
                    organization_id: "org-1".into(),
                    account_id: if run_id == "run-1" {
                        "account-1"
                    } else {
                        "account-2"
                    }
                    .into(),
                    asset_id: "asset-1".into(),
                }),
                _ => None,
            })
        })
    }

    fn resolve_asset<'a>(
        &'a self,
        organization_id: &'a str,
        account_id: &'a str,
        asset_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<AssetRecord>, String>> + Send + 'a>,
    > {
        Box::pin(async move {
            Ok(
                (organization_id == "org-1" && account_id == "account-1" && asset_id == "asset-1")
                    .then(|| AssetRecord {
                        kind: AssetKind::Domaine,
                        valeur: "example.org".into(),
                        hote: None,
                    }),
            )
        })
    }

    fn import<'a>(
        &'a self,
        _account_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<SeoImport>, String>> + Send + 'a>,
    > {
        Box::pin(async { Ok(Vec::new()) })
    }
}

fn make_server(provider: Arc<dyn SeoImportProvider>) -> ToolServer {
    let bridge = Arc::new(LazyObscuraBridge::new(
        rgaa_obscura::ObscuraBridge::with_binary_path("/no-browser".into()),
    ));
    ToolServer::new(
        Arc::new(ObscuraAnalyzeService::new(Arc::clone(&bridge))),
        Arc::new(RemediationServiceImpl::default()),
        Arc::new(ObscuraGuidedService::new(bridge)),
        Arc::new(FixedAudit),
        Arc::new(rgaa_mcp::server::NoOpStorageService),
    )
    .with_license(Arc::new(rgaa_license::LicenseGate::unrestricted()))
    .with_seo_import_provider(provider)
}

fn input(run_id: &str, account_id: &str) -> RgesnAuditInput {
    serde_json::from_value(serde_json::json!({
        "capture_json": r#"{"requests":[],"cookies":null}"#,
        "date": "2026-12-17",
        "audit_run": {
            "schema_version": rgaa_core::AUDIT_RUN_SCHEMA_VERSION,
            "run_id": run_id,
            "organization_id": "org-1",
            "account_id": account_id,
            "asset_id": "asset-1",
            "source": "import",
            "created_at": "2026-12-19T00:00:00Z",
            "updated_at": "2026-12-19T00:00:00Z",
            "lifecycle": "running",
        },
    }))
    .expect("input")
}

#[tokio::test]
async fn evidence_attaches_only_to_the_callers_own_run() {
    let server = make_server(Arc::new(OneRun));
    let attached = server
        .a11y_rgesn_audit(Parameters(input("run-1", "account-1")))
        .await
        .expect("own run")
        .0;
    assert_eq!(attached["audit_run"]["account_id"], "account-1");

    // Same run id, someone else's account.
    assert!(server
        .a11y_rgesn_audit(Parameters(input("run-1", "account-2")))
        .await
        .is_err());
    // A run storage does not know.
    assert!(server
        .a11y_rgesn_audit(Parameters(input("run-9", "account-1")))
        .await
        .is_err());
}

#[tokio::test]
async fn another_accounts_run_cannot_borrow_an_asset_it_does_not_own() {
    let server = make_server(Arc::new(OneRun));
    // run-2 is account-2's own run, but `asset-1` is registered for account-1.
    let error = server
        .a11y_rgesn_audit(Parameters(input("run-2", "account-2")))
        .await
        .err()
        .expect("asset of another account");
    assert!(format!("{error:?}").contains("non autorisée"));
}

#[tokio::test]
async fn a_server_without_run_storage_attaches_nothing() {
    let server = make_server(Arc::new(rgaa_mcp::NoSeoImports));
    assert!(server
        .a11y_rgesn_audit(Parameters(input("run-1", "account-1")))
        .await
        .is_err());
}
