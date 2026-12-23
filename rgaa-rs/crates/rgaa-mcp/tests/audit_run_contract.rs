use rgaa_core::{
    AuditRun, AuditRunError, AuditRunLifecycle, AuditRunRecord, AuditRunSource,
    AUDIT_RUN_SCHEMA_VERSION,
};

#[test]
fn global_audit_run_is_versioned_replayable_and_account_bound() {
    let run = AuditRun {
        schema_version: AUDIT_RUN_SCHEMA_VERSION,
        run_id: "run-golden-1".into(),
        organization_id: "org-golden".into(),
        account_id: "account-golden".into(),
        asset_id: "asset-golden".into(),
        source: AuditRunSource::Url,
        created_at: "2026-12-19T00:00:00Z".into(),
        updated_at: "2026-12-19T00:00:00Z".into(),
        lifecycle: AuditRunLifecycle::Completed,
        captures: vec![],
        observations: vec![AuditRunRecord {
            domain: "rgaa".into(),
            source: "chrome".into(),
            completeness: "complete".into(),
            provenance: "fixture".into(),
            canonical_hash: "sha256:abc".into(),
            payload: Some(serde_json::json!({
                "findings": [],
                "criteria": 106,
                "explicit_null": null
            })),
        }],
        evidence_bundles: vec![],
        review_decisions: vec![],
        remediation_references: vec![],
        provenance: vec![],
        report_fingerprint: Some("sha256:report".into()),
    };

    let json = run.canonical_json();
    let replay: AuditRun = serde_json::from_str(&json).expect("replay serialized run");
    assert_eq!(replay, run);
    assert_eq!(
        replay.observations[0].payload.as_ref().unwrap()["explicit_null"],
        serde_json::Value::Null
    );
    assert_eq!(replay.canonical_json(), json);
    assert!(replay.validate_schema().is_ok());
    let mut unsupported = replay.clone();
    unsupported.schema_version += 1;
    assert_eq!(
        unsupported.validate_schema(),
        Err(AuditRunError::UnsupportedSchemaVersion(
            unsupported.schema_version
        ))
    );
    assert!(replay
        .validate_binding("org-golden", "account-golden", "asset-golden")
        .is_ok());
    assert_eq!(
        replay.validate_binding("org-golden", "account-foreign", "asset-golden"),
        Err(AuditRunError::ForeignBinding)
    );
    assert_eq!(
        replay.validate_binding("org-golden", "account-golden", "asset-foreign"),
        Err(AuditRunError::ForeignBinding)
    );
}

#[test]
fn rgaa_result_is_handed_off_with_plan_findings_and_review_state() {
    let audit: rgaa_core::AuditResult = serde_json::from_value(serde_json::json!({
        "audit_id": "run-rgaa",
        "url": "https://example.test/",
        "navigateur_audit": null,
        "pages": [{
            "url": "https://example.test/",
            "title": "Accueil",
            "criteria": [{
                "criterion_id": "1.1",
                "title": "Images",
                "classification": "Deterministe",
                "status": "needs_review",
                "violations": [],
                "confidence": null,
                "raw_confidence": null,
                "justification": "Chrome unavailable",
                "source": "obscura",
                "review_required": true,
                "evidence": [{"kind": "dom", "hash": "sha256:dom", "location": null}]
            }],
            "compliance_rate": 0.0,
            "crawl_depth": 0
        }],
        "site_criteria": [],
        "total_criteria": 1,
        "passed": 0,
        "failed": 0,
        "na": 0,
        "overall_compliance": 0.0,
        "taux_global": 0.0,
        "coverage_percent": 0.0,
        "etat_conformite": "à vérifier",
        "duration_ms": 1
    }))
    .expect("audit fixture");

    let run = AuditRun::from_rgaa_result(&audit, "org-1", "account-1");
    assert_eq!(run.asset_id, audit.url);
    assert_eq!(
        run.observations[0].payload.as_ref().unwrap()["referential_version"],
        "RGAA 4.1.2"
    );
    let finding = &run.observations[0].payload.as_ref().unwrap()["criteria"][0];
    assert_eq!(finding["criterion_id"], "1.1");
    assert_eq!(finding["engine"], "Deterministic");
    assert_eq!(finding["status"], "needs_review");
    assert_eq!(finding["evidence_identity"][0], "sha256:dom");
    assert_eq!(finding["review_required"], true);
    assert_eq!(run.captures[0].completeness, "incomplete");
    // Contrat de provenance : référentiel versionné, compte du run, motif d'incomplétude.
    let provenance = &run.provenance[0];
    assert_eq!(provenance.domain, "rgaa");
    assert_eq!(
        (
            provenance.referential.as_str(),
            provenance.referential_version.as_str()
        ),
        ("RGAA", "4.1.2")
    );
    assert_eq!(provenance.url, audit.url);
    assert_eq!(provenance.account_id, "account-1");
    assert_eq!(provenance.status, rgaa_core::ObservationStatus::Incomplete);
    assert!(provenance
        .incompleteness_reason
        .as_deref()
        .unwrap()
        .contains("1 critère"));
    assert_eq!(
        provenance.evidence_ref.as_deref(),
        Some(run.observations[0].canonical_hash.as_str())
    );
    assert!(provenance.is_consistent());
    let capture = &run.captures[0];
    assert_eq!(
        capture.canonical_hash,
        rgaa_core::domain_observation_detail_sha256(capture.payload.as_ref().unwrap())
    );
    assert_eq!(
        run.validate_binding("org-1", "other-account", &audit.url),
        Err(AuditRunError::ForeignBinding)
    );
    assert_eq!(
        audit.pages[0].criteria[0].status,
        rgaa_core::CriterionStatus::NeedsReview
    );

    let mut batch_audit = audit;
    batch_audit.pages[0].criteria[0].source = "agent-batch".into();
    let batch_run = AuditRun::from_rgaa_result(&batch_audit, "org-1", "account-1");
    assert_eq!(
        batch_run.observations[0].payload.as_ref().unwrap()["engine_capabilities"]["holo"]["used"],
        true
    );
}
