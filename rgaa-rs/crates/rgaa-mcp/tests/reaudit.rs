//! #451 : `a11y.reaudit` compare un audit enregistré au précédent du même site,
//! derrière la même licence que `a11y.analyze`.

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use rgaa_core::{AuditResult, AuditType};
use rgaa_license::{Feature, GateConfig, LicenseGate, LicenseVerifier, ManualClock, UsageCounter};
use rgaa_mcp::server::{AuditStorageService, LocalAuditStorage, RemediationServiceImpl};
use rgaa_mcp::{
    LazyObscuraBridge, ObscuraAnalyzeService, ObscuraGuidedService, OrchestrationService,
    ReauditInput, ToolServer,
};
use rmcp::handler::server::wrapper::Parameters;
use serde_json::json;

const SITE: &str = "https://example.test/";

fn server(storage: Arc<dyn AuditStorageService>, gate: LicenseGate) -> ToolServer {
    // Jamais démarré : la comparaison ne touche pas au navigateur.
    let bridge = Arc::new(LazyObscuraBridge::new(
        rgaa_obscura::ObscuraBridge::with_binary_path("/nonexistent/obscura-binary".into()),
    ));
    ToolServer::new(
        Arc::new(ObscuraAnalyzeService::new(Arc::clone(&bridge))),
        Arc::new(RemediationServiceImpl::default()),
        Arc::new(ObscuraGuidedService::new(bridge)),
        Arc::new(OrchestrationService::new()),
        storage,
    )
    .with_license(Arc::new(gate))
}

fn free_gate() -> LicenseGate {
    LicenseGate::new(
        LicenseVerifier::new(vec![]),
        Arc::new(UsageCounter::in_memory()),
        Arc::new(ManualClock::new(
            Utc.with_ymd_and_hms(2026, 12, 24, 12, 0, 0).unwrap(),
        )),
        GateConfig {
            enforce_quota: false,
            ..GateConfig::default()
        },
    )
}

/// Un audit d'une page dont les critères `en_echec` ont chacun une violation.
fn audit(id: &str, url: &str, en_echec: &[&str]) -> AuditResult {
    let criteria: Vec<_> = ["1.1", "3.2"]
        .iter()
        .map(|critere| {
            let echec = en_echec.contains(critere);
            json!({
                "criterion_id": critere, "title": "t", "classification": "Deterministe",
                "status": if echec { "fail" } else { "pass" },
                "violations": if echec {
                    json!([{"rule_id": format!("r-{critere}"), "impact": "serious",
                            "description": "d", "nodes_affected": 1}])
                } else { json!([]) },
                "confidence": null, "justification": null, "source": "test"
            })
        })
        .collect();
    serde_json::from_value(json!({
        "audit_id": id, "url": url,
        "pages": [{"url": format!("{url}a"), "title": null, "criteria": criteria,
                   "compliance_rate": 0.0, "crawl_depth": 0}],
        "total_criteria": 2, "passed": 2 - en_echec.len(), "failed": en_echec.len(), "na": 0,
        "overall_compliance": 0.0, "taux_global": 0.0, "coverage_percent": 0.0,
        "automatic_verdict_coverage_percent": 0.0, "test_evidence_coverage_percent": 0.0,
        "verified_compliance_percent": 0.0, "etat_conformite": "non_conforme",
        "duration_ms": 1, "audit_complete": true, "audit_type": AuditType::Complet,
        "domain_observations": []
    }))
    .expect("fixture AuditResult")
}

async fn storage_with(audits: &[AuditResult]) -> (tempfile::TempDir, Arc<LocalAuditStorage>) {
    let directory = tempfile::tempdir().expect("temporary directory");
    let storage = Arc::new(LocalAuditStorage::new(directory.path().join("audits.db")));
    for audit in audits {
        storage.save_audit(audit).await.expect("save audit");
    }
    (directory, storage)
}

fn input(audit_id: &str, reference: Option<&str>) -> Parameters<ReauditInput> {
    Parameters(ReauditInput {
        audit_id: audit_id.into(),
        reference_audit_id: reference.map(Into::into),
    })
}

#[tokio::test]
async fn reaudit_is_refused_without_the_full_audit_licence() {
    let (_dir, storage) = storage_with(&[]).await;
    let error = server(storage, free_gate())
        .reaudit(input("audit-2", None))
        .await
        .err()
        .expect("Free n'a pas FullAudit");
    let expected = free_gate()
        .check(Feature::FullAudit, 1)
        .unwrap_err()
        .jsonrpc_error();
    assert_eq!(error.code.0, expected["code"]);
    assert!(
        error.message.starts_with("tool `a11y.reaudit`:"),
        "{error:?}"
    );
}

#[tokio::test]
async fn reaudit_compares_with_the_previous_audit_of_the_same_site() {
    let (_dir, storage) = storage_with(&[
        audit("audit-1", SITE, &["1.1", "3.2"]),
        audit("autre-site", "https://other.test/", &[]),
        audit("audit-2", SITE, &["1.1"]),
    ])
    .await;
    let server = server(storage, LicenseGate::unrestricted());

    let r = server
        .reaudit(input("audit-2", None))
        .await
        .expect("réaudit")
        .0;
    assert_eq!(
        (r.audit_initial.as_str(), r.reaudit.as_str()),
        ("audit-1", "audit-2")
    );
    assert_eq!(r.par_critere["1.1"].toujours_presentes, 1);
    assert_eq!(r.par_critere["3.2"].corrigees, 1);
    assert_eq!((r.apparies, r.total_cles), (1, 2));

    // Une référence explicite l'emporte sur la recherche du précédent.
    let r = server
        .reaudit(input("audit-1", Some("audit-2")))
        .await
        .expect("réaudit explicite")
        .0;
    assert_eq!(r.audit_initial, "audit-2");
    assert_eq!(r.par_critere["3.2"].nouvelles, 1);
}

#[tokio::test]
async fn reaudit_says_clearly_when_the_reference_audit_is_missing() {
    let (_dir, storage) = storage_with(&[audit("audit-1", SITE, &["1.1"])]).await;
    let server = server(storage, LicenseGate::unrestricted());

    let error = server
        .reaudit(input("audit-1", None))
        .await
        .err()
        .expect("aucun audit précédent");
    assert!(
        error.message.contains("aucun audit précédent") && error.message.contains(SITE),
        "{error:?}"
    );

    let error = server
        .reaudit(input("audit-1", Some("absent")))
        .await
        .err()
        .expect("référence inconnue");
    assert!(
        error
            .message
            .contains("audit de référence introuvable : absent"),
        "{error:?}"
    );

    let error = server
        .reaudit(input("absent", None))
        .await
        .err()
        .expect("audit inconnu");
    assert!(
        error.message.contains("audit introuvable : absent"),
        "{error:?}"
    );
}

#[test]
fn reaudit_is_registered_like_analyze() {
    assert_eq!(
        rgaa_mcp::tool_license("a11y.reaudit"),
        rgaa_mcp::tool_license("a11y.analyze")
    );
    let tool = ToolServer::tool_router()
        .get("a11y.reaudit")
        .cloned()
        .expect("route a11y.reaudit");
    let tool = serde_json::to_value(tool).expect("tool JSON");
    assert_eq!(tool["inputSchema"]["required"], json!(["audit_id"]));
    assert!(
        tool["outputSchema"]["properties"]["par_critere"].is_object(),
        "{tool}"
    );
}

/// History whose first listing triggers three saves, as a concurrent client would.
struct ShiftingHistory {
    audits: Vec<AuditResult>,
    summaries: std::sync::Mutex<Vec<rgaa_local_store::AuditSummary>>,
}

fn summary(id: &str, url: &str, minutes: i64) -> rgaa_local_store::AuditSummary {
    rgaa_local_store::AuditSummary {
        id: id.into(),
        url: url.into(),
        taux_global: 0.0,
        etat_conformite: "non_conforme".into(),
        created_at: Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap()
            + chrono::Duration::minutes(minutes),
    }
}

impl AuditStorageService for ShiftingHistory {
    fn save_audit<'a>(
        &'a self,
        _audit: &'a AuditResult,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn get_audit(
        &self,
        audit_id: &str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<AuditResult>, String>> + Send + '_>,
    > {
        let found = self
            .audits
            .iter()
            .find(|a| a.audit_id.eq_ignore_ascii_case(audit_id))
            .cloned();
        Box::pin(async move { Ok(found) })
    }

    fn list_audits(
        &self,
        limit: usize,
        offset: usize,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<rgaa_local_store::AuditSummary>, String>>
                + Send
                + '_,
        >,
    > {
        let mut summaries = self.summaries.lock().unwrap();
        let page: Vec<_> = summaries.iter().skip(offset).take(limit).cloned().collect();
        if offset == 0 {
            for n in 0..3 {
                summaries.insert(
                    0,
                    summary(&format!("inserted-{n}"), "https://other.test/", 10_000 + n),
                );
            }
        }
        Box::pin(async move { Ok(page) })
    }
}

#[tokio::test]
async fn previous_audit_lookup_survives_case_and_concurrent_saves() {
    // Newest first: 197 other-site audits, then `newer` and `current` at the end of
    // page one, so the three saves push both onto page two ahead of `previous`.
    let mut summaries: Vec<_> = (0..197)
        .map(|n| summary(&format!("other-{n}"), "https://other.test/", 5_000 - n))
        .collect();
    summaries.push(summary("newer", SITE, 300));
    summaries.push(summary("audit-current", SITE, 200));
    summaries.push(summary("other-last", "https://other.test/", 150));
    summaries.push(summary("previous", SITE, 100));
    let storage = Arc::new(ShiftingHistory {
        audits: vec![
            audit("AUDIT-CURRENT", SITE, &["1.1"]),
            audit("previous", SITE, &["1.1", "3.2"]),
            audit("newer", SITE, &[]),
        ],
        summaries: std::sync::Mutex::new(summaries),
    });

    let r = server(storage, LicenseGate::unrestricted())
        .reaudit(input("AUDIT-CURRENT", None))
        .await
        .expect("réaudit")
        .0;
    assert_eq!(r.audit_initial, "previous");
}
