//! Executes guarded EAA journeys and converts their local evidence into dossier observations.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::str::FromStr;

use rgaa_core::{EaaTechnicalOutcome, QualifiedId};
use rgaa_obscura::{
    eaa_journeys::{EaaJourneyError, EaaJourneyPlan, WrittenMandate},
    guided::TerminationReason,
    EvidenceArtifact, EvidenceRef, EvidenceStore, GuidedExecutor, GuidedRunResult, ObscuraBridge,
};
use rgaa_report::eaa::{EaaArtifact, EaaArtifactKind, EaaArtifactStatus};
use thiserror::Error;

use crate::{
    eaa_dossier::{assemble_eaa_dossier, EaaDossierAssembly, EaaDossierContext},
    eaa_review_readiness::{
        EaaApplicabilityReview, EaaRequirementObservation, EaaReviewReadinessError,
    },
};

/// Failure to turn an EAA journey execution into profile observations.
#[derive(Debug, Error)]
pub enum EaaJourneyObservationError {
    #[error(transparent)]
    Journey(#[from] EaaJourneyError),
    #[error("the guided journey has no EAA requirement mapping")]
    NoRequirementMapping,
    #[error("invalid qualified requirement ID in guided journey: {0}")]
    InvalidRequirementId(String),
    #[error("duplicate qualified requirement ID in guided journey: {0}")]
    DuplicateRequirementId(String),
    #[error("guided journey returned an invalid evidence reference")]
    InvalidEvidenceReference,
    #[error("embedded EAA profile is invalid")]
    InvalidProfile,
}

/// Failure to assemble a dossier from one or more executed journeys.
#[derive(Debug, Error)]
pub enum EaaServiceDossierError {
    #[error("at least one EAA journey is required")]
    NoJourney,
    #[error(transparent)]
    Journey(#[from] EaaJourneyObservationError),
    #[error(transparent)]
    Dossier(#[from] EaaReviewReadinessError),
    #[error(transparent)]
    PdfCapture(#[from] crate::eaa_pdf::EaaPdfCaptureError),
    #[error(transparent)]
    ServiceInfo(#[from] crate::eaa_service_info::EaaServiceInfoError),
    #[error("an evidence store is required to capture PDFs from sampled pages")]
    EvidenceStoreRequired,
    #[error("conflicting applicability reviews for requirement {0}")]
    ConflictingApplicabilityReview(QualifiedId),
}

#[derive(Default)]
struct JourneyDocumentBudget {
    count: usize,
    bytes: usize,
    limit_recorded: bool,
}

/// Run the journey through its mandate gate and return one technical observation per mapped ID.
///
/// A successful run records navigation and evidence only; it is still `RequiresReview` until an
/// EAA control actually analyzes those artifacts. Runner issues and incomplete stages also remain
/// attached for human review. No run outcome is a conformity judgment.
pub async fn execute_eaa_journey<E: GuidedExecutor>(
    plan: &EaaJourneyPlan,
    mandate: Option<&WrittenMandate>,
    executor: &mut E,
    evidence_store: Option<&EvidenceStore>,
) -> Result<Vec<(QualifiedId, EaaRequirementObservation)>, EaaJourneyObservationError> {
    let profile = rgaa_core::EaaProfile::embedded()
        .map_err(|_| EaaJourneyObservationError::InvalidProfile)?;
    execute_eaa_journey_for_profile(&profile, plan, mandate, executor, evidence_store).await
}

async fn execute_eaa_journey_for_profile<E: GuidedExecutor>(
    profile: &rgaa_core::EaaProfile,
    plan: &EaaJourneyPlan,
    mandate: Option<&WrittenMandate>,
    executor: &mut E,
    evidence_store: Option<&EvidenceStore>,
) -> Result<Vec<(QualifiedId, EaaRequirementObservation)>, EaaJourneyObservationError> {
    let run = if plan.requires_written_mandate() {
        plan.run_under_mandate(mandate, executor, evidence_store)
            .await?
    } else {
        plan.run(executor, evidence_store).await?
    };
    observations_from_run(profile, plan, &run, evidence_store)
}

/// Execute and combine several observation-only journeys into one service dossier draft.
///
/// Observations for a requirement shared by multiple journeys retain all references. Any
/// incomplete journey keeps that requirement at `RequiresReview`; an observed finding remains
/// visible. The dossier's export gate is not bypassed by this function.
pub async fn execute_eaa_service_dossier<E: GuidedExecutor>(
    profile: &rgaa_core::EaaProfile,
    mut context: EaaDossierContext,
    service_review: Option<EaaApplicabilityReview>,
    journeys: &[(&EaaJourneyPlan, Option<&WrittenMandate>)],
    executor: &mut E,
    evidence_store: Option<&EvidenceStore>,
) -> Result<EaaDossierAssembly, EaaServiceDossierError> {
    if journeys.is_empty() {
        return Err(EaaServiceDossierError::NoJourney);
    }
    capture_sampled_page_documents(&mut context, evidence_store).await?;

    let mut document_budget = journey_document_budget(&context);
    let mut observations: BTreeMap<QualifiedId, EaaRequirementObservation> = BTreeMap::new();
    for (plan, mandate) in journeys {
        let incoming =
            execute_eaa_journey_for_profile(profile, plan, *mandate, executor, evidence_store)
                .await?;
        append_journey_documents(&mut context, plan, evidence_store, &mut document_budget).await?;
        merge_journey_observations(&mut observations, incoming)?;
    }
    if let Some(evidence_store) = evidence_store {
        crate::eaa_pdf::inspect_journey_documents(&mut context.artifact_inventory, evidence_store)
            .await?;
    }

    Ok(assemble_eaa_dossier(
        profile,
        context,
        service_review,
        observations,
    )?)
}

/// Execute and assemble journeys with the local Obscura browser bridge.
///
/// Authenticated steps are rejected before the browser bridge is contacted unless a mandate is
/// supplied. The resulting dossier still passes through the normal EAA readiness gate at export.
pub async fn execute_eaa_service_dossier_with_bridge(
    profile: &rgaa_core::EaaProfile,
    mut context: EaaDossierContext,
    service_review: Option<EaaApplicabilityReview>,
    journeys: &[(&EaaJourneyPlan, Option<&WrittenMandate>)],
    bridge: &ObscuraBridge,
    evidence_store: &EvidenceStore,
) -> Result<EaaDossierAssembly, EaaServiceDossierError> {
    if journeys.is_empty() {
        return Err(EaaServiceDossierError::NoJourney);
    }
    capture_sampled_page_documents(&mut context, Some(evidence_store)).await?;

    let mut document_budget = journey_document_budget(&context);
    let mut observations: BTreeMap<QualifiedId, EaaRequirementObservation> = BTreeMap::new();
    for (plan, mandate) in journeys {
        let run = plan
            .run_with_bridge(bridge, *mandate, evidence_store)
            .await
            .map_err(EaaJourneyObservationError::from)?;
        append_journey_documents(
            &mut context,
            plan,
            Some(evidence_store),
            &mut document_budget,
        )
        .await?;
        merge_journey_observations(
            &mut observations,
            observations_from_run(profile, plan, &run, Some(evidence_store))?,
        )?;
    }
    crate::eaa_pdf::inspect_journey_documents(&mut context.artifact_inventory, evidence_store)
        .await?;

    Ok(assemble_eaa_dossier(
        profile,
        context,
        service_review,
        observations,
    )?)
}

async fn append_journey_documents(
    context: &mut EaaDossierContext,
    plan: &EaaJourneyPlan,
    evidence_store: Option<&EvidenceStore>,
    budget: &mut JourneyDocumentBudget,
) -> Result<(), EaaServiceDossierError> {
    if plan.journey_documents().is_empty() {
        return Ok(());
    }
    let evidence_store = evidence_store.ok_or(EaaServiceDossierError::EvidenceStoreRequired)?;
    for document in plan.journey_documents() {
        let document_bytes = document.evidence.iter().fold(0usize, |total, artifact| {
            total.saturating_add(artifact.bytes.len())
        });
        if budget.count >= crate::eaa_pdf::MAX_JOURNEY_DOCUMENTS
            || document_bytes
                > crate::eaa_pdf::MAX_TOTAL_JOURNEY_DOCUMENT_BYTES.saturating_sub(budget.bytes)
        {
            if !budget.limit_recorded {
                context.artifact_inventory.artifacts.push(EaaArtifact {
                    id: "journey-document-ingestion-limit".into(),
                    kind: EaaArtifactKind::Unknown,
                    status: EaaArtifactStatus::RequiresReview,
                    applicability: rgaa_core::EaaApplicabilityStatus::ToEstablish,
                    source: "local journey document ingestion".into(),
                    context: "one or more journey documents were not persisted because the document count or aggregate byte limit was reached".into(),
                    owner: None,
                    version: None,
                    observed_at: None,
                    requirement_ids: Vec::new(),
                    control_ids: Vec::new(),
                    evidence: Vec::new(),
                    limitations: vec!["journey document ingestion limit reached; omitted documents require human review".into()],
                });
                budget.limit_recorded = true;
            }
            break;
        }
        let mut evidence = Vec::with_capacity(document.evidence.len());
        for artifact in &document.evidence {
            evidence.push(write_journey_evidence(evidence_store, artifact.clone()).await?);
        }
        context.artifact_inventory.artifacts.push(EaaArtifact {
            id: document.id.clone(),
            kind: EaaArtifactKind::DigitalDocument,
            status: if evidence.is_empty() {
                EaaArtifactStatus::RequiresReview
            } else {
                EaaArtifactStatus::Declared
            },
            applicability: rgaa_core::EaaApplicabilityStatus::ToEstablish,
            source: document.source.clone(),
            context: document.context.clone(),
            owner: None,
            version: None,
            observed_at: None,
            requirement_ids: Vec::new(),
            control_ids: Vec::new(),
            evidence,
            limitations: if document.evidence.is_empty() {
                vec!["document evidence is missing; human review required".into()]
            } else {
                Vec::new()
            },
        });
        budget.count += 1;
        budget.bytes += document_bytes;
    }
    Ok(())
}

fn journey_document_budget(context: &EaaDossierContext) -> JourneyDocumentBudget {
    JourneyDocumentBudget {
        count: context
            .artifact_inventory
            .artifacts
            .iter()
            .filter(|artifact| artifact.kind == EaaArtifactKind::DigitalDocument)
            .count(),
        ..JourneyDocumentBudget::default()
    }
}

async fn write_journey_evidence(
    store: &EvidenceStore,
    artifact: EvidenceArtifact,
) -> Result<String, crate::eaa_pdf::EaaPdfCaptureError> {
    let store = store.clone();
    let reference = tokio::task::spawn_blocking(move || store.write(artifact)).await??;
    let artifact_id = Path::new(&reference.path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("artifact");
    Ok(format!("{}:{artifact_id}", reference.sha256))
}

async fn capture_sampled_page_documents(
    context: &mut EaaDossierContext,
    evidence_store: Option<&EvidenceStore>,
) -> Result<(), EaaServiceDossierError> {
    let has_journey_documents = context
        .artifact_inventory
        .artifacts
        .iter()
        .any(|artifact| artifact.kind == rgaa_report::eaa::EaaArtifactKind::DigitalDocument);
    if context.sampled_pages.is_empty() && !has_journey_documents {
        return Ok(());
    }
    let evidence_store = evidence_store.ok_or(EaaServiceDossierError::EvidenceStoreRequired)?;
    if !context.sampled_pages.is_empty() {
        context.document_observations.extend(
            crate::eaa_pdf::capture_and_probe_public_documents(
                &context.sampled_pages,
                &mut context.artifact_inventory,
                evidence_store,
            )
            .await?,
        );
    }
    crate::eaa_pdf::inspect_journey_documents(&mut context.artifact_inventory, evidence_store)
        .await?;
    context.annex_v_information.extend(
        crate::eaa_service_info::capture_service_info_candidates(
            &context.sampled_pages,
            &context.assessed_at,
            evidence_store,
        )
        .await?,
    );
    Ok(())
}

fn merge_journey_observations(
    combined: &mut BTreeMap<QualifiedId, EaaRequirementObservation>,
    incoming: Vec<(QualifiedId, EaaRequirementObservation)>,
) -> Result<(), EaaServiceDossierError> {
    for (id, observation) in incoming {
        if let Some(existing) = combined.get_mut(&id) {
            merge_observation(existing, observation, &id)?;
        } else {
            combined.insert(id, observation);
        }
    }
    Ok(())
}

fn merge_observation(
    existing: &mut EaaRequirementObservation,
    incoming: EaaRequirementObservation,
    id: &QualifiedId,
) -> Result<(), EaaServiceDossierError> {
    match (
        &existing.applicability_review,
        incoming.applicability_review,
    ) {
        (Some(previous), Some(current)) if previous != &current => {
            return Err(EaaServiceDossierError::ConflictingApplicabilityReview(
                id.clone(),
            ));
        }
        (None, Some(current)) => existing.applicability_review = Some(current),
        _ => {}
    }
    existing.outcome = combine_outcomes(existing.outcome, incoming.outcome);
    for (target, values) in [
        (
            &mut existing.mapping_references,
            incoming.mapping_references,
        ),
        (&mut existing.evidence, incoming.evidence),
        (&mut existing.technical_details, incoming.technical_details),
    ] {
        let mut unique: BTreeSet<_> = target.iter().cloned().collect();
        unique.extend(values);
        *target = unique.into_iter().collect();
    }
    existing
        .responsibility_evidence
        .extend(incoming.responsibility_evidence);
    existing.responsibility_evidence.sort();
    existing.responsibility_evidence.dedup();
    Ok(())
}

fn combine_outcomes(
    first: Option<EaaTechnicalOutcome>,
    second: Option<EaaTechnicalOutcome>,
) -> Option<EaaTechnicalOutcome> {
    use EaaTechnicalOutcome::{FindingObserved, NoFindingObserved, RequiresReview};
    match (first, second) {
        (Some(RequiresReview), _) | (_, Some(RequiresReview)) => Some(RequiresReview),
        (Some(FindingObserved), _) | (_, Some(FindingObserved)) => Some(FindingObserved),
        (Some(NoFindingObserved), _) | (_, Some(NoFindingObserved)) => Some(NoFindingObserved),
        (None, None) => None,
    }
}

fn observations_from_run(
    profile: &rgaa_core::EaaProfile,
    plan: &EaaJourneyPlan,
    run: &GuidedRunResult,
    evidence_store: Option<&EvidenceStore>,
) -> Result<Vec<(QualifiedId, EaaRequirementObservation)>, EaaJourneyObservationError> {
    let mapped_ids = &plan.guided_test().criterion_mapping;
    if mapped_ids.is_empty() {
        return Err(EaaJourneyObservationError::NoRequirementMapping);
    }

    let mut ids = BTreeSet::new();
    for value in mapped_ids {
        let id = QualifiedId::from_str(value)
            .map_err(|_| EaaJourneyObservationError::InvalidRequirementId(value.clone()))?;
        if !ids.insert(id) {
            return Err(EaaJourneyObservationError::DuplicateRequirementId(
                value.clone(),
            ));
        }
    }

    let stages_complete =
        plan.expected_stages().is_empty() || plan.expected_stages() == plan.configured_stages();
    let required_evidence_complete = run.evidence_requirements.iter().all(|required| {
        run.evidence
            .iter()
            .any(|evidence| evidence.kind == *required)
    });
    let configured_stage_evidence_complete = plan.configured_stages().is_empty()
        || (0..plan.configured_stages().len()).all(|stage| {
            run.step_evidence
                .get(stage * 3 + 1)
                .is_some_and(|evidence| evidence.iter().any(|item| item.kind == "tree"))
                && run
                    .step_evidence
                    .get(stage * 3 + 2)
                    .is_some_and(|evidence| evidence.iter().any(|item| item.kind == "screenshot"))
        });
    let capture_complete = stages_complete
        && run.terminated_reason == TerminationReason::Completed
        && run.completed_steps == plan.guided_test().steps.len()
        && required_evidence_complete
        && configured_stage_evidence_complete;
    let (observed_axe_rules, axe_review_required) = observed_axe_rules(run, evidence_store);

    let evidence = run
        .evidence
        .iter()
        .map(evidence_reference)
        .collect::<Result<Vec<_>, _>>()?;
    let mut technical_details = run.issues.clone();
    technical_details.extend(run.notes.iter().cloned());
    technical_details.extend(
        run.unanalyzed_elements
            .iter()
            .map(|item| format!("Élément non analysé : {item}")),
    );
    if axe_review_required {
        technical_details.push(
            "La preuve axe-core n’a pas pu être interprétée; résultat conservé à revoir.".into(),
        );
    }
    if !stages_complete {
        let missing: Vec<_> = plan
            .expected_stages()
            .iter()
            .filter(|stage| !plan.configured_stages().contains(stage))
            .cloned()
            .collect();
        technical_details.push(format!(
            "Étapes du parcours non configurées : {}",
            missing.join(", ")
        ));
    }
    if !capture_complete && technical_details.is_empty() {
        technical_details.push(format!(
            "Parcours incomplet : arrêt {:?}, {} étape(s) terminée(s) sur {}.",
            run.terminated_reason,
            run.completed_steps,
            plan.guided_test().steps.len()
        ));
    }
    if capture_complete {
        technical_details.push(
            "Parcours capturé; les preuves axe-core ne constituent pas à elles seules une conclusion EAA.".into(),
        );
    }

    let mapping_reference = format!(
        "guided-test:{}:v{}",
        plan.guided_test().id,
        plan.guided_test().version
    );
    Ok(ids
        .into_iter()
        .map(|id| {
            let mut requirement_details = technical_details.clone();
            let requirement_id = id.to_string();
            let matching_controls: Vec<_> = profile
                .business_controls
                .iter()
                .filter(|control| {
                    control.requirement_id == requirement_id
                        && control
                            .axe_rule_ids
                            .iter()
                            .any(|rule| observed_axe_rules.contains(rule))
                })
                .collect();
            let outcome = if !matching_controls.is_empty() {
                requirement_details.extend(matching_controls.iter().map(|control| {
                    format!(
                        "Règle axe-core observée pour le contrôle {}; revue humaine requise, sans verdict EAA.",
                        control.id
                    )
                }));
                if capture_complete && !axe_review_required {
                    EaaTechnicalOutcome::FindingObserved
                } else {
                    EaaTechnicalOutcome::RequiresReview
                }
            } else {
                EaaTechnicalOutcome::RequiresReview
            };
            let mut mapping_references = vec![mapping_reference.clone()];
            mapping_references.extend(matching_controls.iter().map(|control| control.id.clone()));
            (
                id,
                EaaRequirementObservation {
                    applicability_review: None,
                    outcome: Some(outcome),
                    mapping_references,
                    evidence: evidence.clone(),
                    technical_details: requirement_details,
                    responsibility_evidence: plan.responsibilities().to_vec(),
                },
            )
        })
        .collect())
}

fn observed_axe_rules(
    run: &GuidedRunResult,
    evidence_store: Option<&EvidenceStore>,
) -> (BTreeSet<String>, bool) {
    let mut rules = BTreeSet::new();
    let mut review_required = false;
    for evidence in run
        .evidence
        .iter()
        .filter(|evidence| evidence.kind == "axe")
    {
        let (Some(store), Ok(reference)) = (evidence_store, evidence_reference(evidence)) else {
            review_required = true;
            continue;
        };
        let Ok(bytes) = store.read_hashed_reference(&reference) else {
            review_required = true;
            continue;
        };
        let Ok(report) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            review_required = true;
            continue;
        };
        let Some(violations) = report
            .get("violations")
            .and_then(serde_json::Value::as_array)
        else {
            review_required = true;
            continue;
        };
        for violation in violations {
            match violation.get("id").and_then(serde_json::Value::as_str) {
                Some(id) if !id.trim().is_empty() => {
                    rules.insert(id.to_owned());
                }
                _ => review_required = true,
            }
        }
    }
    (rules, review_required)
}

fn evidence_reference(reference: &EvidenceRef) -> Result<String, EaaJourneyObservationError> {
    let digest = reference
        .sha256
        .strip_prefix("sha256:")
        .ok_or(EaaJourneyObservationError::InvalidEvidenceReference)?;
    if digest.len() != 64
        || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
        || reference.kind.trim().is_empty()
    {
        return Err(EaaJourneyObservationError::InvalidEvidenceReference);
    }
    let artifact_id = Path::new(&reference.path)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.trim().is_empty())
        .ok_or(EaaJourneyObservationError::InvalidEvidenceReference)?;
    Ok(format!("sha256:{digest}:{artifact_id}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_obscura::{
        eaa_journeys::{
            authenticated_identification_journey, ecommerce_checkout_journey,
            information_product_journey, public_support_journey, EaaCheckoutJourneyUrls,
            EaaJourneyDocument, EaaJourneyPlan,
        },
        EvidenceArtifact, GuidedAction, GuidedObservation, ObscuraError,
    };
    use rgaa_report::eaa::EaaArtifactInventory;

    struct MockExecutor {
        calls: usize,
        fail_on: Option<usize>,
        axe_violation: Option<&'static str>,
    }

    impl MockExecutor {
        fn new(fail_on: Option<usize>) -> Self {
            Self {
                calls: 0,
                fail_on,
                axe_violation: None,
            }
        }

        fn with_axe_violation(mut self, rule: &'static str) -> Self {
            self.axe_violation = Some(rule);
            self
        }
    }

    impl GuidedExecutor for MockExecutor {
        async fn execute(
            &mut self,
            action: &GuidedAction,
        ) -> Result<GuidedObservation, ObscuraError> {
            self.calls += 1;
            if self.fail_on == Some(self.calls) {
                return Err(ObscuraError::Navigation("fixture failure".into()));
            }
            let evidence = match action {
                GuidedAction::AccessibilityTree => {
                    let axe = self.axe_violation.map_or_else(
                        || br#"{"violations":[]}"#.to_vec(),
                        |rule| format!(r#"{{"violations":[{{"id":"{rule}"}}]}}"#).into_bytes(),
                    );
                    vec![
                        EvidenceArtifact::new("tree", b"tree".to_vec()),
                        EvidenceArtifact::new("axe", axe),
                    ]
                }
                GuidedAction::Screenshot => vec![EvidenceArtifact::new(
                    "screenshot",
                    [137, 80, 78, 71, 13, 10, 26, 10, 0].to_vec(),
                )],
                _ => Vec::new(),
            };
            Ok(GuidedObservation {
                tree_refs: matches!(action, GuidedAction::AccessibilityTree)
                    .then(|| vec!["ax:1".into()])
                    .unwrap_or_default(),
                evidence,
                notes: matches!(action, GuidedAction::AccessibilityTree)
                    .then(|| vec!["Résultat axe-core joint; revue EAA requise.".into()])
                    .unwrap_or_default(),
                manual_review_required: matches!(action, GuidedAction::AccessibilityTree),
                ..Default::default()
            })
        }
    }

    fn evidence_store() -> (EvidenceStore, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("eaa-journey-{}", uuid::Uuid::new_v4()));
        (EvidenceStore::new(root.clone()), root)
    }

    fn dossier_context() -> EaaDossierContext {
        EaaDossierContext {
            service_id: "service-fixture".into(),
            reference_version: "fixture-v1".into(),
            lever_reference: "fixture:lever".into(),
            lever_version: "fixture-v1".into(),
            lever_reviewed_at: "2026-12-10".into(),
            assessed_at: "2026-12-10T12:00:00Z".into(),
            limitations: vec!["mesure technique uniquement".into()],
            annex_v_information: vec![],
            public_information: vec![],
            document_observations: vec![],
            artifact_inventory: EaaArtifactInventory::default(),
            provider_attestations: Vec::new(),
            sampled_pages: vec![],
            retention_policies: vec![],
        }
    }

    #[tokio::test]
    async fn journey_document_ingestion_stops_at_count_and_byte_limits() {
        let plan = public_support_journey("https://shop.test/support").with_documents(
            (0..=crate::eaa_pdf::MAX_JOURNEY_DOCUMENTS).map(|index| EaaJourneyDocument {
                id: format!("document-{index}"),
                source: "local fixture".into(),
                context: "journey document".into(),
                evidence: vec![EvidenceArtifact::new(
                    "journey_document",
                    format!("document bytes {index}").into_bytes(),
                )],
            }),
        );
        let (store, root) = evidence_store();
        let mut context = dossier_context();
        let mut budget = JourneyDocumentBudget::default();

        append_journey_documents(&mut context, &plan, Some(&store), &mut budget)
            .await
            .expect("documents within the limit are persisted");

        assert_eq!(budget.count, crate::eaa_pdf::MAX_JOURNEY_DOCUMENTS);
        assert_eq!(
            context
                .artifact_inventory
                .artifacts
                .iter()
                .filter(|artifact| artifact.kind == EaaArtifactKind::DigitalDocument)
                .count(),
            crate::eaa_pdf::MAX_JOURNEY_DOCUMENTS
        );
        assert!(context.artifact_inventory.artifacts.iter().any(|artifact| {
            artifact.id == "journey-document-ingestion-limit"
                && artifact.status == EaaArtifactStatus::RequiresReview
        }));
        assert_eq!(
            std::fs::read_dir(&root)
                .expect("evidence directory")
                .count(),
            crate::eaa_pdf::MAX_JOURNEY_DOCUMENTS
        );
        std::fs::remove_dir_all(root).expect("temporary evidence removed");

        let plan = public_support_journey("https://shop.test/support").with_documents([
            EaaJourneyDocument {
                id: "oversized-batch".into(),
                source: "local fixture".into(),
                context: "journey document".into(),
                evidence: vec![EvidenceArtifact::new("journey_document", b"xx".to_vec())],
            },
        ]);
        let (store, root) = evidence_store();
        let mut context = dossier_context();
        let mut budget = JourneyDocumentBudget {
            bytes: crate::eaa_pdf::MAX_TOTAL_JOURNEY_DOCUMENT_BYTES - 1,
            ..JourneyDocumentBudget::default()
        };

        append_journey_documents(&mut context, &plan, Some(&store), &mut budget)
            .await
            .expect("over-budget documents remain a review item");

        assert_eq!(budget.count, 0);
        assert!(!root.exists(), "over-budget evidence is never persisted");
        assert!(context.artifact_inventory.artifacts.iter().any(|artifact| {
            artifact.id == "journey-document-ingestion-limit"
                && artifact.status == EaaArtifactStatus::RequiresReview
        }));
    }

    #[tokio::test]
    async fn public_journey_produces_hashed_evidence_for_each_mapped_requirement() {
        let plan = public_support_journey("https://example.test/support");
        let (store, root) = evidence_store();
        let mut executor = MockExecutor::new(None);

        let observations = execute_eaa_journey(&plan, None, &mut executor, Some(&store))
            .await
            .expect("public journey executes");

        assert_eq!(observations.len(), 3);
        assert!(
            observations.iter().all(|(_, observation)| {
                observation.outcome == Some(EaaTechnicalOutcome::RequiresReview)
                    && observation
                        .technical_details
                        .iter()
                        .any(|detail| detail.contains("conclusion EAA"))
                    && observation.evidence.len() >= 3
                    && observation
                        .evidence
                        .iter()
                        .all(|evidence| evidence.starts_with("sha256:") && evidence.len() > 71)
                    && observation
                        .evidence
                        .iter()
                        .any(|evidence| evidence.ends_with(".json"))
                    && observation
                        .evidence
                        .iter()
                        .any(|evidence| evidence.ends_with(".png"))
                    && observation
                        .evidence
                        .iter()
                        .any(|evidence| evidence.ends_with(".json"))
                    && observation.evidence.iter().all(|evidence| {
                        !evidence
                            .rsplit(':')
                            .next()
                            .unwrap_or_default()
                            .contains('/')
                    })
            }),
            "{observations:#?}"
        );
        std::fs::remove_dir_all(root).expect("temporary evidence removed");
    }

    #[tokio::test]
    async fn mapped_axe_rule_is_linked_to_its_eaa_control_without_claiming_conformity() {
        let (store, root) = evidence_store();
        let plan = ecommerce_checkout_journey(&EaaCheckoutJourneyUrls {
            search: Some("https://fixture.invalid/search".into()),
            product: "https://fixture.invalid/product".into(),
            cart: Some("https://fixture.invalid/cart".into()),
            identification: Some("https://fixture.invalid/identification".into()),
            security: Some("https://fixture.invalid/security".into()),
            signature: Some("https://fixture.invalid/signature".into()),
            payment: Some("https://fixture.invalid/payment".into()),
        });
        let mut executor = MockExecutor::new(None).with_axe_violation("image-alt");

        let mandate = rgaa_obscura::eaa_journeys::WrittenMandate::new("fixture authorization");
        let observations = execute_eaa_journey(&plan, Some(&mandate), &mut executor, Some(&store))
            .await
            .expect("fixture journey yields observations");
        let product_interface = observations
            .iter()
            .find(|(id, _)| id.to_string() == "eaa:annex-i-iii-c")
            .map(|(_, observation)| observation)
            .expect("product interface requirement is mapped");
        assert_eq!(
            product_interface.outcome,
            Some(EaaTechnicalOutcome::FindingObserved)
        );
        assert!(product_interface
            .mapping_references
            .iter()
            .any(|reference| reference == "EAA-C-III-C-INTERFACE-COVERAGE"));
        assert!(product_interface
            .technical_details
            .iter()
            .any(|detail| detail.contains("sans verdict EAA")));
        let payment = observations
            .iter()
            .find(|(id, _)| id.to_string() == "eaa:annex-i-iv-g-ii")
            .map(|(_, observation)| observation)
            .expect("payment service-function requirement is mapped");
        assert_eq!(payment.outcome, Some(EaaTechnicalOutcome::RequiresReview));
        std::fs::remove_dir_all(root).expect("temporary evidence is removed");
    }

    #[tokio::test]
    async fn authenticated_journey_refuses_execution_without_mandate() {
        let plan = authenticated_identification_journey("https://example.test/account");
        let mut executor = MockExecutor::new(None);

        let error = execute_eaa_journey(&plan, None, &mut executor, None)
            .await
            .expect_err("mandate required");

        assert!(matches!(
            error,
            EaaJourneyObservationError::Journey(EaaJourneyError::WrittenMandateRequired)
        ));
        assert_eq!(executor.calls, 0);
    }

    #[tokio::test]
    async fn missing_checkout_stages_remain_under_review() {
        let plan: EaaJourneyPlan = ecommerce_checkout_journey(&EaaCheckoutJourneyUrls {
            product: "https://example.test/product".into(),
            ..Default::default()
        });
        let (store, root) = evidence_store();
        let mut executor = MockExecutor::new(None);

        let observations = execute_eaa_journey(&plan, None, &mut executor, Some(&store))
            .await
            .expect("public product stage executes");

        assert!(observations.iter().all(|(_, observation)| {
            observation.outcome == Some(EaaTechnicalOutcome::RequiresReview)
                && observation
                    .technical_details
                    .iter()
                    .any(|detail| detail.contains("Étapes du parcours non configurées"))
        }));
        std::fs::remove_dir_all(root).expect("temporary evidence removed");
    }

    #[tokio::test]
    async fn partial_journey_keeps_control_mapping_without_promoting_outcome() {
        let (store, root) = evidence_store();
        let plan = ecommerce_checkout_journey(&EaaCheckoutJourneyUrls {
            product: "https://fixture.invalid/product".into(),
            ..Default::default()
        });
        let mut executor = MockExecutor::new(None).with_axe_violation("image-alt");
        let mandate = rgaa_obscura::eaa_journeys::WrittenMandate::new("fixture authorization");

        let observations = execute_eaa_journey(&plan, Some(&mandate), &mut executor, Some(&store))
            .await
            .expect("product-only journey yields observations");
        let product_interface = observations
            .iter()
            .find(|(id, _)| id.to_string() == "eaa:annex-i-iii-c")
            .map(|(_, observation)| observation)
            .expect("product interface requirement is mapped");

        assert_eq!(
            product_interface.outcome,
            Some(EaaTechnicalOutcome::RequiresReview)
        );
        assert!(product_interface
            .mapping_references
            .iter()
            .any(|reference| reference == "EAA-C-III-C-INTERFACE-COVERAGE"));
        std::fs::remove_dir_all(root).expect("temporary evidence removed");
    }

    struct JourneyCassette(std::collections::VecDeque<(GuidedAction, GuidedObservation)>);

    impl GuidedExecutor for JourneyCassette {
        async fn execute(
            &mut self,
            action: &GuidedAction,
        ) -> Result<GuidedObservation, ObscuraError> {
            let (expected, observation) = self.0.pop_front().expect("unexpected extra action");
            assert_eq!(action, &expected);
            Ok(observation)
        }
    }

    #[tokio::test]
    async fn atelier_boreal_replays_identical_dossiers_and_blocks_draft_export() {
        use crate::eaa_dossier::{write_eaa_dossier_archive, EaaDossierArchiveError};

        let profile = rgaa_core::EaaProfile::embedded().expect("embedded profile");
        let corpus: serde_json::Value = serde_json::from_str(include_str!(
            "../../rgaa-test-corpus/eaa-ecommerce/observations-v1.json"
        ))
        .expect("Atelier Boréal manifest");
        let product = information_product_journey("https://atelier.invalid/product.html");
        let replay = || async {
            let (store, root) = evidence_store();
            let mut cassette = JourneyCassette(
                serde_json::from_str(include_str!(
                    "../../rgaa-test-corpus/eaa-ecommerce/product-v1.cassette.json"
                ))
                .expect("product journey cassette"),
            );
            let mut context = dossier_context();
            context.service_id = corpus["dataset_id"].as_str().expect("dataset ID").into();
            let assembly = execute_eaa_service_dossier(
                &profile,
                context,
                None,
                &[(&product, None)],
                &mut cassette,
                Some(&store),
            )
            .await
            .expect("offline replay");
            assert!(cassette.0.is_empty());
            let dossier = assembly.dossier;
            for id in &product.guided_test().criterion_mapping {
                let record = dossier
                    .requirements
                    .iter()
                    .find(|r| &r.requirement_id == id)
                    .expect("mapped requirement");
                let measurement = record.measurement.as_ref().expect("recorded measurement");
                assert_eq!(
                    serde_json::to_value(measurement.outcome).expect("technical outcome"),
                    corpus["expected_requirement_outcomes"][id.as_str()]
                );
                assert!(!measurement.evidence.is_empty());
                for reference in &measurement.evidence {
                    store
                        .read_hashed_reference(reference)
                        .expect("verified local evidence");
                }
            }
            assert!(rgaa_report::render_eaa_dossier_html(&profile, &dossier).is_err());
            let mut zip = std::io::Cursor::new(Vec::new());
            assert!(matches!(
                write_eaa_dossier_archive(&profile, &dossier, &store, &mut zip),
                Err(EaaDossierArchiveError::NotReady(_))
            ));
            assert!(zip.into_inner().is_empty());
            let bytes = serde_json::to_vec(&dossier).expect("serialized dossier");
            std::fs::remove_dir_all(root).expect("remove replay evidence");
            bytes
        };
        assert_eq!(replay().await, replay().await);
    }

    #[tokio::test]
    async fn multiple_journeys_assemble_one_dossier_without_claiming_applicability() {
        let profile = rgaa_core::EaaProfile::embedded().expect("profil embarqué valide");
        let support = public_support_journey("https://example.test/support");
        let information = information_product_journey("https://example.test/product");
        let journeys = [(&support, None), (&information, None)];
        let (store, root) = evidence_store();
        let mut executor = MockExecutor::new(None);

        let assembly = execute_eaa_service_dossier(
            &profile,
            dossier_context(),
            None,
            &journeys,
            &mut executor,
            Some(&store),
        )
        .await
        .expect("journeys assemble into a dossier draft");

        let shared_requirement = assembly
            .dossier
            .requirements
            .iter()
            .find(|record| record.requirement_id == "eaa:annex-i-iii-b")
            .expect("shared requirement exists");
        let measurement = shared_requirement
            .measurement
            .as_ref()
            .expect("journey observations are recorded");
        assert_eq!(measurement.outcome, EaaTechnicalOutcome::RequiresReview);
        assert!(measurement.evidence.len() >= 3);
        assert!(shared_requirement.mapping_references.len() >= 2);
        assert!(!assembly.readiness.service_applicability_reviewed);
        assert!(!assembly.readiness.ready_for_human_review);
        std::fs::remove_dir_all(root).expect("temporary evidence removed");
    }

    #[tokio::test]
    async fn sampled_pages_require_a_store_for_public_pdf_provenance() {
        let profile = rgaa_core::EaaProfile::embedded().expect("profil embarqué valide");
        let support = public_support_journey("https://example.test/support");
        let journeys = [(&support, None)];
        let mut context = dossier_context();
        context.sampled_pages.push(rgaa_spider::PageSummary {
            url: "https://example.test/support".into(),
            html: "<a href='terms.pdf'>conditions</a>".into(),
            links: vec!["https://example.test/terms.pdf".into()],
            status_code: 200,
            truncated: false,
            headers: Default::default(),
            redirected_to: None,
        });
        let mut executor = MockExecutor::new(None);

        let result =
            execute_eaa_service_dossier(&profile, context, None, &journeys, &mut executor, None)
                .await;
        assert!(matches!(
            result,
            Err(EaaServiceDossierError::EvidenceStoreRequired)
        ));
    }
}
