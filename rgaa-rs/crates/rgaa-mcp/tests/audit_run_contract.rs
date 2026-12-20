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
