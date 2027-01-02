//! Typed responsibility and provider evidence records for EAA journeys.

use chrono::{DateTime, NaiveDate, Utc};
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
    #[error("provider attestation evidence reference is malformed")]
    InvalidEvidence,
    #[error("provider attestation date is invalid: {0}")]
    InvalidDate(&'static str),
    #[error("provider attestation validity period is inverted")]
    InvalidValidityPeriod,
    #[error("provider attestation is not valid at the assessment date")]
    InvalidAtAssessment,
}

impl EaaProviderAttestation {
    /// Validate provenance and human review; a URL or logo by itself is not evidence.
    ///
    /// # Errors
    /// Returns an error for incomplete metadata, malformed evidence references, invalid dates,
    /// inverted validity periods, or when no hashed report evidence is present.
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
        let valid_from = NaiveDate::parse_from_str(&self.valid_from, "%Y-%m-%d")
            .map_err(|_| EaaProviderAttestationError::InvalidDate("valid_from"))?;
        NaiveDate::parse_from_str(&self.reviewed_at, "%Y-%m-%d")
            .map_err(|_| EaaProviderAttestationError::InvalidDate("reviewed_at"))?;
        if let Some(valid_until) = &self.valid_until {
            let valid_until = NaiveDate::parse_from_str(valid_until, "%Y-%m-%d")
                .map_err(|_| EaaProviderAttestationError::InvalidDate("valid_until"))?;
            if valid_until < valid_from {
                return Err(EaaProviderAttestationError::InvalidValidityPeriod);
            }
        }

        let mut has_report_evidence = false;
        for reference in self
            .evidence
            .iter()
            .filter(|value| value.starts_with("sha256:"))
        {
            if !is_hashed_evidence_reference(reference) {
                return Err(EaaProviderAttestationError::InvalidEvidence);
            }
            has_report_evidence |= !reference.to_ascii_lowercase().contains("logo");
        }
        if !has_report_evidence {
            return Err(EaaProviderAttestationError::MissingEvidence);
        }
        Ok(())
    }

    /// Validate that this attestation covers the dossier assessment date.
    ///
    /// # Errors
    /// Returns an error when `assessed_at` is invalid or outside the attestation validity period,
    /// or when the attestation metadata itself is invalid.
    pub fn validate_at(&self, assessed_at: &str) -> Result<(), EaaProviderAttestationError> {
        self.validate()?;
        let assessed_at = parse_attestation_date(assessed_at, "assessed_at")?;
        let valid_from = parse_attestation_date(&self.valid_from, "valid_from")?;
        let valid_until = self
            .valid_until
            .as_deref()
            .map(|date| parse_attestation_date(date, "valid_until"))
            .transpose()?;
        if assessed_at < valid_from || valid_until.is_some_and(|date| assessed_at > date) {
            return Err(EaaProviderAttestationError::InvalidAtAssessment);
        }
        Ok(())
    }
}

fn parse_attestation_date(
    value: &str,
    field: &'static str,
) -> Result<NaiveDate, EaaProviderAttestationError> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .or_else(|_| {
            DateTime::parse_from_rfc3339(value).map(|date| date.with_timezone(&Utc).date_naive())
        })
        .map_err(|_| EaaProviderAttestationError::InvalidDate(field))
}

fn is_hashed_evidence_reference(reference: &str) -> bool {
    let Some((digest, artifact_id)) = reference
        .strip_prefix("sha256:")
        .and_then(|value| value.split_once(':'))
    else {
        return false;
    };
    digest.len() == 64
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && !artifact_id.contains('/')
        && !artifact_id.contains('\\')
        && artifact_id
            .strip_prefix(digest)
            .and_then(|suffix| suffix.strip_prefix('.'))
            .is_some_and(|extension| matches!(extension, "png" | "json" | "bin"))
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
        attestation.evidence = vec![format!("sha256:{}:{}.bin", "a".repeat(64), "a".repeat(64))];
        assert!(attestation.validate().is_ok());
        assert!(attestation.validate_at("2026-12-10T12:00:00Z").is_ok());
        assert_eq!(
            attestation.validate_at("2026-01-01T00:30:00+01:00"),
            Err(EaaProviderAttestationError::InvalidAtAssessment)
        );
        assert!(attestation.validate_at("2026-01-01T01:00:00+01:00").is_ok());
        assert_eq!(
            attestation.validate_at("2025-12-31"),
            Err(EaaProviderAttestationError::InvalidAtAssessment)
        );
        assert!(attestation.validate_at("2027-01-01").is_ok());
        attestation.valid_until = Some("2026-12-31".into());
        assert!(attestation.validate_at("2027-01-01T00:30:00+01:00").is_ok());
        assert_eq!(
            attestation.validate_at("2027-01-01T01:00:00+01:00"),
            Err(EaaProviderAttestationError::InvalidAtAssessment)
        );
        assert_eq!(
            attestation.validate_at("not-a-date"),
            Err(EaaProviderAttestationError::InvalidDate("assessed_at"))
        );
        attestation.evidence = vec!["sha256:x:report.bin".into()];
        assert_eq!(
            attestation.validate(),
            Err(EaaProviderAttestationError::InvalidEvidence)
        );
    }

    #[test]
    fn provider_attestation_rejects_invalid_or_inverted_dates() {
        let mut attestation = EaaProviderAttestation {
            provider: "synthetic-psp".into(),
            version: "2026.1".into(),
            report_reference: "https://psp.test/accessibility-report".into(),
            provenance: "operator upload".into(),
            valid_from: "2026-01-01".into(),
            valid_until: Some("2026-12-31".into()),
            reviewed_by: "reviewer".into(),
            reviewed_at: "2026-12-10".into(),
            evidence: vec![format!("sha256:{}:{}.bin", "a".repeat(64), "a".repeat(64))],
            limitations: vec!["synthetic fixture".into()],
        };
        assert!(attestation.validate().is_ok());

        attestation.valid_from = "2026-02-30".into();
        assert_eq!(
            attestation.validate(),
            Err(EaaProviderAttestationError::InvalidDate("valid_from"))
        );
        attestation.valid_from = "2026-01-01".into();
        attestation.valid_until = Some("2025-12-31".into());
        assert_eq!(
            attestation.validate(),
            Err(EaaProviderAttestationError::InvalidValidityPeriod)
        );
        attestation.valid_until = Some("not-a-date".into());
        assert_eq!(
            attestation.validate(),
            Err(EaaProviderAttestationError::InvalidDate("valid_until"))
        );
        attestation.valid_until = Some("2026-12-31".into());
        attestation.reviewed_at = "not-a-date".into();
        assert_eq!(
            attestation.validate(),
            Err(EaaProviderAttestationError::InvalidDate("reviewed_at"))
        );
    }
}
