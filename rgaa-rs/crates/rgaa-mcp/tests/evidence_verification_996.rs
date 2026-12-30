//! Integration test for #996: evidence verification at opportunity/brief boundary with account isolation.
//! This test validates that evidence from one account cannot cross into another account's brief.

use rgaa_core::{AuditBundle, CheckpointResult, CriterionStatus, EvidenceRef};

/// Test that evidence verification rejects bundles from foreign accounts.
#[test]
fn evidence_from_foreign_account_is_rejected() {
    // Create a bundle for account-a with evidence
    let mut bundle_a = AuditBundle::new(
        "audit-account-a",
        "https://client-a.fr/",
        Default::default(),
    );
    bundle_a.checkpoints.push(CheckpointResult {
        checkpoint_id: "cp-1".into(),
        criterion_id: "1.1".into(),
        status: CriterionStatus::Fail,
        evidence: vec![EvidenceRef::new(
            "capture",
            format!("sha256:{}", "a".repeat(64)),
        )],
        summary: "Test evidence for account A".into(),
    });

    // Serialize the bundle to simulate what would be stored
    bundle_a.actualiser_empreinte();
    let bundle_json = serde_json::to_value(&bundle_a).unwrap();
    let bundle_hash = bundle_a.empreinte_bundle.as_deref().unwrap();

    // Try to verify the bundle with a different account's asset
    // This should fail because the asset doesn't match
    let result = rgaa_mcp::tools::compte::verify_report_bundle(
        &bundle_json,
        "audit-account-a",
        &[format!("sha256:{}", "a".repeat(64))],
        &format!("Site : https://client-b.fr/\nBundle : {bundle_hash}"),
    );

    // Should fail because the report references client-b.fr but bundle is for client-a.fr
    assert!(
        result.is_err(),
        "Evidence from account A should not verify for account B's report"
    );
}

/// Test that evidence verification accepts bundles from the correct account.
#[test]
fn evidence_from_correct_account_is_accepted() {
    // Create a bundle for account-a with evidence
    let mut bundle = AuditBundle::new(
        "audit-account-a",
        "https://client-a.fr/",
        Default::default(),
    );
    bundle.checkpoints.push(CheckpointResult {
        checkpoint_id: "cp-1".into(),
        criterion_id: "1.1".into(),
        status: CriterionStatus::Fail,
        evidence: vec![EvidenceRef::new(
            "capture",
            format!("sha256:{}", "a".repeat(64)),
        )],
        summary: "Test evidence for account A".into(),
    });

    bundle.actualiser_empreinte();
    let bundle_json = serde_json::to_value(&bundle).unwrap();
    let bundle_hash = bundle.empreinte_bundle.as_deref().unwrap();

    // Verify the bundle with the correct account's asset
    let result = rgaa_mcp::tools::compte::verify_report_bundle(
        &bundle_json,
        "audit-account-a",
        &[format!("sha256:{}", "a".repeat(64))],
        &format!("Site : https://client-a.fr/\nBundle : {bundle_hash}"),
    );

    // Should succeed because everything matches
    assert!(
        result.is_ok(),
        "Evidence from account A should verify for account A's report"
    );
}

/// Test that modified evidence is rejected.
#[test]
fn modified_evidence_is_rejected() {
    // Create a bundle with evidence
    let mut bundle = AuditBundle::new("audit-1", "https://client.fr/", Default::default());
    bundle.checkpoints.push(CheckpointResult {
        checkpoint_id: "cp-1".into(),
        criterion_id: "1.1".into(),
        status: CriterionStatus::Fail,
        evidence: vec![EvidenceRef::new(
            "capture",
            format!("sha256:{}", "a".repeat(64)),
        )],
        summary: "Original evidence".into(),
    });

    bundle.actualiser_empreinte();
    let bundle_json = serde_json::to_value(&bundle).unwrap();
    let bundle_hash = bundle.empreinte_bundle.as_deref().unwrap();

    // Try to verify with a different evidence hash (foreign proof)
    let result = rgaa_mcp::tools::compte::verify_report_bundle(
        &bundle_json,
        "audit-1",
        &[format!("sha256:{}", "b".repeat(64))], // Different hash
        &format!("Site : https://client.fr/\nBundle : {bundle_hash}"),
    );

    // Should fail because the proof doesn't exist in the bundle
    assert!(result.is_err(), "Modified evidence should be rejected");
}

/// Test that missing evidence in bundle is rejected.
#[test]
fn missing_evidence_in_bundle_is_rejected() {
    // Create an empty bundle
    let mut bundle = AuditBundle::new("audit-empty", "https://client.fr/", Default::default());

    bundle.actualiser_empreinte();
    let bundle_json = serde_json::to_value(&bundle).unwrap();
    let bundle_hash = bundle.empreinte_bundle.as_deref().unwrap();

    // Try to verify with evidence that doesn't exist
    let result = rgaa_mcp::tools::compte::verify_report_bundle(
        &bundle_json,
        "audit-empty",
        &[format!("sha256:{}", "a".repeat(64))],
        &format!("Site : https://client.fr/\nBundle : {bundle_hash}"),
    );

    // Should fail because the bundle doesn't contain this evidence
    assert!(
        result.is_err(),
        "Missing evidence in bundle should be rejected"
    );
}
