use rgaa_core::{AuditType, CrawlConfig};
use rgaa_mcp::{
    server::{AuditOrchestrationService, RemediationServiceImpl},
    LazyObscuraBridge, NoSeoImports, ObscuraAnalyzeService, ObscuraGuidedService, SeoImport,
    SeoImportProvider, SeoRunBinding, SeoSnapshotInput, ToolServer,
};
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{json, Value};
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

#[derive(Default)]
struct ImportStub;
impl SeoImportProvider for ImportStub {
    fn resolve_binding<'a>(
        &'a self,
        run_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<SeoRunBinding>, String>> + Send + 'a>,
    > {
        Box::pin(async move {
            Ok(Some(SeoRunBinding {
                run_id: run_id.to_owned(),
                organization_id: "org-1".into(),
                account_id: "account-1".into(),
                asset_id: "asset-1".into(),
            }))
        })
    }

    fn import<'a>(
        &'a self,
        account_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<SeoImport>, String>> + Send + 'a>,
    > {
        Box::pin(async move {
            assert_eq!(account_id, "account-1");
            let import = |provider: &str, scope: &str, data: Value| SeoImport {
                account_id: account_id.to_owned(),
                provider: provider.into(),
                external_identifier: "https://example.test/".into(),
                scope: scope.into(),
                period: "2026-11-01/2026-11-30".into(),
                collected_at: "2026-12-19T00:00:00Z".into(),
                authorization_reference: "mandate-1".into(),
                evidence_hash: format!("sha256:{}", "a".repeat(64)),
                data,
            };
            Ok(vec![
                import(
                    "search-console",
                    "site",
                    json!({"courant": [{"requete":"sensitive query","clics":1.0,"impressions":2.0,"position":1.0}]}),
                ),
                import(
                    "psi",
                    "mobile",
                    json!([{"url":"https://example.test/","strategie":"mobile"}]),
                ),
                import(
                    "psi",
                    "desktop",
                    json!([{"url":"https://example.test/","strategie":"desktop"}]),
                ),
                import(
                    "crux",
                    "url",
                    json!([{"cible":"https://example.test/","niveau":"url"}]),
                ),
            ])
        })
    }
}

struct ForeignImport;
impl SeoImportProvider for ForeignImport {
    fn resolve_binding<'a>(
        &'a self,
        run_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<SeoRunBinding>, String>> + Send + 'a>,
    > {
        Box::pin(async move {
            Ok(Some(SeoRunBinding {
                run_id: run_id.to_owned(),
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
        Box::pin(async {
            Ok(vec![SeoImport {
                account_id: "foreign-account".into(),
                provider: "search-console".into(),
                external_identifier: "https://example.test/".into(),
                scope: "site".into(),
                period: "2026-11-01/2026-11-30".into(),
                collected_at: "2026-12-19T00:00:00Z".into(),
                authorization_reference: "mandate-foreign".into(),
                evidence_hash: format!("sha256:{}", "a".repeat(64)),
                data: json!({"courant": []}),
            }])
        })
    }
}

fn snapshot() -> Value {
    json!({"date":"2026-12-19","site":"https://example.test/"})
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

#[tokio::test]
async fn frozen_seo_snapshot_is_deterministic_separate_and_provenance_bearing() {
    let server = make_server(Arc::new(ImportStub));

    let input = SeoSnapshotInput {
        snapshot: snapshot(),
        source: "fixture".into(),
        period: "2026-12-19".into(),
        run_id: "run-1".into(),
        organization_id: "org-1".into(),
        account_id: "account-1".into(),
        asset_id: "asset-1".into(),
    };
    let first = server
        .seo_snapshot_on_audit_run(Parameters(input))
        .await
        .expect("snapshot")
        .0;
    let replay: rgaa_core::AuditRun =
        serde_json::from_value(first["run"].clone()).expect("run replay");
    // Contrat de provenance : le snapshot SEO (incomplet faute de GA4) + une entrée par import.
    assert_eq!(replay.provenance.len(), 5);
    let provenance = replay
        .provenance
        .iter()
        .find(|p| p.source == "fixture")
        .expect("snapshot provenance");
    assert_eq!(provenance.domain, "seo");
    assert_eq!(provenance.referential, "SEO");
    assert!(!provenance.referential_version.is_empty());
    assert_eq!(
        (
            provenance.organization_id.as_str(),
            provenance.account_id.as_str(),
            provenance.asset_id.as_str()
        ),
        ("org-1", "account-1", "asset-1")
    );
    assert_eq!(provenance.status, rgaa_core::ObservationStatus::Incomplete);
    assert_eq!(
        provenance.incompleteness_reason.as_deref(),
        Some("sections absentes : ga4")
    );
    assert!(provenance
        .evidence_ref
        .as_deref()
        .unwrap()
        .starts_with("sha256:"));
    assert!(provenance.is_consistent());
    // Connecteur externe : consentement, portée et identifiant externe typés.
    let gsc = replay
        .provenance
        .iter()
        .find(|p| p.source == "gsc")
        .expect("gsc provenance");
    let connector = gsc.connector.as_ref().expect("connector provenance");
    assert_eq!(connector.provider, "search-console");
    assert_eq!(connector.external_identifier, "https://example.test/");
    assert_eq!(connector.scope, "site");
    assert_eq!(connector.consent.authorization_reference, "mandate-1");
    assert_eq!(
        connector.consent.access,
        rgaa_core::ConnectorAccess::ReadOnly
    );
    assert_eq!(gsc.observed_at, "2026-12-19T00:00:00Z");
    assert!(gsc.counts_toward_scores());
    assert!(replay.provenance.iter().all(|p| p.is_consistent()));
    assert!(replay
        .validate_binding("org-1", "account-1", "asset-1")
        .is_ok());
    let canonical = replay.canonical_json();
    assert_eq!(
        serde_json::from_str::<rgaa_core::AuditRun>(&canonical)
            .expect("canonical replay")
            .canonical_json(),
        canonical
    );
    assert_eq!(
        replay
            .observations
            .iter()
            .filter(|r| r.domain == "seo")
            .count(),
        5
    );
    assert!(replay.observations.iter().all(|r| r.domain != "rgaa"));
    assert_eq!(
        replay.observations.iter().find(|r| r.source == "gsc").unwrap().provenance,
        "external_id=https://example.test/; scope=site; authorization=mandate-1; period=2026-11-01/2026-11-30; collected_at=2026-12-19T00:00:00Z"
    );
    assert!(!first.to_string().contains("sensitive query"));
    assert_eq!(
        first["run"]["observations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["source"] == "fixture")
            .unwrap()["payload"]["sections"]["gsc"],
        "present"
    );
    assert_eq!(
        first["run"]["observations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["source"] == "fixture")
            .unwrap()["payload"]["sections"]["psi"],
        "present"
    );
    assert_eq!(
        first["run"]["observations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["source"] == "fixture")
            .unwrap()["payload"]["sections"]["crux"],
        "present"
    );
    assert_eq!(
        first["run"]["observations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["source"] == "fixture")
            .unwrap()["payload"]["report"]["resultats"][0]["verdict"],
        "non_evalue"
    );
    assert!(first["run"]["observations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["source"] == "fixture")
        .unwrap()["payload"]["report"]["comptes"]
        .get("RGAA")
        .is_none());
    let again = server
        .seo_snapshot_on_audit_run(Parameters(SeoSnapshotInput {
            snapshot: snapshot(),
            source: "fixture".into(),
            period: "2026-12-19".into(),
            run_id: "run-1".into(),
            organization_id: "org-1".into(),
            account_id: "account-1".into(),
            asset_id: "asset-1".into(),
        }))
        .await
        .expect("replay")
        .0;
    assert_eq!(first["canonical_run"], again["canonical_run"]);

    let foreign_server = make_server(Arc::new(ForeignImport));
    assert!(foreign_server
        .seo_snapshot_on_audit_run(Parameters(SeoSnapshotInput {
            snapshot: snapshot(),
            source: "fixture".into(),
            period: "2026-12-19".into(),
            run_id: "run-1".into(),
            organization_id: "org-1".into(),
            account_id: "account-1".into(),
            asset_id: "asset-1".into(),
        }))
        .await
        .is_err());
}

#[tokio::test]
async fn mcp_refuses_a_loopback_seo_site() {
    let server = make_server(Arc::new(ImportStub));
    let result = server
        .seo_snapshot_on_audit_run(Parameters(SeoSnapshotInput {
            snapshot: json!({"date":"2026-12-19","site":"http://127.0.0.1/"}),
            source: "fixture".into(),
            period: "2026-12-19".into(),
            run_id: "run-private".into(),
            organization_id: "org-1".into(),
            account_id: "account-1".into(),
            asset_id: "asset-1".into(),
        }))
        .await;
    assert!(result.is_err());
}

#[tokio::test]
async fn seo_run_requires_a_trusted_binding_and_rejects_foreign_assets() {
    let unbound = make_server(Arc::new(NoSeoImports));
    let base = SeoSnapshotInput {
        snapshot: snapshot(),
        source: "fixture".into(),
        period: "2026-12-19".into(),
        run_id: "run-1".into(),
        organization_id: "org-1".into(),
        account_id: "account-1".into(),
        asset_id: "asset-1".into(),
    };
    assert!(unbound
        .seo_snapshot_on_audit_run(Parameters(base))
        .await
        .is_err());

    let bound = make_server(Arc::new(ImportStub));
    assert!(bound
        .seo_snapshot_on_audit_run(Parameters(SeoSnapshotInput {
            snapshot: snapshot(),
            source: "fixture".into(),
            period: "2026-12-19".into(),
            run_id: "run-1".into(),
            organization_id: "org-1".into(),
            account_id: "account-1".into(),
            asset_id: "foreign-asset".into(),
        }))
        .await
        .is_err());
}
