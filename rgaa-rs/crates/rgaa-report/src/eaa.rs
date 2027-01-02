//! Draft EAA dossier records and a conservative export-readiness gate.
//!
//! This module records measurements and Annex V information separately. Passing
//! the gate means only that required dossier fields are present; it makes no
//! legal, compliance, certificate, or presumption claim and performs no I/O.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use rgaa_core::eaa_approbation::{ConclusionProposee, JURIDICTION_V1, MENTION_NON_OPPOSABLE};
use rgaa_core::{
    EaaApplicabilityStatus, EaaCoverageStatus, EaaProfile, EaaRequirementClassification,
    EaaTechnicalOutcome,
};

/// Service-level EAA data for a technical report without a legal conclusion.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EaaDossier {
    pub service_id: String,
    pub profile_id: String,
    pub profile_version: String,
    pub reference_version: String,
    /// Identifier/version metadata for the legal lever snapshot used by the operator.
    /// Presence records provenance only; it does not validate or approve the lever.
    pub lever_reference: String,
    pub lever_version: String,
    pub lever_reviewed_at: String,
    pub assessed_at: String,
    pub limitations: Vec<String>,
    pub applicability_review: Option<EaaApplicabilityDecision>,
    pub requirements: Vec<EaaRequirementRecord>,
    /// Informational Annex V material, intentionally not a measurement result.
    pub annex_v_information: Vec<AnnexVInformation>,
    /// Public service information made available in accessible written and oral forms.
    #[serde(default)]
    pub public_information: Vec<EaaPublicInformation>,
    /// Local technical observations for public documents linked from sampled pages.
    #[serde(default)]
    pub document_observations: Vec<EaaDocumentObservation>,
    /// Versioned inventory of documents, products and other service artifacts.
    #[serde(default)]
    pub artifact_inventory: EaaArtifactInventory,
    /// Retention rules by information type, separate from measurement outcomes.
    pub retention_policies: Vec<EaaRetentionPolicy>,
    /// Operator inventory of products (and services, documents, content) used to
    /// deliver the service, as required by Annex I, Section III(a). Each entry
    /// records provenance and evidence; completeness is validated at readiness
    /// gate time. Missing evidence, version, or owner blocks completeness for
    /// the affected requirement and requires human review. A product version
    /// change requires fresh human review. Non-observable items remain visible
    /// with outcome RequiresReview.
    #[serde(default)]
    pub product_inventory: Vec<EaaProductInventoryItem>,
    /// Generated proposal, never opposable; the gate rejects a hand-edited one.
    pub conclusion: ConclusionProposee,
}

/// The conclusion proposed for these records, as exported in the dossier.
#[must_use]
pub fn conclusion_du_dossier(
    profile: &EaaProfile,
    assessed_at: &str,
    requirements: &[EaaRequirementRecord],
) -> ConclusionProposee {
    profile.conclusion_proposee(
        JURIDICTION_V1,
        assessed_at,
        requirements
            .iter()
            .map(|record| record.measurement.as_ref().map(|m| m.outcome)),
    )
}

/// Build a stable evidence reference from the exact local artifact bytes.
///
/// The resulting digest identifies bytes; callers remain responsible for retaining the
/// artifact itself in the audit bundle so it can be retrieved and re-hashed later.
#[must_use]
pub fn hashed_evidence_reference(artifact_id: &str, bytes: &[u8]) -> String {
    format!("sha256:{}:{artifact_id}", rgaa_analysis::sha256_hex(bytes))
}

/// Human-reviewed applicability decision for a requirement.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EaaApplicabilityDecision {
    pub status: EaaApplicabilityStatus,
    pub rationale: String,
    pub method: String,
    pub reviewed_by: String,
    pub reviewed_at: String,
    pub evidence: Vec<String>,
}

/// One profile requirement with mapping metadata and optional measured result.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EaaRequirementRecord {
    pub requirement_id: String,
    pub mapping_status: String,
    pub mapping_references: Vec<String>,
    pub applicability: Option<EaaApplicabilityDecision>,
    pub measurement: Option<EaaMeasurement>,
    pub exception: Option<EaaException>,
}

/// Measurement details. These fields describe observations, not legal status.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EaaMeasurement {
    pub outcome: EaaTechnicalOutcome,
    pub finding: String,
    pub method: String,
    pub measured_at: String,
    pub evidence: Vec<String>,
    pub limitations: Vec<String>,
}

/// Exception request and its documented review; no legal exemption is inferred.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EaaException {
    pub rationale: String,
    pub evidence: Vec<String>,
    pub reviewed_by: String,
    pub reviewed_at: String,
}

/// Informational content intended for the dossier's Annex V section.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AnnexVInformation {
    pub topic: String,
    pub content: String,
    pub source: String,
    pub recorded_at: String,
}

/// Operator-recorded public information channel required by consumer law D. 412-57(2).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EaaPublicInformation {
    pub format: EaaPublicInformationFormat,
    pub content: String,
    pub accessibility: String,
    pub source: String,
    pub recorded_at: String,
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EaaDocumentObservation {
    pub source_url_sha256: String,
    pub source_page_evidence: String,
    pub source_page_truncated: bool,
    pub document_evidence: Option<String>,
    pub probe_evidence: Option<String>,
    pub inspection_error: Option<String>,
}

/// Versioned inventory carried with an EAA dossier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EaaArtifactInventory {
    pub schema_version: String,
    pub artifacts: Vec<EaaArtifact>,
}

impl Default for EaaArtifactInventory {
    fn default() -> Self {
        Self {
            schema_version: "1".into(),
            artifacts: Vec::new(),
        }
    }
}

/// Kind of service artifact recorded in an EAA dossier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EaaArtifactKind {
    WebPage,
    WebView,
    DigitalDocument,
    Software,
    IctProduct,
    ProductInformation,
    Unknown,
}

/// Collection state of an artifact; it is independent of legal applicability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EaaArtifactStatus {
    Declared,
    Observed,
    Inspected,
    Unsupported,
    InspectionFailed,
    OutsideEngine,
    RequiresReview,
}

/// Inventory record for one artifact related to the service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EaaArtifact {
    /// Stable within this inventory; not an external or filesystem identifier.
    pub id: String,
    pub kind: EaaArtifactKind,
    pub status: EaaArtifactStatus,
    /// Separately documented applicability; old inventory records remain unassessed.
    #[serde(default = "default_artifact_applicability")]
    pub applicability: EaaApplicabilityStatus,
    /// Human-readable source such as `operator-inventory` or a public URL.
    pub source: String,
    pub context: String,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub observed_at: Option<String>,
    #[serde(default)]
    pub requirement_ids: Vec<String>,
    #[serde(default)]
    pub control_ids: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub limitations: Vec<String>,
}

fn default_artifact_applicability() -> EaaApplicabilityStatus {
    EaaApplicabilityStatus::ToEstablish
}

/// Invalid inventory structure or links to undeclared profile items.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EaaArtifactInventoryError {
    #[error("unsupported EAA artifact inventory schema version {0}")]
    UnsupportedVersion(String),
    #[error("EAA artifact inventory has an empty or duplicate artifact ID: {0}")]
    InvalidId(String),
    #[error("EAA artifact {artifact_id} has an empty {field}")]
    MissingField {
        artifact_id: String,
        field: &'static str,
    },
    #[error("EAA artifact {artifact_id} references unknown requirement {requirement_id}")]
    UnknownRequirement {
        artifact_id: String,
        requirement_id: String,
    },
    #[error("EAA artifact {artifact_id} references unknown control {control_id}")]
    UnknownControl {
        artifact_id: String,
        control_id: String,
    },
    #[error("EAA artifact {artifact_id} has an invalid evidence reference")]
    InvalidEvidence { artifact_id: String },
    #[error("unknown EAA artifact {artifact_id} must remain in review")]
    UnknownArtifactNotUnderReview { artifact_id: String },
}

impl EaaArtifactInventory {
    /// Validate stable IDs, provenance, profile links, and evidence references.
    pub fn validate(&self, profile: &EaaProfile) -> Result<(), EaaArtifactInventoryError> {
        if self.schema_version != "1" {
            return Err(EaaArtifactInventoryError::UnsupportedVersion(
                self.schema_version.clone(),
            ));
        }
        let requirements: BTreeSet<_> = profile
            .requirement
            .iter()
            .map(|requirement| requirement.id.to_string())
            .collect();
        let controls: BTreeSet<_> = profile
            .business_controls
            .iter()
            .map(|control| control.id.as_str())
            .collect();
        let mut ids = BTreeSet::new();
        for artifact in &self.artifacts {
            if !nonempty(&artifact.id) || !ids.insert(artifact.id.as_str()) {
                return Err(EaaArtifactInventoryError::InvalidId(artifact.id.clone()));
            }
            if artifact.kind == EaaArtifactKind::Unknown
                && artifact.status != EaaArtifactStatus::RequiresReview
            {
                return Err(EaaArtifactInventoryError::UnknownArtifactNotUnderReview {
                    artifact_id: artifact.id.clone(),
                });
            }
            for (field, value) in [
                ("source", artifact.source.as_str()),
                ("context", artifact.context.as_str()),
            ] {
                if !nonempty(value) {
                    return Err(EaaArtifactInventoryError::MissingField {
                        artifact_id: artifact.id.clone(),
                        field,
                    });
                }
            }
            for requirement_id in &artifact.requirement_ids {
                if !requirements.contains(requirement_id) {
                    return Err(EaaArtifactInventoryError::UnknownRequirement {
                        artifact_id: artifact.id.clone(),
                        requirement_id: requirement_id.clone(),
                    });
                }
            }
            for control_id in &artifact.control_ids {
                if !controls.contains(control_id.as_str()) {
                    return Err(EaaArtifactInventoryError::UnknownControl {
                        artifact_id: artifact.id.clone(),
                        control_id: control_id.clone(),
                    });
                }
            }
            if !artifact.evidence.is_empty() && !has_hashed_evidence(&artifact.evidence) {
                return Err(EaaArtifactInventoryError::InvalidEvidence {
                    artifact_id: artifact.id.clone(),
                });
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EaaPublicInformationFormat {
    Written,
    Oral,
}

/// Record category whose retention treatment must be considered separately.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum EaaRetentionCategory {
    #[serde(alias = "annex_v_service_information")]
    PublicServiceInformation,
    FundamentalAlterationAssessment,
    TechnicalEvidence,
}

/// Retention treatment recorded for one information category.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EaaRetentionPolicy {
    pub category: EaaRetentionCategory,
    pub rule: EaaRetentionRule,
    /// Operator detail or the review needed to settle an individual policy.
    pub details: String,
    pub trigger: String,
    pub source: String,
    pub reviewed_by: String,
    pub reviewed_at: String,
}

/// EAA retention treatment expressed without free-form duration claims.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EaaRetentionRule {
    WhileServiceAvailable,
    FiveYearsAfterLastServiceProvision,
    ToBeDefinedByOperator,
}

/// Category of an item in the operator's product inventory for Annex I, Section III(a).
/// This classification distinguishes the nature of the item; it does not infer
/// applicability, exemption, or conformity of any requirement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EaaProductCategory {
    Product,
    Service,
    Document,
    Content,
    Unknown,
}

fn default_product_outcome() -> EaaTechnicalOutcome {
    EaaTechnicalOutcome::RequiresReview
}

/// Human review snapshot for one product inventory item.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EaaProductReview {
    /// Model/version that was reviewed by a human.
    pub model_version: String,
    pub reviewed_by: String,
    pub reviewed_at: String,
}

/// Structured operator inventory entry for a product (or service, document, content)
/// used to deliver the service, as required by Annex I, Section III(a).
///
/// This record captures provenance and evidence only. It does not evaluate
/// product accessibility, establish applicability, or assert conformity.
/// Missing evidence, version, or owner blocks completeness for the affected
/// requirement and must be resolved by human review before the dossier passes
/// the readiness gate. A product version change requires fresh human review.
/// Non-observable items remain visible with outcome RequiresReview.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EaaProductInventoryItem {
    /// Classification of the item; does not imply applicability or conformity.
    pub category: EaaProductCategory,
    /// Supplier or vendor of the item.
    pub supplier: String,
    /// Model and/or version identifier. A change in this field requires
    /// fresh human review for the associated requirement.
    pub model_version: String,
    /// Date on which this version was recorded by the operator (YYYY-MM-DD).
    #[serde(default)]
    pub version_observed_at: String,
    /// Role or functions this item fulfills in delivering the service.
    pub role_functions: String,
    /// Person or team responsible for this inventory entry.
    pub owner: String,
    /// Provenance description (e.g., contract reference, procurement record).
    pub provenance: String,
    /// Technical observation state; `RequiresReview` is explicit and never
    /// inferred from the category.
    #[serde(default = "default_product_outcome")]
    pub outcome: EaaTechnicalOutcome,
    /// Snapshot proving which version received the last human review.
    #[serde(default)]
    pub review: Option<EaaProductReview>,
    /// Hashed evidence references (sha256:<digest>:<artifact_id>) supporting
    /// this entry. Must not be empty; each reference is verified against the
    /// dossier archive at readiness check time.
    pub evidence: Vec<String>,
    /// Service function identifiers this item supports (free-text, for traceability).
    #[serde(default)]
    pub linked_service_functions: Vec<String>,
    /// Artifact identifiers this entry links to (e.g., evidence artifact IDs).
    #[serde(default)]
    pub linked_artifacts: Vec<String>,
    /// Annex I, Section III(a) crosswalk row identifiers this entry maps to,
    /// only through existing profile/crosswalk mappings.
    #[serde(default)]
    pub linked_iiia_mappings: Vec<String>,
}

/// A concrete reason the dossier is not ready for export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EaaReadinessIssue(pub String);

/// Dedicated conservative gate for EAA dossier export readiness.
pub struct EaaReadinessGate;

impl EaaReadinessGate {
    /// Check dossier completeness against the selected profile requirements.
    ///
    /// This gate does not establish legal validity or authorize a legal claim.
    pub fn check(profile: &EaaProfile, dossier: &EaaDossier) -> Result<(), Vec<EaaReadinessIssue>> {
        let mut issues = Vec::new();
        if let Err(error) = profile.validate_for_technical_dossier() {
            issues.push(EaaReadinessIssue(error.to_string()));
        }
        if let Err(error) = dossier.artifact_inventory.validate(profile) {
            issues.push(EaaReadinessIssue(error.to_string()));
        }
        for artifact in &dossier.artifact_inventory.artifacts {
            if artifact.applicability == EaaApplicabilityStatus::ToEstablish {
                issues.push(EaaReadinessIssue(format!(
                    "artifact {} applicability unreviewed",
                    artifact.id
                )));
            }
            if !has_nonblank(&artifact.requirement_ids) || !has_nonblank(&artifact.control_ids) {
                issues.push(EaaReadinessIssue(format!(
                    "artifact {} mapping incomplete",
                    artifact.id
                )));
            }
            if matches!(
                artifact.status,
                EaaArtifactStatus::Declared
                    | EaaArtifactStatus::Observed
                    | EaaArtifactStatus::Unsupported
                    | EaaArtifactStatus::InspectionFailed
                    | EaaArtifactStatus::RequiresReview
            ) {
                issues.push(EaaReadinessIssue(format!(
                    "artifact {} is not ready: {:?}",
                    artifact.id, artifact.status
                )));
            }
        }
        for (field, value) in [
            ("service_id", dossier.service_id.as_str()),
            ("profile_id", dossier.profile_id.as_str()),
            ("profile_version", dossier.profile_version.as_str()),
            ("reference_version", dossier.reference_version.as_str()),
            ("lever_reference", dossier.lever_reference.as_str()),
            ("lever_version", dossier.lever_version.as_str()),
            ("lever_reviewed_at", dossier.lever_reviewed_at.as_str()),
            ("assessed_at", dossier.assessed_at.as_str()),
        ] {
            if !nonempty(value) {
                issues.push(EaaReadinessIssue(format!("dossier {field} missing")));
            }
        }
        if dossier.profile_id != profile.profile.id.to_string() {
            issues.push(EaaReadinessIssue(
                "dossier profile_id does not match profile".into(),
            ));
        }
        if dossier.profile_version != profile.profile.version {
            issues.push(EaaReadinessIssue(
                "dossier profile_version does not match profile".into(),
            ));
        }
        if !has_nonblank(&dossier.limitations) {
            issues.push(EaaReadinessIssue("dossier limitations missing".into()));
        }
        if dossier.conclusion
            != conclusion_du_dossier(profile, &dossier.assessed_at, &dossier.requirements)
        {
            issues.push(EaaReadinessIssue(
                "dossier conclusion does not match the generated proposal".into(),
            ));
        }
        let review_present = dossier
            .applicability_review
            .as_ref()
            .is_some_and(applicability_complete);
        if !review_present {
            issues.push(EaaReadinessIssue(
                "applicability review missing or incomplete".into(),
            ));
        }

        let profile_ids: BTreeSet<_> = profile
            .requirement
            .iter()
            .map(|requirement| requirement.id.to_string())
            .collect();
        let mut dossier_ids = BTreeSet::new();
        for record in &dossier.requirements {
            if !profile_ids.contains(&record.requirement_id) {
                issues.push(EaaReadinessIssue(format!(
                    "unknown requirement {} in dossier",
                    record.requirement_id
                )));
            }
            if !dossier_ids.insert(record.requirement_id.as_str()) {
                issues.push(EaaReadinessIssue(format!(
                    "duplicate requirement {} in dossier",
                    record.requirement_id
                )));
            }
        }

        for requirement in &profile.requirement {
            let id = requirement.id.to_string();
            let Some(record) = dossier
                .requirements
                .iter()
                .find(|row| row.requirement_id == id)
            else {
                issues.push(EaaReadinessIssue(format!(
                    "requirement {id} missing from dossier"
                )));
                continue;
            };

            if requirement.technical_mapping_status != "complete"
                || requirement.classification == EaaRequirementClassification::Unclassified
                || !has_nonblank(&requirement.technical_mapping_references)
                || record.mapping_status != "complete"
                || !has_nonblank(&record.mapping_references)
            {
                issues.push(EaaReadinessIssue(format!(
                    "requirement {id} mapping incomplete"
                )));
            }

            let Some(applicability) = record.applicability.as_ref() else {
                issues.push(EaaReadinessIssue(format!(
                    "requirement {id} applicability unreviewed"
                )));
                continue;
            };
            if !applicability_complete(applicability) {
                issues.push(EaaReadinessIssue(format!(
                    "requirement {id} applicability review incomplete"
                )));
                continue;
            }
            if !review_present {
                continue;
            }
            let measurement_complete = |measurement: &EaaMeasurement| {
                nonempty(&measurement.finding)
                    && nonempty(&measurement.method)
                    && nonempty(&measurement.measured_at)
                    && has_hashed_evidence(&measurement.evidence)
                    && measurement.outcome != EaaTechnicalOutcome::RequiresReview
            };
            if record
                .measurement
                .as_ref()
                .is_some_and(|measurement| !measurement_complete(measurement))
            {
                issues.push(EaaReadinessIssue(format!(
                    "requirement {id} includes an incomplete measurement"
                )));
            }
            if applicability.status == EaaApplicabilityStatus::Applicable
                && requirement.classification != EaaRequirementClassification::OutOfEngine
                && !record
                    .measurement
                    .as_ref()
                    .is_some_and(measurement_complete)
            {
                issues.push(EaaReadinessIssue(format!(
                    "applicable requirement {id} lacks measurement or evidence"
                )));
            }
            if let Some(exception) = &record.exception {
                if !nonempty(&exception.rationale)
                    || !has_hashed_evidence(&exception.evidence)
                    || !nonempty(&exception.reviewed_by)
                    || !nonempty(&exception.reviewed_at)
                {
                    issues.push(EaaReadinessIssue(format!(
                        "requirement {id} exception lacks evidence or review"
                    )));
                }
            }
        }

        for required in &profile.profile.dossier_information.annex_v.required_content {
            if !dossier
                .annex_v_information
                .iter()
                .any(|item| item.topic == *required)
            {
                issues.push(EaaReadinessIssue(format!(
                    "Annex V information missing or incomplete: {required}"
                )));
            }
        }
        for (index, information) in dossier.annex_v_information.iter().enumerate() {
            if !nonempty(&information.topic)
                || !nonempty(&information.content)
                || !nonempty(&information.source)
                || !nonempty(&information.recorded_at)
            {
                issues.push(EaaReadinessIssue(format!(
                    "Annex V information missing or incomplete: {}",
                    information.topic
                )));
            }
            let contains_evidence_reference =
                information.source.contains("; page=") || information.source.contains("; probe=");
            if contains_evidence_reference {
                let mut pages = Vec::new();
                let mut probes = Vec::new();
                for part in information.source.split("; ") {
                    if let Some(reference) = part.strip_prefix("page=") {
                        pages.push(reference);
                    } else if let Some(reference) = part.strip_prefix("probe=") {
                        probes.push(reference);
                    }
                }
                let valid_references = match (pages.as_slice(), probes.as_slice()) {
                    ([page], [probe]) => {
                        has_hashed_evidence(&[(*page).to_owned(), (*probe).to_owned()])
                    }
                    _ => false,
                };
                if !valid_references {
                    issues.push(EaaReadinessIssue(format!(
                        "service-information observation {index} has incomplete evidence"
                    )));
                }
            }
        }
        for format in [
            EaaPublicInformationFormat::Written,
            EaaPublicInformationFormat::Oral,
        ] {
            let mut entries = dossier
                .public_information
                .iter()
                .filter(|item| item.format == format)
                .peekable();
            if entries.peek().is_none()
                || !entries.all(|information| {
                    nonempty(&information.content)
                        && nonempty(&information.accessibility)
                        && nonempty(&information.source)
                        && nonempty(&information.recorded_at)
                        && has_hashed_evidence(&information.evidence)
                })
            {
                issues.push(EaaReadinessIssue(format!(
                    "public service information missing or incomplete: {format:?}"
                )));
            }
        }
        for (index, document) in dossier.document_observations.iter().enumerate() {
            let source_url_hash_valid = document.source_url_sha256.len() == 64
                && document
                    .source_url_sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit());
            let source_page_ref_valid =
                has_hashed_evidence(std::slice::from_ref(&document.source_page_evidence));
            let document_ref_valid = document
                .document_evidence
                .as_ref()
                .is_some_and(|reference| has_hashed_evidence(std::slice::from_ref(reference)));
            let probe_ref_valid = document
                .probe_evidence
                .as_ref()
                .is_some_and(|reference| has_hashed_evidence(std::slice::from_ref(reference)));
            let has_error = document.inspection_error.as_deref().is_some_and(nonempty);
            let result_is_recorded = match (
                document.document_evidence.is_some(),
                document.probe_evidence.is_some(),
                has_error,
            ) {
                (true, true, false) => document_ref_valid && probe_ref_valid,
                (true, false, true) => document_ref_valid,
                (false, false, true) => true,
                _ => false,
            };
            if !source_url_hash_valid || !source_page_ref_valid || !result_is_recorded {
                issues.push(EaaReadinessIssue(format!(
                    "public document observation {index} has incomplete evidence"
                )));
            }
        }
        let required_retention_categories = [
            EaaRetentionCategory::PublicServiceInformation,
            EaaRetentionCategory::FundamentalAlterationAssessment,
            EaaRetentionCategory::TechnicalEvidence,
        ];
        let mut retention_categories = BTreeSet::new();
        for policy in &dossier.retention_policies {
            if !retention_categories.insert(policy.category) {
                issues.push(EaaReadinessIssue(format!(
                    "duplicate retention policy for {:?}",
                    policy.category
                )));
            }
            let rule_matches_category = matches!(
                (policy.category, policy.rule),
                (
                    EaaRetentionCategory::PublicServiceInformation,
                    EaaRetentionRule::WhileServiceAvailable
                ) | (
                    EaaRetentionCategory::FundamentalAlterationAssessment,
                    EaaRetentionRule::FiveYearsAfterLastServiceProvision
                ) | (
                    EaaRetentionCategory::TechnicalEvidence,
                    EaaRetentionRule::ToBeDefinedByOperator
                )
            );
            if !rule_matches_category {
                issues.push(EaaReadinessIssue(format!(
                    "retention rule does not match {:?}",
                    policy.category
                )));
            }
            if !nonempty(&policy.details)
                || !nonempty(&policy.trigger)
                || !nonempty(&policy.source)
                || !nonempty(&policy.reviewed_by)
                || !nonempty(&policy.reviewed_at)
            {
                issues.push(EaaReadinessIssue(format!(
                    "retention policy for {:?} is incomplete",
                    policy.category
                )));
            }
        }
        for category in required_retention_categories {
            if !retention_categories.contains(&category) {
                issues.push(EaaReadinessIssue(format!(
                    "retention policy missing for {category:?}"
                )));
            }
        }

        // Validate product inventory for Annex I, Section III(a)
        // Only required when the profile includes eaa:annex-i-iii-a AND allows technical dossier output
        if profile.profile.dossier_output_allowed
            && profile
                .requirement
                .iter()
                .any(|r| r.id.to_string() == "eaa:annex-i-iii-a")
        {
            let iii_a_requirement = profile
                .requirement
                .iter()
                .find(|r| r.id.to_string() == "eaa:annex-i-iii-a")
                .expect("eaa:annex-i-iii-a is in profile");

            // Check if requirement is applicable or out-of-engine
            let iii_a_applicable = dossier
                .requirements
                .iter()
                .find(|r| r.requirement_id == "eaa:annex-i-iii-a")
                .and_then(|r| r.applicability.as_ref())
                .map(|a| a.status == EaaApplicabilityStatus::Applicable)
                .unwrap_or(false);

            let iii_a_out_of_engine =
                iii_a_requirement.classification == EaaRequirementClassification::OutOfEngine;

            // If applicable or out-of-engine, product inventory must be present and complete
            if iii_a_applicable || iii_a_out_of_engine {
                if dossier.product_inventory.is_empty() {
                    issues.push(EaaReadinessIssue(
                        "product inventory missing for requirement eaa:annex-i-iii-a".into(),
                    ));
                } else {
                    for (index, item) in dossier.product_inventory.iter().enumerate() {
                        // All fields must be non-empty
                        if !nonempty(&item.supplier) {
                            issues.push(EaaReadinessIssue(format!(
                                "product inventory item {index} missing supplier"
                            )));
                        }
                        if !nonempty(&item.model_version) {
                            issues.push(EaaReadinessIssue(format!(
                                "product inventory item {index} missing model_version"
                            )));
                        }
                        if !nonempty(&item.role_functions) {
                            issues.push(EaaReadinessIssue(format!(
                                "product inventory item {index} missing role_functions"
                            )));
                        }
                        if !nonempty(&item.owner) {
                            issues.push(EaaReadinessIssue(format!(
                                "product inventory item {index} missing owner"
                            )));
                        }
                        if !nonempty(&item.provenance) {
                            issues.push(EaaReadinessIssue(format!(
                                "product inventory item {index} missing provenance"
                            )));
                        }
                        // Evidence must be non-empty and all entries must be valid hashed references
                        if item.evidence.is_empty() || !has_hashed_evidence(&item.evidence) {
                            issues.push(EaaReadinessIssue(format!(
                                "product inventory item {index} missing or invalid hashed evidence"
                            )));
                        }
                        if item.outcome == EaaTechnicalOutcome::RequiresReview {
                            issues.push(EaaReadinessIssue(format!(
                                "product inventory item {index} requires human review"
                            )));
                        }
                        if item.category == EaaProductCategory::Unknown
                            && item.outcome != EaaTechnicalOutcome::RequiresReview
                        {
                            issues.push(EaaReadinessIssue(format!(
                                "product inventory item {index} unknown category must remain RequiresReview"
                            )));
                        }
                        if let Some(review) = item.review.as_ref() {
                            if !nonempty(&review.model_version)
                                || !nonempty(&review.reviewed_by)
                                || !nonempty(&review.reviewed_at)
                            {
                                issues.push(EaaReadinessIssue(format!(
                                    "product inventory item {index} human review is incomplete"
                                )));
                            } else if review.model_version != item.model_version {
                                issues.push(EaaReadinessIssue(format!(
                                    "product inventory item {index} model_version changed; fresh human review required"
                                )));
                            } else if chrono::NaiveDate::parse_from_str(
                                &item.version_observed_at,
                                "%Y-%m-%d",
                            )
                            .ok()
                            .zip(
                                chrono::NaiveDate::parse_from_str(&review.reviewed_at, "%Y-%m-%d")
                                    .ok(),
                            )
                            .is_none_or(|(observed, reviewed)| reviewed < observed)
                            {
                                issues.push(EaaReadinessIssue(format!(
                                    "product inventory item {index} version observation requires a valid date and a review on or after it"
                                )));
                            }
                        } else {
                            issues.push(EaaReadinessIssue(format!(
                                "product inventory item {index} missing human review"
                            )));
                        }
                        if item.linked_service_functions.is_empty() {
                            issues.push(EaaReadinessIssue(format!(
                                "product inventory item {index} missing linked service function"
                            )));
                        }
                        if item.linked_artifacts.is_empty() {
                            issues.push(EaaReadinessIssue(format!(
                                "product inventory item {index} missing linked artifact"
                            )));
                        }
                        let artifact_ids: BTreeSet<_> = dossier
                            .artifact_inventory
                            .artifacts
                            .iter()
                            .map(|artifact| artifact.id.as_str())
                            .collect();
                        for artifact in &item.linked_artifacts {
                            if !artifact_ids.contains(artifact.as_str()) {
                                issues.push(EaaReadinessIssue(format!(
                                    "product inventory item {index} links unknown artifact {artifact}"
                                )));
                            }
                        }
                        // III(a) links must resolve to the selected profile crosswalk.
                        let iii_a_mapping_exists = profile
                            .technical_crosswalk
                            .as_ref()
                            .is_some_and(|crosswalk| {
                                crosswalk
                                    .requirement
                                    .iter()
                                    .any(|mapping| mapping.id.to_string() == "eaa:annex-i-iii-a")
                            });
                        if item.linked_iiia_mappings.is_empty() {
                            issues.push(EaaReadinessIssue(format!(
                                "product inventory item {index} missing linked III(a) mapping"
                            )));
                        }
                        for mapping in &item.linked_iiia_mappings {
                            if !nonempty(mapping)
                                || mapping != "eaa:annex-i-iii-a"
                                || !iii_a_mapping_exists
                            {
                                issues.push(EaaReadinessIssue(format!(
                                    "product inventory item {index} has invalid linked III(a) mapping {mapping}"
                                )));
                            }
                        }
                        // Linked service functions must not contain blank identifiers.
                        for func in &item.linked_service_functions {
                            if !nonempty(func) {
                                issues.push(EaaReadinessIssue(format!(
                                    "product inventory item {index} has empty linked_service_function"
                                )));
                            }
                        }
                        for artifact in &item.linked_artifacts {
                            if !nonempty(artifact) {
                                issues.push(EaaReadinessIssue(format!(
                                    "product inventory item {index} has empty linked_artifact"
                                )));
                            }
                        }
                    }
                }
            }
        }

        if issues.is_empty() {
            Ok(())
        } else {
            Err(issues)
        }
    }
}

/// Render a locally stored EAA dossier as semantic HTML after the readiness gate passes.
///
/// The output records technical inputs only and contains no compliance or legal conclusion.
///
/// # Errors
///
/// Returns an input error when the dossier is not ready for export.
pub fn render_eaa_dossier_html(
    profile: &EaaProfile,
    dossier: &EaaDossier,
) -> Result<String, crate::ReportError> {
    EaaReadinessGate::check(profile, dossier)
        .map_err(|issues| crate::ReportError::invalid_input(format_readiness_issues(&issues)))?;
    Ok(eaa_dossier_html(profile, dossier))
}

/// Render an explicitly labelled, non-opposable preview of an EAA dossier.
///
/// Unlike [`render_eaa_dossier_html`], this preview remains available while the dossier is
/// incomplete. It lists the readiness actions and never changes the final export gate.
pub fn render_eaa_dossier_html_preview(profile: &EaaProfile, dossier: &EaaDossier) -> String {
    let issues = EaaReadinessGate::check(profile, dossier)
        .err()
        .unwrap_or_default();
    eaa_dossier_html_with_preview(profile, dossier, &issues, true)
}

fn eaa_dossier_html(profile: &EaaProfile, dossier: &EaaDossier) -> String {
    eaa_dossier_html_with_preview(profile, dossier, &[], false)
}

fn eaa_dossier_html_with_preview(
    profile: &EaaProfile,
    dossier: &EaaDossier,
    preview_issues: &[EaaReadinessIssue],
    is_preview: bool,
) -> String {
    // The `@page` margin box repeats the mark on every printed page.
    let mut html = format!(
        "<!doctype html><html lang=\"fr\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Dossier technique EAA</title><style>@page{{@bottom-center{{content:\"{MENTION_NON_OPPOSABLE}\"}}}}</style></head><body><main><h1>Dossier technique EAA</h1><section aria-labelledby=\"conclusion\"><h2 id=\"conclusion\">{MENTION_NON_OPPOSABLE}</h2><p>{}</p></section>",
        escape_html(&dossier.conclusion.resume())
    );
    if is_preview {
        html.push_str("<section aria-labelledby=\"draft-preview\"><h2 id=\"draft-preview\">Aperçu de travail non opposable</h2><p>Ce rendu est un aperçu de travail; il ne peut pas remplacer le dossier final ni être exporté comme tel.</p><ul>");
        for issue in preview_issues {
            html.push_str("<li>Action à traiter : ");
            html.push_str(&escape_html(&issue.0));
            html.push_str("</li>");
        }
        if preview_issues.is_empty() {
            html.push_str("<li>Aucune action de readiness en attente.</li>");
        }
        html.push_str("</ul></section>");
    }
    html.push_str("<p>Service : ");
    html.push_str(&escape_html(&dossier.service_id));
    html.push_str("</p><p>Profil : ");
    html.push_str(&escape_html(&dossier.profile_id));
    html.push_str(" (version ");
    html.push_str(&escape_html(&dossier.profile_version));
    html.push_str("). Référentiel : ");
    html.push_str(&escape_html(&dossier.reference_version));
    html.push_str(". Levier enregistré : ");
    html.push_str(&escape_html(&dossier.lever_reference));
    html.push_str(" (version ");
    html.push_str(&escape_html(&dossier.lever_version));
    html.push_str(", revue déclarée le ");
    html.push_str(&escape_html(&dossier.lever_reviewed_at));
    html.push(')');
    html.push_str(". Date de mesure : ");
    html.push_str(&escape_html(&dossier.assessed_at));
    html.push_str(".</p><section aria-labelledby=\"applicability\"><h2 id=\"applicability\">Revue d’applicabilité</h2>");
    render_applicability_html(&mut html, dossier.applicability_review.as_ref());
    html.push_str("</section><section aria-labelledby=\"requirements\"><h2 id=\"requirements\">Exigences et mesures techniques</h2>");
    for record in &dossier.requirements {
        let Some(requirement) = profile
            .requirement
            .iter()
            .find(|requirement| requirement.id.to_string() == record.requirement_id)
        else {
            continue;
        };
        html.push_str("<section><h3>Exigence <code>");
        html.push_str(&escape_html(&record.requirement_id));
        html.push_str("</code></h3>");
        render_applicability_html(&mut html, record.applicability.as_ref());
        html.push_str("<p>Références de mapping technique : ");
        render_values_html(&mut html, &record.mapping_references);
        html.push_str("</p><p>Informations de mapping du référentiel : ");
        html.push_str(&escape_html(&requirement.technical_mapping_status));
        if let Some(references) = crosswalk_reference_text(profile, &record.requirement_id) {
            html.push_str("</p><p>Références normatives détaillées : ");
            html.push_str(&escape_html(&references));
        }
        html.push_str("</p><p>Contrôles métier déclarés (non exécutés par leur seule présence) : ");
        render_values_html(&mut html, &requirement.existing_controls);
        html.push_str("</p><p>Classement et résultat des contrôles : ");
        html.push_str(requirement.classification.as_str());
        html.push_str(" — ");
        html.push_str(coverage_label(coverage_status(
            requirement.classification,
            record,
        )));
        html.push_str(".</p>");
        if let Some(measurement) = &record.measurement {
            html.push_str("<h4>Observation technique</h4><p>");
            html.push_str(&escape_html(&measurement.finding));
            html.push_str("</p><p>Méthode et date : ");
            html.push_str(&escape_html(&measurement.method));
            html.push_str(" — ");
            html.push_str(&escape_html(&measurement.measured_at));
            html.push_str(".</p><p>Références des éléments de preuve : ");
            render_values_html(&mut html, &measurement.evidence);
            html.push_str("</p>");
            render_list_html(&mut html, "Limites de la mesure", &measurement.limitations);
        }
        if let Some(exception) = &record.exception {
            html.push_str("<h4>Informations d’exception communiquées</h4><p>Aucune décision n’est formulée.</p><p>Motif communiqué : ");
            html.push_str(&escape_html(&exception.rationale));
            html.push_str(". Références de preuve : ");
            render_values_html(&mut html, &exception.evidence);
            html.push_str(". Revue enregistrée par ");
            html.push_str(&escape_html(&exception.reviewed_by));
            html.push_str(" le ");
            html.push_str(&escape_html(&exception.reviewed_at));
            html.push_str(".</p>");
        }
        html.push_str("</section>");
    }
    render_list_html(&mut html, "Limites du dossier", &dossier.limitations);
    html.push_str("</section><section aria-labelledby=\"annex-v\"><h2 id=\"annex-v\">Informations distinctes relatives à l’annexe V</h2>");
    for item in &dossier.annex_v_information {
        html.push_str("<section><h3>");
        html.push_str(&escape_html(&item.topic));
        html.push_str("</h3><p>");
        html.push_str(&escape_html(&item.content));
        html.push_str("</p><p>Source : ");
        html.push_str(&escape_html(&item.source));
        html.push_str(". Enregistré le ");
        html.push_str(&escape_html(&item.recorded_at));
        html.push_str(".</p></section>");
    }
    html.push_str("</section><section aria-labelledby=\"public-information\"><h2 id=\"public-information\">Information publique sur le service</h2>");
    for item in &dossier.public_information {
        let format = match item.format {
            EaaPublicInformationFormat::Written => "Écrit",
            EaaPublicInformationFormat::Oral => "Oral",
        };
        html.push_str("<section><h3>Format ");
        html.push_str(format);
        html.push_str("</h3><p>");
        html.push_str(&escape_html(&item.content));
        html.push_str("</p><p>Accessibilité déclarée : ");
        html.push_str(&escape_html(&item.accessibility));
        html.push_str(". Source : ");
        html.push_str(&escape_html(&item.source));
        html.push_str(". Enregistré le ");
        html.push_str(&escape_html(&item.recorded_at));
        html.push_str(". Références de preuve : ");
        render_values_html(&mut html, &item.evidence);
        html.push_str(".</p></section>");
    }
    html.push_str("</section><section aria-labelledby=\"artifact-inventory\"><h2 id=\"artifact-inventory\">Inventaire des artefacts</h2><ul>");
    for artifact in &dossier.artifact_inventory.artifacts {
        html.push_str("<li><strong>");
        html.push_str(&escape_html(&artifact.id));
        html.push_str("</strong> — ");
        html.push_str(artifact_kind_label(artifact.kind));
        html.push_str("; état : ");
        html.push_str(artifact_status_label(artifact.status));
        html.push_str("; applicabilité : ");
        html.push_str(applicability_label(artifact.applicability));
        html.push_str("; source : ");
        html.push_str(&escape_html(&artifact.source));
        html.push_str("; contexte : ");
        html.push_str(&escape_html(&artifact.context));
        for (label, value) in [
            ("propriétaire", artifact.owner.as_deref()),
            ("version", artifact.version.as_deref()),
            ("observé le", artifact.observed_at.as_deref()),
        ] {
            if let Some(value) = value {
                html.push_str("; ");
                html.push_str(label);
                html.push_str(" : ");
                html.push_str(&escape_html(value));
            }
        }
        html.push_str("; exigences : ");
        render_values_html(&mut html, &artifact.requirement_ids);
        html.push_str("; preuves : ");
        render_values_html(&mut html, &artifact.evidence);
        html.push_str(".</li>");
    }
    html.push_str("</ul></section><section aria-labelledby=\"public-documents\"><h2 id=\"public-documents\">Documents PDF publics observés</h2>");
    for document in &dossier.document_observations {
        html.push_str(
            "<section><h3>Observation documentaire</h3><p>Empreinte SHA-256 de l’URL source : ",
        );
        html.push_str(&escape_html(&document.source_url_sha256));
        html.push_str(". Preuve de la page échantillonnée : ");
        html.push_str(&escape_html(&document.source_page_evidence));
        if document.source_page_truncated {
            html.push_str(" (capture tronquée)");
        }
        if let Some(reference) = &document.document_evidence {
            html.push_str(". Preuve du PDF : ");
            html.push_str(&escape_html(reference));
        }
        if let Some(reference) = &document.probe_evidence {
            html.push_str(". Rapport d’observation local : ");
            html.push_str(&escape_html(reference));
        }
        if let Some(error) = &document.inspection_error {
            html.push_str(". Erreur d’inspection : ");
            html.push_str(&escape_html(error));
        }
        html.push_str(". Observations techniques uniquement; revue humaine requise.</p></section>");
    }
    html.push_str("</section>");
    html.push_str("<section aria-labelledby=\"retention\"><h2 id=\"retention\">Conservation par type d’information</h2><ul>");
    for policy in &dossier.retention_policies {
        html.push_str("<li><strong>");
        html.push_str(&escape_html(retention_category_label(policy.category)));
        html.push_str("</strong> : ");
        html.push_str(retention_rule_label(policy.rule));
        html.push_str(": ");
        html.push_str(&escape_html(&policy.details));
        html.push_str(" Déclencheur : ");
        html.push_str(&escape_html(&policy.trigger));
        html.push_str(" Source : ");
        html.push_str(&escape_html(&policy.source));
        html.push_str(". Revue : ");
        html.push_str(&escape_html(&policy.reviewed_by));
        html.push_str(" le ");
        html.push_str(&escape_html(&policy.reviewed_at));
        html.push_str(".</li>");
    }
    html.push_str("</ul></section>");

    // Product inventory (Annex I, Section III(a))
    if !dossier.product_inventory.is_empty() {
        html.push_str("<section aria-labelledby=\"product-inventory\"><h2 id=\"product-inventory\">Inventaire des produits utilisés pour fournir le service (Annexe I, Section III(a))</h2>");
        for item in &dossier.product_inventory {
            html.push_str("<section><h3>Produit : ");
            html.push_str(&escape_html(&item.supplier));
            html.push_str(" — ");
            html.push_str(&escape_html(&item.model_version));
            html.push_str("</h3>");
            html.push_str("<p>Catégorie : ");
            html.push_str(&escape_html(&format!("{:?}", item.category)));
            html.push_str("</p><p>Rôle/fonctions : ");
            html.push_str(&escape_html(&item.role_functions));
            html.push_str("</p><p>Propriétaire : ");
            html.push_str(&escape_html(&item.owner));
            html.push_str("</p><p>Provenance : ");
            html.push_str(&escape_html(&item.provenance));
            html.push_str("</p><p>Éléments de preuve : ");
            render_values_html(&mut html, &item.evidence);
            html.push_str("</p><p>Statut d'observation : ");
            html.push_str(&escape_html(&format!("{:?}", item.outcome)));
            html.push_str("</p><p>Version observée le : ");
            html.push_str(&escape_html(&item.version_observed_at));
            html.push_str(".</p>");
            if let Some(review) = &item.review {
                html.push_str("<p>Revue humaine : version ");
                html.push_str(&escape_html(&review.model_version));
                html.push_str(" — par ");
                html.push_str(&escape_html(&review.reviewed_by));
                html.push_str(" le ");
                html.push_str(&escape_html(&review.reviewed_at));
                html.push_str(".</p>");
            } else {
                html.push_str("<p>Revue humaine : non renseignée.</p>");
            }
            if !item.linked_service_functions.is_empty() {
                render_list_html(
                    &mut html,
                    "Fonctions de service liées",
                    &item.linked_service_functions,
                );
            }
            if !item.linked_artifacts.is_empty() {
                render_list_html(&mut html, "Artefacts liés", &item.linked_artifacts);
            }
            if !item.linked_iiia_mappings.is_empty() {
                render_list_html(
                    &mut html,
                    "Correspondances Annexe I Section III(a)",
                    &item.linked_iiia_mappings,
                );
            }
            html.push_str("</section>");
        }
        html.push_str("</section>");
    }

    html.push_str("</main></body></html>");
    html
}

/// Render an EAA dossier as tagged PDF/UA using the crate's validated native renderer.
///
/// `font` must be supplied from a local font source. No network access is performed.
///
/// # Errors
///
/// Returns an input error when the dossier fails the readiness gate, or a rendering error
/// when the native PDF/UA renderer rejects the font or document.
#[cfg(feature = "pdf-native")]
pub fn render_eaa_dossier_pdf(
    profile: &EaaProfile,
    dossier: &EaaDossier,
    font: &[u8],
) -> Result<Vec<u8>, crate::ReportError> {
    EaaReadinessGate::check(profile, dossier)
        .map_err(|issues| crate::ReportError::invalid_input(format_readiness_issues(&issues)))?;
    let blocks = eaa_dossier_blocks(profile, dossier);
    crate::pdf_native::render_pdf_marque(
        "Dossier technique EAA",
        "fr",
        &blocks,
        font,
        Some(MENTION_NON_OPPOSABLE),
    )
}

/// Render an explicitly labelled, non-opposable PDF preview of an EAA dossier.
///
/// The preview includes readiness actions for incomplete items and does not bypass the final
/// archive/export gate.
#[cfg(feature = "pdf-native")]
pub fn render_eaa_dossier_pdf_preview(
    profile: &EaaProfile,
    dossier: &EaaDossier,
    font: &[u8],
) -> Result<Vec<u8>, crate::ReportError> {
    let issues = EaaReadinessGate::check(profile, dossier)
        .err()
        .unwrap_or_default();
    let blocks = eaa_dossier_blocks_with_preview(profile, dossier, &issues, true);
    crate::pdf_native::render_pdf_marque(
        "Aperçu de travail du dossier EAA — non opposable",
        "fr",
        &blocks,
        font,
        Some(MENTION_NON_OPPOSABLE),
    )
}

#[cfg(feature = "pdf-native")]
fn eaa_dossier_blocks(profile: &EaaProfile, dossier: &EaaDossier) -> Vec<crate::pdf_native::Block> {
    eaa_dossier_blocks_with_preview(profile, dossier, &[], false)
}

#[cfg(feature = "pdf-native")]
fn eaa_dossier_blocks_with_preview(
    profile: &EaaProfile,
    dossier: &EaaDossier,
    preview_issues: &[EaaReadinessIssue],
    is_preview: bool,
) -> Vec<crate::pdf_native::Block> {
    use crate::pdf_native::Block;

    let mut blocks = vec![
        Block::Title("Dossier technique EAA".into()),
        Block::Heading(2, MENTION_NON_OPPOSABLE.into()),
        Block::Paragraph(dossier.conclusion.resume()),
        Block::Paragraph(format!("Service : {}.", dossier.service_id)),
        Block::Paragraph(format!(
            "Profil : {} (version {}). Référentiel : {}. Levier enregistré : {} (version {}, revue déclarée le {}). Date de mesure : {}.",
            dossier.profile_id,
            dossier.profile_version,
            dossier.reference_version,
            dossier.lever_reference,
            dossier.lever_version,
            dossier.lever_reviewed_at,
            dossier.assessed_at
        )),
        Block::Heading(2, "Revue d’applicabilité".into()),
    ];
    if is_preview {
        blocks.insert(
            1,
            Block::Heading(2, "Aperçu de travail non opposable".into()),
        );
        blocks.insert(
            2,
            Block::Paragraph(
                "Ce rendu est un aperçu de travail; il ne peut pas remplacer le dossier final ni être exporté comme tel."
                    .into(),
            ),
        );
        if preview_issues.is_empty() {
            blocks.insert(
                3,
                Block::Paragraph("Aucune action de readiness en attente.".into()),
            );
        } else {
            for (index, issue) in preview_issues.iter().enumerate() {
                blocks.insert(
                    3 + index,
                    Block::Paragraph(format!("Action à traiter : {}", issue.0)),
                );
            }
        }
    }
    push_applicability_blocks(&mut blocks, dossier.applicability_review.as_ref());
    blocks.push(Block::Heading(2, "Exigences et mesures techniques".into()));
    for record in &dossier.requirements {
        let Some(requirement) = profile
            .requirement
            .iter()
            .find(|requirement| requirement.id.to_string() == record.requirement_id)
        else {
            continue;
        };
        blocks.push(Block::Heading(
            3,
            format!("Exigence {}", record.requirement_id),
        ));
        push_applicability_blocks(&mut blocks, record.applicability.as_ref());
        blocks.push(Block::Paragraph(format!(
            "Références de mapping technique : {}. Contrôles métier déclarés (non exécutés par leur seule présence) : {}. Informations de mapping du référentiel : {}. Classement et résultat des contrôles : {} — {}.",
            record.mapping_references.join(", "),
            requirement.existing_controls.join(", "),
            requirement.technical_mapping_status,
            requirement.classification.as_str(),
            coverage_label(coverage_status(requirement.classification, record))
        )));
        if let Some(references) = crosswalk_reference_text(profile, &record.requirement_id) {
            blocks.push(Block::Paragraph(format!(
                "Références normatives détaillées : {references}"
            )));
        }
        if let Some(measurement) = &record.measurement {
            blocks.push(Block::Heading(4, "Observation technique".into()));
            blocks.push(Block::Paragraph(measurement.finding.clone()));
            blocks.push(Block::Paragraph(format!(
                "Méthode : {}. Mesuré le {}. Références des éléments de preuve : {}.",
                measurement.method,
                measurement.measured_at,
                measurement.evidence.join(", ")
            )));
            push_list_blocks(
                &mut blocks,
                4,
                "Limites de la mesure",
                &measurement.limitations,
            );
        }
        if let Some(exception) = &record.exception {
            blocks.push(Block::Heading(
                4,
                "Informations d’exception communiquées".into(),
            ));
            blocks.push(Block::Paragraph("Aucune décision n’est formulée.".into()));
            blocks.push(Block::Paragraph(format!(
                "Motif communiqué : {}. Références de preuve : {}. Revue enregistrée par {} le {}.",
                exception.rationale,
                exception.evidence.join(", "),
                exception.reviewed_by,
                exception.reviewed_at
            )));
        }
    }
    push_list_blocks(&mut blocks, 3, "Limites du dossier", &dossier.limitations);
    blocks.push(Block::Heading(
        2,
        "Informations distinctes relatives à l’annexe V".into(),
    ));
    for item in &dossier.annex_v_information {
        blocks.push(Block::Heading(3, item.topic.clone()));
        blocks.push(Block::Paragraph(item.content.clone()));
        blocks.push(Block::Paragraph(format!(
            "Source : {}. Enregistré le {}.",
            item.source, item.recorded_at
        )));
    }
    blocks.push(Block::Heading(
        2,
        "Information publique sur le service".into(),
    ));
    for item in &dossier.public_information {
        let format = match item.format {
            EaaPublicInformationFormat::Written => "Écrit",
            EaaPublicInformationFormat::Oral => "Oral",
        };
        blocks.push(Block::Heading(3, format.into()));
        blocks.push(Block::Paragraph(item.content.clone()));
        blocks.push(Block::Paragraph(format!(
            "Accessibilité déclarée : {}. Source : {}. Enregistré le {}. Références de preuve : {}.",
            item.accessibility,
            item.source,
            item.recorded_at,
            item.evidence.join(", ")
        )));
    }
    blocks.push(Block::Heading(2, "Inventaire des artefacts".into()));
    for artifact in &dossier.artifact_inventory.artifacts {
        blocks.push(Block::Heading(3, artifact.id.clone()));
        blocks.push(Block::Paragraph(format!(
            "Type : {}. État : {}. Applicabilité : {}. Source : {}. Contexte : {}. Propriétaire : {}. Version : {}. Observé le : {}. Exigences : {}. Contrôles : {}. Preuves : {}. Limites : {}.",
            artifact_kind_label(artifact.kind),
            artifact_status_label(artifact.status),
            applicability_label(artifact.applicability),
            artifact.source,
            artifact.context,
            artifact.owner.as_deref().unwrap_or("non renseigné"),
            artifact.version.as_deref().unwrap_or("non renseignée"),
            artifact.observed_at.as_deref().unwrap_or("non renseignée"),
            artifact.requirement_ids.join(", "),
            artifact.control_ids.join(", "),
            artifact.evidence.join(", "),
            artifact.limitations.join("; ")
        )));
    }
    blocks.push(Block::Heading(2, "Documents PDF publics observés".into()));
    for document in &dossier.document_observations {
        blocks.push(Block::Heading(3, "Observation documentaire".into()));
        let mut references = vec![
            format!("Empreinte URL source : {}", document.source_url_sha256),
            format!("Preuve page source : {}", document.source_page_evidence),
        ];
        if document.source_page_truncated {
            references.push("Capture de la page source tronquée".into());
        }
        if let Some(reference) = &document.document_evidence {
            references.push(format!("Preuve PDF : {reference}"));
        }
        if let Some(reference) = &document.probe_evidence {
            references.push(format!("Rapport d’observation local : {reference}"));
        }
        if let Some(error) = &document.inspection_error {
            references.push(format!("Erreur d’inspection : {error}"));
        }
        references.push("Observations techniques uniquement; revue humaine requise.".into());
        blocks.push(Block::Paragraph(references.join(". ")));
    }
    blocks.push(Block::Heading(
        2,
        "Conservation par type d’information".into(),
    ));
    for policy in &dossier.retention_policies {
        blocks.push(Block::Heading(
            3,
            retention_category_label(policy.category).into(),
        ));
        blocks.push(Block::Paragraph(format!(
            "{} : {}. Déclencheur : {}. Source : {}. Revue : {} le {}.",
            retention_rule_label(policy.rule),
            policy.details,
            policy.trigger,
            policy.source,
            policy.reviewed_by,
            policy.reviewed_at
        )));
    }

    // Product inventory (Annex I, Section III(a))
    if !dossier.product_inventory.is_empty() {
        blocks.push(Block::Heading(
            2,
            "Inventaire des produits utilisés pour fournir le service (Annexe I, Section III(a))"
                .into(),
        ));
        for item in &dossier.product_inventory {
            blocks.push(Block::Heading(
                3,
                format!("{} — {}", item.supplier, item.model_version),
            ));
            blocks.push(Block::Paragraph(format!("Catégorie : {:?}", item.category)));
            blocks.push(Block::Paragraph(format!(
                "Rôle/fonctions : {}",
                item.role_functions
            )));
            blocks.push(Block::Paragraph(format!("Propriétaire : {}", item.owner)));
            blocks.push(Block::Paragraph(format!(
                "Provenance : {}",
                item.provenance
            )));
            blocks.push(Block::Paragraph(format!(
                "Éléments de preuve : {}",
                item.evidence.join(", ")
            )));
            blocks.push(Block::Paragraph(format!(
                "Statut d'observation : {:?}",
                item.outcome
            )));
            blocks.push(Block::Paragraph(format!(
                "Version observée le : {}.",
                item.version_observed_at
            )));
            if let Some(review) = &item.review {
                blocks.push(Block::Paragraph(format!(
                    "Revue humaine : version {} — par {} le {}.",
                    review.model_version, review.reviewed_by, review.reviewed_at
                )));
            } else {
                blocks.push(Block::Paragraph("Revue humaine : non renseignée.".into()));
            }
            if !item.linked_service_functions.is_empty() {
                push_list_blocks(
                    &mut blocks,
                    4,
                    "Fonctions de service liées",
                    &item.linked_service_functions,
                );
            }
            if !item.linked_artifacts.is_empty() {
                push_list_blocks(&mut blocks, 4, "Artefacts liés", &item.linked_artifacts);
            }
            if !item.linked_iiia_mappings.is_empty() {
                push_list_blocks(
                    &mut blocks,
                    4,
                    "Correspondances Annexe I Section III(a)",
                    &item.linked_iiia_mappings,
                );
            }
        }
    }

    blocks
}

fn retention_category_label(category: EaaRetentionCategory) -> &'static str {
    match category {
        EaaRetentionCategory::PublicServiceInformation => {
            "Informations publiques sur le service (dont annexe V)"
        }
        EaaRetentionCategory::FundamentalAlterationAssessment => {
            "Évaluation de modification fondamentale ou charge disproportionnée"
        }
        EaaRetentionCategory::TechnicalEvidence => "Mesures et preuves techniques",
    }
}

fn retention_rule_label(rule: EaaRetentionRule) -> &'static str {
    match rule {
        EaaRetentionRule::WhileServiceAvailable => "Pendant la disponibilité du service",
        EaaRetentionRule::FiveYearsAfterLastServiceProvision => {
            "Cinq ans après la dernière fourniture du service"
        }
        EaaRetentionRule::ToBeDefinedByOperator => "Durée à définir par l’opérateur",
    }
}

fn format_readiness_issues(issues: &[EaaReadinessIssue]) -> String {
    let mut message = String::from("dossier EAA non exportable : ");
    for (index, issue) in issues.iter().enumerate() {
        if index > 0 {
            message.push_str("; ");
        }
        message.push_str(&issue.0);
    }
    message
}

fn render_applicability_html(html: &mut String, review: Option<&EaaApplicabilityDecision>) {
    if let Some(review) = review {
        html.push_str("<p>Décision de revue humaine : ");
        html.push_str(applicability_label(review.status));
        html.push_str(". Motif : ");
        html.push_str(&escape_html(&review.rationale));
        html.push_str(". Méthode : ");
        html.push_str(&escape_html(&review.method));
        html.push_str(". Revue par ");
        html.push_str(&escape_html(&review.reviewed_by));
        html.push_str(" le ");
        html.push_str(&escape_html(&review.reviewed_at));
        html.push_str(". Références de preuve : ");
        render_values_html(html, &review.evidence);
        html.push_str("</p>");
    }
}

#[cfg(feature = "pdf-native")]
fn push_applicability_blocks(
    blocks: &mut Vec<crate::pdf_native::Block>,
    review: Option<&EaaApplicabilityDecision>,
) {
    use crate::pdf_native::Block;

    if let Some(review) = review {
        blocks.push(Block::Paragraph(format!(
            "Décision de revue humaine : {}. Motif : {}. Méthode : {}. Revue par {} le {}. Références de preuve : {}.",
            applicability_label(review.status),
            review.rationale,
            review.method,
            review.reviewed_by,
            review.reviewed_at,
            review.evidence.join(", ")
        )));
    }
}

fn render_list_html(html: &mut String, heading: &str, values: &[String]) {
    html.push_str("<h3>");
    html.push_str(heading);
    html.push_str("</h3><ul>");
    for value in values {
        html.push_str("<li>");
        html.push_str(&escape_html(value));
        html.push_str("</li>");
    }
    html.push_str("</ul>");
}

fn render_values_html(html: &mut String, values: &[String]) {
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            html.push_str(", ");
        }
        html.push_str(&escape_html(value));
    }
}

fn crosswalk_reference_text(profile: &EaaProfile, requirement_id: &str) -> Option<String> {
    let crosswalk = profile.technical_crosswalk.as_ref()?;
    let mapping = crosswalk
        .requirement
        .iter()
        .find(|mapping| mapping.id.to_string() == requirement_id)?;
    let rows = if mapping.annex_zb_rows.is_empty() {
        mapping.annex_zb_row.iter().cloned().collect::<Vec<_>>()
    } else {
        mapping.annex_zb_rows.clone()
    };
    let annex_pages = mapping
        .annex_zb_pdf_pages
        .as_deref()
        .map(str::to_owned)
        .or_else(|| mapping.annex_zb_pdf_page.map(|page| page.to_string()))
        .unwrap_or_else(|| "non précisée".into());
    let en_clauses = if mapping.en_clauses_by_row.is_empty() {
        mapping.en_clauses.join(", ")
    } else {
        mapping
            .en_clauses_by_row
            .iter()
            .map(|row| format!("{} : {}", row.row, row.clauses.join(", ")))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let en_clauses = if mapping.en_clause_emphasis.is_empty() {
        en_clauses
    } else {
        format!(
            "{en_clauses}; emphase : {}",
            mapping.en_clause_emphasis.join(", ")
        )
    };
    let mut details = format!(
        "{} v{} ({}); source légale {} § {} (pages PDF {}); Annexe {} lignes {} (pages PDF {}); clauses EN 301 549 {} ; état RGAA {}",
        crosswalk.crosswalk.id,
        crosswalk.crosswalk.version,
        crosswalk.crosswalk.status,
        mapping.legal_source,
        mapping.legal_pinpoint,
        mapping.legal_pdf_pages,
        mapping.annex_zb_table,
        rows.join(", "),
        annex_pages,
        if en_clauses.is_empty() { "à établir" } else { &en_clauses },
        mapping.rgaa_mapping_status,
    );
    if !mapping.rgaa_links.is_empty() {
        details.push_str(" (liens : ");
        details.push_str(&mapping.rgaa_links.join(", "));
        details.push(')');
    }
    for source in crosswalk
        .source
        .iter()
        .filter(|source| source.id == mapping.legal_source || source.kind == "technical_reference")
    {
        details.push_str(&format!(
            "; source {} v{} ({}) : {} — {}",
            source.id, source.version, source.role, source.url, source.kind
        ));
        if let Some(pages) = &source.pdf_pages {
            details.push_str("; pages de référence : ");
            details.push_str(pages);
        }
    }
    if !mapping.en_clause_scope_by_row.is_empty() {
        details.push_str("; portée conditionnelle : ");
        details.push_str(
            &mapping
                .en_clause_scope_by_row
                .iter()
                .map(|scope| format!("{} : {}", scope.row, scope.additional_scope))
                .collect::<Vec<_>>()
                .join("; "),
        );
    }
    if let Some(scope) = &mapping.en_clause_scope {
        details.push_str("; portée EN : ");
        details.push_str(scope);
    }
    details.push_str("; limite RGAA : ");
    details.push_str(&mapping.rgaa_mapping_limit);
    details.push_str("; limites : ");
    details.push_str(&mapping.mapping_limits.join("; "));
    details.push_str(". Pas de conclusion de conformité ni de présomption.");
    Some(details)
}

#[cfg(feature = "pdf-native")]
fn push_list_blocks(
    blocks: &mut Vec<crate::pdf_native::Block>,
    level: u16,
    heading: &str,
    values: &[String],
) {
    use crate::pdf_native::Block;

    blocks.push(Block::Heading(level, heading.into()));
    for value in values {
        blocks.push(Block::Paragraph(format!("• {value}")));
    }
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn nonempty(value: &str) -> bool {
    !value.trim().is_empty()
}

fn applicability_complete(review: &EaaApplicabilityDecision) -> bool {
    review.status != EaaApplicabilityStatus::ToEstablish
        && nonempty(&review.rationale)
        && nonempty(&review.method)
        && nonempty(&review.reviewed_by)
        && nonempty(&review.reviewed_at)
        && has_hashed_evidence(&review.evidence)
}

fn applicability_label(status: EaaApplicabilityStatus) -> &'static str {
    match status {
        EaaApplicabilityStatus::Applicable => "applicable selon la revue documentée",
        EaaApplicabilityStatus::Exempted => "exemption invoquée et documentée par l’opérateur",
        EaaApplicabilityStatus::OutOfScope => "hors champ selon la revue documentée",
        EaaApplicabilityStatus::ToEstablish => "à établir",
    }
}

fn coverage_status(
    classification: EaaRequirementClassification,
    record: &EaaRequirementRecord,
) -> EaaCoverageStatus {
    match record
        .applicability
        .as_ref()
        .map(|decision| decision.status)
    {
        Some(EaaApplicabilityStatus::Exempted | EaaApplicabilityStatus::OutOfScope) => {
            EaaCoverageStatus::NotApplicable
        }
        Some(EaaApplicabilityStatus::ToEstablish) | None => EaaCoverageStatus::ReviewRequired,
        Some(EaaApplicabilityStatus::Applicable) => {
            if classification == EaaRequirementClassification::OutOfEngine {
                return EaaCoverageStatus::OutsideEngine;
            }
            match record
                .measurement
                .as_ref()
                .map(|measurement| measurement.outcome)
            {
                Some(EaaTechnicalOutcome::FindingObserved) => EaaCoverageStatus::FindingObserved,
                Some(EaaTechnicalOutcome::NoFindingObserved) => {
                    EaaCoverageStatus::NoFindingOnMappedControls
                }
                Some(EaaTechnicalOutcome::RequiresReview) | None => {
                    EaaCoverageStatus::ReviewRequired
                }
            }
        }
    }
}

fn coverage_label(status: EaaCoverageStatus) -> &'static str {
    match status {
        EaaCoverageStatus::NoFindingOnMappedControls => {
            "aucun écart observé sur les contrôles cartographiés"
        }
        EaaCoverageStatus::FindingObserved => "écart observé",
        EaaCoverageStatus::ReviewRequired => "à revoir",
        EaaCoverageStatus::OutsideEngine => "hors moteur, revue manuelle requise",
        EaaCoverageStatus::NotApplicable => "non applicable selon la décision documentée",
    }
}

fn artifact_kind_label(kind: EaaArtifactKind) -> &'static str {
    match kind {
        EaaArtifactKind::WebPage => "page web",
        EaaArtifactKind::WebView => "WebView",
        EaaArtifactKind::DigitalDocument => "document numérique",
        EaaArtifactKind::Software => "logiciel",
        EaaArtifactKind::IctProduct => "produit TIC",
        EaaArtifactKind::ProductInformation => "information produit",
        EaaArtifactKind::Unknown => "type inconnu",
    }
}

fn artifact_status_label(status: EaaArtifactStatus) -> &'static str {
    match status {
        EaaArtifactStatus::Declared => "déclaré",
        EaaArtifactStatus::Observed => "observé",
        EaaArtifactStatus::Inspected => "inspecté",
        EaaArtifactStatus::Unsupported => "non pris en charge",
        EaaArtifactStatus::InspectionFailed => "échec d’inspection",
        EaaArtifactStatus::OutsideEngine => "hors moteur",
        EaaArtifactStatus::RequiresReview => "revue requise",
    }
}

fn has_nonblank(values: &[String]) -> bool {
    !values.is_empty() && values.iter().all(|value| nonempty(value))
}

fn has_hashed_evidence(values: &[String]) -> bool {
    !values.is_empty()
        && values.iter().all(|value| {
            let Some((prefix, artifact_id)) = value
                .strip_prefix("sha256:")
                .and_then(|v| v.split_once(':'))
            else {
                return false;
            };
            prefix.len() == 64
                && prefix.bytes().all(|byte| byte.is_ascii_hexdigit())
                && nonempty(artifact_id)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review(applicable: bool) -> EaaApplicabilityDecision {
        EaaApplicabilityDecision {
            status: if applicable {
                EaaApplicabilityStatus::Applicable
            } else {
                EaaApplicabilityStatus::OutOfScope
            },
            rationale: "reviewed scope".into(),
            method: "human review".into(),
            reviewed_by: "reviewer".into(),
            reviewed_at: "2026-12-10".into(),
            evidence: vec![hashed_evidence_reference("scope-record", b"scope")],
        }
    }

    fn dossier(profile: &EaaProfile) -> EaaDossier {
        let mut dossier = EaaDossier {
            conclusion: conclusion_du_dossier(profile, "2026-12-10", &[]),
            service_id: "service-1".into(),
            profile_id: profile.profile.id.to_string(),
            profile_version: profile.profile.version.clone(),
            reference_version: "draft".into(),
            lever_reference: "eaa-2019-882".into(),
            lever_version: "synthetic-1".into(),
            lever_reviewed_at: "2026-12-10".into(),
            assessed_at: "2026-12-10".into(),
            limitations: vec!["technical draft".into()],
            applicability_review: Some(review(true)),
            requirements: profile
                .requirement
                .iter()
                .map(|requirement| EaaRequirementRecord {
                    requirement_id: requirement.id.to_string(),
                    mapping_status: "complete".into(),
                    mapping_references: requirement.technical_mapping_references.clone(),
                    applicability: Some(review(true)),
                    measurement: Some(EaaMeasurement {
                        outcome: EaaTechnicalOutcome::FindingObserved,
                        finding: "observed".into(),
                        method: "manual".into(),
                        measured_at: "2026-12-10".into(),
                        evidence: vec![hashed_evidence_reference("evidence-1", b"evidence")],
                        limitations: vec![],
                    }),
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
                    content: "information only".into(),
                    source: "operator-record".into(),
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
                    evidence: vec![hashed_evidence_reference("public-info", b"public-info")],
                },
                EaaPublicInformation {
                    format: EaaPublicInformationFormat::Oral,
                    content: "Information publique orale".into(),
                    accessibility: "modalité accessible déclarée".into(),
                    source: "operator-record".into(),
                    recorded_at: "2026-12-10".into(),
                    evidence: vec![hashed_evidence_reference("public-info", b"public-info")],
                },
            ],
            document_observations: vec![],
            artifact_inventory: EaaArtifactInventory::default(),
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
        };
        dossier.conclusion =
            conclusion_du_dossier(profile, &dossier.assessed_at, &dossier.requirements);
        dossier
    }

    #[test]
    fn artifact_inventory_validates_ids_links_and_hashed_evidence() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let requirement_id = profile.requirement[0].id.to_string();
        let control_id = profile.business_controls[0].id.clone();
        let artifact = EaaArtifact {
            id: "storefront".into(),
            kind: EaaArtifactKind::Software,
            status: EaaArtifactStatus::Inspected,
            applicability: EaaApplicabilityStatus::Applicable,
            source: "operator-inventory".into(),
            context: "checkout flow".into(),
            owner: None,
            version: None,
            observed_at: None,
            requirement_ids: vec![requirement_id],
            control_ids: vec![control_id],
            evidence: vec![hashed_evidence_reference("storefront", b"fixture")],
            limitations: vec![],
        };
        let inventory = EaaArtifactInventory {
            schema_version: "1".into(),
            artifacts: vec![artifact],
        };

        assert_eq!(inventory.validate(&profile), Ok(()));
        assert!(matches!(
            EaaArtifactInventory {
                artifacts: vec![
                    inventory.artifacts[0].clone(),
                    inventory.artifacts[0].clone()
                ],
                ..inventory.clone()
            }
            .validate(&profile),
            Err(EaaArtifactInventoryError::InvalidId(_))
        ));
        assert!(matches!(
            EaaArtifactInventory {
                artifacts: vec![EaaArtifact {
                    evidence: vec!["unhashed".into()],
                    ..inventory.artifacts[0].clone()
                }],
                ..inventory.clone()
            }
            .validate(&profile),
            Err(EaaArtifactInventoryError::InvalidEvidence { .. })
        ));
        assert!(EaaArtifactInventory {
            artifacts: vec![EaaArtifact {
                status: EaaArtifactStatus::Unsupported,
                ..inventory.artifacts[0].clone()
            }],
            ..inventory.clone()
        }
        .validate(&profile)
        .is_ok());
        assert!(matches!(
            EaaArtifactInventory {
                artifacts: vec![EaaArtifact {
                    kind: EaaArtifactKind::Unknown,
                    status: EaaArtifactStatus::Observed,
                    ..inventory.artifacts[0].clone()
                }],
                ..inventory.clone()
            }
            .validate(&profile),
            Err(EaaArtifactInventoryError::UnknownArtifactNotUnderReview { .. })
        ));
        assert!(EaaArtifactInventory {
            artifacts: vec![EaaArtifact {
                kind: EaaArtifactKind::Unknown,
                status: EaaArtifactStatus::RequiresReview,
                applicability: EaaApplicabilityStatus::Applicable,
                ..inventory.artifacts[0].clone()
            }],
            ..inventory.clone()
        }
        .validate(&profile)
        .is_ok());
        let mut legacy_artifact = serde_json::to_value(&inventory.artifacts[0]).unwrap();
        legacy_artifact
            .as_object_mut()
            .unwrap()
            .remove("applicability");
        assert_eq!(
            serde_json::from_value::<EaaArtifact>(legacy_artifact)
                .unwrap()
                .applicability,
            EaaApplicabilityStatus::ToEstablish
        );
    }

    #[test]
    fn old_dossier_json_defaults_to_an_empty_artifact_inventory() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let mut json = serde_json::to_value(dossier(&profile)).expect("dossier serializes");
        json.as_object_mut()
            .expect("dossier is an object")
            .remove("artifact_inventory");
        json.as_object_mut()
            .expect("dossier is an object")
            .remove("product_inventory");

        let restored: EaaDossier = serde_json::from_value(json).expect("legacy dossier loads");
        assert_eq!(restored.artifact_inventory, EaaArtifactInventory::default());
        assert!(restored.product_inventory.is_empty());
    }

    #[test]
    fn artifact_traceability_is_rendered_in_html_and_pdf_blocks() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let mut dossier = dossier(&profile);
        dossier.artifact_inventory.artifacts.push(EaaArtifact {
            id: "product-1".into(),
            kind: EaaArtifactKind::IctProduct,
            status: EaaArtifactStatus::RequiresReview,
            applicability: EaaApplicabilityStatus::ToEstablish,
            source: "operator-inventory".into(),
            context: "payment terminal".into(),
            owner: Some("Acme & Co".into()),
            version: Some("2.4".into()),
            observed_at: Some("2026-12-31".into()),
            requirement_ids: vec![],
            control_ids: vec![],
            evidence: vec![],
            limitations: vec![],
        });

        let html = eaa_dossier_html(&profile, &dossier);
        assert!(html.contains("applicabilité : à établir"));
        assert!(html.contains("propriétaire : Acme &amp; Co"));
        assert!(html.contains("version : 2.4"));
        assert!(html.contains("observé le : 2026-12-31"));
        #[cfg(feature = "pdf-native")]
        assert!(eaa_dossier_blocks(&profile, &dossier)
            .iter()
            .any(|block| matches!(
                block,
                crate::pdf_native::Block::Paragraph(text)
                    if text.contains("Applicabilité : à établir")
                        && text.contains("Acme & Co")
                        && text.contains("2.4")
                        && text.contains("2026-12-31")
            )));
    }

    #[test]
    fn draft_preview_shows_incomplete_inventory_actions_while_final_gate_rejects() {
        let mut profile = EaaProfile::embedded().expect("embedded profile loads");
        profile.profile.dossier_output_allowed = true;
        let mut dossier = dossier(&profile);
        dossier.product_inventory.push(EaaProductInventoryItem {
            category: EaaProductCategory::Unknown,
            supplier: String::new(),
            model_version: String::new(),
            version_observed_at: String::new(),
            role_functions: String::new(),
            owner: String::new(),
            provenance: String::new(),
            outcome: EaaTechnicalOutcome::RequiresReview,
            review: None,
            evidence: vec![],
            linked_service_functions: vec![],
            linked_artifacts: vec![],
            linked_iiia_mappings: vec![],
        });

        assert!(EaaReadinessGate::check(&profile, &dossier).is_err());
        assert!(render_eaa_dossier_html(&profile, &dossier).is_err());
        let preview = render_eaa_dossier_html_preview(&profile, &dossier);
        assert!(preview.contains("Aperçu de travail non opposable"));
        assert!(preview.contains("Action à traiter"));
        assert!(preview.contains("product inventory item 0 missing supplier"));

        #[cfg(feature = "pdf-native")]
        {
            let issues = EaaReadinessGate::check(&profile, &dossier).expect_err("preview issues");
            assert!(
                eaa_dossier_blocks_with_preview(&profile, &dossier, &issues, true)
                    .iter()
                    .any(|block| matches!(
                        block,
                        crate::pdf_native::Block::Paragraph(text)
                            if text.contains("product inventory item 0 missing supplier")
                    ))
            );
        }
    }

    #[test]
    fn product_review_snapshot_is_visible_in_html_and_pdf_preview() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let mut dossier = dossier(&profile);
        dossier.product_inventory.push(EaaProductInventoryItem {
            category: EaaProductCategory::Product,
            supplier: "Acme".into(),
            model_version: "v2".into(),
            version_observed_at: "2026-12-10".into(),
            role_functions: "checkout".into(),
            owner: "team".into(),
            provenance: "contract".into(),
            outcome: EaaTechnicalOutcome::NoFindingObserved,
            review: Some(EaaProductReview {
                model_version: "v2".into(),
                reviewed_by: "reviewer-1".into(),
                reviewed_at: "2027-01-02".into(),
            }),
            evidence: vec![hashed_evidence_reference("review", b"review")],
            linked_service_functions: vec!["checkout".into()],
            linked_artifacts: vec![],
            linked_iiia_mappings: vec![],
        });

        let preview = render_eaa_dossier_html_preview(&profile, &dossier);
        assert!(preview.contains("version v2"));
        assert!(preview.contains("reviewer-1"));
        assert!(preview.contains("2027-01-02"));
        assert!(preview.contains("Version observée le : 2026-12-10."));

        #[cfg(feature = "pdf-native")]
        {
            let blocks = eaa_dossier_blocks_with_preview(&profile, &dossier, &[], true);
            assert!(blocks.iter().any(|block| matches!(
                block,
                crate::pdf_native::Block::Paragraph(text)
                    if text.contains("reviewer-1")
                        && text.contains("2027-01-02")
                        && text.contains("version v2")
            )));
            assert!(blocks.iter().any(|block| matches!(
                block,
                crate::pdf_native::Block::Paragraph(text)
                    if text.contains("Version observée le : 2026-12-10.")
            )));
        }
    }

    // Completes only the requirement fields used by these focused gate tests;
    // the embedded profile-level crosswalk remains intentionally incomplete.
    fn profile_with_complete_mapping_fields() -> EaaProfile {
        let mut profile = EaaProfile::embedded().expect("embedded profile loads");
        for requirement in &mut profile.requirement {
            requirement.technical_mapping_status = "complete".into();
            requirement.technical_mapping_references = vec!["eu-eaa-2019-882".into()];
            if requirement.classification == EaaRequirementClassification::Unclassified {
                requirement.classification = EaaRequirementClassification::ManualReview;
            }
        }
        profile
            .profile
            .conditional_mechanism
            .technical_mapping_status = "complete".into();
        profile
            .profile
            .conditional_mechanism
            .technical_mapping_references = vec!["eu-eaa-2019-882".into()];
        profile
    }

    fn first_in_engine_requirement(profile: &EaaProfile) -> usize {
        profile
            .requirement
            .iter()
            .position(|requirement| {
                requirement.classification != EaaRequirementClassification::OutOfEngine
            })
            .expect("profile has an in-engine requirement")
    }

    #[test]
    fn gate_blocks_profile_mapping_gaps_and_missing_applicability_review() {
        let mut profile = EaaProfile::embedded().expect("embedded profile loads");
        profile.requirement[0].technical_mapping_status = "incomplete".into();
        profile.requirement[0].technical_mapping_references.clear();
        profile.requirement[0].classification = EaaRequirementClassification::Unclassified;
        let mut dossier = dossier(&profile);
        dossier.applicability_review = None;
        let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(issues
            .iter()
            .any(|issue| issue.0.contains("applicability review")));
        assert!(issues
            .iter()
            .any(|issue| issue.0.contains("mapping incomplete")
                || issue.0.contains("complete technical method")));
    }

    #[test]
    fn gate_blocks_applicable_measurement_and_unreviewed_exception() {
        let mut profile = EaaProfile::embedded().expect("embedded profile loads");
        // Isolate gate behavior from the draft catalogue's intentionally open mappings.
        for requirement in &mut profile.requirement {
            requirement.technical_mapping_references = vec!["eu-eaa-2019-882".into()];
        }
        let mut dossier = dossier(&profile);
        let index = first_in_engine_requirement(&profile);
        dossier.requirements[index].measurement = None;
        dossier.requirements[index].exception = Some(EaaException {
            rationale: "requested".into(),
            evidence: vec![],
            reviewed_by: String::new(),
            reviewed_at: String::new(),
        });
        let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(issues
            .iter()
            .any(|issue| issue.0.contains("lacks measurement or evidence")));
        assert!(issues
            .iter()
            .any(|issue| issue.0.contains("exception lacks evidence or review")));
    }

    #[test]
    fn gate_rejects_pending_applicability_reviews_at_both_levels() {
        let profile = profile_with_complete_mapping_fields();
        let mut dossier = dossier(&profile);
        dossier.applicability_review.as_mut().unwrap().status = EaaApplicabilityStatus::ToEstablish;
        dossier.requirements[0]
            .applicability
            .as_mut()
            .unwrap()
            .status = EaaApplicabilityStatus::ToEstablish;

        let errors = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(errors
            .iter()
            .any(|issue| issue.0 == "applicability review missing or incomplete"));
        assert!(errors.iter().any(|issue| issue.0.contains(&format!(
            "requirement {} applicability review incomplete",
            dossier.requirements[0].requirement_id
        ))));
    }

    #[test]
    fn gate_validates_measurements_that_are_included() {
        let profile = profile_with_complete_mapping_fields();
        let mut dossier = dossier(&profile);
        dossier.requirements[0]
            .applicability
            .as_mut()
            .unwrap()
            .status = EaaApplicabilityStatus::OutOfScope;
        dossier.requirements[0]
            .measurement
            .as_mut()
            .unwrap()
            .evidence
            .clear();

        let errors = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(errors.iter().any(|issue| issue.0.contains(&format!(
            "requirement {} includes an incomplete measurement",
            dossier.requirements[0].requirement_id
        ))));
    }

    #[test]
    fn embedded_draft_profile_is_rejected_for_technical_dossier() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let dossier = dossier(&profile);
        assert!(EaaReadinessGate::check(&profile, &dossier).is_err());
    }

    #[test]
    fn gate_rejects_unknown_duplicate_ids_and_missing_dossier_metadata() {
        let mut profile = EaaProfile::embedded().expect("embedded profile loads");
        for requirement in &mut profile.requirement {
            requirement.technical_mapping_references = vec!["eu-eaa-2019-882".into()];
        }
        let mut dossier = dossier(&profile);
        dossier.requirements.push(dossier.requirements[0].clone());
        dossier.requirements.push(EaaRequirementRecord {
            requirement_id: "eaa:unknown".into(),
            mapping_status: "complete".into(),
            mapping_references: vec!["control".into()],
            applicability: Some(review(true)),
            measurement: None,
            exception: None,
        });
        dossier.reference_version.clear();
        dossier.limitations.clear();

        let errors = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(errors
            .iter()
            .any(|issue| issue.0.contains("duplicate requirement")));
        assert!(errors
            .iter()
            .any(|issue| issue.0.contains("unknown requirement")));
        assert!(errors
            .iter()
            .any(|issue| issue.0.contains("reference_version missing")));
        assert!(errors
            .iter()
            .any(|issue| issue.0.contains("limitations missing")));
    }

    #[test]
    fn readiness_gate_rejects_unresolved_artifacts() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let mut dossier = dossier(&profile);
        dossier.artifact_inventory.artifacts.push(EaaArtifact {
            id: "public-pdf".into(),
            kind: EaaArtifactKind::DigitalDocument,
            status: EaaArtifactStatus::Unsupported,
            applicability: EaaApplicabilityStatus::ToEstablish,
            source: "public-page".into(),
            context: "linked document".into(),
            owner: None,
            version: None,
            observed_at: None,
            requirement_ids: vec![profile.requirement[0].id.to_string()],
            control_ids: vec![profile.business_controls[0].id.clone()],
            evidence: vec![],
            limitations: vec!["format not supported".into()],
        });

        let errors = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(errors.iter().any(|issue| issue.0.contains("not ready")));
        assert!(errors.iter().any(|issue| issue
            .0
            .contains("artifact public-pdf applicability unreviewed")));

        dossier.artifact_inventory.artifacts[0].status = EaaArtifactStatus::Inspected;
        dossier.artifact_inventory.artifacts[0].control_ids.clear();
        let errors = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(errors
            .iter()
            .any(|issue| issue.0.contains("artifact public-pdf mapping incomplete")));
        dossier.artifact_inventory.artifacts[0].applicability = EaaApplicabilityStatus::Applicable;
        let errors = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(!errors.iter().any(|issue| issue
            .0
            .contains("artifact public-pdf applicability unreviewed")));
    }

    #[test]
    fn gate_rejects_blank_evidence_even_when_references_are_present() {
        let mut profile = EaaProfile::embedded().expect("embedded profile loads");
        for requirement in &mut profile.requirement {
            requirement.technical_mapping_references = vec!["eu-eaa-2019-882".into()];
        }
        let mut dossier = dossier(&profile);
        let index = first_in_engine_requirement(&profile);
        dossier.requirements[index]
            .measurement
            .as_mut()
            .expect("fixture has measurement")
            .evidence = vec!["  ".into()];
        let errors = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(errors
            .iter()
            .any(|issue| issue.0.contains("lacks measurement or evidence")));
    }

    #[test]
    fn annex_v_information_is_separate_from_measurement_findings() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let dossier = dossier(&profile);
        assert!(!dossier.annex_v_information.is_empty());
        assert!(dossier
            .requirements
            .iter()
            .all(|row| row.measurement.is_some()));
    }

    #[test]
    fn gate_rejects_unsourced_additions_even_when_required_information_is_present() {
        let profile = profile_with_complete_mapping_fields();
        let mut dossier = dossier(&profile);
        let mut extra = dossier.annex_v_information[0].clone();
        extra.source = " ".into();
        dossier.annex_v_information.push(extra);
        let mut written = dossier.public_information[0].clone();
        written.evidence.clear();
        dossier.public_information.push(written);

        let errors = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(errors.iter().any(|issue| issue
            .0
            .starts_with("Annex V information missing or incomplete")));
        assert!(errors.iter().any(|issue| issue
            .0
            .contains("public service information missing or incomplete: Written")));
    }

    #[test]
    fn gate_requires_accessible_public_information_in_both_formats() {
        let profile = profile_with_complete_mapping_fields();
        let mut dossier = dossier(&profile);
        dossier
            .public_information
            .retain(|item| item.format != EaaPublicInformationFormat::Oral);
        let errors = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(errors.iter().any(|error| error
            .0
            .contains("public service information missing or incomplete: Oral")));
        assert_eq!(
            serde_json::from_str::<EaaRetentionCategory>("\"annex_v_service_information\"")
                .unwrap(),
            EaaRetentionCategory::PublicServiceInformation
        );
    }

    #[test]
    fn gate_requires_hashed_evidence_for_public_information() {
        let profile = profile_with_complete_mapping_fields();
        let mut dossier = dossier(&profile);
        dossier.public_information[0].evidence.clear();
        let errors = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(errors.iter().any(|error| error
            .0
            .contains("public service information missing or incomplete: Written")));
    }

    #[test]
    fn gate_requires_provenance_for_public_document_observations() {
        let profile = profile_with_complete_mapping_fields();
        let mut dossier = dossier(&profile);
        dossier.document_observations.push(EaaDocumentObservation {
            source_url_sha256: "a".repeat(64),
            source_page_evidence: "unhashed-page".into(),
            source_page_truncated: false,
            document_evidence: None,
            probe_evidence: None,
            inspection_error: None,
        });

        let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(issues
            .iter()
            .any(|issue| issue.0.contains("public document observation 0")));
    }

    #[test]
    fn gate_rejects_partial_service_information_provenance() {
        let profile = profile_with_complete_mapping_fields();
        let mut dossier = dossier(&profile);
        dossier.annex_v_information[0].source =
            format!("source; probe=sha256:{}:probe.bin", "a".repeat(64));

        let issues = EaaReadinessGate::check(&profile, &dossier).unwrap_err();
        assert!(issues.iter().any(|issue| issue
            .0
            .contains("service-information observation 0 has incomplete evidence")));
    }

    #[test]
    fn html_rendering_rejects_the_embedded_draft_profile() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let dossier = dossier(&profile);
        let error = render_eaa_dossier_html(&profile, &dossier).unwrap_err();
        assert!(error.to_string().contains("mapping incomplete"));
    }

    #[cfg(feature = "pdf-native")]
    #[test]
    fn tagged_pdf_renderer_rejects_the_embedded_draft_profile() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let dossier = dossier(&profile);
        let error = render_eaa_dossier_pdf(&profile, &dossier, &[]).unwrap_err();
        assert!(error.to_string().contains("mapping incomplete"));
    }

    #[cfg(feature = "pdf-native")]
    #[test]
    fn tagged_pdf_metadata_includes_the_declared_lever_review() {
        use crate::pdf_native::Block;

        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let dossier = dossier(&profile);
        let blocks = eaa_dossier_blocks(&profile, &dossier);
        assert!(blocks.iter().any(|block| matches!(
            block,
            Block::Paragraph(text)
                if text.contains(&dossier.lever_reference)
                    && text.contains(&dossier.lever_version)
                    && text.contains(&dossier.lever_reviewed_at)
                    && text.contains("revue déclarée")
        )));
    }

    #[test]
    fn the_proposed_conclusion_is_generated_and_marked_in_every_export() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let dossier = dossier(&profile);
        assert_eq!(
            dossier.conclusion.exigences_avec_constat,
            profile.requirement.len()
        );

        let json = serde_json::to_string(&dossier).expect("json export");
        assert!(json.contains(MENTION_NON_OPPOSABLE));
        let html = eaa_dossier_html(&profile, &dossier);
        assert!(html.contains("@page"));
        assert!(html.contains(&format!(
            "<h2 id=\"conclusion\">{MENTION_NON_OPPOSABLE}</h2>"
        )));
        #[cfg(feature = "pdf-native")]
        assert!(eaa_dossier_blocks(&profile, &dossier)
            .iter()
            .any(|block| matches!(
                block,
                crate::pdf_native::Block::Heading(2, text) if text == MENTION_NON_OPPOSABLE
            )));

        let mut forged = dossier.clone();
        forged.conclusion.opposable = true;
        let issues = EaaReadinessGate::check(&profile, &forged).expect_err("forged");
        assert!(issues.iter().any(|issue| issue.0.contains("conclusion")));
    }
}
