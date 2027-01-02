//! Deterministic EAA review-readiness aggregation.
//!
//! This module reports whether profile mappings and caller-provided evidence are ready for
//! human review. It deliberately makes no legal or conformity assessment.

use std::collections::BTreeMap;

use rgaa_core::{
    EaaApplicabilityStatus, EaaCoverageStatus, EaaProfile, EaaRequirementClassification,
    EaaTechnicalOutcome, QualifiedId,
};

/// Caller-supplied information for one profile requirement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EaaRequirementObservation {
    /// Human-documented applicability decision. Absent or `ToEstablish` reviews require review.
    pub applicability_review: Option<EaaApplicabilityReview>,
    /// Technical result on the mapped controls, if the requirement is in engine scope.
    pub outcome: Option<EaaTechnicalOutcome>,
    /// Concrete technical references supplied by the caller.
    pub mapping_references: Vec<String>,
    /// Evidence references supplied by the caller.
    pub evidence: Vec<String>,
    /// Human-readable technical context retained for the dossier.
    pub technical_details: Vec<String>,
}

/// Human-documented applicability decision for the service or a requirement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EaaApplicabilityReview {
    /// Reviewed state; `ToEstablish` records a pending decision.
    pub status: EaaApplicabilityStatus,
    /// Human rationale for the recorded state.
    pub rationale: String,
    /// Method used to review applicability.
    pub method: String,
    /// Person who recorded the review.
    pub reviewed_by: String,
    /// Date the review was recorded.
    pub reviewed_at: String,
    /// Evidence supporting a decision other than `ToEstablish`.
    pub evidence: Vec<String>,
}

impl EaaApplicabilityReview {
    fn is_complete(&self) -> bool {
        !self.rationale.trim().is_empty()
            && !self.method.trim().is_empty()
            && !self.reviewed_by.trim().is_empty()
            && !self.reviewed_at.trim().is_empty()
            && (self.status == EaaApplicabilityStatus::ToEstablish
                || self.evidence.iter().any(|item| !item.trim().is_empty()))
    }
}

/// Completeness reported for one requirement. `applicability_reviewed` may be true for a
/// recorded `ToEstablish` decision, while `ready_for_human_review` remains false.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EaaRequirementReadiness {
    /// Profile requirement identifier.
    pub id: QualifiedId,
    /// True when a decision is recorded, including a pending `ToEstablish` decision.
    pub applicability_reviewed: bool,
    /// True when profile and caller both provide technical mapping references.
    pub mapping_complete: bool,
    /// True when at least one non-empty evidence reference is present.
    pub evidence_complete: bool,
    /// True when applicability, mapping, evidence, and coverage allow human review.
    pub ready_for_human_review: bool,
    /// Aggregated coverage state; this is not a conformity result.
    pub coverage: EaaCoverageStatus,
}

/// Deterministically ordered readiness summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EaaReviewReadiness {
    /// Recorded service-level state, if supplied.
    pub service_applicability: Option<EaaApplicabilityStatus>,
    /// True when the service review is complete; pending `ToEstablish` can be recorded.
    pub service_applicability_reviewed: bool,
    /// Per-requirement results in identifier order.
    pub requirements: Vec<EaaRequirementReadiness>,
    /// True only when service and requirement reviews plus the profile crosswalk are ready.
    pub ready_for_human_review: bool,
}

/// Invalid caller observations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EaaReviewReadinessError {
    /// The caller supplied an ID absent from the profile.
    UnknownRequirement(QualifiedId),
    /// The caller supplied the same profile requirement more than once.
    DuplicateRequirement(QualifiedId),
}

impl std::fmt::Display for EaaReviewReadinessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownRequirement(id) => write!(f, "unknown EAA requirement: {id}"),
            Self::DuplicateRequirement(id) => write!(f, "duplicate EAA requirement: {id}"),
        }
    }
}

impl std::error::Error for EaaReviewReadinessError {}

/// Aggregate caller observations against the requirements in `profile`.
///
/// Missing observations are treated as unreviewed with no mapping references or evidence.
/// Mapping is complete when the profile declares a complete classification and both the profile
/// and caller provide references. Evidence is required for recorded outcomes and manual reviews.
/// Global readiness also requires a valid, complete profile crosswalk; per-requirement results
/// remain available for valid draft profiles with incomplete crosswalks.
///
/// # Errors
///
/// Returns [`EaaReviewReadinessError::UnknownRequirement`] for an undeclared ID and
/// [`EaaReviewReadinessError::DuplicateRequirement`] when an ID is supplied more than once.
pub fn aggregate_eaa_review_readiness<I>(
    profile: &EaaProfile,
    service_review: Option<EaaApplicabilityReview>,
    observations: I,
) -> Result<EaaReviewReadiness, EaaReviewReadinessError>
where
    I: IntoIterator<Item = (QualifiedId, EaaRequirementObservation)>,
{
    let known: BTreeMap<_, _> = profile
        .requirement
        .iter()
        .map(|r| (r.id.clone(), r))
        .collect();
    let mut supplied = BTreeMap::new();
    for (id, observation) in observations {
        if !known.contains_key(&id) {
            return Err(EaaReviewReadinessError::UnknownRequirement(id));
        }
        if supplied.insert(id.clone(), observation).is_some() {
            return Err(EaaReviewReadinessError::DuplicateRequirement(id));
        }
    }

    let requirements: Vec<_> = known
        .into_iter()
        .map(|(id, requirement)| {
            let observation = supplied.remove(&id).unwrap_or_default();
            let mapping_complete = requirement
                .technical_mapping_status
                .trim()
                .eq_ignore_ascii_case("complete")
                && requirement.classification != EaaRequirementClassification::Unclassified
                && !requirement.technical_mapping_references.is_empty()
                && observation
                    .mapping_references
                    .iter()
                    .any(|value| !value.trim().is_empty());
            let evidence_complete = observation
                .evidence
                .iter()
                .any(|value| !value.trim().is_empty());
            let applicability_reviewed = observation
                .applicability_review
                .as_ref()
                .is_some_and(EaaApplicabilityReview::is_complete);
            let applicability = observation
                .applicability_review
                .as_ref()
                .filter(|review| review.is_complete())
                .map(|review| review.status);
            let coverage = match applicability {
                None | Some(EaaApplicabilityStatus::ToEstablish) => {
                    EaaCoverageStatus::ReviewRequired
                }
                Some(EaaApplicabilityStatus::Exempted | EaaApplicabilityStatus::OutOfScope) => {
                    EaaCoverageStatus::NotApplicable
                }
                Some(EaaApplicabilityStatus::Applicable) => match requirement.classification {
                    EaaRequirementClassification::OutOfEngine => {
                        // Technical coverage OutsideEngine; legal conformity is
                        // explicitly excluded by this aggregator — no `Conforme`
                        // / `Non conforme` is ever emitted.
                        EaaCoverageStatus::OutsideEngine
                    }
                    _ => match observation.outcome {
                        Some(EaaTechnicalOutcome::NoFindingObserved)
                            if mapping_complete && evidence_complete =>
                        {
                            EaaCoverageStatus::NoFindingOnMappedControls
                        }
                        Some(EaaTechnicalOutcome::FindingObserved) if evidence_complete => {
                            EaaCoverageStatus::FindingObserved
                        }
                        _ => EaaCoverageStatus::ReviewRequired,
                    },
                },
            };
            // evidence_needed is true when coverage is not NotApplicable
            // (i.e. when the requirement is in-scope and technically assessable).
            let evidence_needed = coverage != EaaCoverageStatus::NotApplicable;
            // Per-requirement readiness: applicability reviewed, mapping complete,
            // evidence complete when needed, and coverage permits human review.
            let ready_for_human_review = applicability_reviewed
                && mapping_complete
                && (!evidence_needed || evidence_complete)
                && coverage != EaaCoverageStatus::ReviewRequired;
            EaaRequirementReadiness {
                id,
                applicability_reviewed,
                mapping_complete,
                evidence_complete,
                ready_for_human_review,
                coverage,
            }
        })
        .collect();
    let service_applicability_reviewed = service_review
        .as_ref()
        .is_some_and(EaaApplicabilityReview::is_complete);
    let service_applicability = service_review.as_ref().map(|review| review.status);
    // Overall readiness: service reviewed, crosswalk complete, all requirements ready,
    // profile validated, and service applicability is not a pending ToEstablish decision.
    let ready_for_human_review = !requirements.is_empty()
        && profile.validate().is_ok()
        && profile
            .technical_crosswalk
            .as_ref()
            .is_some_and(|crosswalk| crosswalk.crosswalk.status == "complete")
        && service_applicability_reviewed
        && service_applicability
            .is_some_and(|status| status != EaaApplicabilityStatus::ToEstablish)
        && requirements.iter().all(|item| item.ready_for_human_review);
    Ok(EaaReviewReadiness {
        service_applicability,
        service_applicability_reviewed,
        requirements,
        ready_for_human_review,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn id(value: &str) -> QualifiedId {
        QualifiedId::from_str(value).expect("valid fixture ID")
    }

    fn profile() -> EaaProfile {
        EaaProfile::embedded().expect("embedded EAA profile is valid")
    }

    // Satisfies this aggregator's per-requirement mapping checks; the embedded
    // profile-level crosswalk deliberately remains incomplete.
    fn profile_with_complete_requirement_mappings() -> EaaProfile {
        let mut profile = profile();
        for requirement in &mut profile.requirement {
            requirement.technical_mapping_status = "complete".into();
            requirement.technical_mapping_references = vec!["synthetic-control-map".into()];
            if requirement.classification == EaaRequirementClassification::Unclassified {
                requirement.classification = EaaRequirementClassification::ManualReview;
            }
        }
        profile
    }

    fn complete_profile() -> EaaProfile {
        let mut profile = profile_with_complete_requirement_mappings();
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
            requirement.technical_mapping_references = vec!["synthetic-technical-reference".into()];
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

    fn profile_with_one_complete_crosswalk_row() -> EaaProfile {
        let mut profile = profile();
        let id = profile.requirement[0].id.clone();
        profile.requirement[0].technical_mapping_status = "complete".into();
        profile.requirement[0].technical_mapping_references = vec!["synthetic-control-map".into()];
        profile.requirement[0].classification = EaaRequirementClassification::OutOfEngine;
        let mapping = profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement
            .iter_mut()
            .find(|mapping| mapping.id == id)
            .expect("crosswalk row exists");
        mapping.mapping_status = "complete".into();
        mapping.rgaa_mapping_status = "not_applicable".into();
        mapping.rgaa_links.clear();
        profile
    }

    fn ready_observation() -> EaaRequirementObservation {
        EaaRequirementObservation {
            applicability_review: Some(ready_applicability_review(
                EaaApplicabilityStatus::Applicable,
            )),
            outcome: Some(EaaTechnicalOutcome::NoFindingObserved),
            mapping_references: vec!["ui:control".into()],
            evidence: vec!["capture:1".into()],
            technical_details: Vec::new(),
        }
    }

    fn ready_applicability_review(status: EaaApplicabilityStatus) -> EaaApplicabilityReview {
        EaaApplicabilityReview {
            status,
            rationale: "service scope reviewed".into(),
            method: "human review".into(),
            reviewed_by: "reviewer".into(),
            reviewed_at: "2026-12-10".into(),
            evidence: vec!["scope-record".into()],
        }
    }

    fn ready_service_review() -> EaaApplicabilityReview {
        ready_applicability_review(EaaApplicabilityStatus::Applicable)
    }

    #[test]
    fn output_is_deterministic_and_sorted() {
        let profile = profile_with_one_complete_crosswalk_row();
        let observations = profile
            .requirement
            .iter()
            .rev()
            .map(|r| (r.id.clone(), ready_observation()))
            .collect::<Vec<_>>();
        let first = aggregate_eaa_review_readiness(
            &profile,
            Some(ready_service_review()),
            observations.clone(),
        )
        .unwrap();
        let second =
            aggregate_eaa_review_readiness(&profile, Some(ready_service_review()), observations)
                .unwrap();
        assert_eq!(first, second);
        assert!(first
            .requirements
            .windows(2)
            .all(|pair| pair[0].id < pair[1].id));
        assert!(first.requirements[0].ready_for_human_review);
        assert!(!first.ready_for_human_review);
    }

    #[test]
    fn coverage_distinguishes_observations_from_out_of_engine_requirements() {
        let profile = profile_with_complete_requirement_mappings();
        let observations = profile
            .requirement
            .iter()
            .map(|requirement| (requirement.id.clone(), ready_observation()));
        let result =
            aggregate_eaa_review_readiness(&profile, Some(ready_service_review()), observations)
                .unwrap();

        for requirement in &profile.requirement {
            let readiness = result
                .requirements
                .iter()
                .find(|readiness| readiness.id == requirement.id)
                .expect("every profile requirement has readiness");
            if requirement.classification == EaaRequirementClassification::OutOfEngine {
                assert_eq!(readiness.coverage, EaaCoverageStatus::OutsideEngine);
            } else {
                assert_eq!(
                    readiness.coverage,
                    EaaCoverageStatus::NoFindingOnMappedControls
                );
            }
        }
    }

    #[test]
    fn service_applicability_is_a_separate_required_axis() {
        let profile = profile_with_complete_requirement_mappings();
        let observations = profile
            .requirement
            .iter()
            .map(|requirement| (requirement.id.clone(), ready_observation()));
        let result = aggregate_eaa_review_readiness(&profile, None, observations).unwrap();

        assert!(!result.service_applicability_reviewed);
        assert!(result
            .requirements
            .iter()
            .all(|requirement| requirement.ready_for_human_review));
        assert!(!result.ready_for_human_review);
    }

    #[test]
    fn rejects_unknown_and_duplicate_ids() {
        let profile = profile();
        let known = profile.requirement[0].id.clone();
        assert_eq!(
            aggregate_eaa_review_readiness(
                &profile,
                Some(ready_service_review()),
                [(id("eaa:unknown"), ready_observation())]
            ),
            Err(EaaReviewReadinessError::UnknownRequirement(id(
                "eaa:unknown"
            )))
        );
        assert_eq!(
            aggregate_eaa_review_readiness(
                &profile,
                Some(ready_service_review()),
                [
                    (known.clone(), ready_observation()),
                    (known.clone(), ready_observation())
                ]
            ),
            Err(EaaReviewReadinessError::DuplicateRequirement(known))
        );
    }

    #[test]
    fn incomplete_mapping_blocks_review_readiness() {
        let profile = profile();
        let req = &profile.requirement[0];
        let result = aggregate_eaa_review_readiness(
            &profile,
            Some(ready_service_review()),
            [(
                req.id.clone(),
                EaaRequirementObservation {
                    applicability_review: Some(ready_applicability_review(
                        EaaApplicabilityStatus::Applicable,
                    )),
                    mapping_references: vec![],
                    evidence: vec!["capture".into()],
                    ..EaaRequirementObservation::default()
                },
            )],
        )
        .unwrap();
        assert!(
            !result
                .requirements
                .iter()
                .find(|r| r.id == req.id)
                .unwrap()
                .mapping_complete
        );
        assert!(!result.ready_for_human_review);
    }

    #[test]
    fn caller_evidence_cannot_override_incomplete_profile_mapping() {
        let mut profile = profile();
        for requirement in &mut profile.requirement {
            requirement.technical_mapping_status = "incomplete".into();
        }
        let observations = profile
            .requirement
            .iter()
            .map(|requirement| (requirement.id.clone(), ready_observation()));

        let result =
            aggregate_eaa_review_readiness(&profile, Some(ready_service_review()), observations)
                .unwrap();

        assert!(!result.ready_for_human_review);
        assert!(result
            .requirements
            .iter()
            .all(|item| !item.mapping_complete));
    }

    #[test]
    fn missing_evidence_is_incomplete() {
        let profile = profile();
        let req = &profile.requirement[0];
        let result = aggregate_eaa_review_readiness(
            &profile,
            Some(ready_service_review()),
            [(
                req.id.clone(),
                EaaRequirementObservation {
                    evidence: vec![],
                    ..ready_observation()
                },
            )],
        )
        .unwrap();
        let item = result.requirements.iter().find(|r| r.id == req.id).unwrap();
        assert!(!item.evidence_complete);
        assert!(!item.ready_for_human_review);
    }

    #[test]
    fn applicability_is_never_inferred_from_profile_or_observations() {
        let profile = profile();
        let req = &profile.requirement[0];
        let result = aggregate_eaa_review_readiness(
            &profile,
            Some(ready_service_review()),
            [(
                req.id.clone(),
                EaaRequirementObservation {
                    applicability_review: None,
                    mapping_references: vec!["map".into()],
                    evidence: vec!["evidence".into()],
                    ..EaaRequirementObservation::default()
                },
            )],
        )
        .unwrap();
        let item = result.requirements.iter().find(|r| r.id == req.id).unwrap();
        assert!(!item.applicability_reviewed);
        assert!(!item.ready_for_human_review);
    }

    #[test]
    fn out_of_engine_with_applicable_applicability_has_outside_engine_coverage() {
        let mut profile = profile_with_complete_requirement_mappings();
        // Override classification to OutOfEngine while keeping complete mappings
        profile.requirement[0].classification = EaaRequirementClassification::OutOfEngine;
        let req = &profile.requirement[0];
        let result = aggregate_eaa_review_readiness(
            &profile,
            Some(ready_service_review()),
            [(
                req.id.clone(),
                EaaRequirementObservation {
                    applicability_review: Some(ready_applicability_review(
                        EaaApplicabilityStatus::Applicable,
                    )),
                    outcome: Some(EaaTechnicalOutcome::NoFindingObserved),
                    mapping_references: vec!["control:fixture".into()],
                    evidence: vec!["capture:1".into()],
                    technical_details: Vec::new(),
                },
            )],
        )
        .unwrap();
        let item = result.requirements.iter().find(|r| r.id == req.id).unwrap();
        // OutOfEngine + Applicable => OutsideEngine (technical, not legal conformity)
        assert_eq!(item.coverage, EaaCoverageStatus::OutsideEngine);
        // Per-requirement readiness: mapping complete + evidence complete
        assert!(item.ready_for_human_review);
    }

    #[test]
    fn exempted_applicability_has_not_applicable_coverage() {
        let mut profile = profile_with_complete_requirement_mappings();
        // Override classification to ManualReview (exempted-like) while keeping complete mappings
        profile.requirement[0].classification = EaaRequirementClassification::ManualReview;
        let req = &profile.requirement[0];
        let result = aggregate_eaa_review_readiness(
            &profile,
            Some(ready_service_review()),
            [(
                req.id.clone(),
                EaaRequirementObservation {
                    applicability_review: Some(ready_applicability_review(
                        EaaApplicabilityStatus::Exempted,
                    )),
                    outcome: Some(EaaTechnicalOutcome::NoFindingObserved),
                    mapping_references: vec!["control:fixture".into()],
                    evidence: vec![],
                    technical_details: Vec::new(),
                },
            )],
        )
        .unwrap();
        let item = result.requirements.iter().find(|r| r.id == req.id).unwrap();
        // Exempted => NotApplicable coverage (technical, no legal exemption inferred)
        assert_eq!(item.coverage, EaaCoverageStatus::NotApplicable);
        // When coverage is NotApplicable, evidence is not needed for readiness
        assert!(item.ready_for_human_review);
    }

    #[test]
    fn to_establish_applicability_has_review_required_coverage() {
        let mut profile = profile();
        profile.requirement[0].classification = EaaRequirementClassification::ManualReview;
        let req = &profile.requirement[0];
        let result = aggregate_eaa_review_readiness(
            &profile,
            Some(ready_service_review()),
            [(
                req.id.clone(),
                EaaRequirementObservation {
                    applicability_review: Some(ready_applicability_review(
                        EaaApplicabilityStatus::ToEstablish,
                    )),
                    outcome: Some(EaaTechnicalOutcome::NoFindingObserved),
                    mapping_references: vec!["control:fixture".into()],
                    evidence: vec!["capture:1".into()],
                    technical_details: Vec::new(),
                },
            )],
        )
        .unwrap();
        let item = result.requirements.iter().find(|r| r.id == req.id).unwrap();
        // ToEstablish => ReviewRequired coverage
        assert_eq!(item.coverage, EaaCoverageStatus::ReviewRequired);
        // With ReviewRequired coverage, readiness depends on mapping + evidence
        assert!(!item.ready_for_human_review);
    }

    #[test]
    fn service_applicability_to_establish_blocks_overall_readiness() {
        let profile = complete_profile();
        assert!(profile.validate().is_ok());
        let observations = profile
            .requirement
            .iter()
            .map(|requirement| (requirement.id.clone(), ready_observation()))
            .collect::<Vec<_>>();
        let applicable = aggregate_eaa_review_readiness(
            &profile,
            Some(ready_service_review()),
            observations.clone(),
        )
        .unwrap();
        assert!(applicable.ready_for_human_review);

        let result = aggregate_eaa_review_readiness(
            &profile,
            Some(ready_applicability_review(
                EaaApplicabilityStatus::ToEstablish,
            )),
            observations,
        )
        .unwrap();
        // is_complete() returns true for ToEstablish (pending decision can be recorded),
        // but global readiness is blocked because status == ToEstablish is not allowed.
        assert!(result.service_applicability_reviewed);
        assert_eq!(
            result.service_applicability,
            Some(EaaApplicabilityStatus::ToEstablish)
        );
        assert!(!result.ready_for_human_review);
    }

    #[test]
    fn deterministic_output_across_calls() {
        let profile = profile_with_one_complete_crosswalk_row();
        let observations = profile
            .requirement
            .iter()
            .rev()
            .map(|r| (r.id.clone(), ready_observation()))
            .collect::<Vec<_>>();
        let first = aggregate_eaa_review_readiness(
            &profile,
            Some(ready_service_review()),
            observations.clone(),
        )
        .unwrap();
        let second =
            aggregate_eaa_review_readiness(&profile, Some(ready_service_review()), observations)
                .unwrap();
        assert_eq!(first, second);
        // Requirements should be sorted by ID (BTreeMap guarantees ordering)
        assert!(first
            .requirements
            .windows(2)
            .all(|pair| pair[0].id < pair[1].id));
    }
}
