use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use rgaa_core::AuditResult;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GetAuditInput {
    pub audit_id: String,
}

/// What the auditor decides about the proposed page sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DecisionEchantillonInput {
    /// Keep the proposed sample as is.
    Accepter,
    /// Replace it with `urls`; `justification` is then required.
    Remplacer,
}

/// Input of `a11y.valider_echantillon`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ValiderEchantillonInput {
    /// Stored audit whose sample is decided (from `audit_url` with `stored: true`).
    pub audit_id: String,
    pub decision: DecisionEchantillonInput,
    /// Replacement URLs (http or https), with `decision: remplacer` only.
    #[serde(default)]
    pub urls: Vec<String>,
    /// Why the proposal is replaced; required with `decision: remplacer`.
    #[serde(default)]
    pub justification: Option<String>,
    /// Auditor name.
    pub auteur: String,
}

impl ValiderEchantillonInput {
    /// The core decision; URLs or a justification sent with `accepter` are refused
    /// rather than silently ignored.
    pub fn decision(&self) -> Result<rgaa_core::DecisionEchantillon, String> {
        match self.decision {
            DecisionEchantillonInput::Accepter => {
                if !self.urls.is_empty() || self.justification.is_some() {
                    return Err("`accepter` ne prend ni `urls` ni `justification`".to_owned());
                }
                Ok(rgaa_core::DecisionEchantillon::Accepter)
            }
            DecisionEchantillonInput::Remplacer => Ok(rgaa_core::DecisionEchantillon::Remplacer {
                urls: self.urls.clone(),
                justification: self.justification.clone().unwrap_or_default(),
            }),
        }
    }
}

/// Output of `a11y.valider_echantillon`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ValiderEchantillonOutput {
    pub audit_id: String,
    /// Sample now in force, read back from the decision log.
    pub echantillon: rgaa_core::EchantillonRetenu,
    /// Retained URLs this audit did not cover: audit them before declaring.
    pub urls_non_auditees: Vec<String>,
}

/// Entrée de `a11y.reaudit` (#451).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReauditInput {
    /// Le réaudit : un audit enregistré.
    pub audit_id: String,
    /// L'audit initial. Absent : l'audit enregistré juste avant `audit_id` sur la même URL.
    #[serde(default)]
    pub reference_audit_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ListAuditsInput {
    #[serde(default = "default_audit_page_size")]
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AuditSummaryDto {
    pub id: String,
    pub url: String,
    pub taux_global: f64,
    pub etat_conformite: String,
    #[schemars(with = "String")]
    pub created_at: chrono::DateTime<chrono::Utc>,
}

impl From<rgaa_local_store::AuditSummary> for AuditSummaryDto {
    fn from(summary: rgaa_local_store::AuditSummary) -> Self {
        Self {
            id: summary.id,
            url: summary.url,
            taux_global: summary.taux_global,
            etat_conformite: summary.etat_conformite,
            created_at: summary.created_at,
        }
    }
}

fn default_audit_page_size() -> usize {
    50
}

/// Verdict of one criterion; evidence stays in `analyze`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AuditCriterionStatusDto {
    pub criterion_id: String,
    pub status: rgaa_core::CriterionStatus,
}

/// Criterion verdicts of one audited page.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PageCriteriaDto {
    pub url: String,
    pub criteria: Vec<AuditCriterionStatusDto>,
}

fn statuts(criteres: Vec<rgaa_core::CriterionResult>) -> Vec<AuditCriterionStatusDto> {
    criteres
        .into_iter()
        .map(|c| AuditCriterionStatusDto {
            criterion_id: c.criterion_id,
            status: c.status,
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AuditResultDto {
    pub audit_id: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<serde_json::Value>")]
    pub audit_run: Option<rgaa_core::AuditRun>,
    pub taux_global: f64,
    pub etat_conformite: String,
    pub passed: usize,
    pub failed: usize,
    pub na: usize,
    pub duration_ms: u64,
    #[serde(default)]
    #[schemars(with = "Vec<serde_json::Value>")]
    pub domain_observations: Vec<rgaa_core::DomainObservation>,
    /// Page sample proposed by the pipeline; decide it with `a11y.valider_echantillon`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub echantillon_propose: Vec<rgaa_core::PageProposee>,
    /// Status of every criterion, page by page (#244 B1).
    #[serde(default)]
    pub pages: Vec<PageCriteriaDto>,
    /// Criteria decided once for the whole site ("set of pages" criteria); absent from `pages`.
    #[serde(default)]
    pub site_criteria: Vec<AuditCriterionStatusDto>,
}

impl From<AuditResult> for AuditResultDto {
    fn from(result: AuditResult) -> Self {
        Self {
            audit_id: result.audit_id,
            url: result.url,
            audit_run: result.audit_run,
            taux_global: result.taux_global,
            etat_conformite: result.etat_conformite,
            passed: result.passed,
            failed: result.failed,
            na: result.na,
            duration_ms: result.duration_ms,
            domain_observations: result.domain_observations,
            echantillon_propose: result.echantillon_propose,
            pages: result
                .pages
                .into_iter()
                .map(|p| PageCriteriaDto {
                    url: p.url,
                    criteria: statuts(p.criteria),
                })
                .collect(),
            site_criteria: statuts(result.site_criteria),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GuidedStepDto {
    Navigate { url: String },
    AccessibilityTree,
    PressKey { key: String },
    ClickRef { reference: String },
    FillRef { reference: String, value: String },
    Screenshot,
    AssertState { expected: serde_json::Value },
}

impl From<GuidedStepDto> for rgaa_obscura::GuidedStep {
    fn from(step: GuidedStepDto) -> Self {
        match step {
            GuidedStepDto::Navigate { url } => Self::Navigate { url },
            GuidedStepDto::AccessibilityTree => Self::AccessibilityTree,
            GuidedStepDto::PressKey { key } => Self::PressKey { key },
            GuidedStepDto::ClickRef { reference } => Self::ClickRef { reference },
            GuidedStepDto::FillRef { reference, value } => Self::FillRef { reference, value },
            GuidedStepDto::Screenshot => Self::Screenshot,
            GuidedStepDto::AssertState { expected } => Self::AssertState { expected },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GuidedTestInput {
    pub id: String,
    pub version: u32,
    #[serde(default)]
    pub preconditions: Vec<String>,
    pub steps: Vec<GuidedStepDto>,
    #[serde(default)]
    pub criterion_mapping: Vec<String>,
    #[serde(default)]
    pub evidence_requirements: Vec<String>,
}

impl From<GuidedTestInput> for rgaa_obscura::GuidedTest {
    fn from(test: GuidedTestInput) -> Self {
        Self {
            id: test.id,
            version: test.version,
            preconditions: test.preconditions,
            steps: test.steps.into_iter().map(Into::into).collect(),
            criterion_mapping: test.criterion_mapping,
            evidence_requirements: test.evidence_requirements,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TerminationReasonDto {
    Completed,
    MissingReference,
    AssertionFailed,
    KeyboardTrap,
    Timeout,
    NavigationError,
    ExecutionError,
    InvalidOrdering,
}

impl From<rgaa_obscura::TerminationReason> for TerminationReasonDto {
    fn from(reason: rgaa_obscura::TerminationReason) -> Self {
        match reason {
            rgaa_obscura::TerminationReason::Completed => Self::Completed,
            rgaa_obscura::TerminationReason::MissingReference => Self::MissingReference,
            rgaa_obscura::TerminationReason::AssertionFailed => Self::AssertionFailed,
            rgaa_obscura::TerminationReason::KeyboardTrap => Self::KeyboardTrap,
            rgaa_obscura::TerminationReason::Timeout => Self::Timeout,
            rgaa_obscura::TerminationReason::NavigationError => Self::NavigationError,
            rgaa_obscura::TerminationReason::ExecutionError => Self::ExecutionError,
            rgaa_obscura::TerminationReason::InvalidOrdering => Self::InvalidOrdering,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct GuidedEvidenceDto {
    pub kind: String,
    pub path: String,
    pub sha256: String,
}

impl From<rgaa_obscura::EvidenceRef> for GuidedEvidenceDto {
    fn from(evidence: rgaa_obscura::EvidenceRef) -> Self {
        Self {
            kind: evidence.kind,
            path: evidence.path,
            sha256: evidence.sha256,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct GuidedTestResponse {
    pub issues: Vec<String>,
    pub unanalyzed_elements: Vec<String>,
    pub terminated_reason: TerminationReasonDto,
    pub completed_steps: usize,
    pub evidence: Vec<GuidedEvidenceDto>,
    pub manual_review_required: bool,
}

impl From<rgaa_obscura::GuidedRunResult> for GuidedTestResponse {
    fn from(result: rgaa_obscura::GuidedRunResult) -> Self {
        Self {
            issues: result.issues,
            unanalyzed_elements: result.unanalyzed_elements,
            terminated_reason: result.terminated_reason.into(),
            completed_steps: result.completed_steps,
            evidence: result.evidence.into_iter().map(Into::into).collect(),
            manual_review_required: result.manual_review_required,
        }
    }
}

/// Public IGT status exposed by the MCP transport.
///
/// This enum is `#[non_exhaustive]`: downstream exhaustive matches need a
/// wildcard arm. `NotExecutable` is a new variant, so this is a breaking Rust
/// API change recorded as version 0.2.0 in `SPEC.md`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum IgtStatus {
    Complete,
    Incomplete,
    /// Focus did not move after Tab, so the keyboard test could not run.
    NotExecutable,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct IgtIssueDto {
    pub rule: String,
    pub element: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct IgtElementDto {
    pub role: String,
    pub name: String,
    pub value: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct IgtResultDto {
    pub status: IgtStatus,
    pub issues: Vec<IgtIssueDto>,
    pub igt_elements: Vec<IgtElementDto>,
    pub terminated_reason: Option<TerminationReasonDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct IgtResultsDto {
    pub keyboard: IgtResultDto,
}

impl From<rgaa_obscura::IgtResult> for IgtResultDto {
    fn from(result: rgaa_obscura::IgtResult) -> Self {
        let status = match result.status.as_str() {
            "complete" => IgtStatus::Complete,
            "not_executable" => IgtStatus::NotExecutable,
            "incomplete" => IgtStatus::Incomplete,
            _ => IgtStatus::Incomplete,
        };

        Self::from_status(result, status)
    }
}

impl IgtResultDto {
    fn from_status(result: rgaa_obscura::IgtResult, status: IgtStatus) -> Self {
        Self {
            status,
            issues: result
                .issues
                .into_iter()
                .map(|i| IgtIssueDto {
                    rule: i.rule,
                    element: i.element,
                    description: i.description,
                })
                .collect(),
            igt_elements: result
                .igt_elements
                .into_iter()
                .map(|e| IgtElementDto {
                    role: e.role,
                    name: e.name,
                    value: e.value,
                    description: e.description,
                })
                .collect(),
            terminated_reason: result.terminated_reason.map(Into::into),
        }
    }

    /// Converts an Obscura keyboard result while validating its public status.
    ///
    /// # Errors
    /// Returns `RgaaError::InvalidStatus` when the result contains an unknown status.
    #[must_use = "handle unknown IGT statuses before using the DTO"]
    pub fn try_from_result(result: rgaa_obscura::IgtResult) -> rgaa_core::Result<Self> {
        let status = match result.status.as_str() {
            "complete" => IgtStatus::Complete,
            "incomplete" => IgtStatus::Incomplete,
            "not_executable" => IgtStatus::NotExecutable,
            unknown => {
                return Err(rgaa_core::RgaaError::InvalidStatus(format!(
                    "unknown IGT status: {unknown}"
                )));
            }
        };
        Ok(Self::from_status(result, status))
    }
}

impl From<rgaa_obscura::IgtResults> for IgtResultsDto {
    fn from(results: rgaa_obscura::IgtResults) -> Self {
        Self {
            keyboard: results.keyboard.into(),
        }
    }
}

impl IgtResultsDto {
    pub(crate) fn from_legacy(results: rgaa_obscura::IgtResults) -> Self {
        results.into()
    }

    /// Converts an Obscura IGT result while validating each public status.
    ///
    /// # Errors
    /// Returns `RgaaError::InvalidStatus` when any result contains an unknown status.
    #[must_use = "handle unknown IGT statuses before using the DTO"]
    pub fn try_from_results(results: rgaa_obscura::IgtResults) -> rgaa_core::Result<Self> {
        Ok(Self {
            keyboard: IgtResultDto::try_from_result(results.keyboard)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_result_dto_exposes_domain_observations_and_keeps_rgaa_summary() {
        let result = AuditResult {
            echantillon_propose: Vec::new(),
            cost: None,
            audit_run: None,
            audit_id: "seo-audit".into(),
            url: "https://example.test".into(),
            navigateur_audit: None,
            pages: Vec::new(),
            site_criteria: Vec::new(),
            total_criteria: 0,
            passed: 0,
            failed: 0,
            na: 0,
            overall_compliance: 0.0,
            taux_global: 0.0,
            coverage_percent: 0.0,
            automatic_verdict_coverage_percent: 0.0,
            test_evidence_coverage_percent: 0.0,
            verified_compliance_percent: 0.0,
            etat_conformite: "observations de domaine uniquement".into(),
            duration_ms: 10,
            audit_complete: false,
            audit_type: rgaa_core::AuditType::Complet,
            domain_observations: vec![rgaa_core::DomainObservation {
                domain: rgaa_core::AuditDomain::Seo,
                subject_url: "https://example.test/".into(),
                source: "llms.txt".into(),
                state: rgaa_core::DomainObservationState::Observed,
                detail: serde_json::json!({"http_status": 200}),
                observed_at: "2026-12-13T00:00:00Z".into(),
                complete: true,
                evidence_sha256: Some("b".repeat(64)),
            }],
            preuves_plugins: Vec::new(),
        };
        let mut result = result;
        result.audit_run = Some(rgaa_core::AuditRun::from_rgaa_result(
            &result,
            "org-test",
            "account-test",
        ));
        let value = serde_json::to_value(AuditResultDto::from(result)).unwrap();
        assert_eq!(value["taux_global"], 0.0);
        assert_eq!(value["passed"], 0);
        assert_eq!(value["domain_observations"][0]["source"], "llms.txt");
        assert_eq!(value["audit_run"]["account_id"], "account-test");
        assert_eq!(
            value["domain_observations"][0]["detail"]["http_status"],
            200
        );
    }

    #[test]
    fn audit_result_dto_exposes_every_criterion_status_per_page_and_site() {
        let critere = |id: &str, status: &str| -> rgaa_core::CriterionResult {
            serde_json::from_value(serde_json::json!({
                "criterion_id": id, "title": "t", "classification": "Deterministe",
                "status": status, "violations": [], "confidence": null,
                "justification": null, "source": "axe-core"
            }))
            .unwrap()
        };
        let mut result: AuditResult = serde_json::from_value(serde_json::json!({
            "audit_id": "a", "url": "https://example.test", "navigateur_audit": null,
            "pages": [], "total_criteria": 0, "passed": 0, "failed": 0, "na": 0,
            "overall_compliance": 0.0, "taux_global": 0.0, "coverage_percent": 0.0,
            "etat_conformite": "non conforme", "duration_ms": 1
        }))
        .unwrap();
        result.pages.push(rgaa_core::PageResult {
            url: "https://example.test/".into(),
            title: None,
            criteria: vec![critere("1.1", "pass"), critere("3.2", "not_tested")],
            compliance_rate: 0.0,
            crawl_depth: 0,
        });
        result.site_criteria = vec![critere("12.1", "needs_review")];
        let value = serde_json::to_value(AuditResultDto::from(result)).unwrap();
        assert_eq!(value["pages"][0]["url"], "https://example.test/");
        assert_eq!(value["pages"][0]["criteria"][0]["criterion_id"], "1.1");
        assert_eq!(value["pages"][0]["criteria"][0]["status"], "pass");
        assert_eq!(value["pages"][0]["criteria"][1]["status"], "not_tested");
        assert_eq!(value["site_criteria"][0]["criterion_id"], "12.1");
        assert_eq!(value["site_criteria"][0]["status"], "needs_review");
    }

    #[test]
    fn not_executable_status_survives_mcp_conversion() {
        let result = IgtResultDto::try_from_result(rgaa_obscura::IgtResult {
            status: "not_executable".into(),
            issues: vec![],
            igt_elements: vec![],
            terminated_reason: None,
        })
        .unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap()["status"],
            "not_executable"
        );
    }

    #[test]
    fn unknown_status_is_rejected_during_mcp_conversion() {
        let result = IgtResultDto::try_from_result(rgaa_obscura::IgtResult {
            status: "future_status".into(),
            issues: vec![],
            igt_elements: vec![],
            terminated_reason: None,
        });

        assert!(matches!(
            result.unwrap_err(),
            rgaa_core::RgaaError::InvalidStatus(message) if message == "unknown IGT status: future_status"
        ));
    }

    #[test]
    fn historical_from_conversions_remain_available() {
        let result = rgaa_obscura::IgtResult {
            status: "future_status".into(),
            issues: vec![],
            igt_elements: vec![],
            terminated_reason: None,
        };
        let dto: IgtResultDto = result.into();
        assert_eq!(dto.status, IgtStatus::Incomplete);
    }
}
