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
        "domain_observations": [{
            "domain": "performance",
            "subject_url": "https://example.test/",
            "source": "rgaa-audit-performance:perf.structure",
            "state": "needs_review",
            "detail": {"poids_decompresse": 1024},
            "observed_at": "2026-12-30T00:00:00Z",
            "complete": false,
            "evidence_sha256": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        }, {
            "domain": "performance",
            "subject_url": "https://example.test/",
            "source": "rgaa-audit-performance",
            "state": "needs_review",
            "detail": {"error": "capture unavailable"},
            "observed_at": "2026-12-30T00:00:00Z",
            "complete": false,
            "evidence_sha256": null
        }, {
            "domain": "performance",
            "subject_url": "https://example.test/",
            "source": "rgaa-audit-performance",
            "state": "observed",
            "detail": {"poids_decompresse": 1024},
            "observed_at": "2026-12-30T00:00:00Z",
            "complete": true,
            "evidence_sha256": "sha256:invalid"
        }],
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
    let performance = &run.observations[1];
    assert_eq!(performance.domain, "performance");
    assert_eq!(performance.source, "rgaa-audit-performance:perf.structure");
    assert_eq!(performance.completeness, "incomplete");
    assert_eq!(performance.provenance, "https://example.test/");
    assert_eq!(
        performance.payload.as_ref().unwrap()["coverage"],
        serde_json::json!({
            "state": "needs_review",
            "complete": false,
            "evidence_sha256": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        })
    );
    let performance_provenance = &run.provenance[1];
    assert_eq!(performance_provenance.domain, "performance");
    assert_eq!(performance_provenance.referential, "F-AUD-8");
    assert_eq!(performance_provenance.referential_version, "schema 1");
    assert_eq!(performance_provenance.organization_id, "org-1");
    assert_eq!(performance_provenance.account_id, "account-1");
    assert_eq!(performance_provenance.asset_id, "https://example.test/");
    assert_eq!(performance_provenance.url, "https://example.test/");
    assert_eq!(performance_provenance.observed_at, "2026-12-30T00:00:00Z");
    assert_eq!(
        performance_provenance.evidence_ref.as_deref(),
        Some(performance.canonical_hash.as_str())
    );
    assert_eq!(
        performance_provenance.status,
        rgaa_core::ObservationStatus::Incomplete
    );
    assert!(performance_provenance.is_consistent());
    let performance_without_evidence = &run.provenance[2];
    assert_eq!(
        performance_without_evidence.status,
        rgaa_core::ObservationStatus::NoEvidence
    );
    assert!(performance_without_evidence.evidence_ref.is_none());
    assert!(performance_without_evidence.is_consistent());
    let performance_with_invalid_evidence = &run.provenance[3];
    assert_eq!(
        performance_with_invalid_evidence.status,
        rgaa_core::ObservationStatus::NoEvidence
    );
    assert!(performance_with_invalid_evidence.evidence_ref.is_none());

    let mut performance_only_audit = audit.clone();
    performance_only_audit.pages.clear();
    performance_only_audit.site_criteria.clear();
    let performance_only =
        AuditRun::from_domain_only_result(&performance_only_audit, "org-1", "account-1");
    assert_eq!(performance_only.observations.len(), 3);
    assert!(performance_only
        .observations
        .iter()
        .all(|observation| observation.domain == "performance"));
    assert_eq!(performance_only.provenance.len(), 3);

    let mut distinct_source_audit = performance_only_audit.clone();
    let mut same_payload_from_another_source = distinct_source_audit.domain_observations[0].clone();
    same_payload_from_another_source.source = "other-performance-source".into();
    distinct_source_audit
        .domain_observations
        .push(same_payload_from_another_source);
    let distinct_sources =
        AuditRun::from_domain_only_result(&distinct_source_audit, "org-1", "account-1");
    // CodeRabbit: a domain-only audit keeps its owner, without any RGAA record, performance or not.
    let mut seo_only_audit = performance_only_audit.clone();
    seo_only_audit.domain_observations.clear();
    for domains in [
        vec![rgaa_core::AuditDomain::Performance],
        vec![rgaa_core::AuditDomain::Seo],
    ] {
        let run =
            AuditRun::from_result_for_domains(&seo_only_audit, &domains, "org-1", "account-1");
        assert_eq!(run.account_id, "account-1");
        assert!(run.captures.is_empty());
        assert!(run
            .observations
            .iter()
            .all(|record| record.domain != "rgaa"));
    }
    let rgaa_run = AuditRun::from_result_for_domains(
        &audit,
        &[rgaa_core::AuditDomain::A11y],
        "org-1",
        "account-1",
    );
    assert_eq!(rgaa_run.captures[0].domain, "rgaa");

    assert_eq!(distinct_sources.observations.len(), 4);
    assert_eq!(distinct_sources.provenance.len(), 4);
    assert_eq!(
        distinct_sources.observations[3].source,
        "other-performance-source"
    );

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

#[test]
fn rgesn_not_applicable_keeps_its_status_and_replay_does_not_duplicate_across_versions() {
    let audit: rgaa_core::AuditResult = serde_json::from_value(serde_json::json!({
        "audit_id": "run-rgesn",
        "url": "https://example.test/",
        "navigateur_audit": null,
        "pages": [],
        "site_criteria": [],
        "domain_observations": [{
            "domain": "rgesn",
            "subject_url": "https://example.test/",
            "source": "rgaa-audit-rgesn:rgesn-1",
            "state": "observed",
            "detail": {"id": "rgesn-1", "statut": "not_applicable"},
            "observed_at": "2026-12-30T00:00:00Z",
            "complete": true,
            "evidence_sha256": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        }],
        "total_criteria": 0,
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

    let mut run = AuditRun::from_domain_only_result(&audit, "org-1", "account-1");
    assert_eq!(run.provenance.len(), 1);
    assert_eq!(
        run.provenance[0].status,
        rgaa_core::ObservationStatus::NotApplicable
    );
    assert!(run.provenance[0].is_consistent());

    // Replay after a catalogue bump: the stored measurement keeps its version, nothing is added.
    run.observations[0].payload.as_mut().unwrap()["referential_version"] = "2023".into();
    run.provenance[0].referential_version = "2023".into();
    run.attach_domain_observations(&audit);
    assert_eq!(run.observations.len(), 1);
    assert_eq!(run.provenance.len(), 1);
    assert_eq!(run.provenance[0].referential_version, "2023");
}

/// Transverse contract (#1043): every non-RGAA domain an audit can emit is attached to the run
/// with its referential and version; missing evidence is `NoEvidence`, never an observed result.
#[test]
fn every_domain_observation_carries_the_provenance_contract() {
    let domains = [
        "seo",
        "securite",
        "delivrabilite",
        "obsolescence",
        "traceurs",
        "assistants_ia",
        "performance",
        "rgesn",
        "contenu",
    ];
    let hash = format!("sha256:{}", "a".repeat(64));
    let observation = |domain: &str, evidence: Option<&str>| {
        serde_json::json!({
            "domain": domain,
            "subject_url": "https://example.test/",
            "source": format!("source-{domain}"),
            "state": "observed",
            "detail": {"domain": domain},
            "observed_at": "2026-12-31T00:00:00Z",
            "complete": true,
            "evidence_sha256": evidence,
        })
    };
    let audit: rgaa_core::AuditResult = serde_json::from_value(serde_json::json!({
        "audit_id": "run-all-domains",
        "url": "https://example.test/",
        "navigateur_audit": null,
        "pages": [],
        "site_criteria": [],
        "domain_observations": domains
            .iter()
            .flat_map(|domain| [observation(domain, Some(&hash)), observation(domain, None)])
            .collect::<Vec<_>>(),
        "total_criteria": 0,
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

    let run = AuditRun::from_domain_only_result(&audit, "org-1", "account-1");

    assert_eq!(run.observations.len(), domains.len() * 2);
    assert_eq!(run.provenance.len(), run.observations.len());
    for domain in domains {
        let entries: Vec<_> = run
            .provenance
            .iter()
            .filter(|entry| entry.domain == domain)
            .collect();
        assert_eq!(entries.len(), 2, "{domain}: one provenance per observation");
        for entry in &entries {
            assert!(entry.is_consistent(), "{domain}: provenance inconsistent");
            assert!(!entry.referential.is_empty(), "{domain}: no referential");
            assert!(
                !entry.referential_version.is_empty(),
                "{domain}: no referential version"
            );
            assert_eq!(entry.account_id, "account-1");
        }
        assert!(
            entries
                .iter()
                .any(|entry| entry.status == rgaa_core::ObservationStatus::Observed),
            "{domain}: verifiable evidence is observed"
        );
        assert!(
            entries.iter().any(
                |entry| entry.status == rgaa_core::ObservationStatus::NoEvidence
                    && entry.confidence == rgaa_core::Confidence::Untrusted
            ),
            "{domain}: missing evidence is not evaluated"
        );
    }
}

#[test]
fn seo_control_keeps_its_referential_version_and_non_applicable_verdict() {
    let hash = format!("sha256:{}", "b".repeat(64));
    let audit: rgaa_core::AuditResult = serde_json::from_value(serde_json::json!({
        "audit_id": "run-seo-control",
        "url": "https://example.test/",
        "navigateur_audit": null,
        "pages": [],
        "site_criteria": [],
        "domain_observations": [{
            "domain": "seo",
            "subject_url": "https://example.test/",
            "source": "controles-seo:C-1",
            "state": "unknown",
            "detail": {"verdict": "non_applicable", "version_referentiel": 7},
            "observed_at": "2026-12-31T00:00:00Z",
            "complete": true,
            "evidence_sha256": hash
        }],
        "total_criteria": 0,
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

    let mut run = AuditRun::from_domain_only_result(&audit, "org-1", "account-1");

    assert_eq!(run.provenance[0].referential_version, "7");
    assert_eq!(
        run.provenance[0].status,
        rgaa_core::ObservationStatus::NotApplicable
    );
    run.attach_domain_observations(&audit);
    assert_eq!(run.observations.len(), 1);
}
