//! Assembly of an EAA technical dossier from the deterministic review summary.
//!
//! This adapter preserves caller-entered reviews and measurements. It does not
//! create them, infer applicability, or make a conformity or legal assessment.

use std::collections::BTreeMap;
use std::io::{Seek, SeekFrom, Write};

use rgaa_core::{EaaProfile, QualifiedId};
use rgaa_obscura::{EvidenceStore, ObscuraError};
use rgaa_report::eaa::{
    conclusion_du_dossier, render_eaa_dossier_html, AnnexVInformation, EaaApplicabilityDecision,
    EaaDocumentObservation, EaaDossier, EaaMeasurement, EaaPublicInformation, EaaReadinessGate,
    EaaRequirementRecord, EaaRetentionPolicy,
};
use rgaa_spider::PageSummary;
use thiserror::Error;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

use crate::eaa_review_readiness::{
    aggregate_eaa_review_readiness, EaaApplicabilityReview, EaaRequirementObservation,
    EaaReviewReadiness, EaaReviewReadinessError,
};

pub const MAX_EAA_DOSSIER_ARCHIVE_BYTES: u64 = 32 * 1024 * 1024;

/// Operator and run metadata needed to assemble a technical dossier draft.
#[derive(Debug, Clone)]
pub struct EaaDossierContext {
    pub service_id: String,
    pub reference_version: String,
    pub lever_reference: String,
    pub lever_version: String,
    pub lever_reviewed_at: String,
    pub assessed_at: String,
    pub limitations: Vec<String>,
    pub annex_v_information: Vec<AnnexVInformation>,
    pub public_information: Vec<EaaPublicInformation>,
    pub document_observations: Vec<EaaDocumentObservation>,
    pub sampled_pages: Vec<PageSummary>,
    pub retention_policies: Vec<EaaRetentionPolicy>,
}

/// Dossier assembled with its separate technical readiness summary.
#[derive(Debug, Clone)]
pub struct EaaDossierAssembly {
    pub dossier: EaaDossier,
    pub readiness: EaaReviewReadiness,
}

/// Errors while creating a self-contained EAA dossier archive.
#[derive(Debug, Error)]
pub enum EaaDossierArchiveError {
    #[error("EAA dossier is not ready: {0}")]
    NotReady(String),
    #[error("failed to read dossier evidence: {0}")]
    Evidence(#[from] ObscuraError),
    #[error("failed to render dossier HTML: {0}")]
    Report(#[from] rgaa_report::ReportError),
    #[error("failed to serialize dossier archive metadata: {0}")]
    Json(#[from] serde_json::Error),
    #[error("failed to write dossier archive: {0}")]
    Archive(#[from] zip::result::ZipError),
    #[error("failed to write dossier archive bytes: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid evidence artifact name in reference")]
    InvalidEvidenceName,
    #[error("EAA dossier archive exceeds the 32 MiB upload limit")]
    ArchiveTooLarge,
}

/// Write a gated, self-contained dossier ZIP containing its HTML, JSON, and verified evidence.
///
/// Evidence references are resolved from the local store and rechecked against their SHA-256
/// digest before any archive entry is written.
pub fn write_eaa_dossier_archive<W: Write + Seek>(
    profile: &EaaProfile,
    dossier: &EaaDossier,
    evidence_store: &EvidenceStore,
    writer: W,
) -> Result<W, EaaDossierArchiveError> {
    EaaReadinessGate::check(profile, dossier).map_err(|issues| {
        EaaDossierArchiveError::NotReady(
            issues
                .iter()
                .map(|issue| issue.0.as_str())
                .collect::<Vec<_>>()
                .join("; "),
        )
    })?;
    let html = render_eaa_dossier_html(profile, dossier)?;
    let dossier_json = serde_json::to_vec_pretty(dossier)?;
    let crosswalk_json = serde_json::to_vec_pretty(&profile.technical_crosswalk)?;
    let artifacts = verified_dossier_evidence(dossier, evidence_store)?;

    let mut archive = ZipWriter::new(writer);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, bytes) in [
        ("dossier.json", dossier_json.as_slice()),
        ("dossier.html", html.as_bytes()),
        ("crosswalk.json", crosswalk_json.as_slice()),
    ] {
        archive.start_file(name, options)?;
        archive.write_all(bytes)?;
    }
    for (artifact_id, reference) in artifacts {
        // Read one artifact at a time so peak memory does not grow with the archive.
        let bytes = evidence_store.read_hashed_reference(reference)?;
        archive.start_file(format!("evidence/{artifact_id}"), options)?;
        archive.write_all(&bytes)?;
    }
    let mut writer = archive.finish()?;
    if writer.seek(SeekFrom::End(0))? > MAX_EAA_DOSSIER_ARCHIVE_BYTES {
        return Err(EaaDossierArchiveError::ArchiveTooLarge);
    }
    Ok(writer)
}

fn verified_dossier_evidence<'a>(
    dossier: &'a EaaDossier,
    evidence_store: &EvidenceStore,
) -> Result<BTreeMap<String, &'a str>, EaaDossierArchiveError> {
    let mut artifacts = BTreeMap::new();
    for reference in dossier_evidence(dossier) {
        let artifact_id = reference
            .splitn(3, ':')
            .nth(2)
            .filter(|name| !name.is_empty() && !name.contains('/') && !name.contains('\\'))
            .ok_or(EaaDossierArchiveError::InvalidEvidenceName)?;
        drop(evidence_store.read_hashed_reference(reference)?);
        artifacts.entry(artifact_id.to_owned()).or_insert(reference);
    }
    Ok(artifacts)
}

fn dossier_evidence(dossier: &EaaDossier) -> Vec<&str> {
    let mut out = Vec::new();
    if let Some(ref review) = dossier.applicability_review {
        out.extend(review.evidence.iter().map(String::as_str));
    }
    for information in &dossier.public_information {
        out.extend(information.evidence.iter().map(String::as_str));
    }
    for information in &dossier.annex_v_information {
        for part in information.source.split("; ") {
            if let Some(reference) = part
                .strip_prefix("page=")
                .or_else(|| part.strip_prefix("probe="))
            {
                if reference.starts_with("sha256:") {
                    out.push(reference);
                }
            }
        }
    }
    for document in &dossier.document_observations {
        out.push(document.source_page_evidence.as_str());
        if let Some(ref ev) = document.document_evidence {
            out.push(ev.as_str());
        }
        if let Some(ref ev) = document.probe_evidence {
            out.push(ev.as_str());
        }
    }
    for record in &dossier.requirements {
        if let Some(ref applicability) = record.applicability {
            out.extend(applicability.evidence.iter().map(String::as_str));
        }
        if let Some(ref measurement) = record.measurement {
            out.extend(measurement.evidence.iter().map(String::as_str));
        }
        if let Some(ref exception) = record.exception {
            out.extend(exception.evidence.iter().map(String::as_str));
        }
        out.extend(record.outside_engine_evidence.iter().map(String::as_str));
    }
    out
}

/// Build a deterministic dossier draft from an EAA profile and recorded observations.
///
/// Missing observations remain absent in the dossier and incomplete in the readiness summary.
/// Applicability decisions are copied only when supplied by the caller.
pub fn assemble_eaa_dossier<I>(
    profile: &EaaProfile,
    context: EaaDossierContext,
    service_review: Option<EaaApplicabilityReview>,
    observations: I,
) -> Result<EaaDossierAssembly, EaaReviewReadinessError>
where
    I: IntoIterator<Item = (QualifiedId, EaaRequirementObservation)>,
{
    let observations: Vec<_> = observations.into_iter().collect();
    let readiness = aggregate_eaa_review_readiness(
        profile,
        service_review.clone(),
        observations.iter().cloned(),
    )?;
    let by_id: BTreeMap<_, _> = observations.into_iter().collect();
    let requirements: Vec<EaaRequirementRecord> = profile
        .requirement
        .iter()
        .map(|requirement| {
            let observation = by_id.get(&requirement.id);
            let mut mapping_references: Vec<_> = requirement
                .technical_mapping_references
                .iter()
                .chain(
                    observation
                        .into_iter()
                        .flat_map(|value| &value.mapping_references),
                )
                .filter(|reference| !reference.trim().is_empty())
                .cloned()
                .collect();
            mapping_references.sort();
            mapping_references.dedup();

            let applicability = observation
                .and_then(|value| value.applicability_review.as_ref())
                .map(applicability_decision);
            let measurement = observation
                .and_then(|value| value.outcome.map(|outcome| (value, outcome)))
                .map(|(value, outcome)| EaaMeasurement {
                    outcome,
                    finding: if value.technical_details.is_empty() {
                        format!(
                            "Observation technique : {}",
                            technical_outcome_label(outcome)
                        )
                    } else {
                        value.technical_details.join("; ")
                    },
                    method: requirement.method.clone(),
                    measured_at: context.assessed_at.clone(),
                    evidence: value.evidence.clone(),
                    limitations: requirement.limitations.clone(),
                });

            EaaRequirementRecord {
                requirement_id: requirement.id.to_string(),
                mapping_status: requirement.technical_mapping_status.clone(),
                mapping_references,
                applicability,
                outside_engine_evidence: if requirement.classification
                    == rgaa_core::EaaRequirementClassification::OutOfEngine
                {
                    observation.map_or_else(Vec::new, |value| value.evidence.clone())
                } else {
                    Vec::new()
                },
                measurement,
                exception: None,
            }
        })
        .collect();

    let dossier = EaaDossier {
        conclusion: conclusion_du_dossier(profile, &context.assessed_at, &requirements),
        service_id: context.service_id,
        profile_id: profile.profile.id.to_string(),
        profile_version: profile.profile.version.clone(),
        reference_version: context.reference_version,
        lever_reference: context.lever_reference,
        lever_version: context.lever_version,
        lever_reviewed_at: context.lever_reviewed_at,
        assessed_at: context.assessed_at,
        limitations: context.limitations,
        applicability_review: service_review.as_ref().map(applicability_decision),
        requirements,
        annex_v_information: context.annex_v_information,
        public_information: context.public_information,
        document_observations: context.document_observations,
        retention_policies: context.retention_policies,
    };

    Ok(EaaDossierAssembly { dossier, readiness })
}

fn applicability_decision(review: &EaaApplicabilityReview) -> EaaApplicabilityDecision {
    EaaApplicabilityDecision {
        status: review.status,
        rationale: review.rationale.clone(),
        method: review.method.clone(),
        reviewed_by: review.reviewed_by.clone(),
        reviewed_at: review.reviewed_at.clone(),
        evidence: review.evidence.clone(),
    }
}

fn technical_outcome_label(outcome: rgaa_core::EaaTechnicalOutcome) -> &'static str {
    match outcome {
        rgaa_core::EaaTechnicalOutcome::NoFindingObserved => {
            "aucun défaut observé sur les contrôles mappés"
        }
        rgaa_core::EaaTechnicalOutcome::FindingObserved => "défaut observé",
        rgaa_core::EaaTechnicalOutcome::RequiresReview => "revue technique requise",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::{EaaApplicabilityStatus, EaaRequirementClassification, EaaTechnicalOutcome};
    use rgaa_obscura::EvidenceArtifact;
    use rgaa_report::eaa::{
        EaaPublicInformationFormat, EaaRetentionCategory, EaaRetentionPolicy, EaaRetentionRule,
    };
    use std::io::Read;

    fn review(status: EaaApplicabilityStatus) -> EaaApplicabilityReview {
        EaaApplicabilityReview {
            status,
            rationale: "décision de fixture, sans portée juridique".into(),
            method: "fixture".into(),
            reviewed_by: "reviewer-fixture".into(),
            reviewed_at: "2026-12-10".into(),
            evidence: vec!["fixture:review".into()],
        }
    }

    fn context() -> EaaDossierContext {
        EaaDossierContext {
            service_id: "service-fixture".into(),
            reference_version: "fixture-v1".into(),
            lever_reference: "fixture:lever".into(),
            lever_version: "fixture-v1".into(),
            lever_reviewed_at: "2026-12-10".into(),
            assessed_at: "2026-12-10T12:00:00Z".into(),
            limitations: vec!["résultat technique uniquement".into()],
            annex_v_information: vec![],
            public_information: vec![],
            document_observations: vec![],
            sampled_pages: vec![],
            retention_policies: vec![],
        }
    }

    fn archive_test_dossier(
        profile: &EaaProfile,
        evidence: &str,
        public_evidence: &str,
    ) -> EaaDossier {
        let applicability = || EaaApplicabilityDecision {
            status: EaaApplicabilityStatus::ToEstablish,
            rationale: "fixture de test uniquement".into(),
            method: "test déterministe".into(),
            reviewed_by: "reviewer-fixture".into(),
            reviewed_at: "2026-12-10".into(),
            evidence: vec![evidence.into()],
        };
        EaaDossier {
            conclusion: profile.conclusion_proposee("FR", "2026-12-10", []),
            service_id: "service-fixture".into(),
            profile_id: profile.profile.id.to_string(),
            profile_version: profile.profile.version.clone(),
            reference_version: "fixture-v1".into(),
            lever_reference: "fixture:lever".into(),
            lever_version: "fixture-v1".into(),
            lever_reviewed_at: "2026-12-10".into(),
            assessed_at: "2026-12-10T12:00:00Z".into(),
            limitations: vec!["fixture, aucune conclusion juridique".into()],
            applicability_review: Some(applicability()),
            requirements: profile
                .requirement
                .iter()
                .map(|requirement| EaaRequirementRecord {
                    requirement_id: requirement.id.to_string(),
                    mapping_status: requirement.technical_mapping_status.clone(),
                    mapping_references: requirement.technical_mapping_references.clone(),
                    applicability: Some(applicability()),
                    outside_engine_evidence: Vec::new(),
                    measurement: None,
                    exception: None,
                })
                .collect(),
            annex_v_information: profile
                .profile
                .dossier_information
                .annex_v
                .required_content
                .iter()
                .map(|topic| AnnexVInformation {
                    topic: topic.clone(),
                    content: "fixture de test".into(),
                    source: "fixture de test".into(),
                    recorded_at: "2026-12-10".into(),
                })
                .collect(),
            public_information: vec![
                EaaPublicInformation {
                    format: EaaPublicInformationFormat::Written,
                    content: "Information publique écrite".into(),
                    accessibility: "format accessible déclaré".into(),
                    source: "operator-record".into(),
                    recorded_at: "2026-12-10".into(),
                    evidence: vec![public_evidence.into()],
                },
                EaaPublicInformation {
                    format: EaaPublicInformationFormat::Oral,
                    content: "Information publique orale".into(),
                    accessibility: "modalité accessible déclarée".into(),
                    source: "operator-record".into(),
                    recorded_at: "2026-12-10".into(),
                    evidence: vec![public_evidence.into()],
                },
            ],
            document_observations: vec![],
            retention_policies: [
                (
                    EaaRetentionCategory::PublicServiceInformation,
                    EaaRetentionRule::WhileServiceAvailable,
                ),
                (
                    EaaRetentionCategory::FundamentalAlterationAssessment,
                    EaaRetentionRule::FiveYearsAfterLastServiceProvision,
                ),
                (
                    EaaRetentionCategory::TechnicalEvidence,
                    EaaRetentionRule::ToBeDefinedByOperator,
                ),
            ]
            .into_iter()
            .map(|(category, rule)| EaaRetentionPolicy {
                category,
                rule,
                details: "fixture de test".into(),
                trigger: "fixture de test".into(),
                source: "fixture de test".into(),
                reviewed_by: "reviewer-fixture".into(),
                reviewed_at: "2026-12-10".into(),
            })
            .collect(),
        }
    }

    fn complete_archive_profile() -> EaaProfile {
        let mut profile = EaaProfile::embedded().expect("embedded EAA profile is valid");
        for id in ["synthetic-vii-reference", "synthetic-technical-reference"] {
            let mut source = profile.sources[0].clone();
            source.id = id.into();
            profile.sources.push(source);
        }
        profile.profile.dossier_output_allowed = true;
        profile
            .profile
            .conditional_mechanism
            .technical_mapping_status = "complete".into();
        profile
            .profile
            .conditional_mechanism
            .technical_mapping_references = vec!["synthetic-vii-reference".into()];
        for requirement in &mut profile.requirement {
            requirement.technical_mapping_status = "complete".into();
            requirement.technical_mapping_references = vec!["synthetic-technical-reference".into()];
            if requirement.classification == EaaRequirementClassification::Unclassified {
                requirement.classification = EaaRequirementClassification::ManualReview;
            }
            if requirement.id.to_string() == "eaa:annex-i-iii-a" {
                requirement.classification = EaaRequirementClassification::OutOfEngine;
            }
        }
        let crosswalk = profile
            .technical_crosswalk
            .as_mut()
            .expect("profile has crosswalk");
        crosswalk.crosswalk.status = "complete".into();
        for mapping in &mut crosswalk.requirement {
            mapping.mapping_status = "complete".into();
            if mapping.id.to_string() == "eaa:annex-i-iii-a" {
                mapping.rgaa_mapping_status = "not_applicable".into();
                mapping.rgaa_links.clear();
            } else {
                mapping.rgaa_mapping_status = "proven".into();
                mapping.rgaa_links = vec!["synthetic-rgaa-link".into()];
            }
        }
        profile
    }

    fn ready_archive_test_dossier(
        profile: &EaaProfile,
        review_evidence: &str,
        public_evidence: &str,
        page: &str,
        probe: &str,
        inventory: &str,
    ) -> EaaDossier {
        let mut dossier = archive_test_dossier(profile, review_evidence, public_evidence);
        dossier
            .applicability_review
            .as_mut()
            .expect("fixture applicability review")
            .status = EaaApplicabilityStatus::Applicable;
        dossier.annex_v_information[0].source = format!("source-url; page={page}; probe={probe}");
        for (requirement, record) in profile.requirement.iter().zip(&mut dossier.requirements) {
            record
                .applicability
                .as_mut()
                .expect("fixture requirement review")
                .status = EaaApplicabilityStatus::Applicable;
            record.mapping_status = "complete".into();
            record.mapping_references = requirement.technical_mapping_references.clone();
            if requirement.classification == EaaRequirementClassification::OutOfEngine {
                record.outside_engine_evidence = vec![inventory.into()];
            } else {
                record.measurement = Some(EaaMeasurement {
                    outcome: EaaTechnicalOutcome::NoFindingObserved,
                    finding: "fixture finding".into(),
                    method: "fixture method".into(),
                    measured_at: "2026-12-10".into(),
                    evidence: vec![review_evidence.into()],
                    limitations: vec![],
                });
            }
        }
        dossier.conclusion =
            conclusion_du_dossier(profile, &dossier.assessed_at, &dossier.requirements);
        dossier
    }

    fn write_fixture_evidence(store: &EvidenceStore, bytes: &[u8]) -> String {
        let reference = store
            .write(EvidenceArtifact::new("fixture", bytes.to_vec()))
            .expect("fixture evidence is written");
        let artifact_id = std::path::Path::new(&reference.path)
            .file_name()
            .expect("fixture artifact has a file name")
            .to_string_lossy();
        format!("{}:{artifact_id}", reference.sha256)
    }

    #[test]
    fn dossier_archive_rejects_the_embedded_draft_profile() {
        let profile = EaaProfile::embedded().expect("profil embarqué valide");
        let root = std::env::temp_dir().join(format!("eaa-archive-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = EvidenceStore::new(root.join("evidence"));
        let dossier = archive_test_dossier(&profile, "review:evidence", "public-info:evidence");

        assert!(write_eaa_dossier_archive(
            &profile,
            &dossier,
            &store,
            std::io::Cursor::new(Vec::new())
        )
        .is_err());
    }

    #[test]
    fn dossier_archive_refuses_an_incomplete_dossier() {
        let profile = EaaProfile::embedded().expect("profil embarqué valide");
        let root =
            std::env::temp_dir().join(format!("eaa-archive-gate-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = EvidenceStore::new(root.join("evidence"));
        let mut dossier = archive_test_dossier(
            &profile,
            "sha256:unresolved:artifact.bin",
            "sha256:unresolved:public.bin",
        );
        dossier.applicability_review = None;

        let result =
            write_eaa_dossier_archive(&profile, &dossier, &store, std::io::Cursor::new(Vec::new()));
        assert!(matches!(result, Err(EaaDossierArchiveError::NotReady(_))));
        assert!(
            !root.exists(),
            "blocked export does not read or write evidence"
        );
    }

    #[test]
    fn dossier_archive_refuses_missing_evidence() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let root = std::env::temp_dir().join(format!(
            "eaa-archive-missing-evidence-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let store = EvidenceStore::new(root.join("evidence"));
        let missing_reference = format!("sha256:{}:{}.bin", "0".repeat(64), "0".repeat(64));
        let dossier = archive_test_dossier(&profile, &missing_reference, &missing_reference);

        let result = verified_dossier_evidence(&dossier, &store);
        assert!(matches!(result, Err(EaaDossierArchiveError::Evidence(_))));
        assert!(
            !root.exists(),
            "unresolved evidence does not create an archive"
        );
    }

    #[test]
    fn archive_includes_service_information_evidence_references() {
        let profile = complete_archive_profile();
        let root = std::env::temp_dir().join(format!(
            "eaa-archive-service-information-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let store = EvidenceStore::new(root.join("evidence"));
        let review = write_fixture_evidence(&store, b"review evidence");
        let public = write_fixture_evidence(&store, b"public evidence");
        let page = write_fixture_evidence(&store, b"service information page");
        let probe = write_fixture_evidence(&store, b"service information probe");
        let inventory = write_fixture_evidence(&store, b"outside-engine inventory");
        let dossier =
            ready_archive_test_dossier(&profile, &review, &public, &page, &probe, &inventory);
        assert!(dossier
            .requirements
            .iter()
            .filter(|record| !record.outside_engine_evidence.is_empty())
            .all(|record| record.measurement.is_none()));

        let archive =
            write_eaa_dossier_archive(&profile, &dossier, &store, std::io::Cursor::new(Vec::new()))
                .expect("ready dossier is archived");
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive.into_inner()))
            .expect("archive is readable");
        let inventory_id = inventory
            .splitn(3, ':')
            .nth(2)
            .expect("inventory reference has an artifact id");
        let mut packaged = Vec::new();
        zip.by_name(&format!("evidence/{inventory_id}"))
            .expect("outside-engine evidence is packaged")
            .read_to_end(&mut packaged)
            .expect("packaged evidence is readable");
        assert_eq!(packaged, b"outside-engine inventory");
        assert!(zip.by_name("dossier.json").is_ok());
        assert!(zip.by_name("dossier.html").is_ok());
        assert!(zip.by_name("crosswalk.json").is_ok());
        std::fs::remove_dir_all(root).expect("temporary evidence is removed");
    }

    #[test]
    fn archive_rejects_a_missing_outside_engine_artifact() {
        let profile = complete_archive_profile();
        let root = std::env::temp_dir().join(format!(
            "eaa-archive-missing-outside-engine-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let store = EvidenceStore::new(root.join("evidence"));
        let review = write_fixture_evidence(&store, b"review evidence");
        let public = write_fixture_evidence(&store, b"public evidence");
        let page = write_fixture_evidence(&store, b"service information page");
        let probe = write_fixture_evidence(&store, b"service information probe");
        let missing = format!("sha256:{}:missing.bin", "f".repeat(64));
        let dossier =
            ready_archive_test_dossier(&profile, &review, &public, &page, &probe, &missing);

        let result =
            write_eaa_dossier_archive(&profile, &dossier, &store, std::io::Cursor::new(Vec::new()));
        assert!(matches!(result, Err(EaaDossierArchiveError::Evidence(_))));
        std::fs::remove_dir_all(root).expect("temporary evidence is removed");
    }

    #[test]
    fn dossier_copie_les_observations_et_laisse_les_absences_a_revoir() {
        let profile = EaaProfile::embedded().expect("profil embarqué valide");
        let requirement = &profile.requirement[0];
        let id = requirement.id.clone();
        let assembly = assemble_eaa_dossier(
            &profile,
            context(),
            Some(review(EaaApplicabilityStatus::Applicable)),
            [(
                id.clone(),
                EaaRequirementObservation {
                    applicability_review: Some(review(EaaApplicabilityStatus::Applicable)),
                    outcome: Some(EaaTechnicalOutcome::FindingObserved),
                    mapping_references: vec!["control:fixture".into()],
                    evidence: vec!["sha256:fixture:artifact".into()],
                    technical_details: vec!["détail observé en fixture".into()],
                },
            )],
        )
        .expect("observations align with profile");

        let record = assembly
            .dossier
            .requirements
            .iter()
            .find(|record| record.requirement_id == id.to_string())
            .expect("requirement copied to dossier");
        assert_eq!(
            record
                .measurement
                .as_ref()
                .map(|measurement| measurement.outcome),
            Some(EaaTechnicalOutcome::FindingObserved)
        );
        assert!(record
            .mapping_references
            .iter()
            .any(|reference| reference == "control:fixture"));
        assert!(!assembly.readiness.ready_for_human_review);
        assert!(assembly
            .dossier
            .requirements
            .iter()
            .any(|item| item.measurement.is_none()));
    }

    #[test]
    fn dossier_conserve_les_preuves_hors_moteur_sans_inventer_de_resultat() {
        let profile = EaaProfile::embedded().expect("profil embarqué valide");
        let requirement = profile
            .requirement
            .iter()
            .find(|item| {
                item.classification == rgaa_core::EaaRequirementClassification::OutOfEngine
            })
            .expect("exigence hors moteur");
        let evidence = rgaa_report::eaa::hashed_evidence_reference("inventaire", b"produit");

        let assembly = assemble_eaa_dossier(
            &profile,
            context(),
            Some(review(EaaApplicabilityStatus::Applicable)),
            [(
                requirement.id.clone(),
                EaaRequirementObservation {
                    applicability_review: Some(review(EaaApplicabilityStatus::Applicable)),
                    outcome: None,
                    mapping_references: vec!["control:inventory".into()],
                    evidence: vec![evidence.clone()],
                    technical_details: Vec::new(),
                },
            )],
        )
        .expect("observation valide");
        let record = assembly
            .dossier
            .requirements
            .iter()
            .find(|item| item.requirement_id == requirement.id.to_string())
            .expect("exigence dans le dossier");
        assert_eq!(record.outside_engine_evidence, vec![evidence]);
        assert!(record.measurement.is_none());
    }

    #[test]
    fn rejette_les_observations_dupliquees_ou_hors_profil() {
        let profile = EaaProfile::embedded().expect("profil embarqué valide");
        let id = profile.requirement[0].id.clone();
        let observation = EaaRequirementObservation::default();
        let duplicate = assemble_eaa_dossier(
            &profile,
            context(),
            None,
            [(id.clone(), observation.clone()), (id, observation.clone())],
        );
        assert!(matches!(
            duplicate,
            Err(EaaReviewReadinessError::DuplicateRequirement(_))
        ));

        let unknown: QualifiedId = "eaa:unknown-fixture".parse().expect("ID qualifié");
        let result = assemble_eaa_dossier(&profile, context(), None, [(unknown, observation)]);
        assert!(matches!(
            result,
            Err(EaaReviewReadinessError::UnknownRequirement(_))
        ));
    }
}
