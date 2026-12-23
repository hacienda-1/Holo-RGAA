//! `a11y.rgesn_audit` only attaches evidence to a run that trusted storage binds to the caller.

use rgaa_core::{AuditType, CrawlConfig};
use rgaa_mcp::{
    server::{AuditOrchestrationService, RemediationServiceImpl},
    LazyObscuraBridge, ObscuraAnalyzeService, ObscuraGuidedService, RgesnAuditInput, SeoImport,
    SeoImportProvider, SeoRunBinding, ToolServer,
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

/// Storage that knows exactly one run, owned by `account-1`.
struct OneRun;
impl SeoImportProvider for OneRun {
    fn resolve_binding<'a>(
        &'a self,
        run_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<SeoRunBinding>, String>> + Send + 'a>,
    > {
        Box::pin(async move {
            Ok((run_id == "run-1").then(|| SeoRunBinding {
                run_id: "run-1".into(),
                organization_id: "org-1".into(),
                account_id: "account-1".into(),
                asset_id: "asset-1".into(),
            }))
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
async fn a_server_without_run_storage_attaches_nothing() {
    let server = make_server(Arc::new(rgaa_mcp::NoSeoImports));
    assert!(server
        .a11y_rgesn_audit(Parameters(input("run-1", "account-1")))
        .await
        .is_err());
}
