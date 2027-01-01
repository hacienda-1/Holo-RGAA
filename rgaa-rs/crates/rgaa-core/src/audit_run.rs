//! Versioned, domain-neutral context for a Holo audit run.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// Schema version for newly-created global audit runs.
pub const AUDIT_RUN_SCHEMA_VERSION: u16 = 1;

/// Shared source that started or supplied an audit run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AuditRunSource {
    Url,
    Import,
    Schedule,
    Api,
}

/// Lifecycle of a run, independent of any domain verdict.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AuditRunLifecycle {
    Queued,
    Running,
    Completed,
    Failed,
}

/// Domain observation or reusable evidence reference with its own fingerprint.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditRunRecord {
    pub domain: String,
    /// Emitting tool (for example, `"chrome"`), distinct from the run trigger [`AuditRunSource`].
    pub source: String,
    pub completeness: String,
    pub provenance: String,
    pub canonical_hash: String,
    #[serde(
        default,
        deserialize_with = "deserialize_payload",
        skip_serializing_if = "Option::is_none"
    )]
    pub payload: Option<Value>,
}

fn deserialize_payload<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

/// Account and asset scoped envelope shared by all Holo audit domains.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditRun {
    pub schema_version: u16,
    pub run_id: String,
    pub organization_id: String,
    pub account_id: String,
    pub asset_id: String,
    pub source: AuditRunSource,
    pub created_at: String,
    pub updated_at: String,
    pub lifecycle: AuditRunLifecycle,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captures: Vec<AuditRunRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observations: Vec<AuditRunRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence_bundles: Vec<AuditRunRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_decisions: Vec<AuditRunRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remediation_references: Vec<AuditRunRecord>,
    /// Cross-domain provenance of `observations`, one entry per observation, kept per domain.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provenance: Vec<crate::ObservationProvenance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_fingerprint: Option<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AuditRunError {
    #[error("audit run account or asset binding does not match")]
    ForeignBinding,
    #[error("unsupported audit run schema version: {0}")]
    UnsupportedSchemaVersion(u16),
}

impl AuditRun {
    /// Builds the reusable RGAA observation from the existing audit output without
    /// recalculating or replacing any criterion verdict.
    #[must_use]
    pub fn from_rgaa_result(
        audit: &crate::AuditResult,
        organization_id: impl Into<String>,
        account_id: impl Into<String>,
    ) -> Self {
        let criteria: Vec<_> = audit
            .pages
            .iter()
            .flat_map(|page| {
                page.criteria
                    .iter()
                    .map(move |criterion| (criterion, page.url.as_str()))
            })
            .chain(
                audit
                    .site_criteria
                    .iter()
                    .map(|criterion| (criterion, crate::types::TRANSVERSE_PAGE_URL)),
            )
            .map(|(criterion, page_url)| {
                let plan = crate::EnginePlan::get(&criterion.criterion_id);
                serde_json::json!({
                    "criterion_id": criterion.criterion_id,
                    "title": criterion.title,
                    "mechanism": criterion.source,
                    "engine": plan.map(|entry| entry.primary),
                    "status": criterion.status,
                    "automated_verdict": criterion.automated_verdict,
                    "verified_status": criterion.verified_status,
                    "verdict_basis": criterion.verdict_basis,
                    "coverage": criterion.tests,
                    "source": criterion.source,
                    "evidence": criterion.evidence,
                    "evidence_identity": criterion.evidence.iter().map(|evidence| &evidence.hash).collect::<Vec<_>>(),
                    "review_required": criterion.review_required,
                    "review_reason": criterion.review_reason,
                    "review_events": criterion.review_events,
                    "page_url": page_url,
                })
            })
            .collect();
        let payload = serde_json::json!({
            "referential_version": "RGAA 4.1.2",
            "engine_plan": crate::EnginePlan::owned_by(crate::PlanEngine::Deterministic)
                .into_iter()
                .chain(crate::EnginePlan::owned_by(crate::PlanEngine::AxeCore))
                .chain(crate::EnginePlan::owned_by(crate::PlanEngine::Holo))
                .chain(crate::EnginePlan::owned_by(crate::PlanEngine::Human))
                .map(|id| crate::EnginePlan::get(id).expect("owned plan criterion exists"))
                .collect::<Vec<_>>(),
            "engine_capabilities": {
                "obscura_version": audit.navigateur_audit,
                "chrome_route": "not used by current pipeline",
                "axe_core": true,
                "holo": {
                    // shortcut: mode read from env (same source as the pipeline), not carried on AuditResult; upgrade if envelopes are built in another process.
                    "coverage_mode": crate::LlmCoverage::from_env().as_str(),
                    "eligible_unresolved_only": crate::LlmCoverage::from_env() == crate::LlmCoverage::Owned,
                    "used": criteria.iter().any(|finding| {
                        let is_agent = |source: &Value| source.as_str().is_some_and(|source| {
                            source == "agent" || source.starts_with("agent-")
                        });
                        is_agent(&finding["source"])
                            || finding["coverage"].as_array().is_some_and(|tests| {
                                tests.iter().any(|test| is_agent(&test["source"]))
                            })
                    })
                }
            },
            "page_sample_scope": {
                "pages": audit.pages.iter().map(|page| &page.url).collect::<Vec<_>>(),
                "complete": audit.audit_complete,
                "audit_type": audit.audit_type,
                "page_count": audit.pages.len()
            },
            "criteria": criteria,
            "summary": {
                "audit_complete": audit.audit_complete,
                "automatic_verdict_coverage_percent": audit.automatic_verdict_coverage_percent,
                "test_evidence_coverage_percent": audit.test_evidence_coverage_percent
            }
        });
        let canonical_hash = crate::domain_observation_detail_sha256(&payload);
        let capture_payload = serde_json::json!({
            "referential_version": "RGAA 4.1.2",
            "engine_capabilities": payload["engine_capabilities"],
            "page_sample_scope": payload["page_sample_scope"]
        });
        let capture_hash = crate::domain_observation_detail_sha256(&capture_payload);
        let now = chrono::Utc::now().to_rfc3339();
        let unresolved = audit
            .pages
            .iter()
            .flat_map(|page| &page.criteria)
            .chain(&audit.site_criteria)
            .filter(|criterion| {
                matches!(
                    criterion.status,
                    crate::CriterionStatus::NeedsReview
                        | crate::CriterionStatus::NotTested
                        | crate::CriterionStatus::Error
                )
            })
            .count();
        let mut run = Self {
            schema_version: AUDIT_RUN_SCHEMA_VERSION,
            run_id: audit.audit_id.clone(),
            organization_id: organization_id.into(),
            account_id: account_id.into(),
            asset_id: audit.url.clone(),
            source: AuditRunSource::Url,
            created_at: now.clone(),
            updated_at: now,
            lifecycle: AuditRunLifecycle::Completed,
            captures: vec![AuditRunRecord {
                domain: "rgaa".into(),
                source: "obscura".into(),
                completeness: if audit.audit_complete {
                    "complete"
                } else {
                    "incomplete"
                }
                .into(),
                provenance: audit.url.clone(),
                canonical_hash: capture_hash,
                payload: Some(capture_payload),
            }],
            observations: vec![AuditRunRecord {
                domain: "rgaa".into(),
                source: "rgaa-orchestrator".into(),
                completeness: if audit.audit_complete {
                    "complete"
                } else {
                    "incomplete"
                }
                .into(),
                provenance: audit.url.clone(),
                canonical_hash: canonical_hash.clone(),
                payload: Some(payload),
            }],
            evidence_bundles: Vec::new(),
            review_decisions: Vec::new(),
            remediation_references: Vec::new(),
            provenance: Vec::new(),
            report_fingerprint: Some(canonical_hash),
        };
        let mut provenance = crate::ObservationProvenance::for_record(
            &run,
            &run.observations[0],
            "RGAA",
            "4.1.2",
            &audit.url,
        );
        if !audit.audit_complete {
            provenance = provenance.with_gap(
                crate::ObservationStatus::Incomplete,
                format!("audit incomplet : {unresolved} critère(s) non conclus (à vérifier, non testés ou en erreur)"),
            );
        }
        run.provenance.push(provenance);
        run.attach_domain_observations(audit);
        run
    }

    /// RGAA run when the audit evaluates A11y (or no domain is named), owner-only run otherwise.
    #[must_use]
    pub fn from_result_for_domains(
        audit: &crate::AuditResult,
        domains: &[crate::AuditDomain],
        organization_id: impl Into<String>,
        account_id: impl Into<String>,
    ) -> Self {
        if !domains.is_empty() && !domains.contains(&crate::AuditDomain::A11y) {
            Self::from_domain_only_result(audit, organization_id, account_id)
        } else {
            Self::from_rgaa_result(audit, organization_id, account_id)
        }
    }

    /// Builds a run for a domain-only audit: no RGAA record, the owning account is kept
    /// (`compte_de_l_audit` reads it) and Performance and RGESN observations, if any, are attached.
    #[must_use]
    pub fn from_domain_only_result(
        audit: &crate::AuditResult,
        organization_id: impl Into<String>,
        account_id: impl Into<String>,
    ) -> Self {
        let now = chrono::Utc::now().to_rfc3339();
        let mut run = Self {
            schema_version: AUDIT_RUN_SCHEMA_VERSION,
            run_id: audit.audit_id.clone(),
            organization_id: organization_id.into(),
            account_id: account_id.into(),
            asset_id: audit.url.clone(),
            source: AuditRunSource::Url,
            created_at: now.clone(),
            updated_at: now,
            lifecycle: AuditRunLifecycle::Completed,
            captures: Vec::new(),
            observations: Vec::new(),
            evidence_bundles: Vec::new(),
            review_decisions: Vec::new(),
            remediation_references: Vec::new(),
            provenance: Vec::new(),
            report_fingerprint: None,
        };
        run.attach_domain_observations(audit);
        run
    }

    /// Adds the missing observations of every non-RGAA domain to an existing run, including
    /// replays. Each one carries the provenance contract of its domain: no domain is attached
    /// without a declared referential and version.
    pub fn attach_domain_observations(&mut self, audit: &crate::AuditResult) {
        use crate::AuditDomain::{
            AssistantsIa, Contenu, Delivrabilite, Obsolescence, Performance, Rgesn, Securite, Seo,
            Traceurs,
        };
        for domain in [
            Seo,
            Securite,
            Delivrabilite,
            Obsolescence,
            Traceurs,
            AssistantsIa,
            Performance,
            Rgesn,
            Contenu,
        ] {
            self.attach_one_domain(audit, domain);
        }
    }

    /// `(record domain, subject, referential, version)` of a non-RGAA domain; `None` for A11y,
    /// whose run is built by `from_rgaa_result`. RGESN declares the catalogue version embedded in
    /// `rgaa-core` (owner decision, #1043); the other domains declare the audit control that
    /// produces them (`F-AUD-n`, schema 1) until the owner names their published referential.
    fn domain_contract(
        domain: crate::AuditDomain,
    ) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
        use crate::AuditDomain as D;
        Some(match domain {
            D::A11y => return None,
            D::Seo => ("seo", "SEO", "SEO", "schema 1"),
            D::Securite => ("securite", "de sécurité", "F-AUD-3", "schema 1"),
            D::Delivrabilite => ("delivrabilite", "de délivrabilité", "F-AUD-2", "schema 1"),
            D::Obsolescence => ("obsolescence", "d'obsolescence", "F-AUD-4", "schema 1"),
            D::Traceurs => ("traceurs", "de traceurs", "F-AUD-7", "schema 1"),
            D::AssistantsIa => ("assistants_ia", "d'assistants IA", "F-AUD-5", "schema 1"),
            D::Performance => ("performance", "de performance", "F-AUD-8", "schema 1"),
            D::Rgesn => (
                "rgesn",
                "RGESN",
                "RGESN",
                crate::rgesn::RgesnCatalog::version(),
            ),
            D::Contenu => ("contenu", "de contenu", "F-AUD-11", "schema 1"),
        })
    }

    fn attach_one_domain(&mut self, audit: &crate::AuditResult, domain: crate::AuditDomain) {
        let Some((record_domain, subject, referential, default_version)) =
            Self::domain_contract(domain)
        else {
            return;
        };
        // The version is left out of the key: a replay after a catalogue bump must not duplicate a
        // measurement already attached under the version it was judged against.
        let measured = |record: &AuditRunRecord| {
            let mut payload = record.payload.clone();
            if let Some(fields) = payload.as_mut().and_then(serde_json::Value::as_object_mut) {
                fields.remove("referential_version");
            }
            (
                record.domain.clone(),
                record.source.clone(),
                serde_json::to_string(&payload).unwrap_or_default(),
            )
        };
        let mut seen: std::collections::HashSet<_> =
            self.observations.iter().map(measured).collect();
        for observation in audit
            .domain_observations
            .iter()
            .filter(|observation| observation.domain == domain)
        {
            // A control that records the referential version it ran against (SEO) keeps it.
            let version = observation.detail["version_referentiel"]
                .as_u64()
                .map_or_else(|| default_version.to_owned(), |v| v.to_string());
            let version = version.as_str();
            let has_verifiable_evidence = observation
                .evidence_sha256
                .as_deref()
                .is_some_and(crate::is_verifiable_hash);
            let payload = serde_json::json!({
                "referential_version": version,
                "coverage": {
                    "state": observation.state,
                    "complete": observation.complete,
                    "evidence_sha256": observation.evidence_sha256,
                },
                "subject_url": observation.subject_url,
                "observed_at": observation.observed_at,
                "detail": observation.detail,
            });
            let record = AuditRunRecord {
                domain: record_domain.into(),
                source: observation.source.clone(),
                completeness: if observation.complete
                    && observation.state != crate::DomainObservationState::NeedsReview
                    && observation.state != crate::DomainObservationState::Unknown
                    && has_verifiable_evidence
                {
                    "complete"
                } else {
                    "incomplete"
                }
                .into(),
                provenance: observation.subject_url.clone(),
                canonical_hash: crate::domain_observation_detail_sha256(&payload),
                payload: Some(payload),
            };
            if !seen.insert(measured(&record)) {
                continue;
            }
            let mut provenance = crate::ObservationProvenance::for_record(
                self,
                &record,
                referential,
                version,
                &observation.subject_url,
            );
            provenance.observed_at.clone_from(&observation.observed_at);
            if !has_verifiable_evidence {
                provenance = provenance.with_gap(
                    crate::ObservationStatus::NoEvidence,
                    format!("aucune preuve {subject} vérifiable collectée"),
                );
            } else if observation.complete
                && (observation.detail["statut"] == "not_applicable"
                    || observation.detail["verdict"] == "non_applicable")
            {
                // Not applicable is a verdict of its own, not an observed or incomplete result.
                provenance.status = crate::ObservationStatus::NotApplicable;
            } else if !observation.complete
                || matches!(
                    observation.state,
                    crate::DomainObservationState::NeedsReview
                        | crate::DomainObservationState::Unknown
                )
            {
                provenance = provenance.with_gap(
                    crate::ObservationStatus::Incomplete,
                    format!(
                        "observation {subject} à revoir (état : {})",
                        observation.state
                    ),
                );
            }
            self.observations.push(record);
            self.provenance.push(provenance);
        }
    }

    /// Ties every observation of the run to the campaign (the batch id, #1087) it was audited in.
    #[must_use]
    pub fn with_campaign(mut self, campaign_id: &str) -> Self {
        for entry in &mut self.provenance {
            entry.campaign_id = Some(campaign_id.to_owned());
        }
        self
    }

    /// Rejects runs whose schema version differs from the supported one.
    pub fn validate_schema(&self) -> Result<(), AuditRunError> {
        if self.schema_version != AUDIT_RUN_SCHEMA_VERSION {
            return Err(AuditRunError::UnsupportedSchemaVersion(self.schema_version));
        }
        Ok(())
    }

    /// Rejects a run or handoff whose account or asset differs from the run binding.
    pub fn validate_binding(
        &self,
        organization_id: &str,
        account_id: &str,
        asset_id: &str,
    ) -> Result<(), AuditRunError> {
        if self.organization_id != organization_id
            || self.account_id != account_id
            || self.asset_id != asset_id
            || self.provenance.iter().any(|entry| {
                entry.organization_id != organization_id
                    || entry.account_id != account_id
                    || entry.asset_id != asset_id
            })
        {
            return Err(AuditRunError::ForeignBinding);
        }
        Ok(())
    }

    /// Returns stable JSON with recursively sorted object keys for replay and hashing.
    #[must_use]
    pub fn canonical_json(&self) -> String {
        let value = serde_json::to_value(self).expect("AuditRun is serializable");
        serde_json::to_string(&crate::domain_observation::canonical_value(value))
            .expect("JSON value is serializable")
    }
}
