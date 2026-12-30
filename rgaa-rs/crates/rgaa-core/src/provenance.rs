//! Cross-domain provenance and coverage contract carried next to the [`AuditRun`] envelope.
//!
//! One entry per domain observation: it never replaces the domain payload, it only says
//! where the observation comes from, which referential version it was judged against and
//! why it may be incomplete.

use serde::{Deserialize, Serialize};
use thiserror::Error;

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
    /// No verifiable evidence: excluded from scores.
    Untrusted,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProvenanceError {
    #[error("connector field `{0}` is empty")]
    MissingField(&'static str),
    /// Write allowlist v1 (#1054): GitHub issues and pull requests only.
    #[error("connector write not allowed for provider `{provider}` and scope `{scope}`")]
    WriteNotAllowed { provider: String, scope: String },
    #[error("connector write needs a dry-run reference and a human confirmation")]
    WriteNotConfirmed,
    #[error("connector write batch must contain between 1 and 50 writes")]
    InvalidWriteBatchSize,
    #[error("connector write batch contains duplicate idempotency keys")]
    DuplicateIdempotencyKey,
    #[error("connector write batch entries must share one dry-run and confirmer")]
    InconsistentWriteBatch,
}

/// Maximum number of writes a human may confirm in one batch (#1054 Q16).
pub const MAX_CONNECTOR_WRITE_BATCH_SIZE: usize = 50;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorAccess {
    ReadOnly,
    Write,
}

/// Consent given for one connector access.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConnectorConsent {
    /// Mandate or consent reference; for GitHub, the GitHub App installation (no PAT, #1054 Q18).
    pub authorization_reference: String,
    pub access: ConnectorAccess,
    /// Dry-run that preceded a write (#1054 Q16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dry_run_reference: Option<String>,
    /// Authenticated human who confirmed the write batch, never an agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed_by: Option<String>,
}

/// External connector an observation was read from or written through.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConnectorProvenance {
    pub provider: String,
    pub external_identifier: String,
    pub scope: String,
    pub consent: ConnectorConsent,
}

/// Auditable record of one connector write batch before and after dispatch.
///
/// This is a persistence contract; connectors must still enforce idempotency and
/// compensation at their dispatch boundary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConnectorWriteJournal {
    pub idempotency_key: String,
    pub provider: String,
    pub scope: String,
    pub authorization_reference: String,
    pub confirmed_by: String,
    pub dry_run_reference: String,
    pub before: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compensation_reference: Option<String>,
    /// RFC 3339 expiration time of the short-lived authorization.
    pub expires_at: String,
}

impl ConnectorWriteJournal {
    /// Validates fields required to audit and safely retry a write batch.
    pub fn validate(&self) -> Result<(), ProvenanceError> {
        for (name, value) in [
            ("idempotency_key", self.idempotency_key.as_str()),
            ("provider", self.provider.as_str()),
            ("scope", self.scope.as_str()),
            (
                "authorization_reference",
                self.authorization_reference.as_str(),
            ),
            ("confirmed_by", self.confirmed_by.as_str()),
            ("dry_run_reference", self.dry_run_reference.as_str()),
            ("before", self.before.as_str()),
            ("expires_at", self.expires_at.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(ProvenanceError::MissingField(name));
            }
        }
        if self.provider != "github" || !matches!(self.scope.as_str(), "issues" | "pull_requests") {
            return Err(ProvenanceError::WriteNotAllowed {
                provider: self.provider.clone(),
                scope: self.scope.clone(),
            });
        }
        if chrono::DateTime::parse_from_rfc3339(&self.expires_at).is_err() {
            return Err(ProvenanceError::MissingField("expires_at"));
        }
        Ok(())
    }
}

/// A GitHub write batch bound to one dry-run and one confirmer.
///
/// The caller must authenticate `confirmed_by`; this type only checks batch consistency.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConnectorWriteBatch {
    pub dry_run_reference: String,
    pub confirmed_by: String,
    pub writes: Vec<ConnectorWriteJournal>,
}

impl ConnectorWriteBatch {
    /// Validates the entire batch before any connector side effect is allowed.
    pub fn validate(&self) -> Result<(), ProvenanceError> {
        if self.writes.is_empty() || self.writes.len() > MAX_CONNECTOR_WRITE_BATCH_SIZE {
            return Err(ProvenanceError::InvalidWriteBatchSize);
        }

        let mut keys = std::collections::HashSet::with_capacity(self.writes.len());
        for write in &self.writes {
            write.validate()?;
            if write.dry_run_reference != self.dry_run_reference
                || write.confirmed_by != self.confirmed_by
            {
                return Err(ProvenanceError::InconsistentWriteBatch);
            }
            if !keys.insert(write.idempotency_key.as_str()) {
                return Err(ProvenanceError::DuplicateIdempotencyKey);
            }
        }
        Ok(())
    }
}

impl ConnectorProvenance {
    /// Consent, scope and external identifier are mandatory; writes are limited to GitHub
    /// issues and pull requests, with a dry-run and a human confirmation (#1054 Q15-Q16).
    pub fn validate(&self) -> Result<(), ProvenanceError> {
        let filled = |value: &str| !value.trim().is_empty();
        for (name, value) in [
            ("provider", self.provider.as_str()),
            ("external_identifier", self.external_identifier.as_str()),
            ("scope", self.scope.as_str()),
            (
                "authorization_reference",
                self.consent.authorization_reference.as_str(),
            ),
        ] {
            if !filled(value) {
                return Err(ProvenanceError::MissingField(name));
            }
        }
        if self.consent.access == ConnectorAccess::Write {
            if self.provider != "github"
                || !matches!(self.scope.as_str(), "issues" | "pull_requests")
            {
                return Err(ProvenanceError::WriteNotAllowed {
                    provider: self.provider.clone(),
                    scope: self.scope.clone(),
                });
            }
            let confirmed = |value: &Option<String>| value.as_deref().is_some_and(filled);
            if !confirmed(&self.consent.dry_run_reference) || !confirmed(&self.consent.confirmed_by)
            {
                return Err(ProvenanceError::WriteNotConfirmed);
            }
        }
        Ok(())
    }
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
    /// Set when the observation comes from an external connector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connector: Option<ConnectorProvenance>,
}

/// `sha256:<64 hex>` or bare 64-hex digest.
#[must_use]
pub fn is_verifiable_hash(reference: &str) -> bool {
    let digest = reference.strip_prefix("sha256:").unwrap_or(reference);
    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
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
            // Set by `AuditRun::with_campaign` when the run is one item of a campaign (#1087).
            campaign_id: None,
            source: record.source.clone(),
            observed_at: run.updated_at.clone(),
            evidence_ref: Some(record.canonical_hash.clone()),
            status: ObservationStatus::Observed,
            // Strictest default rule (revisable): no verifiable evidence, no trust.
            confidence: if is_verifiable_hash(&record.canonical_hash) {
                Confidence::High
            } else {
                Confidence::Untrusted
            },
            incompleteness_reason: None,
            connector: None,
        }
    }

    /// Marks the observation `Incomplete` or `NoEvidence` (no evidence reference kept) with its reason.
    #[must_use]
    pub fn with_gap(mut self, status: ObservationStatus, reason: impl Into<String>) -> Self {
        self.status = status;
        self.incompleteness_reason = Some(reason.into());
        if status == ObservationStatus::NoEvidence {
            self.evidence_ref = None;
        }
        self.confidence = match (status, self.confidence) {
            (ObservationStatus::NoEvidence, _) | (_, Confidence::Untrusted) => {
                Confidence::Untrusted
            }
            _ => Confidence::Low,
        };
        self
    }

    #[must_use]
    pub fn with_connector(mut self, connector: ConnectorProvenance) -> Self {
        self.connector = Some(connector);
        self
    }

    /// Whether the observation may feed a score: verifiable evidence and a consistent contract.
    /// An observation without verifiable evidence is `Untrusted` and left out of scores.
    #[must_use]
    pub fn counts_toward_scores(&self) -> bool {
        self.confidence != Confidence::Untrusted
            && self.evidence_ref.as_deref().is_some_and(is_verifiable_hash)
            && self.is_consistent()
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
        if self
            .connector
            .as_ref()
            .is_some_and(|c| c.validate().is_err())
        {
            return false;
        }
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
            canonical_hash: format!("sha256:{}", "a".repeat(64)),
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

    #[test]
    fn a_campaign_run_tags_every_observation_with_its_campaign() {
        let mut run = run();
        run.provenance.push(ObservationProvenance::for_record(
            &run,
            &record(),
            "SEO",
            "1",
            "u",
        ));
        assert_eq!(run.provenance[0].campaign_id, None);
        let run = run.with_campaign("batch-1");
        assert_eq!(run.provenance[0].campaign_id.as_deref(), Some("batch-1"));
        assert!(serde_json::to_string(&run)
            .unwrap()
            .contains("\"campaign_id\":\"batch-1\""));
    }

    fn github_write() -> ConnectorProvenance {
        ConnectorProvenance {
            provider: "github".into(),
            external_identifier: "org/repo".into(),
            scope: "issues".into(),
            consent: ConnectorConsent {
                authorization_reference: "app-installation-1".into(),
                access: ConnectorAccess::Write,
                dry_run_reference: Some("dry-1".into()),
                confirmed_by: Some("human@example.test".into()),
            },
        }
    }

    #[test]
    fn connector_writes_need_github_scope_dry_run_and_human_confirmation() {
        assert_eq!(github_write().validate(), Ok(()));
        let mut gitlab = github_write();
        gitlab.provider = "gitlab".into();
        assert!(matches!(
            gitlab.validate(),
            Err(ProvenanceError::WriteNotAllowed { .. })
        ));
        let mut contents = github_write();
        contents.scope = "contents".into();
        assert!(matches!(
            contents.validate(),
            Err(ProvenanceError::WriteNotAllowed { .. })
        ));
        let mut unconfirmed = github_write();
        unconfirmed.consent.confirmed_by = None;
        assert_eq!(
            unconfirmed.validate(),
            Err(ProvenanceError::WriteNotConfirmed)
        );
        let mut no_consent = github_write();
        no_consent.consent.authorization_reference = " ".into();
        assert_eq!(
            no_consent.validate(),
            Err(ProvenanceError::MissingField("authorization_reference"))
        );
        let provenance = ObservationProvenance::for_record(&run(), &record(), "SEO", "1", "u")
            .with_connector(unconfirmed);
        assert!(!provenance.is_consistent());
    }

    #[test]
    fn connector_write_journal_requires_idempotency_confirmation_and_compensation_data() {
        let journal = ConnectorWriteJournal {
            idempotency_key: "batch-1".into(),
            provider: "github".into(),
            scope: "issues".into(),
            authorization_reference: "installation-1".into(),
            confirmed_by: "human".into(),
            dry_run_reference: "dry-1".into(),
            before: "issue absent".into(),
            after: Some("issue #5 created".into()),
            compensation_reference: Some("close issue #5".into()),
            expires_at: "2026-12-28T12:00:00Z".into(),
        };
        assert_eq!(journal.validate(), Ok(()));
        let mut unkeyed = journal.clone();
        unkeyed.idempotency_key.clear();
        assert_eq!(
            unkeyed.validate(),
            Err(ProvenanceError::MissingField("idempotency_key"))
        );
        let mut expired_format = journal.clone();
        expired_format.expires_at = "tomorrow".into();
        assert_eq!(
            expired_format.validate(),
            Err(ProvenanceError::MissingField("expires_at"))
        );
        let mut destructive = journal;
        destructive.scope = "contents".into();
        assert!(matches!(
            destructive.validate(),
            Err(ProvenanceError::WriteNotAllowed { .. })
        ));
    }

    #[test]
    fn connector_write_batches_are_capped_and_bound_to_one_human_confirmation() {
        let write = |idempotency_key: String| ConnectorWriteJournal {
            idempotency_key,
            provider: "github".into(),
            scope: "issues".into(),
            authorization_reference: "installation-1".into(),
            confirmed_by: "octocat".into(),
            dry_run_reference: "dry-1".into(),
            before: "issue absent".into(),
            after: None,
            compensation_reference: None,
            expires_at: "2026-12-28T12:00:00Z".into(),
        };
        let batch = |writes| ConnectorWriteBatch {
            dry_run_reference: "dry-1".into(),
            confirmed_by: "octocat".into(),
            writes,
        };

        assert!(batch((0..50).map(|i| write(format!("key-{i}"))).collect())
            .validate()
            .is_ok());
        assert_eq!(
            batch(vec![]).validate(),
            Err(ProvenanceError::InvalidWriteBatchSize)
        );
        assert_eq!(
            batch((0..51).map(|i| write(format!("key-{i}"))).collect()).validate(),
            Err(ProvenanceError::InvalidWriteBatchSize)
        );
        assert_eq!(
            batch(vec![write("same".into()), write("same".into())]).validate(),
            Err(ProvenanceError::DuplicateIdempotencyKey)
        );

        let mut other_human = write("key-1".into());
        other_human.confirmed_by = "agent".into();
        assert_eq!(
            batch(vec![other_human]).validate(),
            Err(ProvenanceError::InconsistentWriteBatch)
        );

        let mut other_dry_run = write("key-2".into());
        other_dry_run.dry_run_reference = "dry-2".into();
        assert_eq!(
            batch(vec![other_dry_run]).validate(),
            Err(ProvenanceError::InconsistentWriteBatch)
        );
    }

    #[test]
    fn evidence_that_cannot_be_verified_is_untrusted_and_left_out_of_scores() {
        let ok = ObservationProvenance::for_record(&run(), &record(), "SEO", "1", "u");
        assert!(ok.counts_toward_scores());
        let mut weak = record();
        weak.canonical_hash = "not-a-digest".into();
        let weak = ObservationProvenance::for_record(&run(), &weak, "SEO", "1", "u");
        assert_eq!(weak.confidence, Confidence::Untrusted);
        assert!(!weak.counts_toward_scores());
        let none = ok.with_gap(ObservationStatus::NoEvidence, "vide");
        assert_eq!(none.confidence, Confidence::Untrusted);
        assert!(!none.counts_toward_scores());
    }
}
