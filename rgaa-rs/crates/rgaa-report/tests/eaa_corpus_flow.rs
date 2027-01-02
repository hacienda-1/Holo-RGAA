use rgaa_core::{
    EaaApplicabilityStatus, EaaProfile, EaaRequirementClassification, EaaTechnicalOutcome,
};
use rgaa_report::eaa::{
    hashed_evidence_reference, AnnexVInformation, EaaApplicabilityDecision, EaaArtifact,
    EaaArtifactInventory, EaaArtifactKind, EaaArtifactStatus, EaaDossier, EaaMeasurement,
    EaaProductCategory, EaaProductInventoryItem, EaaProductReview, EaaPublicInformation,
    EaaPublicInformationFormat, EaaReadinessGate, EaaRequirementRecord, EaaRetentionCategory,
    EaaRetentionPolicy, EaaRetentionRule,
};
use serde_json::Value;

const OBSERVATIONS: &str =
    include_str!("../../rgaa-test-corpus/eaa-ecommerce/observations-v1.json");

fn dossier_from_corpus(profile: &EaaProfile, corpus: &Value) -> EaaDossier {
    let artifact_inventory: EaaArtifactInventory = serde_json::from_str(include_str!(
        "../../rgaa-test-corpus/eaa-ecommerce/product-inventory.json"
    ))
    .expect("typed product inventory corpus fixture");
    artifact_inventory
        .validate(profile)
        .expect("product inventory links to the EAA profile");
    let observations = corpus["observations"]
        .as_array()
        .expect("fixture observations");
    let requirements = profile
        .requirement
        .iter()
        .map(|requirement| {
            let id = requirement.id.to_string();
            let matching: Vec<_> = observations
                .iter()
                .filter(|row| {
                    row["requirement_ids"]
                        .as_array()
                        .is_some_and(|ids| ids.iter().any(|value| value == &id))
                })
                .collect();
            let evidence: Vec<_> = matching
                .iter()
                .map(|row| {
                    let bytes = serde_json::to_vec(row).expect("serialize fixture observation");
                    hashed_evidence_reference(row["id"].as_str().expect("observation id"), &bytes)
                })
                .collect();
            let expected_outcome = corpus["expected_requirement_outcomes"][&id]
                .as_str()
                .expect("versioned expected requirement outcome");
            let applicability = match corpus["expected_requirement_applicability"][&id]
                .as_str()
                .expect("explicit expected requirement applicability")
            {
                "applicable" => EaaApplicabilityStatus::Applicable,
                "exempted" => EaaApplicabilityStatus::Exempted,
                "out_of_scope" => EaaApplicabilityStatus::OutOfScope,
                "to_establish" => EaaApplicabilityStatus::ToEstablish,
                other => panic!("unknown expected requirement applicability: {other}"),
            };
            EaaRequirementRecord {
                requirement_id: id,
                mapping_status: "complete".into(),
                mapping_references: requirement.technical_mapping_references.clone(),
                applicability: Some(EaaApplicabilityDecision {
                    status: applicability,
                    rationale: if applicability == EaaApplicabilityStatus::ToEstablish {
                        "le corpus ne permet pas d’établir l’applicabilité de cette exigence".into()
                    } else {
                        "fictional corpus scope for technical test".into()
                    },
                    method: "synthetic fixture review".into(),
                    reviewed_by: "test fixture".into(),
                    reviewed_at: corpus["sample_date"]
                        .as_str()
                        .unwrap_or("2026-12-10")
                        .into(),
                    evidence: if evidence.is_empty() {
                        vec![hashed_evidence_reference(
                            "observations-v1.json",
                            OBSERVATIONS.as_bytes(),
                        )]
                    } else {
                        evidence.clone()
                    },
                }),
                measurement: (expected_outcome != "out_of_engine").then(|| EaaMeasurement {
                    outcome: match expected_outcome {
                        "finding_observed" => EaaTechnicalOutcome::FindingObserved,
                        "requires_review" => EaaTechnicalOutcome::RequiresReview,
                        other => panic!("unknown expected requirement outcome: {other}"),
                    },
                    finding: "résultat synthétique issu du corpus".into(),
                    method: requirement.method.clone(),
                    measured_at: corpus["sample_date"]
                        .as_str()
                        .unwrap_or("2026-12-10")
                        .into(),
                    evidence,
                    limitations: vec!["corpus fictif, aucune conclusion juridique".into()],
                }),
                exception: None,
            }
        })
        .collect();
    EaaDossier {
        conclusion: profile.conclusion_proposee("FR", "2026-12-10", []),
        service_id: corpus["dataset_id"].as_str().unwrap_or("fixture").into(),
        profile_id: profile.profile.id.to_string(),
        profile_version: profile.profile.version.clone(),
        reference_version: "synthetic-corpus-1.0.0".into(),
        lever_reference: "synthetic-eaa-lever".into(),
        lever_version: "synthetic-corpus-1.0.0".into(),
        lever_reviewed_at: corpus["sample_date"]
            .as_str()
            .unwrap_or("2026-12-10")
            .into(),
        assessed_at: corpus["sample_date"]
            .as_str()
            .unwrap_or("2026-12-10")
            .into(),
        limitations: vec!["fictional corpus; technical observations only".into()],
        applicability_review: Some(EaaApplicabilityDecision {
            status: EaaApplicabilityStatus::Applicable,
            rationale: "fictional sample profile".into(),
            method: "fixture setup".into(),
            reviewed_by: "test fixture".into(),
            reviewed_at: corpus["sample_date"]
                .as_str()
                .unwrap_or("2026-12-10")
                .into(),
            evidence: vec![hashed_evidence_reference(
                "observations-v1.json",
                OBSERVATIONS.as_bytes(),
            )],
        }),
        requirements,
        annex_v_information: profile
            .profile
            .dossier_information
            .annex_v
            .required_content
            .iter()
            .map(|topic| AnnexVInformation {
                topic: topic.clone(),
                content: format!("synthetic information for {topic}"),
                source: "fictional corpus fixture".into(),
                recorded_at: corpus["sample_date"]
                    .as_str()
                    .unwrap_or("2026-12-10")
                    .into(),
            })
            .collect(),
        public_information: vec![
            EaaPublicInformation {
                format: EaaPublicInformationFormat::Written,
                content: "Information publique écrite synthétique".into(),
                accessibility: "format accessible déclaré dans le corpus".into(),
                source: "synthetic fixture".into(),
                recorded_at: corpus["sample_date"].as_str().unwrap_or("2026-12-10").into(),
                evidence: vec![hashed_evidence_reference("observations-v1.json", OBSERVATIONS.as_bytes())],
            },
            EaaPublicInformation {
                format: EaaPublicInformationFormat::Oral,
                content: "Information publique orale synthétique".into(),
                accessibility: "modalité accessible déclarée dans le corpus".into(),
                source: "synthetic fixture".into(),
                recorded_at: corpus["sample_date"].as_str().unwrap_or("2026-12-10").into(),
                evidence: vec![hashed_evidence_reference("observations-v1.json", OBSERVATIONS.as_bytes())],
            },
        ],
        document_observations: vec![],
        artifact_inventory,
        retention_policies: vec![
            EaaRetentionPolicy {
                category: EaaRetentionCategory::PublicServiceInformation,
                rule: EaaRetentionRule::WhileServiceAvailable,
                details: "Conserver les informations publiques requises, dont celles de l’annexe V".into(),
                trigger: "Durée de disponibilité du service".into(),
                source: "Directive (UE) 2019/882, article 13(2); Code de la consommation, D. 412-57".into(),
                reviewed_by: "fixture".into(),
                reviewed_at: "2026-12-10".into(),
            },
            EaaRetentionPolicy {
                category: EaaRetentionCategory::FundamentalAlterationAssessment,
                rule: EaaRetentionRule::FiveYearsAfterLastServiceProvision,
                details: "Résultats de l’évaluation concernée".into(),
                trigger: "Dernière fourniture du service".into(),
                source: "Directive (UE) 2019/882, article 14(3); Code de la consommation, D. 412-60".into(),
                reviewed_by: "fixture".into(),
                reviewed_at: "2026-12-10".into(),
            },
            EaaRetentionPolicy {
                category: EaaRetentionCategory::TechnicalEvidence,
                rule: EaaRetentionRule::ToBeDefinedByOperator,
                details: "Définir selon les finalités et autres obligations applicables; aucune durée uniforme n’est fixée ici par l’EAA".into(),
                trigger: "Politique de conservation documentée par l’opérateur".into(),
                source: "Règle opérateur à documenter; revue juridique requise".into(),
                reviewed_by: "fixture".into(),
                reviewed_at: "2026-12-10".into(),
            },
        ],
        product_inventory: vec![],
    }
}

#[test]
fn fictional_corpus_is_blocked_by_the_embedded_draft_profile() {
    let profile = EaaProfile::embedded().expect("embedded EAA profile");
    let corpus: Value = serde_json::from_str(OBSERVATIONS).expect("valid corpus JSON");
    assert_eq!(corpus["claims"]["legal_applicability"], "not_assessed");
    assert_eq!(corpus["claims"]["conformity"], "not_assessed");

    let dossier = dossier_from_corpus(&profile, &corpus);
    for requirement in &dossier.requirements {
        let expected = corpus["expected_requirement_outcomes"][&requirement.requirement_id]
            .as_str()
            .expect("versioned expected requirement outcome");
        match (expected, requirement.measurement.as_ref()) {
            ("out_of_engine", None) => {}
            ("finding_observed", Some(measurement)) => {
                assert_eq!(measurement.outcome, EaaTechnicalOutcome::FindingObserved);
            }
            ("requires_review", Some(measurement)) => {
                assert_eq!(measurement.outcome, EaaTechnicalOutcome::RequiresReview);
            }
            unexpected => panic!("unexpected corpus outcome mapping: {unexpected:?}"),
        }
    }
    let repeated_dossier = dossier_from_corpus(&profile, &corpus);
    assert_eq!(
        serde_json::to_vec(&dossier).expect("serialize dossier"),
        serde_json::to_vec(&repeated_dossier).expect("serialize repeated dossier"),
        "same profile and corpus produce identical dossiers"
    );
    assert!(EaaReadinessGate::check(&profile, &dossier).is_err());
}

#[test]
fn corpus_dossier_gate_rejects_a_measurement_without_evidence() {
    let profile = EaaProfile::embedded().expect("embedded EAA profile");
    let corpus: Value = serde_json::from_str(OBSERVATIONS).expect("valid corpus JSON");
    let mut dossier = dossier_from_corpus(&profile, &corpus);
    let measured = dossier
        .requirements
        .iter_mut()
        .find(|record| record.requirement_id == "eaa:annex-i-iii-c")
        .and_then(|record| record.measurement.as_mut())
        .expect("finding-observed requirement has a measurement");
    measured.evidence.clear();

    assert!(EaaReadinessGate::check(&profile, &dossier)
        .unwrap_err()
        .iter()
        .any(|issue| issue.0.contains("lacks measurement or evidence")));
}

#[test]
fn corpus_dossier_gate_rejects_unhashed_evidence_references() {
    let profile = EaaProfile::embedded().expect("embedded EAA profile");
    let corpus: Value = serde_json::from_str(OBSERVATIONS).expect("valid corpus JSON");
    let mut dossier = dossier_from_corpus(&profile, &corpus);
    let measured = dossier
        .requirements
        .iter_mut()
        .find(|record| record.requirement_id == "eaa:annex-i-iii-c")
        .and_then(|record| record.measurement.as_mut())
        .expect("finding-observed requirement has a measurement");
    measured.evidence[0] = "corpus:fixture-observation".into();

    assert!(EaaReadinessGate::check(&profile, &dossier)
        .unwrap_err()
        .iter()
        .any(|issue| issue.0.contains("lacks measurement or evidence")));
}

#[test]
fn corpus_dossier_gate_requires_distinct_retention_rules_by_information_type() {
    let profile = EaaProfile::embedded().expect("embedded EAA profile");
    let corpus: Value = serde_json::from_str(OBSERVATIONS).expect("valid corpus JSON");
    let mut dossier = dossier_from_corpus(&profile, &corpus);
    dossier.retention_policies.pop();
    let missing = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(missing
        .iter()
        .any(|issue| issue.0.contains("retention policy missing")));

    dossier = dossier_from_corpus(&profile, &corpus);
    dossier.retention_policies[0].rule = EaaRetentionRule::ToBeDefinedByOperator;
    let mismatched = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(mismatched
        .iter()
        .any(|issue| issue.0.contains("retention rule does not match")));

    dossier = dossier_from_corpus(&profile, &corpus);
    dossier
        .retention_policies
        .push(dossier.retention_policies[0].clone());
    let duplicate = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(duplicate
        .iter()
        .any(|issue| issue.0.contains("duplicate retention policy")));
}

#[test]
fn local_fixtures_match_the_versioned_observation_manifest() {
    let profile = EaaProfile::embedded().expect("embedded EAA profile");
    let corpus: Value = serde_json::from_str(OBSERVATIONS).expect("valid corpus JSON");
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rgaa-test-corpus/eaa-ecommerce");
    let known_requirements: Vec<_> = profile
        .requirement
        .iter()
        .map(|requirement| requirement.id.to_string())
        .collect();
    let covered_requirements: Vec<_> = corpus["observations"]
        .as_array()
        .expect("observations")
        .iter()
        .flat_map(|observation| {
            observation["requirement_ids"]
                .as_array()
                .expect("requirement ids")
        })
        .map(|id| id.as_str().expect("requirement ID").to_owned())
        .collect();
    for id in &known_requirements {
        assert!(
            covered_requirements.contains(id),
            "profile requirement lacks a corpus sample: {id}"
        );
    }
    assert_eq!(
        corpus["expected_requirement_outcomes"]
            .as_object()
            .expect("versioned requirement outcomes")
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>(),
        known_requirements.iter().cloned().collect(),
        "each profile requirement has one explicit technical outcome"
    );
    assert_eq!(
        corpus["expected_requirement_applicability"]
            .as_object()
            .expect("explicit requirement applicability")
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>(),
        known_requirements.iter().cloned().collect(),
        "each profile requirement has one explicit applicability decision"
    );

    for observation in corpus["observations"].as_array().expect("observations") {
        let artifact = observation["artifact"].as_str().expect("artifact name");
        assert!(root.join(artifact).is_file(), "missing fixture {artifact}");
        for id in observation["requirement_ids"]
            .as_array()
            .expect("requirement ids")
            .iter()
        {
            assert!(known_requirements.contains(&id.as_str().expect("requirement ID").to_owned()));
        }
    }
    for id in [
        "service-product-inventory",
        "seller-product-accessibility-information",
    ] {
        let observation = corpus["observations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|observation| observation["id"] == id)
            .expect("human-review corpus row");
        assert_eq!(observation["expected_human_review"], true);
    }
    for sample in corpus["document_samples"]
        .as_array()
        .expect("document samples")
    {
        let filename = sample["artifact"].as_str().expect("PDF artifact");
        let pdf = std::fs::read(root.join(filename)).expect("synthetic PDF exists");
        assert_eq!(
            pdf.len(),
            sample["byte_length"].as_u64().expect("byte length") as usize
        );
        assert_eq!(fnv1a64(&pdf), sample["fnv1a64"].as_str().expect("digest"));
    }
}

#[test]
fn seeded_html_defects_are_present_in_their_declared_fixtures() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rgaa-test-corpus/eaa-ecommerce");
    let product = std::fs::read_to_string(root.join("product.html")).expect("product fixture");
    let checkout = std::fs::read_to_string(root.join("checkout.html")).expect("checkout fixture");
    let support = std::fs::read_to_string(root.join("support.html")).expect("support fixture");

    assert!(product.contains("<img src=\"blue-scarf.svg\">"));
    assert!(checkout.contains("<label for=\"email\">Email</label>"));
    assert!(checkout.contains("<input id=\"email\" type=\"email\" aria-label=\"Contact address\">"));
    assert!(support.contains("<img src=\"support-hours.svg\" alt=\"\">"));
    assert!(!support.contains("Monday") && !support.contains("hours:"));
}

// ===== Product Inventory Tests =====

fn complete_test_profile() -> EaaProfile {
    // Create a complete profile that passes the readiness gate for testing inventory validation.
    let mut profile = EaaProfile::embedded().expect("embedded EAA profile");

    // Complete all requirement mappings
    for requirement in &mut profile.requirement {
        requirement.technical_mapping_status = "complete".into();
        requirement.technical_mapping_references = vec!["eu-eaa-2019-882".into()];
        if requirement.classification == EaaRequirementClassification::Unclassified {
            requirement.classification = EaaRequirementClassification::ManualReview;
        }
    }

    // Complete conditional mechanism
    profile
        .profile
        .conditional_mechanism
        .technical_mapping_status = "complete".into();
    profile
        .profile
        .conditional_mechanism
        .technical_mapping_references = vec!["eu-eaa-2019-882".into()];

    // Complete the crosswalk - must properly fill all fields for each requirement
    if let Some(crosswalk) = profile.technical_crosswalk.as_mut() {
        crosswalk.crosswalk.status = "complete".into();
        crosswalk.crosswalk.version = "1.0.0".into();
        crosswalk.crosswalk.legal_effect = "not_assessed".into();
        crosswalk.crosswalk.conformity_or_presumption_claimed = false;
        crosswalk.crosswalk.completion_policy = "all_requirements_mapped".into();

        for mapping in &mut crosswalk.requirement {
            mapping.mapping_status = "complete".into();
            if mapping.id.to_string() == "eaa:annex-i-iii-a" {
                // III(a) is OutOfEngine, so rgaa_mapping_status should be "not_applicable"
                mapping.rgaa_mapping_status = "not_applicable".into();
                mapping.rgaa_links = vec![];
            } else {
                mapping.rgaa_mapping_status = "proven".into();
                mapping.rgaa_links = vec!["synthetic-rgaa-link".into()];
            }
        }
    }

    // Enable dossier output for testing
    profile.profile.dossier_output_allowed = true;
    profile.profile.readiness = "ready".into();

    profile
}

fn complete_dossier(profile: &EaaProfile) -> EaaDossier {
    let review = EaaApplicabilityDecision {
        status: EaaApplicabilityStatus::Applicable,
        rationale: "test review".into(),
        method: "human review".into(),
        reviewed_by: "tester".into(),
        reviewed_at: "2026-12-10".into(),
        evidence: vec![hashed_evidence_reference("test", b"test")],
    };
    let evidence = vec![hashed_evidence_reference("evidence-1", b"evidence")];
    let requirements: Vec<EaaRequirementRecord> = profile
        .requirement
        .iter()
        .map(|requirement| {
            let measurement =
                if requirement.classification != EaaRequirementClassification::OutOfEngine {
                    Some(EaaMeasurement {
                        outcome: EaaTechnicalOutcome::NoFindingObserved,
                        finding: "no finding".into(),
                        method: "manual".into(),
                        measured_at: "2026-12-10".into(),
                        evidence: evidence.clone(),
                        limitations: vec![],
                    })
                } else {
                    None
                };
            EaaRequirementRecord {
                requirement_id: requirement.id.to_string(),
                mapping_status: "complete".into(),
                mapping_references: requirement.technical_mapping_references.clone(),
                applicability: Some(review.clone()),
                measurement: measurement.clone(),
                exception: None,
            }
        })
        .collect();
    // Generate conclusion based on the actual requirement outcomes
    let conclusion = profile.conclusion_proposee(
        "FR",
        "2026-12-10",
        requirements
            .iter()
            .map(|r| r.measurement.as_ref().map(|m| m.outcome)),
    );
    EaaDossier {
        conclusion,
        service_id: "test-service".into(),
        profile_id: profile.profile.id.to_string(),
        profile_version: profile.profile.version.clone(),
        reference_version: "test-1.0.0".into(),
        lever_reference: "eaa-2019-882".into(),
        lever_version: "test-1.0.0".into(),
        lever_reviewed_at: "2026-12-10".into(),
        assessed_at: "2026-12-10".into(),
        limitations: vec!["test limitations".into()],
        applicability_review: Some(review.clone()),
        requirements,
        annex_v_information: profile
            .profile
            .dossier_information
            .annex_v
            .required_content
            .iter()
            .map(|topic| AnnexVInformation {
                topic: topic.clone(),
                content: "info".into(),
                source: "operator-record".into(),
                recorded_at: "2026-12-10".into(),
            })
            .collect(),
        public_information: vec![
            EaaPublicInformation {
                format: EaaPublicInformationFormat::Written,
                content: "Written info".into(),
                accessibility: "accessible".into(),
                source: "operator-record".into(),
                recorded_at: "2026-12-10".into(),
                evidence: vec![hashed_evidence_reference("public-info", b"public-info")],
            },
            EaaPublicInformation {
                format: EaaPublicInformationFormat::Oral,
                content: "Oral info".into(),
                accessibility: "accessible".into(),
                source: "operator-record".into(),
                recorded_at: "2026-12-10".into(),
                evidence: vec![hashed_evidence_reference("public-info", b"public-info")],
            },
        ],
        document_observations: vec![],
        retention_policies: vec![
            EaaRetentionPolicy {
                category: EaaRetentionCategory::PublicServiceInformation,
                rule: EaaRetentionRule::WhileServiceAvailable,
                details: "Keep public info".into(),
                trigger: "Service available".into(),
                source: "EAA Art 13(2)".into(),
                reviewed_by: "fixture".into(),
                reviewed_at: "2026-12-10".into(),
            },
            EaaRetentionPolicy {
                category: EaaRetentionCategory::FundamentalAlterationAssessment,
                rule: EaaRetentionRule::FiveYearsAfterLastServiceProvision,
                details: "Keep assessment".into(),
                trigger: "Last provision".into(),
                source: "EAA Art 14(3)".into(),
                reviewed_by: "fixture".into(),
                reviewed_at: "2026-12-10".into(),
            },
            EaaRetentionPolicy {
                category: EaaRetentionCategory::TechnicalEvidence,
                rule: EaaRetentionRule::ToBeDefinedByOperator,
                details: "Define per operator".into(),
                trigger: "Operator policy".into(),
                source: "Operator".into(),
                reviewed_by: "fixture".into(),
                reviewed_at: "2026-12-10".into(),
            },
        ],
        artifact_inventory: EaaArtifactInventory {
            schema_version: "1".into(),
            artifacts: vec![EaaArtifact {
                id: "product-record".into(),
                kind: EaaArtifactKind::IctProduct,
                status: EaaArtifactStatus::Inspected,
                applicability: EaaApplicabilityStatus::Applicable,
                source: "operator-inventory".into(),
                context: "service delivery".into(),
                owner: Some("team".into()),
                version: Some("v1.0".into()),
                observed_at: Some("2026-12-10".into()),
                requirement_ids: vec!["eaa:annex-i-iii-a".into()],
                control_ids: vec!["EAA-C-III-A-PRODUCT-INVENTORY".into()],
                evidence: vec![hashed_evidence_reference("evidence-1", b"evidence")],
                limitations: vec!["fixture".into()],
            }],
        },
        product_inventory: vec![],
    }
}

/// Test 1: Absent item — product inventory missing for eaa:annex-i-iii-a blocks readiness.
#[test]
fn product_inventory_absent_blocks_readiness() {
    let profile = complete_test_profile();
    let mut dossier = complete_dossier(&profile);
    // The III(a) requirement is OutOfEngine; inventory is required.
    dossier.product_inventory.clear();

    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    // The product inventory validation should produce this error alongside other profile validation errors.
    // Note: the actual error message includes "requirement"
    assert!(
        issues.iter().any(|issue| issue
            .0
            .contains("product inventory missing for requirement eaa:annex-i-iii-a")),
        "expected missing inventory error among issues, got: {:?}",
        issues
    );
}

/// Test 2: Incomplete fields — missing supplier, model_version, role_functions, owner, provenance, or evidence blocks readiness.
#[test]
fn product_inventory_incomplete_fields_block_readiness() {
    let profile = complete_test_profile();
    let mut dossier = complete_dossier(&profile);

    // Add an item with missing supplier
    dossier.product_inventory.push(EaaProductInventoryItem {
        category: EaaProductCategory::Product,
        supplier: String::new(), // missing
        model_version: "v1.0".into(),
        version_observed_at: "2026-12-10".into(),
        role_functions: "storefront".into(),
        owner: "team".into(),
        provenance: "contract".into(),
        outcome: rgaa_core::EaaTechnicalOutcome::NoFindingObserved,
        review: Some(EaaProductReview {
            model_version: "v1.0".into(),
            reviewed_by: "reviewer".into(),
            reviewed_at: "2026-12-10".into(),
        }),
        evidence: vec![hashed_evidence_reference("evidence-1", b"evidence")],
        linked_service_functions: vec!["storefront".into()],
        linked_artifacts: vec!["product-record".into()],
        linked_iiia_mappings: vec!["eaa:annex-i-iii-a".into()],
    });

    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    // Error message is "product inventory item 0 missing supplier"
    assert!(
        issues
            .iter()
            .any(|issue| issue.0.contains("missing supplier")),
        "expected supplier missing error, got: {:?}",
        issues
    );

    // Test missing model_version
    dossier.product_inventory[0].supplier = "Acme".into();
    dossier.product_inventory[0].model_version = String::new();
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(
        issues
            .iter()
            .any(|issue| issue.0.contains("missing model_version")),
        "expected model_version missing error, got: {:?}",
        issues
    );

    // Test missing role_functions
    dossier.product_inventory[0].model_version = "v1.0".into();
    dossier.product_inventory[0].role_functions = String::new();
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(
        issues
            .iter()
            .any(|issue| issue.0.contains("missing role_functions")),
        "expected role_functions missing error, got: {:?}",
        issues
    );

    // Test missing owner
    dossier.product_inventory[0].role_functions = "storefront".into();
    dossier.product_inventory[0].owner = String::new();
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(
        issues.iter().any(|issue| issue.0.contains("missing owner")),
        "expected owner missing error, got: {:?}",
        issues
    );

    // Test missing provenance
    dossier.product_inventory[0].owner = "team".into();
    dossier.product_inventory[0].provenance = String::new();
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(
        issues
            .iter()
            .any(|issue| issue.0.contains("missing provenance")),
        "expected provenance missing error, got: {:?}",
        issues
    );

    // Test missing/invalid evidence
    dossier.product_inventory[0].provenance = "contract".into();
    dossier.product_inventory[0].evidence = vec!["not-a-hash".into()];
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(
        issues
            .iter()
            .any(|issue| issue.0.contains("missing or invalid hashed evidence")),
        "expected evidence format error, got: {:?}",
        issues
    );

    // Unknown is not itself a review state; the explicit outcome must be RequiresReview.
    dossier.product_inventory[0].evidence =
        vec![hashed_evidence_reference("evidence-1", b"evidence")];
    dossier.product_inventory[0].category = EaaProductCategory::Unknown;
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(issues
        .iter()
        .any(|issue| issue.0.contains("must remain RequiresReview")));

    dossier.product_inventory[0].category = EaaProductCategory::Product;
    dossier.product_inventory[0].linked_iiia_mappings = vec!["arbitrary-mapping".into()];
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(issues
        .iter()
        .any(|issue| issue.0.contains("invalid linked III(a) mapping")));

    dossier.product_inventory[0]
        .linked_service_functions
        .clear();
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(issues
        .iter()
        .any(|issue| issue.0.contains("missing linked service function")));
    dossier.product_inventory[0].linked_service_functions = vec!["storefront".into()];

    dossier.product_inventory[0].linked_artifacts.clear();
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(issues
        .iter()
        .any(|issue| issue.0.contains("missing linked artifact")));
    dossier.product_inventory[0].linked_artifacts = vec!["missing-artifact".into()];
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(issues
        .iter()
        .any(|issue| issue.0.contains("links unknown artifact missing-artifact")));
}

/// Test 3: Changed version — product version change requires fresh human review.
/// The review must match the version and postdate the operator's observation.
#[test]
fn product_inventory_version_change_requires_fresh_review() {
    let profile = complete_test_profile();
    let mut dossier = complete_dossier(&profile);

    // Add a complete item
    dossier.product_inventory.push(EaaProductInventoryItem {
        category: EaaProductCategory::Product,
        supplier: "Acme Corp".into(),
        model_version: "v1.0".into(),
        version_observed_at: "2026-12-10".into(),
        role_functions: "storefront".into(),
        owner: "team-a".into(),
        provenance: "contract-123".into(),
        outcome: rgaa_core::EaaTechnicalOutcome::NoFindingObserved,
        review: Some(EaaProductReview {
            model_version: "v1.0".into(),
            reviewed_by: "reviewer".into(),
            reviewed_at: "2026-12-10".into(),
        }),
        evidence: vec![hashed_evidence_reference("evidence-1", b"evidence")],
        linked_service_functions: vec!["checkout".into()],
        linked_artifacts: vec!["product-record".into()],
        linked_iiia_mappings: vec!["eaa:annex-i-iii-a".into()],
    });

    // First check passes
    EaaReadinessGate::check(&profile, &dossier).expect("complete inventory passes");

    // Changing only the version blocks.
    dossier.product_inventory[0].model_version = "v2.0".into();
    dossier.product_inventory[0].version_observed_at = "2026-12-11".into();
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(issues
        .iter()
        .any(|issue| issue.0.contains("fresh human review required")));
    dossier.product_inventory[0]
        .review
        .as_mut()
        .expect("review snapshot")
        .model_version = "v2.0".into();
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(issues
        .iter()
        .any(|issue| issue.0.contains("review on or after it")));
    dossier.product_inventory[0]
        .review
        .as_mut()
        .expect("review snapshot")
        .reviewed_at = "2026-12-11".into();
    EaaReadinessGate::check(&profile, &dossier).expect("re-reviewed version passes");

    // Verify the model_version is tracked and any change is visible
    assert_eq!(dossier.product_inventory[0].model_version, "v2.0");
}

/// Test 4: Unobservable product — non-observable items remain visible with outcome RequiresReview.
/// The product inventory distinguishes category Unknown for items that cannot
/// be observed; these remain in the inventory with RequiresReview semantics.
#[test]
fn product_inventory_unobservable_items_remain_visible() {
    let profile = complete_test_profile();
    let mut dossier = complete_dossier(&profile);

    // Add an item with category Unknown (non-observable)
    dossier.product_inventory.push(EaaProductInventoryItem {
        category: EaaProductCategory::Unknown,
        supplier: "Unknown Vendor".into(),
        model_version: "unknown".into(),
        version_observed_at: "2026-12-10".into(),
        role_functions: "third-party widget".into(),
        owner: "team-b".into(),
        provenance: "procurement-record-456".into(),
        outcome: rgaa_core::EaaTechnicalOutcome::RequiresReview,
        review: Some(EaaProductReview {
            model_version: "unknown".into(),
            reviewed_by: "reviewer".into(),
            reviewed_at: "2026-12-10".into(),
        }),
        evidence: vec![hashed_evidence_reference("evidence-unknown", b"evidence")],
        linked_service_functions: vec!["support-chat".into()],
        linked_artifacts: vec!["product-record".into()],
        linked_iiia_mappings: vec!["eaa:annex-i-iii-a".into()],
    });

    // The item remains visible but cannot silently count as complete.
    let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
    assert!(issues
        .iter()
        .any(|issue| issue.0.contains("requires human review")));
    let json =
        serde_json::to_string(&dossier.product_inventory[0]).expect("serialize review state");
    assert!(json.contains("requires_review"));

    // Verify the item is present and its category is preserved
    assert_eq!(dossier.product_inventory.len(), 1);
    assert_eq!(
        dossier.product_inventory[0].category,
        EaaProductCategory::Unknown
    );
    assert_eq!(dossier.product_inventory[0].supplier, "Unknown Vendor");

    // Verify it serializes correctly (round-trip)
    let json = serde_json::to_string(&dossier.product_inventory[0]).expect("serialize");
    let deserialized: EaaProductInventoryItem = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(deserialized.category, EaaProductCategory::Unknown);
}

fn fnv1a64(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}
