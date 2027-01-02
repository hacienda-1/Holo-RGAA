//! Typed responsibility and provider evidence records for EAA journeys.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Boundary assigned to one observed checkout step.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum EaaResponsibilityBoundary {
    Operator,
    Product,
    EmbeddedProvider,
    RedirectedProvider,
    Unknown,
}

impl EaaResponsibilityBoundary {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Product => "product",
            Self::EmbeddedProvider => "embedded_provider",
            Self::RedirectedProvider => "redirected_provider",
            Self::Unknown => "unknown",
        }
    }
}

/// Whether a checkout step was observable or remains for human review.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum EaaStepEvidenceStatus {
    Observed,
    RequiresReview,
}

/// Provenance retained for a responsibility boundary; this is not provider conformity evidence.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct EaaResponsibilityEvidence {
    pub step: String,
    pub boundary: EaaResponsibilityBoundary,
    pub status: EaaStepEvidenceStatus,
    pub owner: String,
    pub source: String,
    pub date: String,
    pub version: String,
    pub evidence: Vec<String>,
    pub limitations: Vec<String>,
}

impl EaaResponsibilityEvidence {
    #[must_use]
    pub fn unknown(step: impl Into<String>, source: impl Into<String>) -> Self {
        Self {
            step: step.into(),
            boundary: EaaResponsibilityBoundary::Unknown,
            status: EaaStepEvidenceStatus::RequiresReview,
            owner: "unknown".into(),
            source: source.into(),
            date: "not-observed".into(),
            version: "not-versioned".into(),
            evidence: vec!["not-collected".into()],
            limitations: vec![
                "responsibility boundary was not observable; provider conformity was not inferred"
                    .into(),
            ],
        }
    }

    #[must_use]
    pub fn requires_review(&self) -> bool {
        self.status == EaaStepEvidenceStatus::RequiresReview
            || self.boundary == EaaResponsibilityBoundary::Unknown
    }

    /// Validate that all required metadata fields are present and review-required
    /// evidence includes evidence and limitations.
    ///
    /// # Errors
    /// Returns `EaaResponsibilityError::IncompleteMetadata` if any required field is empty.
    /// Returns `EaaResponsibilityError::MissingReviewDetails` if the evidence requires review
    /// but lacks evidence or limitations.
    #[must_use]
    pub fn validate(&self) -> Result<(), EaaResponsibilityError> {
        for (field, value) in [
            ("step", self.step.as_str()),
            ("owner", self.owner.as_str()),
            ("source", self.source.as_str()),
            ("date", self.date.as_str()),
            ("version", self.version.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(EaaResponsibilityError::IncompleteMetadata { field });
            }
        }
        if self.requires_review() && (self.evidence.is_empty() || self.limitations.is_empty()) {
            return Err(EaaResponsibilityError::MissingReviewDetails);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EaaResponsibilityError {
    #[error("responsibility evidence metadata is incomplete: {field}")]
    IncompleteMetadata { field: &'static str },
    #[error("review-required responsibility evidence needs evidence and limitations")]
    MissingReviewDetails,
}

/// Manually imported provider attestation or versioned accessibility report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EaaProviderAttestation {
    pub provider: String,
    pub version: String,
    pub report_reference: String,
    pub provenance: String,
    pub valid_from: String,
    pub valid_until: Option<String>,
    pub reviewed_by: String,
    pub reviewed_at: String,
    pub evidence: Vec<String>,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EaaProviderAttestationError {
    #[error("provider attestation field is missing: {0}")]
    MissingField(&'static str),
    #[error("provider attestation needs a hashed report or evidence artifact")]
    MissingEvidence,
}

impl EaaProviderAttestation {
    /// Validate provenance and human review; a URL or logo by itself is not evidence.
    #[must_use]
    pub fn validate(&self) -> Result<(), EaaProviderAttestationError> {
        for (field, value) in [
            ("provider", self.provider.as_str()),
            ("version", self.version.as_str()),
            ("report_reference", self.report_reference.as_str()),
            ("provenance", self.provenance.as_str()),
            ("valid_from", self.valid_from.as_str()),
            ("reviewed_by", self.reviewed_by.as_str()),
            ("reviewed_at", self.reviewed_at.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(EaaProviderAttestationError::MissingField(field));
            }
        }
        if !self.evidence.iter().any(|value| {
            value.starts_with("sha256:") && !value.to_ascii_lowercase().contains("logo")
        }) {
            return Err(EaaProviderAttestationError::MissingEvidence);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_step_keeps_review_metadata_and_never_claims_provider_conformity() {
        let evidence = EaaResponsibilityEvidence::unknown("payment", "stage-not-configured");
        assert_eq!(evidence.boundary, EaaResponsibilityBoundary::Unknown);
        assert!(evidence.requires_review());
        assert!(evidence.validate().is_ok());
    }

    #[test]
    fn provider_attestation_rejects_url_or_logo_without_hashed_report_evidence() {
        let mut attestation = EaaProviderAttestation {
            provider: "synthetic-psp".into(),
            version: "2026.1".into(),
            report_reference: "https://psp.test/logo.svg".into(),
            provenance: "operator upload".into(),
            valid_from: "2026-01-01".into(),
            valid_until: None,
            reviewed_by: "reviewer".into(),
            reviewed_at: "2026-12-10".into(),
            evidence: vec!["https://psp.test/logo.svg".into()],
            limitations: vec!["synthetic fixture".into()],
        };
        assert_eq!(
            attestation.validate(),
            Err(EaaProviderAttestationError::MissingEvidence)
        );
        attestation.evidence = vec![format!("sha256:{}:report.pdf", "a".repeat(64))];
        assert!(attestation.validate().is_ok());
    }
}
