//! Assembly of an EAA technical dossier from the deterministic review summary.
//!
//! This adapter preserves caller-entered reviews and measurements. It does not
//! create them, infer applicability, or make a conformity or legal assessment.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Seek, SeekFrom, Write};
use std::str::FromStr;

use rgaa_core::{EaaProfile, NativeMobileObservation, QualifiedId};
use rgaa_obscura::{EvidenceStore, ObscuraError};
use rgaa_report::eaa::{
    conclusion_du_dossier, render_eaa_dossier_html, AnnexVInformation, EaaApplicabilityDecision,
    EaaArtifactInventory, EaaDocumentObservation, EaaDossier, EaaMeasurement, EaaPublicInformation,
    EaaReadinessGate, EaaRequirementRecord, EaaRetentionPolicy,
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
    pub artifact_inventory: EaaArtifactInventory,
    pub native_mobile_observations: Vec<NativeMobileObservation>,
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
    for observation in &dossier.native_mobile_observations {
        observation.validate().map_err(|error| {
            EaaDossierArchiveError::NotReady(format!("native mobile observation invalid: {error}"))
        })?;
    }
    let artifacts = verified_dossier_evidence(dossier, evidence_store)?;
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
        let bytes = evidence_store.read_hashed_reference(&reference)?;
        archive.start_file(format!("evidence/{artifact_id}"), options)?;
        archive.write_all(&bytes)?;
    }
    let mut writer = archive.finish()?;
    if writer.seek(SeekFrom::End(0))? > MAX_EAA_DOSSIER_ARCHIVE_BYTES {
        return Err(EaaDossierArchiveError::ArchiveTooLarge);
    }
    Ok(writer)
}

fn verified_dossier_evidence(
    dossier: &EaaDossier,
    evidence_store: &EvidenceStore,
) -> Result<BTreeMap<String, String>, EaaDossierArchiveError> {
    let mut artifacts = BTreeMap::new();
    for reference in dossier_evidence(dossier) {
        let artifact_id = reference
            .splitn(3, ':')
            .nth(2)
            .filter(|name| !name.is_empty() && !name.contains('/') && !name.contains('\\'))
            .ok_or(EaaDossierArchiveError::InvalidEvidenceName)?;
        drop(evidence_store.read_hashed_reference(&reference)?);
        artifacts.entry(artifact_id.to_owned()).or_insert(reference);
    }
    Ok(artifacts)
}

fn dossier_evidence(dossier: &EaaDossier) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(ref review) = dossier.applicability_review {
        out.extend(review.evidence.iter().cloned());
    }
    for information in &dossier.public_information {
        out.extend(information.evidence.iter().cloned());
    }
    for information in &dossier.annex_v_information {
        for part in information.source.split("; ") {
            if let Some(reference) = part
                .strip_prefix("page=")
                .or_else(|| part.strip_prefix("probe="))
            {
                if reference.starts_with("sha256:") {
                    out.push(reference.to_owned());
                }
            }
        }
    }
    for document in &dossier.document_observations {
        out.push(document.source_page_evidence.clone());
        if let Some(ref ev) = document.document_evidence {
            out.push(ev.clone());
        }
        if let Some(ref ev) = document.probe_evidence {
            out.push(ev.clone());
        }
    }
    for record in &dossier.requirements {
        if let Some(ref applicability) = record.applicability {
            out.extend(applicability.evidence.iter().cloned());
        }
        if let Some(ref measurement) = record.measurement {
            out.extend(measurement.evidence.iter().cloned());
        }
        if let Some(ref exception) = record.exception {
            out.extend(exception.evidence.iter().cloned());
        }
    }
    for artifact in &dossier.artifact_inventory.artifacts {
        out.extend(artifact.evidence.iter().cloned());
    }
    for observation in &dossier.native_mobile_observations {
        out.extend(
            observation
                .evidence_refs()
                .map(|reference| reference.hashed_reference()),
        );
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
    let mut supplied_observations = BTreeMap::new();
    for (id, observation) in observations {
        if supplied_observations
            .insert(id.clone(), observation)
            .is_some()
        {
            return Err(EaaReviewReadinessError::DuplicateRequirement(id));
        }
    }
    let mut observations = supplied_observations;
    for native in &context.native_mobile_observations {
        native.validate().map_err(|error| {
            EaaReviewReadinessError::InvalidNativeObservation(error.to_string())
        })?;
        let evidence = native
            .evidence_refs()
            .map(|reference| reference.hashed_reference())
            .collect::<Vec<_>>();
        let mut requirement_ids = BTreeSet::new();
        for requirement_id in &native.requirement_ids {
            let id = QualifiedId::from_str(requirement_id).map_err(|_| {
                EaaReviewReadinessError::InvalidNativeRequirement(requirement_id.clone())
            })?;
            requirement_ids.insert(id);
        }
        for id in requirement_ids {
            let entry = observations.entry(id).or_default();
            entry.outcome = Some(rgaa_core::EaaTechnicalOutcome::RequiresReview);
            entry
                .mapping_references
                .extend(native.mapping_references.iter().cloned());
            entry.evidence.extend(evidence.iter().cloned());
            entry.technical_details.push(format!(
                "Native {:?} observation for {} {} remains human review only ({:?}).",
                native.platform, native.app_id, native.app_version, native.support
            ));
            entry
                .technical_details
                .extend(native.limitations.iter().cloned());
        }
    }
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
        artifact_inventory: context.artifact_inventory,
        native_mobile_observations: context.native_mobile_observations,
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
    use rgaa_core::{EaaApplicabilityStatus, EaaTechnicalOutcome};
    use rgaa_report::eaa::{
        EaaPublicInformationFormat, EaaRetentionCategory, EaaRetentionPolicy, EaaRetentionRule,
    };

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
            artifact_inventory: EaaArtifactInventory::default(),
            native_mobile_observations: vec![],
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
            artifact_inventory: EaaArtifactInventory::default(),
            native_mobile_observations: vec![],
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
    fn dossier_archive_verifies_evidence_before_readiness_gate() {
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
        assert!(matches!(result, Err(EaaDossierArchiveError::Evidence(_))));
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
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let mut dossier = archive_test_dossier(&profile, "review:evidence", "public:evidence");
        let page = format!("sha256:{}:page.bin", "a".repeat(64));
        let probe = format!("sha256:{}:probe.bin", "b".repeat(64));
        dossier.annex_v_information[0].source = format!("source-url; page={page}; probe={probe}");
        let artifact_evidence = format!("sha256:{}:artifact.bin", "c".repeat(64));
        dossier
            .artifact_inventory
            .artifacts
            .push(rgaa_report::EaaArtifact {
                id: "artifact-1".into(),
                kind: rgaa_report::EaaArtifactKind::Software,
                status: rgaa_report::EaaArtifactStatus::Observed,
                applicability: rgaa_core::EaaApplicabilityStatus::ToEstablish,
                source: "operator-inventory".into(),
                context: "checkout".into(),
                owner: None,
                version: None,
                observed_at: None,
                requirement_ids: vec![],
                control_ids: vec![],
                evidence: vec![artifact_evidence.clone()],
                limitations: vec![],
            });

        let references: Vec<_> = dossier_evidence(&dossier).into_iter().collect();
        assert!(references.contains(&page));
        assert!(references.contains(&probe));
        assert!(references.contains(&artifact_evidence));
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
    fn native_observation_reaches_dossier_and_human_review_gate() {
        let profile = EaaProfile::embedded().expect("profil embarqué valide");
        let requirement_id = profile.requirement[0].id.to_string();
        for support in [
            rgaa_core::NativeMobileSupport::Unsupported,
            rgaa_core::NativeMobileSupport::Collected,
        ] {
            let mut native = rgaa_core::NativeMobileAdapter::collect(
                &rgaa_core::NativeMobileCollectionRequest {
                    platform: rgaa_core::NativeMobilePlatform::Android,
                    app_id: "com.example.shop".into(),
                    app_version: "fixture".into(),
                    os_version: "14".into(),
                    locale: "fr-FR".into(),
                    assistive_configuration: vec!["talkback:enabled".into()],
                    journey_id: "native-review".into(),
                    journey_state: rgaa_core::NativeJourneyState::Errors,
                    authenticated: false,
                    mandate_id: None,
                    synthetic_data: false,
                },
            )
            .expect("adapter returns explicit review status");
            native.support = support;
            if support == rgaa_core::NativeMobileSupport::Collected {
                native.capability.collector = Some("fixture-real-device".into());
                native.capability.real_device_collection = true;
            }
            native.requirement_ids = vec![requirement_id.clone()];
            native.mapping_references = vec!["native:fixture".into()];

            let assembly = assemble_eaa_dossier(
                &profile,
                EaaDossierContext {
                    native_mobile_observations: vec![native],
                    ..context()
                },
                Some(review(EaaApplicabilityStatus::ToEstablish)),
                std::iter::empty(),
            )
            .expect("native observation maps to the profile");

            assert_eq!(assembly.dossier.native_mobile_observations.len(), 1);
            let record = assembly
                .dossier
                .requirements
                .iter()
                .find(|record| record.requirement_id == requirement_id)
                .expect("native requirement reaches dossier");
            assert_eq!(
                record
                    .measurement
                    .as_ref()
                    .map(|measurement| measurement.outcome),
                Some(EaaTechnicalOutcome::RequiresReview)
            );
            assert!(record
                .mapping_references
                .iter()
                .any(|reference| reference == "native:fixture"));
            assert!(!assembly.readiness.ready_for_human_review);
        }
    }

    #[test]
    fn mobile_agent_fixture_evidence_reaches_dossier_and_archive_inputs() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let requirement_id = profile.requirement[0].id.to_string();
        let root =
            std::env::temp_dir().join(format!("eaa-mobile-agent-fixture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = EvidenceStore::new(root.join("evidence"));
        let request = rgaa_core::NativeMobileCollectionRequest {
            platform: rgaa_core::NativeMobilePlatform::Android,
            app_id: "com.example.public-fixture".into(),
            app_version: "fixture-1".into(),
            os_version: "android-fixture".into(),
            locale: "fr-FR".into(),
            assistive_configuration: vec!["talkback:enabled".into()],
            journey_id: "public-fixture".into(),
            journey_state: rgaa_core::NativeJourneyState::Startup,
            authenticated: false,
            mandate_id: None,
            synthetic_data: true,
        };
        let open =
            br#"{"success":true,"data":{"target":"fixture-android","settled":true},"error":null}"#;
        let snapshot = br#"{"success":true,"data":{"target":"fixture-android","origin":"com.example.public-fixture","snapshot":"- heading \"Accueil public\" [ref=e1]","refs":{"e1":{"role":"heading","name":"Accueil public"}},"verdict":{"backend":"fake","degraded":true}},"error":null,"warning":"degraded snapshot: sparse tree"}"#;
        let screenshot_response = br#"{"success":true,"data":{"target":"fixture-android","path":"/tmp/fixture.jpg"},"error":null}"#;
        let observation = crate::mobile_agent::normalize_fixture(
            &request,
            std::slice::from_ref(&requirement_id),
            crate::mobile_agent::MobileAgentEvidenceInput {
                target: "fixture-android",
                open,
                snapshot,
                screenshot_response,
                capture: b"fixture-jpeg-capture",
                cli_version: "mobile-agent fixture",
                fixture: true,
            },
            &store,
        )
        .expect("documented CLI fixture envelope normalizes");
        rgaa_obscura::verify_native_mobile_observation(&observation, &store)
            .expect("all fixture evidence is local and hash verified");
        assert_eq!(
            observation.support,
            rgaa_core::NativeMobileSupport::RequiresReview
        );
        assert!(observation
            .limitations
            .iter()
            .any(|limitation| limitation.contains("not live device collection")));
        assert!(observation.limitations.iter().any(|limitation| limitation
            == "mobile-agent snapshot warning: degraded snapshot: sparse tree"));
        assert!(observation.limitations.iter().any(
            |limitation| limitation == "mobile-agent snapshot reported a degraded observation"
        ));
        let provenance = observation.events[0]
            .evidence
            .last()
            .expect("mobile-agent provenance is attached to the event");
        let provenance: serde_json::Value = serde_json::from_slice(
            &store
                .read_hashed_reference(&provenance.hashed_reference())
                .expect("provenance evidence is hash verified"),
        )
        .expect("provenance is JSON");
        assert_eq!(provenance["evidence_source"], "fixture");

        let assembly = assemble_eaa_dossier(
            &profile,
            EaaDossierContext {
                native_mobile_observations: vec![observation],
                ..context()
            },
            None,
            std::iter::empty(),
        )
        .expect("fixture observation maps to the EAA dossier");
        let record = assembly
            .dossier
            .requirements
            .iter()
            .find(|record| record.requirement_id == requirement_id)
            .expect("mapped requirement is present");
        assert_eq!(
            record
                .measurement
                .as_ref()
                .map(|measurement| measurement.outcome),
            Some(EaaTechnicalOutcome::RequiresReview)
        );
        assert!(!assembly.readiness.ready_for_human_review);
        assert_eq!(
            verified_dossier_evidence(&assembly.dossier, &store)
                .expect("archive evidence references verify")
                .len(),
            5
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn duplicate_native_requirement_ids_are_merged_before_readiness() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let requirement_id = profile.requirement[0].id.to_string();
        let mut native =
            rgaa_core::NativeMobileAdapter::collect(&rgaa_core::NativeMobileCollectionRequest {
                platform: rgaa_core::NativeMobilePlatform::Android,
                app_id: "com.example.shop".into(),
                app_version: "fixture".into(),
                os_version: "14".into(),
                locale: "fr-FR".into(),
                assistive_configuration: vec!["talkback:enabled".into()],
                journey_id: "native-review".into(),
                journey_state: rgaa_core::NativeJourneyState::Errors,
                authenticated: false,
                mandate_id: None,
                synthetic_data: false,
            })
            .expect("adapter returns explicit review status");
        native.requirement_ids = vec![requirement_id.clone(), requirement_id.clone()];
        native.mapping_references = vec!["native:fixture".into()];

        let assembly = assemble_eaa_dossier(
            &profile,
            EaaDossierContext {
                native_mobile_observations: vec![native],
                ..context()
            },
            Some(review(EaaApplicabilityStatus::ToEstablish)),
            std::iter::empty(),
        )
        .expect("duplicate native requirement IDs are deduplicated");
        let record = assembly
            .dossier
            .requirements
            .iter()
            .find(|record| record.requirement_id == requirement_id)
            .expect("native requirement reaches dossier");
        assert_eq!(
            record
                .measurement
                .as_ref()
                .expect("native measurement is retained")
                .finding
                .matches("Native Android observation")
                .count(),
            1
        );
        assert!(!assembly.readiness.ready_for_human_review);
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
