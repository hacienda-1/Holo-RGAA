//! Cross-domain provenance and coverage contract carried next to the [`AuditRun`] envelope.
//!
//! One entry per domain observation: it never replaces the domain payload, it only says
//! where the observation comes from, which referential version it was judged against and
//! why it may be incomplete.

use serde::{Deserialize, Serialize};

use crate::{AuditRun, AuditRunRecord};

/// Coverage state of an observation. `NoEvidence` and `NotApplicable` are deliberately distinct.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ObservationStatus {
    /// Measured, with an evidence reference.
    Observed,
    /// Partially measured; `incompleteness_reason` says what is missing.
    Incomplete,
    /// Applicable but nothing could be collected.
    NoEvidence,
    /// The referential does not apply to this asset.
    NotApplicable,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

/// Provenance of one domain observation of an [`AuditRun`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ObservationProvenance {
    pub domain: String,
    pub referential: String,
    pub referential_version: String,
    pub organization_id: String,
    pub account_id: String,
    pub asset_id: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub campaign_id: Option<String>,
    pub source: String,
    pub observed_at: String,
    /// Fingerprint of the observation payload; absent only when nothing was collected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_ref: Option<String>,
    pub status: ObservationStatus,
    pub confidence: Confidence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incompleteness_reason: Option<String>,
}

impl ObservationProvenance {
    /// Binds `record` to the run's organization, account and asset, so an observation
    /// cannot carry a different account than its run. Starts `Observed`; adapters call
    /// [`Self::with_gap`] when the observation is not fully measured.
    #[must_use]
    pub fn for_record(
        run: &AuditRun,
        record: &AuditRunRecord,
        referential: &str,
        referential_version: impl Into<String>,
        url: &str,
    ) -> Self {
        Self {
            domain: record.domain.clone(),
            referential: referential.into(),
            referential_version: referential_version.into(),
            organization_id: run.organization_id.clone(),
            account_id: run.account_id.clone(),
            asset_id: run.asset_id.clone(),
            url: url.into(),
            campaign_id: None,
            source: record.source.clone(),
            observed_at: run.updated_at.clone(),
            evidence_ref: Some(record.canonical_hash.clone()),
            status: ObservationStatus::Observed,
            confidence: Confidence::High,
            incompleteness_reason: None,
        }
    }

    /// Marks the observation `Incomplete` or `NoEvidence` (no evidence reference kept) with its reason.
    #[must_use]
    pub fn with_gap(mut self, status: ObservationStatus, reason: impl Into<String>) -> Self {
        self.status = status;
        self.confidence = Confidence::Low;
        self.incompleteness_reason = Some(reason.into());
        if status == ObservationStatus::NoEvidence {
            self.evidence_ref = None;
        }
        self
    }

    /// An incomplete or evidence-less observation must say why; an observed one needs evidence.
    #[must_use]
    pub fn is_consistent(&self) -> bool {
        let has_reason = self
            .incompleteness_reason
            .as_deref()
            .is_some_and(|reason| !reason.trim().is_empty());
        let has_evidence = self
            .evidence_ref
            .as_deref()
            .is_some_and(|evidence| !evidence.trim().is_empty());
        match self.status {
            ObservationStatus::Observed => has_evidence && !has_reason,
            ObservationStatus::Incomplete => has_reason,
            ObservationStatus::NoEvidence => has_reason && !has_evidence,
            ObservationStatus::NotApplicable => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AuditRunLifecycle, AuditRunSource};

    fn run() -> AuditRun {
        AuditRun {
            schema_version: crate::AUDIT_RUN_SCHEMA_VERSION,
            run_id: "run".into(),
            organization_id: "org".into(),
            account_id: "acc".into(),
            asset_id: "asset".into(),
            source: AuditRunSource::Import,
            created_at: "2026-12-23T00:00:00Z".into(),
            updated_at: "2026-12-23T00:00:00Z".into(),
            lifecycle: AuditRunLifecycle::Completed,
            captures: vec![],
            observations: vec![],
            evidence_bundles: vec![],
            review_decisions: vec![],
            remediation_references: vec![],
            provenance: vec![],
            report_fingerprint: None,
        }
    }

    fn record() -> AuditRunRecord {
        AuditRunRecord {
            domain: "seo".into(),
            source: "gsc".into(),
            completeness: "complete".into(),
            provenance: "p".into(),
            canonical_hash: "sha256:abc".into(),
            payload: None,
        }
    }

    #[test]
    fn no_evidence_and_not_applicable_stay_distinct_and_gaps_need_a_reason() {
        let base =
            ObservationProvenance::for_record(&run(), &record(), "SEO", "1", "https://a.test/");
        assert!(base.is_consistent());
        let none = base
            .clone()
            .with_gap(ObservationStatus::NoEvidence, "capture vide");
        assert!(none.is_consistent() && none.evidence_ref.is_none());
        let mut na = base.clone();
        na.status = ObservationStatus::NotApplicable;
        assert_ne!(none.status, na.status);
        let mut silent = base.with_gap(ObservationStatus::Incomplete, "x");
        silent.incompleteness_reason = None;
        assert!(!silent.is_consistent());
    }

    #[test]
    fn a_provenance_bound_to_another_account_is_rejected_with_the_run() {
        let mut run = run();
        let mut foreign = ObservationProvenance::for_record(&run, &record(), "SEO", "1", "u");
        foreign.account_id = "other".into();
        run.provenance.push(foreign);
        assert_eq!(
            run.validate_binding("org", "acc", "asset"),
            Err(crate::AuditRunError::ForeignBinding)
        );
    }
}
