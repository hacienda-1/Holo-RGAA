use crate::{merge, site_comparison, sitemap_links, transverse};
use rgaa_agent::agent::{AuditEstimateBudget, PageEstimateBudget, RgaaAgent};
use rgaa_browser_tools::{BrowserSession, ToolContext};
use rgaa_core::catalog::Automatable;
use rgaa_core::na_detection;
use rgaa_core::test_plan::CoverageLevel;
use rgaa_core::types::{is_deterministic_source, TestOutcome, VerdictBasis};
use rgaa_core::{
    is_site_level_criterion, pages_with_site_criteria, preuves_plugins_pour_page, AuditDomain,
    AuditResult, AuditType, Classification, CrawlConfig, Criterion, CriterionResult,
    CriterionStatus, DomainObservation, EnginePlan, LlmCoverage, PageResult, PlanEngine,
    RgaaCatalog, RgaaCriteria, SITE_LEVEL_NOT_EVALUATED,
};
use rgaa_holo::PageContext;
use rgaa_rules::{AxeMapper, GapFixRules};
use rgaa_spider::{CrawlSiteArgs, SpiderTool};
use rgaa_storage::Storage;
use rig_core::tool::Tool;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::sync::Semaphore;
use tracing::{info, Instrument};

use rgaa_obscura::ObscuraBridge;

/// Notified once per URL as a batch progresses, with that URL and its
/// outcome. Shared across every in-flight audit task, hence `Arc`.
pub type BatchObserver = Arc<dyn Fn(&str, Result<&AuditResult, &str>) + Send + Sync>;

/// At most this many audits run concurrently in this process.
const MAX_CONCURRENT_AUDITS: usize = 8;
static AUDIT_SLOTS: LazyLock<Arc<Semaphore>> =
    LazyLock::new(|| Arc::new(Semaphore::new(MAX_CONCURRENT_AUDITS)));

/// Pipeline stage reported to progress callbacks, in execution order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditPhase {
    Axe,
    GapFix,
    PageContext,
    AgentIaAssiste,
    AgentPartial,
    Merging,
}

impl AuditPhase {
    fn index(self) -> usize {
        match self {
            AuditPhase::Axe => 0,
            AuditPhase::GapFix => 1,
            AuditPhase::PageContext => 2,
            AuditPhase::AgentIaAssiste => 3,
            AuditPhase::AgentPartial => 4,
            AuditPhase::Merging => 5,
        }
    }

    /// Short human-readable label for progress displays.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            AuditPhase::Axe => "Running axe-core checks...",
            AuditPhase::GapFix => "Running gap-fix rules...",
            AuditPhase::PageContext => "Extracting page context...",
            AuditPhase::AgentIaAssiste => "Agentic IA_ASSISTE evaluation...",
            AuditPhase::AgentPartial => "Partially-automatable evaluation...",
            AuditPhase::Merging => "Merging results...",
        }
    }

    /// Fraction complete when this phase starts (6 phases, evenly weighted).
    #[must_use]
    pub fn progress(self) -> f32 {
        self.index() as f32 / 6.0
    }
}

fn partially_automatable_status() -> CriterionStatus {
    CriterionStatus::NeedsReview
}

fn manual_status() -> CriterionStatus {
    CriterionStatus::NeedsReview
}

fn parse_page_context(url: &str, raw_context: serde_json::Value) -> Result<PageContext, String> {
    serde_json::from_value(raw_context).map_err(|error| {
        tracing::warn!(url, error = %error, "malformed page context; failing audit instead of evaluating empty data");
        format!("malformed page context for {url}: {error}")
    })
}

fn calculate_compliance(criteria: &[CriterionResult]) -> f64 {
    rgaa_report::compliance_rate(criteria)
}

/// Catalog criteria whose automatic estimate or routed test outcome is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverageError {
    pub missing_criterion_ids: Vec<String>,
}

impl std::fmt::Display for CoverageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "automatic verdict coverage is incomplete for {} criterion(s): {}",
            self.missing_criterion_ids.len(),
            self.missing_criterion_ids.join(", ")
        )
    }
}

impl std::error::Error for CoverageError {}

/// Ensure every catalog criterion owned by an automatic mechanism has a
/// prediction and every *machined* test has an outcome from an allowed source.
///
/// Manual criteria and tests with no mechanism are explicitly routed to human
/// review: the absence of a machine verdict there is a decision, not a gap.
/// A model estimate may close an automatic verdict slot on a partial route,
/// but it remains an estimate — never proof of conformance.
pub fn validate_automatic_verdict_coverage(
    results: &[CriterionResult],
    audit_type: AuditType,
) -> Result<(), CoverageError> {
    validate_automatic_verdict_coverage_with_transverse(results, &[], audit_type)
}

/// Validate a source page while resolving `transverse_reference` rows from the
/// sparse virtual page. A reference without a matching transverse result stays missing.
pub fn validate_automatic_verdict_coverage_with_transverse(
    results: &[CriterionResult],
    transverse_results: &[CriterionResult],
    audit_type: AuditType,
) -> Result<(), CoverageError> {
    let mut by_id = HashMap::with_capacity(results.len());
    let mut duplicate_ids = std::collections::HashSet::new();
    for result in results {
        if by_id.insert(result.criterion_id.as_str(), result).is_some() {
            duplicate_ids.insert(result.criterion_id.as_str());
        }
    }
    let transverse_by_id: HashMap<_, _> = transverse_results
        .iter()
        .map(|result| (result.criterion_id.as_str(), result))
        .collect();

    let mut missing = Vec::new();
    for criterion in RgaaCriteria::all() {
        if !audit_type.contains(criterion.id) {
            continue;
        }
        let id = criterion.id;
        // A human-owned criterion is covered by a human decision; asking for
        // an automatic verdict on it would turn "needs a human" into a defect.
        if criterion.classification == Classification::Manuel
            || EnginePlan::primary(id) == Some(PlanEngine::Human)
        {
            continue;
        }
        let Some(result) = by_id.get(id).copied() else {
            missing.push(id.to_owned());
            continue;
        };
        let result = if result.source == rgaa_core::TRANSVERSE_REFERENCE_SOURCE {
            let Some(transverse) = transverse_by_id.get(id).copied() else {
                missing.push(id.to_owned());
                continue;
            };
            transverse
        } else {
            result
        };
        if result.review_events.last().is_some()
            && rgaa_report::verified_status_for(result).is_some()
        {
            continue;
        }
        let mut complete = !duplicate_ids.contains(id);
        if let Some(test_map) = RgaaCatalog::tests(id) {
            let mut has_complete_route = false;
            let mut has_machine_route = false;
            for test_key in test_map.keys() {
                let Some(route) = EnginePlan::route_test(id, test_key) else {
                    complete = false;
                    continue;
                };
                if !route.has_mechanism() {
                    // Unsupported test: the route itself says "human review".
                    continue;
                }
                has_machine_route = true;
                has_complete_route |= route.coverage == CoverageLevel::Complete;
                let outcome_present = result.tests.iter().any(|outcome| {
                    outcome.test_key == *test_key && outcome_is_allowed(outcome, route.coverage)
                });
                complete &= outcome_present;
            }
            if has_machine_route && result.automated_verdict.is_none() {
                complete = false;
            }
            // A criterion-wide deterministic failure is valid verified
            // evidence, but it does not identify which complete-route test
            // failed. Keep the audit open until a mechanism supplies that key.
            if has_complete_route
                && result.status == CriterionStatus::Fail
                && !result.tests.iter().any(|outcome| {
                    outcome.status == CriterionStatus::Fail
                        && is_deterministic_source(&outcome.source)
                })
            {
                complete = false;
            }
            let site_comparison_failed = (result.source == "site-comparison"
                && result.status == CriterionStatus::Fail)
                || result
                    .justification
                    .as_deref()
                    .is_some_and(|justification| {
                        justification.contains("Site-level comparison returned Fail:")
                    });
            if result.status == CriterionStatus::Fail
                && site_comparison_failed
                && !result.tests.iter().any(|outcome| {
                    outcome.status == CriterionStatus::Fail && outcome.source == "site-comparison"
                })
            {
                complete = false;
            }
        } else {
            complete = false;
        }
        if !complete {
            missing.push(id.to_owned());
        }
    }

    if missing.is_empty() {
        Ok(())
    } else {
        Err(CoverageError {
            missing_criterion_ids: missing,
        })
    }
}

/// Merge page-level candidates, complete the catalog, apply deterministic
/// inapplicability observations, and build the same audited result used by the
/// production page pipeline.
///
/// This is the final page assembly boundary shared by `audit_one` and tests
/// with mocked browser observations. Candidates must already contain outputs
/// from the evaluators that actually ran; missing model estimates remain
/// unresolved and prevent `audit_complete`.
pub fn assemble_page_audit(
    url: String,
    title: Option<String>,
    candidates: impl IntoIterator<Item = (String, CriterionResult)>,
    na_map: &HashMap<&'static str, bool>,
    duration_ms: u64,
    audit_type: AuditType,
) -> AuditResult {
    assemble_page_audit_with_missing_proofs(
        url,
        title,
        candidates,
        na_map,
        duration_ms,
        audit_type,
        &crate::analysis_plugins::ResultatPlugins::default(),
    )
}

/// [`assemble_page_audit`], after which the plugins' proofs set statuses
/// (P-00 §5, `analysis_plugins::appliquer_preuves`) and the criteria served by
/// a failed analysis plugin go to review « preuve manquante » (P-00 §8,
/// criterion 5), before the page and site metrics are computed.
pub fn assemble_page_audit_with_missing_proofs(
    url: String,
    title: Option<String>,
    candidates: impl IntoIterator<Item = (String, CriterionResult)>,
    na_map: &HashMap<&'static str, bool>,
    duration_ms: u64,
    audit_type: AuditType,
    plugins: &crate::analysis_plugins::ResultatPlugins,
) -> AuditResult {
    // Only the criteria in the requested scope are audited. An out-of-scope
    // candidate is evidence produced for a criterion nobody asked about; it
    // must never leak into a partial audit's rate or report.
    let mut all_results = merge::merge_results(
        candidates
            .into_iter()
            .filter(|(id, _)| audit_type.contains(id)),
    );

    // Preserve a row for every in-scope criterion, while keeping silence
    // unresolved rather than turning it into an automatic pass.
    // Use EnginePlan to route each criterion to its correct primary engine.
    for criterion in RgaaCriteria::all() {
        if !audit_type.contains(criterion.id) {
            continue;
        }
        // Manual and partially-automatable criteria keep their NeedsReview row,
        // built by the loop below; the plan must not shadow it with NotTested.
        let partially_automatable = RgaaCatalog::by_id(criterion.id)
            .is_some_and(|(_, cat)| cat.automatable == Automatable::PartiallyAutomatable);
        if criterion.classification == Classification::Manuel || partially_automatable {
            continue;
        }
        let primary_engine = EnginePlan::primary(criterion.id);
        // Criterion owned by axe-core: keep axe-core verdict, mark as routed
        if primary_engine == Some(PlanEngine::AxeCore) {
            all_results
                .entry(criterion.id.to_string())
                .or_insert_with(|| CriterionResult {
                    criterion_id: criterion.id.to_string(),
                    title: criterion.title.to_string(),
                    classification: criterion.classification,
                    status: CriterionStatus::NotTested,
                    violations: vec![],
                    confidence: None,
                    raw_confidence: None,
                    justification: Some("Axe-core route — verdict from axe-core phase".into()),
                    source: "axe-core-plan".into(),
                    citations: vec![],
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: vec![],
                    evidence: Vec::new(),
                    confidence_calibration_version: None,
                    review_required: false,
                    review_reason: None,
                    verified_status: None,
                    review_events: Vec::new(),
                });
            continue;
        }
        // Criterion owned by deterministic: keep deterministic probe verdict
        if primary_engine == Some(PlanEngine::Deterministic) {
            all_results
                .entry(criterion.id.to_string())
                .or_insert_with(|| CriterionResult {
                    criterion_id: criterion.id.to_string(),
                    title: criterion.title.to_string(),
                    classification: criterion.classification,
                    status: CriterionStatus::NotTested,
                    violations: vec![],
                    confidence: None,
                    raw_confidence: None,
                    justification: Some(
                        "Deterministic route — probe verdict to be supplied".into(),
                    ),
                    source: "deterministic-plan".into(),
                    citations: vec![],
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: vec![],
                    evidence: Vec::new(),
                    confidence_calibration_version: None,
                    review_required: false,
                    review_reason: None,
                    verified_status: None,
                    review_events: Vec::new(),
                });
            continue;
        }
        // Criterion owned by Holo: will be evaluated by IA
        if primary_engine == Some(PlanEngine::Holo) {
            all_results
                .entry(criterion.id.to_string())
                .or_insert_with(|| CriterionResult {
                    criterion_id: criterion.id.to_string(),
                    title: criterion.title.to_string(),
                    classification: criterion.classification,
                    status: CriterionStatus::NotTested,
                    violations: vec![],
                    confidence: None,
                    raw_confidence: None,
                    justification: Some("Holo route — IA estimate pending".into()),
                    source: "holo-plan".into(),
                    citations: vec![],
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: vec![],
                    evidence: Vec::new(),
                    confidence_calibration_version: None,
                    review_required: false,
                    review_reason: None,
                    verified_status: None,
                    review_events: Vec::new(),
                });
            continue;
        }
        // Criterion owned by human: manual verification required
        if primary_engine == Some(PlanEngine::Human) {
            all_results
                .entry(criterion.id.to_string())
                .or_insert_with(|| CriterionResult {
                    criterion_id: criterion.id.to_string(),
                    title: criterion.title.to_string(),
                    classification: criterion.classification,
                    status: CriterionStatus::NeedsReview,
                    violations: vec![],
                    confidence: None,
                    raw_confidence: None,
                    justification: Some("Human route — manual review required".into()),
                    source: "human-plan".into(),
                    citations: vec![],
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: vec![],
                    evidence: Vec::new(),
                    confidence_calibration_version: None,
                    review_required: true,
                    review_reason: None,
                    verified_status: None,
                    review_events: Vec::new(),
                });
            continue;
        }
        // Fallback: criterion not in EnginePlan
        all_results
            .entry(criterion.id.to_string())
            .or_insert_with(|| CriterionResult {
                criterion_id: criterion.id.to_string(),
                title: criterion.title.to_string(),
                classification: criterion.classification,
                status: CriterionStatus::NotTested,
                violations: vec![],
                confidence: None,
                raw_confidence: None,
                justification: Some("No EnginePlan route found".into()),
                source: "unrouted".into(),
                citations: vec![],
                considered_sources: vec![],
                tests: vec![],
                automated_verdict: None,
                verdict_basis: vec![],
                evidence: Vec::new(),
                confidence_calibration_version: None,
                review_required: false,
                review_reason: None,
                verified_status: None,
                review_events: Vec::new(),
            });
        continue;
    }
    // Preserve a row for every in-scope criterion, while keeping silence
    // unresolved rather than turning it into an automatic pass.
    for criterion in RgaaCriteria::all() {
        if !audit_type.contains(criterion.id) {
            continue;
        }
        if criterion.classification == Classification::Manuel {
            all_results
                .entry(criterion.id.to_string())
                .or_insert_with(|| CriterionResult {
                    criterion_id: criterion.id.to_string(),
                    title: criterion.title.to_string(),
                    classification: Classification::Manuel,
                    status: manual_status(),
                    violations: vec![],
                    confidence: None,
                    raw_confidence: None,
                    justification: Some("Manual verification required".into()),
                    source: "manual".into(),
                    citations: vec![],
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: Vec::new(),
                    evidence: Vec::new(),
                    confidence_calibration_version: None,
                    review_required: false,
                    review_reason: None,
                    verified_status: None,
                    review_events: Vec::new(),
                });
        } else if !all_results.contains_key(criterion.id) {
            let is_partially_automatable = RgaaCatalog::by_id(criterion.id)
                .is_some_and(|(_, cat)| cat.automatable == Automatable::PartiallyAutomatable);

            let (status, justification, source) = if is_partially_automatable {
                (
                    partially_automatable_status(),
                    "Partially automatable — human review required for uncovered portions".into(),
                    "partially-automatable".into(),
                )
            } else {
                (
                    CriterionStatus::NotTested,
                    "Not tested — no automated check covered this criterion".into(),
                    "automated".into(),
                )
            };

            all_results
                .entry(criterion.id.to_string())
                .or_insert_with(|| CriterionResult {
                    criterion_id: criterion.id.to_string(),
                    title: criterion.title.to_string(),
                    classification: criterion.classification,
                    status,
                    violations: vec![],
                    confidence: None,
                    raw_confidence: None,
                    justification: Some(justification),
                    source,
                    citations: vec![],
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: Vec::new(),
                    evidence: Vec::new(),
                    confidence_calibration_version: None,
                    review_required: false,
                    review_reason: None,
                    verified_status: None,
                    review_events: Vec::new(),
                });
        }
    }

    // Catalog order, not `HashMap` order: repeated audits of the same page
    // must yield byte-identical findings (#43).
    let mut criteria: Vec<CriterionResult> = RgaaCriteria::all()
        .iter()
        .filter_map(|criterion| all_results.remove(criterion.id))
        .collect();
    let mut leftovers: Vec<CriterionResult> = all_results.into_values().collect();
    leftovers.sort_by(|a, b| a.criterion_id.cmp(&b.criterion_id));
    criteria.extend(leftovers);
    for criterion in &mut criteria {
        if let Some(&false) = na_map.get(criterion.criterion_id.as_str()) {
            mark_deterministically_not_applicable(criterion);
        }
    }
    // Proofs first, so a deterministic pass is judged before a missing proof
    // puts it in review.
    crate::analysis_plugins::appliquer_preuves(&mut criteria, &plugins.preuves);
    crate::analysis_plugins::marquer_preuves_manquantes(&mut criteria, &plugins.manquantes);

    let coverage_result = validate_automatic_verdict_coverage(&criteria, audit_type);
    if let Err(error) = &coverage_result {
        tracing::warn!(missing = ?error.missing_criterion_ids, "automatic verdict coverage is incomplete");
    }

    let compliance = calculate_compliance(&criteria);
    let page = PageResult {
        url: url.clone(),
        title,
        criteria,
        compliance_rate: compliance,
        crawl_depth: 0,
    };

    assemble_site_audit(url, vec![page], duration_ms, audit_type)
}

/// Aggregate assembled page results into the persisted site audit shape.
///
/// Shared by the single-page pipeline, the crawl pipeline, and offline
/// integration tests that inject browser observations at the evaluator
/// boundary. Metric and completion values are always derived here.
pub fn assemble_site_audit(
    url: String,
    all_pages: Vec<PageResult>,
    duration_ms: u64,
    audit_type: AuditType,
) -> AuditResult {
    // The scope is enforced at the aggregation boundary too: a caller that
    // hands us an unfiltered page must not be able to inflate the rate with
    // criteria outside the requested audit type.
    let mut all_pages: Vec<PageResult> = all_pages
        .into_iter()
        .map(|mut page| {
            page.criteria
                .retain(|criterion| audit_type.contains(&criterion.criterion_id));
            page.compliance_rate = calculate_compliance(&page.criteria);
            page
        })
        .collect();
    let site_criteria = extract_site_criteria(&mut all_pages);
    let (taux_global, coverage_percent, measured_state) =
        aggregate_compliance_with_site_criteria(&all_pages, &site_criteria);
    let audit_metrics = rgaa_report::compute_audit_metrics(&all_pages);
    let all_criteria: Vec<CriterionResult> = all_pages
        .iter()
        .flat_map(|page| page.criteria.clone())
        .chain(site_criteria.iter().cloned())
        .collect();
    let total = audit_type.count();
    let pass_count = all_criteria
        .iter()
        .filter(|criterion| criterion.status == CriterionStatus::Pass)
        .count();
    let fail_count = all_criteria
        .iter()
        .filter(|criterion| criterion.status == CriterionStatus::Fail)
        .count();
    let na_count = all_criteria
        .iter()
        .filter(|criterion| criterion.status == CriterionStatus::NotApplicable)
        .count();
    let compliance = calculate_compliance(&all_criteria);
    let audit_complete = audit_scope_is_complete(
        &pages_with_site_criteria(&all_pages, &site_criteria),
        audit_type,
    );
    let etat_conformite = if !audit_type.allows_conformity_declaration() {
        "audit partiel".to_string()
    } else if audit_complete {
        measured_state
    } else {
        "incomplet".to_string()
    };

    info!(
        pass = pass_count,
        fail = fail_count,
        na = na_count,
        total,
        compliance = format!("{:.1}%", compliance),
        taux_global = format!("{:.1}%", taux_global),
        coverage_percent = format!("{:.1}%", coverage_percent),
        etat_conformite,
        "Audit finished"
    );

    AuditResult {
        echantillon_propose: Vec::new(),
        cost: None,
        audit_run: None,
        audit_id: uuid::Uuid::new_v4().to_string(),
        navigateur_audit: None,
        url,
        pages: all_pages,
        site_criteria,
        total_criteria: total,
        passed: pass_count,
        failed: fail_count,
        na: na_count,
        overall_compliance: compliance,
        taux_global,
        coverage_percent,
        automatic_verdict_coverage_percent: audit_metrics.automatic_verdict_coverage_percent,
        test_evidence_coverage_percent: audit_metrics.test_evidence_coverage_percent,
        verified_compliance_percent: audit_metrics.verified_compliance_percent,
        etat_conformite,
        duration_ms,
        audit_complete,
        audit_type,
        domain_observations: Vec::new(),
        preuves_plugins: Vec::new(),
    }
}

fn extract_site_criteria(pages: &mut [PageResult]) -> Vec<CriterionResult> {
    let mut site_criteria = Vec::new();
    for criterion_id in rgaa_core::SITE_LEVEL_CRITERIA {
        let site_criterion = pages
            .iter()
            .flat_map(|page| &page.criteria)
            .find_map(|criterion| {
                (criterion.criterion_id == *criterion_id && criterion.source == "site-comparison")
                    .then(|| criterion.clone())
            })
            .or_else(|| {
                pages
                    .iter()
                    .flat_map(|page| &page.criteria)
                    .find_map(|criterion| {
                        (criterion.criterion_id == *criterion_id).then(|| {
                            let mut criterion = criterion.clone();
                            criterion.status = CriterionStatus::NeedsReview;
                            criterion.justification = Some(SITE_LEVEL_NOT_EVALUATED.to_string());
                            criterion.automated_verdict = None;
                            criterion
                        })
                    })
            });
        if let Some(criterion) = site_criterion {
            site_criteria.push(criterion);
        }
    }
    for page in pages {
        page.criteria
            .retain(|criterion| !is_site_level_criterion(&criterion.criterion_id));
    }
    site_criteria
}

/// Aggregates page criteria and criteria evaluated once for the whole site.
#[must_use]
pub fn aggregate_compliance_with_site_criteria(
    page_results: &[PageResult],
    site_criteria: &[CriterionResult],
) -> (f64, f64, String) {
    let mut all_pages = page_results.to_vec();
    if !site_criteria.is_empty() {
        all_pages.push(PageResult {
            url: rgaa_core::TRANSVERSE_PAGE_URL.to_string(),
            title: None,
            criteria: site_criteria.to_vec(),
            compliance_rate: calculate_compliance(site_criteria),
            crawl_depth: 0,
        });
    }
    aggregate_site_compliance(&all_pages)
}

/// An `agent-estimate` outcome fills an automatic-verdict slot on a partial
/// route; it is deliberately not a proof source and never settles conformance.
fn outcome_is_allowed(outcome: &TestOutcome, coverage: CoverageLevel) -> bool {
    let decided = matches!(
        outcome.status,
        CriterionStatus::Pass | CriterionStatus::Fail | CriterionStatus::NotApplicable
    );
    if !decided {
        return false;
    }
    if outcome.status == CriterionStatus::NotApplicable {
        return is_deterministic_source(&outcome.source);
    }
    match coverage {
        CoverageLevel::Complete => is_deterministic_source(&outcome.source),
        CoverageLevel::Partial => {
            is_deterministic_source(&outcome.source) || outcome.source == "agent-estimate"
        }
    }
}

fn criterion_has_routed_mechanism(criterion_id: &str, mechanism_id: &str) -> bool {
    RgaaCatalog::tests(criterion_id).is_some_and(|tests| {
        tests.keys().any(|test_key| {
            EnginePlan::route_test(criterion_id, test_key)
                .is_some_and(|route| route.mechanisms.iter().any(|id| id == mechanism_id))
        })
    })
}

fn mechanism_is_routed_for_audit(
    audit_type: AuditType,
    criterion_id: &str,
    mechanism_id: &str,
) -> bool {
    audit_type.contains(criterion_id) && criterion_has_routed_mechanism(criterion_id, mechanism_id)
}

fn mechanism_id(prefix: &str, criterion_id: &str) -> String {
    format!("{prefix}-{}", criterion_id.replace('.', "-"))
}

fn transverse_target_selectors_by_url(
    pages: &[PageResult],
    audit_type: AuditType,
) -> HashMap<String, Vec<(String, String)>> {
    let mut targets_by_url = HashMap::new();
    for page in pages {
        let mut page_target_count = 0;
        for (criterion_index, criterion) in page.criteria.iter().enumerate() {
            if !audit_type.contains(&criterion.criterion_id) {
                continue;
            }
            for (violation_index, violation) in criterion.violations.iter().enumerate() {
                for (node_index, target) in violation.targets.iter().enumerate() {
                    let Some(target) = target.as_ref().filter(|target| {
                        target.selector.len() <= rgaa_obscura::MAX_TRANSVERSE_SELECTOR_LEN
                    }) else {
                        continue;
                    };
                    if page_target_count == rgaa_obscura::MAX_TRANSVERSE_TARGETS_PER_PAGE {
                        continue;
                    }
                    targets_by_url
                        .entry(page.url.clone())
                        .or_insert_with(Vec::new)
                        .push((
                            transverse::target_id(criterion_index, violation_index, node_index),
                            target.selector.clone(),
                        ));
                    page_target_count += 1;
                }
            }
        }
    }
    targets_by_url
}

/// Plan snippets registered under a `probe-*` id rather than `gapfix-<criterion>`
/// (#1140). The dedicated-path probes of the same criteria (Tab observation,
/// listener inventory) are not snippets and stay out of this list.
const SNIPPET_PROBES: [&str; 17] = [
    "probe-1-6-long-description-candidates",
    "probe-3-3-graphic-contrast",
    "probe-4-12-nontemporal-keyboard-control",
    "probe-4-12-keydown-sweep",
    "probe-4-13-media-accessibility-inventory",
    "probe-8-7-language-change-candidates",
    "probe-10-9-visual-cue-inventory",
    "probe-10-13-focus-hover-disclosure",
    "probe-11-3-visible-accessible-labels",
    "probe-11-8-list-grouping",
    "probe-12-9-keydown-sweep",
    "probe-12-10-single-key-shortcuts",
    "probe-12-11-supplemental-keyboard-access",
    "probe-13-3-document-download-inventory",
    "probe-13-10-gesture-alternatives",
    "probe-13-11-pointer-cancellation",
    "probe-13-12-motion-alternative",
];

/// Whether the criterion's gap-fix snippet runs and its result is admitted: a
/// route cites `gapfix-<criterion>` or one of the snippet's `probe-*` ids.
fn gap_fix_is_routed(criterion_id: &str) -> bool {
    criterion_has_routed_mechanism(criterion_id, &mechanism_id("gapfix", criterion_id))
        || SNIPPET_PROBES
            .iter()
            .any(|id| criterion_has_routed_mechanism(criterion_id, id))
}

fn routed_gap_fix_snippets() -> HashMap<String, String> {
    GapFixRules::snippets()
        .iter()
        .filter(|(criterion_id, _)| gap_fix_is_routed(criterion_id))
        .map(|(criterion_id, snippet)| (criterion_id.clone(), (*snippet).to_owned()))
        .collect()
}

fn admit_routed_results(
    results: impl IntoIterator<Item = (String, CriterionResult)>,
    mechanism_prefix: &str,
) -> HashMap<String, CriterionResult> {
    results
        .into_iter()
        .filter(|(criterion_id, _)| {
            criterion_has_routed_mechanism(
                criterion_id,
                &mechanism_id(mechanism_prefix, criterion_id),
            )
        })
        .collect()
}

/// A successful audit that could not be persisted is a failed unit of work.
///
/// Keeping the audit and logging a warning let callers observe a successful
/// batch whose results were never stored. The conversion is isolated here so
/// the observer and the batch result see the same failure.
fn outcome_after_persistence<T, E: std::fmt::Display>(
    url: &str,
    outcome: Result<T, String>,
    save: Option<Result<(), E>>,
) -> Result<T, String> {
    match (outcome, save) {
        (Ok(_), Some(Err(error))) => Err(format!("failed to save audit for {url}: {error}")),
        (Ok(value), _) => Ok(value),
        (Err(error), _) => Err(error),
    }
}

fn format_persistence_failures(failures: &[(String, String)]) -> String {
    format!(
        "batch could not persist {} audit(s): {}",
        failures.len(),
        failures
            .iter()
            .map(|(url, error)| format!("{url}: {error}"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn pages_have_complete_automatic_coverage(pages: &[PageResult], audit_type: AuditType) -> bool {
    let transverse_results = pages
        .iter()
        .find(|page| page.url == rgaa_core::TRANSVERSE_PAGE_URL)
        .map_or(&[][..], |page| page.criteria.as_slice());
    let real_pages: Vec<_> = pages
        .iter()
        .filter(|page| page.url != rgaa_core::TRANSVERSE_PAGE_URL)
        .collect();
    !real_pages.is_empty()
        && real_pages.iter().all(|page| {
            validate_automatic_verdict_coverage_with_transverse(
                &page.criteria,
                transverse_results,
                audit_type,
            )
            .is_ok()
        })
}

/// True only when the complete RGAA scope has one evidence-backed decision
/// for every criterion on every page, including human-owned criteria.
#[must_use]
pub fn audit_scope_is_complete(pages: &[PageResult], audit_type: AuditType) -> bool {
    if !audit_type.allows_conformity_declaration()
        || !pages_have_complete_automatic_coverage(pages, audit_type)
    {
        return false;
    }
    if pages
        .iter()
        .find(|page| page.url == rgaa_core::TRANSVERSE_PAGE_URL)
        .is_some_and(|page| {
            page.criteria
                .iter()
                .any(|criterion| !criterion_has_decision(criterion))
        })
    {
        return false;
    }
    let expected: Vec<&str> = RgaaCriteria::all()
        .iter()
        .filter(|criterion| audit_type.contains(criterion.id))
        .map(|criterion| criterion.id)
        .collect();
    let transverse_results = pages
        .iter()
        .find(|page| page.url == rgaa_core::TRANSVERSE_PAGE_URL)
        .map_or(&[][..], |page| page.criteria.as_slice());
    pages
        .iter()
        .filter(|page| page.url != rgaa_core::TRANSVERSE_PAGE_URL)
        .all(|page| {
            expected.iter().all(|id| {
                let mut matches = page
                    .criteria
                    .iter()
                    .filter(|result| result.criterion_id == *id);
                let Some(result) = matches.next() else {
                    return false;
                };
                if matches.next().is_some() {
                    return false;
                }
                let result = if result.source == rgaa_core::TRANSVERSE_REFERENCE_SOURCE {
                    transverse_results
                        .iter()
                        .find(|transverse| transverse.criterion_id == *id)
                } else {
                    Some(result)
                };
                result.is_some_and(criterion_has_decision)
            })
        })
}

fn record_site_comparison_evidence(
    result: &mut CriterionResult,
    site_result: &site_comparison::SiteCriterionObservation,
) {
    let details = format!(
        "{}; sample_complete={}, sampled_pages={}, failed_pages={}",
        site_result.details,
        site_result.sample_complete,
        site_result.sampled_pages,
        site_result.failed_pages
    );
    let existing_failure = result.status == CriterionStatus::Fail;
    let site_finding = format!(
        "Site-level comparison returned {:?}: {details}",
        site_result.status
    );
    if existing_failure {
        result
            .justification
            .get_or_insert_with(String::new)
            .push_str(&format!("; {site_finding}"));
    } else {
        result.status = site_result.status.clone();
        result.source = "site-comparison".to_string();
        result.justification = Some(site_finding);
    }

    if !result
        .considered_sources
        .iter()
        .any(|source| source == "site-comparison")
    {
        result
            .considered_sources
            .push("site-comparison".to_string());
    }
    let evidence = format!("site-comparison: {details}");
    if !result.verdict_basis.contains(&VerdictBasis::Deterministic) {
        result.verdict_basis.push(VerdictBasis::Deterministic);
    }
    if matches!(
        site_result.status,
        CriterionStatus::Pass | CriterionStatus::Fail | CriterionStatus::NotApplicable
    ) {
        result.verified_status = Some(site_result.status.clone());

        // The site comparison can identify a test outcome only when the
        // catalog has one key for this criterion. For multi-test criteria,
        // preserve the aggregate evidence and let the coverage gate stay open
        // on a Fail rather than attributing it to every test.
        if let Some(test_map) = RgaaCatalog::tests(&result.criterion_id) {
            if test_map.len() == 1 {
                let test_key = test_map.keys().next().expect("a single test key exists");
                if !result.tests.iter().any(|outcome| {
                    outcome.test_key == *test_key
                        && outcome.source == "site-comparison"
                        && outcome.status == site_result.status
                }) {
                    result.tests.push(TestOutcome {
                        test_key: test_key.clone(),
                        status: site_result.status.clone(),
                        source: "site-comparison".into(),
                        evidence: Some(evidence),
                    });
                }
            }
        }
    }
}

/// Materialize per-test `Pass` outcomes only when an executed complete
/// mechanism explicitly returned a criterion-wide pass. A criterion-wide
/// failure does not reveal which test failed, so it stays aggregate evidence.
fn attach_complete_mechanism_passes<'a>(
    results: impl IntoIterator<Item = &'a mut CriterionResult>,
) {
    for result in results {
        if result.status != CriterionStatus::Pass {
            continue;
        }
        let Some(test_map) = RgaaCatalog::tests(&result.criterion_id) else {
            continue;
        };
        for test_key in test_keys_in_order(test_map) {
            let Some(route) = EnginePlan::route_test(&result.criterion_id, test_key) else {
                continue;
            };
            let mechanism = match result.source.as_str() {
                "axe-core" => mechanism_id("axe", &result.criterion_id),
                "gap-fix" => mechanism_id("gapfix", &result.criterion_id),
                _ => continue,
            };
            if route.coverage != CoverageLevel::Complete
                || !route.mechanisms.iter().any(|id| id == &mechanism)
            {
                continue;
            }
            if !result
                .tests
                .iter()
                .any(|test| test.test_key == *test_key && test.source == result.source)
            {
                result.tests.push(TestOutcome {
                    test_key: test_key.clone(),
                    status: CriterionStatus::Pass,
                    source: result.source.clone(),
                    evidence: Some(format!(
                        "{} returned a pass under its complete-coverage contract",
                        result.source
                    )),
                });
            }
        }
    }
}

/// Catalog test keys in numeric order ("1", "2", …, "10"): the catalog keeps
/// them in a `HashMap`, whose order changes between processes (#43).
fn test_keys_in_order(test_map: &HashMap<String, Vec<String>>) -> Vec<&String> {
    let mut keys: Vec<&String> = test_map.keys().collect();
    keys.sort_by_key(|key| (key.parse::<u32>().unwrap_or(u32::MAX), key.as_str()));
    keys
}

fn mark_deterministically_not_applicable(result: &mut CriterionResult) {
    // An applicability detector only adds evidence: it must never erase a
    // failure, nor a decision a human already recorded on this criterion.
    let has_failure = result.status == CriterionStatus::Fail
        || result.verified_status.as_ref() == Some(&CriterionStatus::Fail)
        || result
            .review_events
            .iter()
            .any(|event| event.status == CriterionStatus::Fail);
    if has_failure
        || result
            .verified_status
            .as_ref()
            .is_some_and(|status| *status != CriterionStatus::NeedsReview)
    {
        return;
    }

    result.status = CriterionStatus::NotApplicable;
    result.verified_status = Some(CriterionStatus::NotApplicable);
    // A criterion skipped before the model call (#797) has no prediction yet;
    // keep any existing one, including an exhaustive-mode model Fail.
    result
        .automated_verdict
        .get_or_insert(rgaa_core::AutomatedVerdict::NotApplicable);
    if !result.verdict_basis.contains(&VerdictBasis::Deterministic) {
        result.verdict_basis.push(VerdictBasis::Deterministic);
    }
    if let Some(test_map) = RgaaCatalog::tests(&result.criterion_id) {
        for test_key in test_keys_in_order(test_map) {
            if !result.tests.iter().any(|test| {
                test.test_key == *test_key
                    && test.status == CriterionStatus::NotApplicable
                    && is_deterministic_source(&test.source)
            }) {
                result.tests.push(TestOutcome {
                    test_key: test_key.clone(),
                    status: CriterionStatus::NotApplicable,
                    source: "automated".into(),
                    evidence: Some(
                        "deterministic applicability detector marked criterion not applicable"
                            .into(),
                    ),
                });
            }
        }
    }
}

pub struct Orchestrator {
    storage: Option<Arc<dyn Storage>>,
}

/// Events emitted by the audit pipeline for progress tracking.
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum AuditEvent {
    Phase(AuditPhase),
    Done(Box<Result<AuditResult, String>>),
}

impl Default for Orchestrator {
    fn default() -> Self {
        Self::new()
    }
}

impl Orchestrator {
    pub fn new() -> Self {
        Self { storage: None }
    }

    pub fn with_storage(storage: Arc<dyn Storage>) -> Self {
        Self {
            storage: Some(storage),
        }
    }

    /// Audit a single URL. Behavior is identical to the pre-batch implementation:
    /// it runs the per-URL pipeline and returns a single [`AuditResult`].
    pub async fn run(&self, url: &str, config: &CrawlConfig) -> Result<AuditResult, String> {
        let mut results = self.run_batch(&[url.to_string()], config).await?;
        results
            .remove(url)
            .ok_or_else(|| format!("audit result missing for {url}"))
    }

    /// Audit a URL with full crawl support.
    /// If config.sample_mode is true, uses RGAA mandatory 7-page sampling.
    /// Otherwise, crawls the site up to max_pages/max_depth.
    /// Returns a single AuditResult with all pages and site-wide aggregated metrics.
    pub async fn run_crawl_and_audit(
        &self,
        url: &str,
        config: &CrawlConfig,
    ) -> Result<AuditResult, String> {
        run_crawl_and_audit(self, url, config).await
    }

    /// Audit an explicit, already-discovered list of page URLs, aggregated
    /// into one site-wide [`AuditResult`] the same way
    /// [`Orchestrator::run_crawl_and_audit`] does. For callers that discover
    /// pages another way (e.g. a site's `sitemap.xml`) rather than the RGAA
    /// sample or spider-crawl discovery built into `run_crawl_and_audit`.
    pub async fn run_explicit_audit(
        &self,
        url: &str,
        urls: Vec<String>,
        config: &CrawlConfig,
    ) -> Result<AuditResult, String> {
        run_explicit_audit(self, url, urls, config).await
    }

    /// Audit multiple URLs, returning one [`AuditResult`] per URL keyed by the
    /// URL (successful audits only — a failed URL is logged and skipped, not
    /// allowed to abort the rest of the batch).
    ///
    /// Runs up to [`MAX_CONCURRENT_AUDITS`] audits concurrently under one
    /// shared semaphore rather than one at a time: each audit gets its own
    /// [`BrowserSession`] (via [`ObscuraBridge::handle`], a handle to the
    /// same running server — not a `BrowserSession`/mutex shared across every
    /// in-flight audit), and is persisted to storage as soon as it completes
    /// instead of being held in an accumulator until the whole batch is
    /// done — a crash or kill mid-batch loses only the audits still
    /// in-flight, not every audit that had already finished. The Obscura CDP
    /// server itself is started once before the fan-out and stopped via
    /// [`ObscuraBridge`] `Drop` after every audit has finished.
    pub async fn run_batch(
        &self,
        urls: &[String],
        config: &CrawlConfig,
    ) -> Result<HashMap<String, AuditResult>, String> {
        self.run_batch_observed(urls, config, Arc::new(|_, _| {}))
            .await
    }

    /// [`Orchestrator::run_batch`], plus a callback fired the moment each
    /// individual URL finishes (before the batch as a whole returns).
    ///
    /// Exists because `run_batch` only ever hands back the whole map at the
    /// end: a caller tracking per-URL progress — the REST batch endpoints
    /// (#167) — otherwise had no way to observe anything between "batch
    /// started" and "batch finished", and would have had to fan URLs out
    /// itself, duplicating this concurrency control. The observer runs on
    /// the audit's own task while its semaphore permit is still held, so a
    /// slow observer throttles the fan-out rather than racing ahead of it;
    /// keep it cheap (a store write, not an audit).
    pub async fn run_batch_observed(
        &self,
        urls: &[String],
        config: &CrawlConfig,
        observer: BatchObserver,
    ) -> Result<HashMap<String, AuditResult>, String> {
        let (results, failures, _) = self
            .run_batch_observed_scoped(
                urls,
                config,
                observer,
                true,
                None,
                None,
                Arc::default(),
                None,
            )
            .await?;
        if !failures.is_empty() {
            return Err(format_persistence_failures(&failures));
        }
        Ok(results)
    }

    /// Run a batch whose results must be stored in the caller's organization.
    pub async fn run_batch_observed_for_org(
        &self,
        org_id: uuid::Uuid,
        urls: &[String],
        config: &CrawlConfig,
        observer: BatchObserver,
    ) -> Result<(), String> {
        self.run_batch_observed_for_org_and_compte(org_id, None, urls, config, observer)
            .await
    }

    pub async fn run_batch_observed_for_org_and_compte(
        &self,
        org_id: uuid::Uuid,
        compte_id: Option<uuid::Uuid>,
        urls: &[String],
        config: &CrawlConfig,
        observer: BatchObserver,
    ) -> Result<(), String> {
        if self.storage.is_none() {
            return Err("tenant-scoped batch requires storage".to_string());
        }
        let (_, failures, _) = self
            .run_batch_observed_scoped(
                urls,
                config,
                observer,
                true,
                Some((org_id, compte_id)),
                None,
                Arc::default(),
                None,
            )
            .await?;
        if failures.is_empty() {
            Ok(())
        } else {
            Err(format_persistence_failures(&failures))
        }
    }

    /// [`Self::run_batch_observed_for_org_and_compte`] for a persisted batch.
    ///
    /// Each audit is stored under an id derived from the batch and its URL
    /// ([`rgaa_storage::batch_item_audit_id`]), so replaying an item after a
    /// crash between the audit commit and the batch checkpoint reuses the
    /// stored audit instead of auditing and storing it a second time.
    pub async fn run_batch_observed_for_batch(
        &self,
        batch_id: &str,
        org_id: uuid::Uuid,
        compte_id: Option<uuid::Uuid>,
        urls: &[String],
        config: &CrawlConfig,
        observer: BatchObserver,
    ) -> Result<(), String> {
        if self.storage.is_none() {
            return Err("tenant-scoped batch requires storage".to_string());
        }
        let (_, failures, _) = self
            .run_batch_observed_scoped(
                urls,
                config,
                observer,
                true,
                Some((org_id, compte_id)),
                Some(batch_id),
                Arc::default(),
                None,
            )
            .await?;
        if failures.is_empty() {
            Ok(())
        } else {
            Err(format_persistence_failures(&failures))
        }
    }

    // Private: the batch id (#1032) and transverse exclusions (#429) are
    // independent knobs every caller sets explicitly.
    #[allow(clippy::too_many_arguments)]
    async fn run_batch_observed_scoped(
        &self,
        urls: &[String],
        config: &CrawlConfig,
        observer: BatchObserver,
        collect_full_seo: bool,
        org_id: Option<(uuid::Uuid, Option<uuid::Uuid>)>,
        batch_id: Option<&str>,
        transverse_exclusions: Arc<HashMap<String, Vec<String>>>,
        audit_budget: Option<AuditEstimateBudget>,
    ) -> Result<
        (
            HashMap<String, AuditResult>,
            Vec<(String, String)>,
            Option<String>,
        ),
        String,
    > {
        use futures::stream::{self, StreamExt};

        let bridge = {
            let mut b = ObscuraBridge::from_env()
                .with_ephemeral_port()
                .map_err(|e| format!("failed to allocate an ephemeral CDP port: {e}"))?;
            b.start_server().await?;
            b
        };

        let navigateur_audit = bridge.verified_version().map(str::to_owned);
        let result_navigateur_audit = navigateur_audit.clone();

        let agent_config = rgaa_agent::config::AgentConfig::from_env()
            .map_err(|e| format!("invalid agent configuration: {e}"))?;
        let agent = Arc::new(
            rgaa_agent::agent::RgaaAgent::new(&agent_config)
                .await
                .map_err(|e| format!("failed to create agent: {e}"))?,
        );

        let semaphore = Arc::clone(&AUDIT_SLOTS);
        let storage = self.storage.clone();
        let domain_observations_by_origin = if collect_full_seo {
            collecter_domaines_par_origine(urls, &config.domains).await
        } else {
            HashMap::new()
        };

        let mut outcomes = stream::iter(urls.iter().cloned())
            .map(|url| {
                let agent = Arc::clone(&agent);
                let tool_ctx = ToolContext::new(BrowserSession::new(bridge.handle()));
                let semaphore = Arc::clone(&semaphore);
                let storage = storage.clone();
                let config = config.clone();
                let observer = Arc::clone(&observer);
                let navigateur_audit = navigateur_audit.clone();
                let excluded = transverse_exclusions.get(&url).cloned().unwrap_or_default();
                // Some only for a persisted batch: the item's idempotency key.
                let item_audit_id = batch_id.zip(org_id).map(|(batch_id, (org, compte))| {
                    rgaa_storage::batch_item_audit_id(org, compte, batch_id, &url)
                });
                let campaign_id = batch_id.map(str::to_owned);
                let audit_budget = audit_budget.clone();
                let domain_observations = origine(&url)
                    .and_then(|origin| domain_observations_by_origin.get(&origin).cloned())
                    .unwrap_or_default();
                let domains = config.domains.clone();
                async move {
                    let _permit = semaphore
                        .acquire()
                        .await
                        .expect("semaphore is never closed");

                    let include_rgaa_run = !est_audit_domaines_uniquement(&config.domains);
                    // Replay after a crash: the audit committed but its
                    // checkpoint did not. Reuse it rather than audit again.
                    let stored = match (&storage, org_id, &item_audit_id) {
                        (Some(storage), Some((org, _)), Some(id)) => {
                            storage.get_audit_for_org(org, id).await.ok().flatten()
                        }
                        _ => None,
                    };
                    let replayed = stored.is_some();
                    let mut audit_outcome = match stored {
                        Some(audit) => Ok(audit),
                        None => with_audit_deadline(
                            &url,
                            audit_timeout(),
                            measured_session(audit_one(
                                agent,
                                tool_ctx,
                                url.clone(),
                                config,
                                Arc::new(|_| {}),
                                collect_full_seo,
                                excluded,
                                item_audit_id.clone(),
                                audit_budget.unwrap_or_default(),
                            )),
                        )
                        .await
                        .map(|mut audit| {
                            audit.navigateur_audit = navigateur_audit;
                            // audit_one's SEO-only early return keeps its own id.
                            if let Some(id) = &item_audit_id {
                                audit.audit_id = id.clone();
                            }
                            audit
                        }),
                    };
                    let mut audit_run_changed = false;
                    if let Ok(audit) = &mut audit_outcome {
                        attacher_observations_domaines(audit, &domains, domain_observations);
                        if let Some((organization_id, Some(account_id))) = org_id {
                            audit_run_changed = attacher_run_audit(
                                audit,
                                organization_id.to_string(),
                                account_id.to_string(),
                                include_rgaa_run,
                                campaign_id.as_deref(),
                            );
                        }
                    }

                    let mut kept = None;
                    let save = match (&audit_outcome, &storage) {
                        (Ok(audit), Some(storage)) if replayed && audit_run_changed => {
                            let result = match (org_id, audit.audit_run.as_ref()) {
                                (Some((org_id, compte_id)), Some(run)) => {
                                    storage
                                        .update_audit_run_for_org_and_compte(
                                            org_id,
                                            compte_id,
                                            &audit.audit_id,
                                            run,
                                        )
                                        .await
                                }
                                _ => Ok(()),
                            };
                            Some(result)
                        }
                        _ if replayed => None,
                        (Ok(audit), Some(storage)) => Some(match (org_id, &item_audit_id) {
                            // First writer wins: a former runner that raced
                            // this one has already stored its observation.
                            (Some((org_id, compte_id)), Some(_)) => storage
                                .save_audit_once_for_org_and_compte(org_id, compte_id, audit)
                                .await
                                .map(|stored| kept = Some(stored)),
                            (Some((org_id, compte_id)), None) => storage
                                .save_audit_for_org_and_compte(org_id, compte_id, audit)
                                .await
                                .map(|_| ()),
                            (None, _) => storage.save_audit(audit).await.map(|_| ()),
                        }),
                        _ => None,
                    };
                    if let Some(stored) = kept {
                        audit_outcome = Ok(stored);
                    }
                    let persist_failed = matches!(save, Some(Err(_)));
                    let partial = if persist_failed && org_id.is_none() {
                        audit_outcome.as_ref().ok().cloned()
                    } else {
                        None
                    };
                    let outcome = outcome_after_persistence(&url, audit_outcome, save);

                    // Fired after the persist attempt, so an observer that
                    // marks the URL done can never advertise a result that
                    // is not yet readable from storage.
                    observer(&url, outcome.as_ref().map_err(String::as_str));

                    (url, outcome, persist_failed, partial)
                }
            })
            .buffer_unordered(MAX_CONCURRENT_AUDITS);

        let mut results = HashMap::new();
        let mut persistence_failures = Vec::new();
        while let Some((url, outcome, persist_failed, partial)) = outcomes.next().await {
            match outcome {
                Ok(audit) => {
                    if org_id.is_none() {
                        results.insert(url, audit);
                    }
                }
                Err(e) => {
                    tracing::warn!(url, error = %e, "audit failed; excluded from batch results");
                    if persist_failed {
                        persistence_failures.push((url.clone(), e));
                        if let Some(audit) = partial {
                            results.insert(url, audit);
                        }
                    }
                }
            }
        }
        Ok((results, persistence_failures, result_navigateur_audit))
    }

    /// Audit a single URL with progress reporting.
    pub async fn run_with_progress(
        &self,
        url: &str,
        config: &CrawlConfig,
        on_phase: impl Fn(AuditPhase) + Send + Sync + 'static,
    ) -> Result<AuditResult, String> {
        let mut results = self
            .run_batch_with_progress(&[url.to_string()], config, on_phase)
            .await?;
        results
            .remove(url)
            .ok_or_else(|| format!("audit result missing for {url}"))
    }

    /// Audit multiple URLs with progress reporting.
    ///
    /// Unlike [`Orchestrator::run_batch`], this runs URLs sequentially — a
    /// single `on_phase` callback can't meaningfully report progress for
    /// several audits running concurrently at once.
    pub async fn run_batch_with_progress(
        &self,
        urls: &[String],
        config: &CrawlConfig,
        on_phase: impl Fn(AuditPhase) + Send + Sync + 'static,
    ) -> Result<HashMap<String, AuditResult>, String> {
        let bridge = {
            let mut b = ObscuraBridge::from_env()
                .with_ephemeral_port()
                .map_err(|e| format!("failed to allocate an ephemeral CDP port: {e}"))?;
            b.start_server().await?;
            b
        };
        let navigateur_audit = bridge.verified_version().map(str::to_owned);

        let session = BrowserSession::new(bridge);
        let tool_ctx = ToolContext::new(session);

        let agent_config = rgaa_agent::config::AgentConfig::from_env()
            .map_err(|e| format!("invalid agent configuration: {e}"))?;
        let agent = rgaa_agent::agent::RgaaAgent::new(&agent_config)
            .await
            .map_err(|e| format!("failed to create agent: {e}"))?;

        let semaphore = Arc::clone(&AUDIT_SLOTS);
        let on_phase = Arc::new(on_phase);
        let domain_observations_by_origin =
            collecter_domaines_par_origine(urls, &config.domains).await;
        let mut handles = Vec::new();

        for url in urls {
            let permit = semaphore.clone().acquire_owned().await.unwrap();
            let agent = agent.clone();
            let tool_ctx = tool_ctx.clone();
            let config = config.clone();
            let url = url.clone();
            let on_phase = on_phase.clone();
            let navigateur_audit = navigateur_audit.clone();
            let domain_observations = origine(&url)
                .and_then(|origin| domain_observations_by_origin.get(&origin).cloned())
                .unwrap_or_default();
            let domains = config.domains.clone();
            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let url_for_result = url.clone();
                let mut audit = audit_one(
                    Arc::new(agent),
                    tool_ctx,
                    url,
                    config,
                    on_phase,
                    true,
                    Vec::new(),
                    None,
                    AuditEstimateBudget::new(),
                )
                .await?;
                audit.navigateur_audit = navigateur_audit;
                attacher_observations_domaines(&mut audit, &domains, domain_observations);
                Ok::<(String, AuditResult), String>((url_for_result, audit))
            }));
        }

        let mut results = HashMap::new();
        for handle in handles {
            let (url, audit) = handle.await.map_err(|e| e.to_string())??;
            results.insert(url, audit);
        }

        let mut save_failures = Vec::new();
        if let Some(storage) = &self.storage {
            for (url, audit) in &results {
                if let Err(error) = storage.save_audit(audit).await {
                    save_failures.push(format!("{url}: {error}"));
                }
            }
        }
        if !save_failures.is_empty() {
            return Err(format!(
                "failed to save {} audit(s): {}",
                save_failures.len(),
                save_failures.join(", ")
            ));
        }

        Ok(results)
    }
}

/// Audit a URL with full crawl support.
/// If config.sample_mode is true, uses RGAA mandatory 7-page sampling.
/// Otherwise, crawls the site up to max_pages/max_depth.
/// Returns a single AuditResult with all pages and site-wide aggregated metrics.
pub async fn run_crawl_and_audit(
    orchestrator: &Orchestrator,
    url: &str,
    config: &CrawlConfig,
) -> Result<AuditResult, String> {
    let start = std::time::Instant::now();

    let (urls, raw_html, explorees) = if config.sample_mode {
        let (urls, explorees) = discover_rgaa_sample_pages(url, config).await?;
        (urls, HashMap::new(), explorees)
    } else {
        let spider_args = CrawlSiteArgs {
            url: url.to_string(),
            max_pages: Some(config.max_pages as u32),
            max_depth: Some(config.max_depth),
            respect_robots_txt: Some(config.respect_robots),
            concurrency_limit: None,
            request_delay_ms: None,
            request_timeout_ms: None,
            crawl_timeout_ms: None,
            retry_budget: None,
            url_blacklist: None,
        };
        let output = SpiderTool::new()
            .call(&mut rig_core::tool::ToolContext::new(), spider_args)
            .await
            .map_err(|e| e.to_string())?;
        let raw_html = output
            .pages
            .iter()
            .cloned()
            .map(|page| (page.url.clone(), page))
            .collect();
        (
            output.pages.iter().map(|p| p.url.clone()).collect(),
            raw_html,
            output.pages,
        )
    };

    let proposition = if est_audit_domaines_uniquement(&config.domains) {
        Vec::new()
    } else {
        proposer_echantillon_audite(url, &urls, &explorees, config.max_pages)
    };
    let mut audit = audit_discovered_urls(orchestrator, url, urls, raw_html, config, start).await?;
    audit.echantillon_propose = proposition;
    Ok(audit)
}

/// Template sample (#452) over the pages this audit will actually cover, so
/// every proposed page is audited. It stays a proposal until the auditor
/// records a decision (`rgaa_core::decider_echantillon`).
fn proposer_echantillon_audite(
    base_url: &str,
    urls: &[String],
    explorees: &[rgaa_spider::PageSummary],
    max_pages: usize,
) -> Vec<rgaa_core::PageProposee> {
    let audites: Vec<String> = urls.iter().take(max_pages).cloned().collect();
    let explorees: Vec<rgaa_spider::PageSummary> = explorees
        .iter()
        .filter(|page| audites.contains(&page.url))
        .cloned()
        .collect();
    crate::gabarits::proposer_echantillon(&explorees, &pages_obligatoires(base_url, &audites))
}

/// Audits an explicit, already-discovered list of page URLs and aggregates
/// them into one site-wide [`AuditResult`] — the same aggregation
/// [`run_crawl_and_audit`] does for its own (RGAA-sample or spider-crawl)
/// discovery, shared here for callers that discover pages another way, e.g.
/// from a site's `sitemap.xml`.
pub async fn run_explicit_audit(
    orchestrator: &Orchestrator,
    url: &str,
    urls: Vec<String>,
    config: &CrawlConfig,
) -> Result<AuditResult, String> {
    let start = std::time::Instant::now();
    audit_discovered_urls(orchestrator, url, urls, HashMap::new(), config, start).await
}

async fn audit_discovered_urls(
    orchestrator: &Orchestrator,
    url: &str,
    urls: Vec<String>,
    raw_html: HashMap<String, rgaa_spider::PageSummary>,
    config: &CrawlConfig,
    start: std::time::Instant,
) -> Result<AuditResult, String> {
    if est_audit_domaines_uniquement(&config.domains) {
        let urls: Vec<String> = urls.into_iter().take(config.max_pages).collect();
        let mut observations = Vec::new();
        let capture_reseau = config.domains.contains(&AuditDomain::Traceurs)
            || config.domains.contains(&AuditDomain::Performance)
            || config.domains.contains(&AuditDomain::Rgesn);
        let veut_html = veut_html(&config.domains);
        let contenu = config.domains.contains(&AuditDomain::Contenu);
        let mut pages_contenu = Vec::new();
        if capture_reseau || veut_html {
            let bridge = async {
                let mut bridge = ObscuraBridge::from_env()
                    .with_ephemeral_port()
                    .map_err(|error| error.to_string())?;
                if capture_reseau || urls.iter().any(|url| !raw_html.contains_key(url)) {
                    bridge.start_server().await?;
                }
                Ok::<_, String>(bridge)
            }
            .await;
            for page_url in &urls {
                let spider_html = raw_html.get(page_url).map(|page| page.html.as_str());
                let page = match &bridge {
                    Ok(bridge) => {
                        let html = veut_html && spider_html.is_none();
                        capturer_page(
                            bridge,
                            page_url,
                            false,
                            capture_reseau,
                            html,
                            config.domains.contains(&AuditDomain::Rgesn),
                            None,
                        )
                        .await
                    }
                    Err(error) => CapturePage {
                        reseau: Some(Err(error.clone())),
                        ..CapturePage::default()
                    },
                };
                observations.extend(observations_traceurs_assistants(
                    page_url,
                    &config.domains,
                    page.reseau.as_ref(),
                    spider_html.or(page.html.as_deref()),
                    page.page_evidence.as_ref(),
                ));
                if contenu {
                    pages_contenu.push((
                        page_url.clone(),
                        spider_html
                            .or(page.html.as_deref())
                            .map(crate::seo_content::texte_visible),
                    ));
                }
            }
        }
        if contenu {
            observations.extend(observations_contenu(
                pages_contenu,
                chrono::Datelike::year(&chrono::Utc::now()),
            ));
        }
        if config.domains.contains(&AuditDomain::Seo) {
            let contexts = capture_seo_contexts(&urls, false).await;
            let (mut seo_observations, mut fichiers) = seo_robots_collecte(&urls).await;
            for page_url in &urls {
                let rendered = contexts
                    .get(page_url)
                    .and_then(|context| context.get("seo_content"));
                let mut observation = seo_content_observation(page_url, rendered);
                compare_raw_and_rendered(&mut observation, raw_html.get(page_url));
                seo_observations.push(observation);
            }
            seo_observations.extend(raw_html.values().map(spider_status_observation));
            let (llms, llms_fichier) = llms_txt_collecte(url).await;
            seo_observations.push(llms);
            fichiers.llms_txt = llms_fichier;
            seo_observations.extend(crate::seo_controles::observations(
                url, &raw_html, &fichiers,
            ));
            observations.extend(seo_observations);
        }
        observations.extend(
            collecter_domaines_par_origine(&urls, &config.domains)
                .await
                .into_values()
                .flatten(),
        );
        return Ok(seo_only_audit(url, observations, config.audit_type));
    }
    let audit_type = config.audit_type;
    let discovered_count = urls.len();
    // Cap at max_pages
    let urls: Vec<String> = urls.into_iter().take(config.max_pages).collect();

    if urls.is_empty() {
        return Err("no pages to audit".to_string());
    }

    let failures = Arc::new(std::sync::Mutex::new(HashMap::<String, String>::new()));
    let observed_failures = Arc::clone(&failures);
    let observer: BatchObserver = Arc::new(move |page_url, outcome| {
        if let Err(error) = outcome {
            if let Ok(mut failures) = observed_failures.lock() {
                failures.insert(page_url.to_string(), error.to_string());
            }
        }
    });
    // #429: the repeated blocks are found *before* the audit, from one local
    // scrape of the sample, so that each is evaluated on a single page and
    // skipped (axe, page context, hence Holo prompts) on the others. A failed
    // scrape evaluates every page in full, as before.
    let transverse_exclusions = Arc::new(transverse_exclusion_plan(&urls).await);
    let (mut batch_results, persistence_failures, navigateur_audit) = orchestrator
        .run_batch_observed_scoped(
            &urls,
            config,
            observer,
            false,
            None,
            None,
            Arc::clone(&transverse_exclusions),
            Some(AuditEstimateBudget::for_pages(urls.len())),
        )
        .await?;
    let mut failures = failures
        .lock()
        .map(|failures| failures.clone())
        .unwrap_or_default();
    for (page_url, error) in persistence_failures {
        failures.insert(page_url, error);
    }

    // Extract PageResults in the caller's requested order — run_batch
    // returns a HashMap, whose iteration order is arbitrary and would
    // otherwise silently discard a meaningful input order (e.g. sitemap
    // priority ranking) that report/export consumers rely on.
    let mut all_pages = Vec::new();
    let mut domain_observations = Vec::new();
    let mut preuves_plugins = Vec::new();
    for page_url in &urls {
        if let Some(error) = failures.get(page_url) {
            all_pages.push(failed_page_result(page_url, error, audit_type));
        } else if let Some(audit) = batch_results.remove(page_url) {
            let mut page_observations = audit.domain_observations;
            for observation in &mut page_observations {
                if observation.source == "HTML brut/rendu et JSON-LD" {
                    compare_raw_and_rendered(observation, raw_html.get(page_url));
                }
            }
            domain_observations.extend(page_observations);
            preuves_plugins.extend(preuves_plugins_pour_page(audit.preuves_plugins, page_url));
            all_pages.extend(audit.pages);
        } else {
            all_pages.push(failed_page_result(
                page_url,
                "audit did not return a result or an error callback",
                audit_type,
            ));
        }
    }

    // One local scrape for this exact crawl sample. The normalized landmark
    // subtrees drive transverse detection (all audit types); the same
    // observations feed the site-level criteria when they are in scope.
    // This is browser instrumentation only — it creates no Holo request.
    let target_selectors_by_url = transverse_target_selectors_by_url(&all_pages, audit_type);
    let site_contexts = {
        let extraction = ObscuraBridge::extract_page_context_batch_with_targets(
            ObscuraBridge::from_env().binary_path().to_string(),
            urls.clone(),
            1,
            target_selectors_by_url,
        )
        .await;
        match extraction {
            Ok(mut contexts) => {
                crate::egress::retain_public_captures(&mut contexts).await;
                contexts
            }
            Err(error) => {
                tracing::warn!(error = %error, "page-context Obscura observation failed; transverse and site-level criteria remain unresolved");
                HashMap::new()
            }
        }
    };

    // #429: a block repeated on more than 80 % of the sample is evaluated once
    // on the `transverses` page. Its findings live there alone, so the review
    // queue holds a single decision for the whole sample (R5).
    let page_landmarks = transverse::page_landmarks_from_contexts(&urls, &site_contexts);
    let transverse_signatures = transverse::detect_transverse_landmarks(&page_landmarks);
    if !transverse_signatures.is_empty() {
        info!(
            blocks = transverse_signatures.len(),
            "transverse elements detected on the sample"
        );
        transverse::apply_transverse_pages(
            &mut all_pages,
            &transverse_signatures,
            &page_landmarks,
            audit_type,
        );
    }

    // RGAA 12.1/12.2/12.4/12.5 are scoped to a set of pages. A partial audit
    // has none of these criteria in scope, so it must not emit site-level
    // verdicts at all (#428).
    let site_results = if ["12.1", "12.2", "12.4", "12.5"]
        .iter()
        .any(|id| audit_type.contains(id))
    {
        let sampled_observations: Vec<(String, Option<site_comparison::PageObservation>)> = urls
            .iter()
            .map(|page_url| {
                let observation = site_contexts
                    .get(page_url)
                    .and_then(|value| serde_json::from_value(value.clone()).ok());
                (page_url.clone(), observation)
            })
            .collect();
        let page_observations: Vec<site_comparison::PageObservation> = sampled_observations
            .iter()
            .filter_map(|(_, observation)| observation.clone())
            .collect();
        let failed_pages = urls
            .iter()
            .filter(|page_url| {
                failures.contains_key(*page_url) || !site_contexts.contains_key(*page_url)
            })
            .count();
        let sample_complete = discovered_count < config.max_pages
            && failed_pages == 0
            && page_observations.len() == urls.len();
        let mut results = site_comparison::compare_site(
            &page_observations,
            urls.len(),
            failed_pages,
            sample_complete,
        );
        let (comparable_pages, exclusions) =
            site_comparison::select_comparable_pages(&sampled_observations, url);
        let mut comparable_results = site_comparison::compare_site(
            &comparable_pages,
            comparable_pages.len(),
            0,
            sample_complete,
        );
        site_comparison::apply_comparable_set(
            &mut comparable_results,
            comparable_pages.len(),
            &exclusions,
        );
        for comparable in comparable_results
            .into_iter()
            .filter(|result| matches!(result.criterion_id, "12.2" | "12.5"))
        {
            if let Some(result) = results
                .iter_mut()
                .find(|result| result.criterion_id == comparable.criterion_id)
            {
                *result = comparable;
            }
        }
        results
    } else {
        tracing::info!(
            audit_type = audit_type.as_str(),
            "site-level criteria out of scope; skipping site comparison"
        );
        Vec::new()
    };
    for site_result in site_results {
        let Some(criterion) = RgaaCriteria::all()
            .iter()
            .find(|criterion| criterion.id == site_result.criterion_id)
        else {
            continue;
        };
        for page in &mut all_pages {
            if let Some(existing) = page
                .criteria
                .iter_mut()
                .find(|result| result.criterion_id == site_result.criterion_id)
            {
                record_site_comparison_evidence(existing, &site_result);
                existing.violations.clear();
            } else {
                let mut result = CriterionResult {
                    criterion_id: criterion.id.to_string(),
                    title: criterion.title.to_string(),
                    classification: criterion.classification,
                    status: site_result.status.clone(),
                    violations: vec![],
                    confidence: None,
                    raw_confidence: None,
                    justification: Some(format!(
                        "{}; sample_complete={}, sampled_pages={}, failed_pages={}",
                        site_result.details,
                        site_result.sample_complete,
                        site_result.sampled_pages,
                        site_result.failed_pages
                    )),
                    source: "site-comparison".to_string(),
                    citations: vec![],
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: Vec::new(),
                    evidence: Vec::new(),
                    confidence_calibration_version: None,
                    review_required: false,
                    review_reason: None,
                    verified_status: None,
                    review_events: Vec::new(),
                };
                record_site_comparison_evidence(&mut result, &site_result);
                page.criteria.push(result);
            }
            page.compliance_rate = calculate_compliance(&page.criteria);
        }
    }

    let mut audit = assemble_site_audit(
        url.to_string(),
        all_pages,
        start.elapsed().as_millis() as u64,
        audit_type,
    );
    audit.navigateur_audit = navigateur_audit;
    audit.preuves_plugins = preuves_plugins;
    if config.domains.contains(&AuditDomain::Seo) {
        let (robots, mut fichiers) = seo_robots_collecte(&urls).await;
        domain_observations.extend(robots);
        let (llms, llms_fichier) = llms_txt_collecte(url).await;
        domain_observations.push(llms);
        fichiers.llms_txt = llms_fichier;
        domain_observations.extend(crate::seo_controles::observations(
            url, &raw_html, &fichiers,
        ));
        for page in raw_html.values() {
            domain_observations.push(spider_status_observation(page));
            if !domain_observations.iter().any(|observation| {
                observation.subject_url == page.url
                    && observation.source == "HTML brut/rendu et JSON-LD"
            }) {
                let mut observation = seo_content_observation(&page.url, None);
                compare_raw_and_rendered(&mut observation, Some(page));
                domain_observations.push(observation);
            }
        }
    }
    let domain_observations_by_origin =
        collecter_domaines_par_origine(&urls, &config.domains).await;
    domain_observations.extend(domain_observations_by_origin.into_values().flatten());
    dedupliquer_observations_domaines(&mut domain_observations);
    audit.domain_observations = domain_observations;
    Ok(audit)
}

fn dedupliquer_observations_domaines(observations: &mut Vec<DomainObservation>) {
    let mut seen = Vec::new();
    observations.retain(|observation| {
        let key = (
            observation.domain,
            observation.subject_url.clone(),
            observation.source.clone(),
        );
        if seen.contains(&key) {
            false
        } else {
            seen.push(key);
            true
        }
    });
}

fn seo_only_audit(
    url: &str,
    domain_observations: Vec<DomainObservation>,
    audit_type: AuditType,
) -> AuditResult {
    AuditResult {
        echantillon_propose: Vec::new(),
        cost: None,
        audit_run: None,
        audit_id: uuid::Uuid::new_v4().to_string(),
        url: url.to_owned(),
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
        duration_ms: 0,
        audit_complete: false,
        audit_type,
        domain_observations,
        preuves_plugins: Vec::new(),
    }
}

fn attacher_observations_domaines(
    audit: &mut AuditResult,
    domaines_demandes: &[AuditDomain],
    observations: Vec<DomainObservation>,
) {
    for observation in observations
        .into_iter()
        .filter(|observation| domaines_demandes.contains(&observation.domain))
    {
        if !audit.domain_observations.iter().any(|current| {
            current.domain == observation.domain
                && current.subject_url == observation.subject_url
                && current.source == observation.source
        }) {
            audit.domain_observations.push(observation);
        }
    }
}

async fn collecter_observations_domaines(
    url: &str,
    domaines: &[AuditDomain],
) -> Vec<DomainObservation> {
    use rgaa_collecteur_domaine::{CollecteurDomaine, Lecture, ResolveurPublic};

    let demandés: Vec<_> = [
        AuditDomain::Securite,
        AuditDomain::Delivrabilite,
        AuditDomain::Obsolescence,
    ]
    .into_iter()
    .filter(|domain| domaines.contains(domain))
    .collect();
    if demandés.is_empty() {
        return Vec::new();
    }

    let collecte = match ResolveurPublic::cloudflare() {
        Ok(resolveur) => CollecteurDomaine::collecter(url, &resolveur)
            .await
            .map_err(|error| error.to_string()),
        Err(error) => Err(error.to_string()),
    };
    let collecte = match collecte {
        Ok(collecte) => collecte,
        Err(error) => {
            return demandés
                .into_iter()
                .map(|domain| DomainObservation {
                    domain,
                    subject_url: url.to_owned(),
                    source: "rgaa-collecteur-domaine".into(),
                    state: rgaa_core::DomainObservationState::NeedsReview,
                    detail: serde_json::json!({ "error": error }),
                    observed_at: chrono::Utc::now().to_rfc3339(),
                    complete: false,
                    evidence_sha256: None,
                })
                .collect();
        }
    };
    let observed_at = collecte.collectee_le.to_rfc3339();
    let hash = collecte.sha256.clone();
    let mut observations = Vec::new();

    if domaines.contains(&AuditDomain::Securite) {
        let result = rgaa_audit_securite::Referentiel::integre().and_then(|referentiel| {
            rgaa_audit_securite::AuditeurSecurite::auditer(&referentiel, &collecte)
        });
        match result {
            Ok(verdicts) => observations.extend(verdicts.into_iter().map(|verdict| {
                observation_verdict(
                    AuditDomain::Securite,
                    url,
                    format!("rgaa-audit-securite:{}", verdict.controle),
                    verdict.statut.clone(),
                    serde_json::json!(verdict),
                    observed_at.clone(),
                    hash.clone(),
                )
            })),
            Err(error) => observations.push(observation_erreur_domaine(
                AuditDomain::Securite,
                url,
                "rgaa-audit-securite",
                error.to_string(),
                observed_at.clone(),
                Some(hash.clone()),
            )),
        }
    }

    if domaines.contains(&AuditDomain::Delivrabilite) {
        match rgaa_audit_delivrabilite::DelivrabiliteAuditor::auditer(&collecte) {
            Ok(rapport) => observations.extend(rapport.verdicts.into_values().map(|verdict| {
                let status = verdict.statut.clone();
                let source = format!("rgaa-audit-delivrabilite:{}", verdict.controle);
                observation_verdict(
                    AuditDomain::Delivrabilite,
                    url,
                    source,
                    status,
                    serde_json::json!(verdict),
                    observed_at.clone(),
                    hash.clone(),
                )
            })),
            Err(error) => observations.push(observation_erreur_domaine(
                AuditDomain::Delivrabilite,
                url,
                "rgaa-audit-delivrabilite",
                error.to_string(),
                observed_at.clone(),
                Some(hash.clone()),
            )),
        }
    }

    if domaines.contains(&AuditDomain::Obsolescence) {
        let components = match &collecte.preuve.http {
            Lecture::Lue(response) => rgaa_collecteur_domaine::DetecteurStack::detecter(
                rgaa_collecteur_domaine::Observation {
                    url: &response.url_finale,
                    en_tetes: &response.en_tetes,
                    html: "",
                    requetes: &[],
                },
            ),
            _ => Vec::new(),
        };
        let result = rgaa_audit_obsolescence::Referentiel::integre().and_then(|referentiel| {
            rgaa_audit_obsolescence::AuditeurObsolescence::fins_de_vie_integrees().and_then(
                |fins| {
                    rgaa_audit_obsolescence::AuditeurObsolescence::auditer(
                        &referentiel,
                        &fins,
                        &components,
                        chrono::Utc::now().date_naive(),
                    )
                },
            )
        });
        match result {
            Ok(verdicts) if verdicts.is_empty() => observations.push(observation_erreur_domaine(
                AuditDomain::Obsolescence,
                url,
                "rgaa-audit-obsolescence",
                "aucun composant de stack n'a été détecté par la collecte domaine".into(),
                observed_at.clone(),
                Some(hash.clone()),
            )),
            Ok(verdicts) => observations.extend(verdicts.into_iter().map(|verdict| {
                let status = verdict.statut.clone();
                let source = format!("rgaa-audit-obsolescence:{}", verdict.controle);
                observation_verdict(
                    AuditDomain::Obsolescence,
                    url,
                    source,
                    status,
                    serde_json::json!(verdict),
                    observed_at.clone(),
                    hash.clone(),
                )
            })),
            Err(error) => observations.push(observation_erreur_domaine(
                AuditDomain::Obsolescence,
                url,
                "rgaa-audit-obsolescence",
                error.to_string(),
                observed_at,
                Some(hash),
            )),
        }
    }
    observations
}

fn origine(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .map(|url| url.origin().ascii_serialization())
}

async fn collecter_domaines_par_origine(
    urls: &[String],
    domaines: &[AuditDomain],
) -> HashMap<String, Vec<DomainObservation>> {
    let mut premieres_urls = HashMap::new();
    for url in urls {
        if let Some(origin) = origine(url) {
            premieres_urls.entry(origin).or_insert_with(|| url.clone());
        }
    }
    let mut observations = HashMap::with_capacity(premieres_urls.len());
    for (origin, url) in premieres_urls {
        observations.insert(
            origin,
            collecter_observations_domaines(&url, domaines).await,
        );
    }
    observations
}

fn observation_verdict(
    domain: AuditDomain,
    subject_url: &str,
    source: String,
    status: CriterionStatus,
    detail: serde_json::Value,
    observed_at: String,
    evidence_sha256: String,
) -> DomainObservation {
    let state = match status {
        CriterionStatus::Pass | CriterionStatus::NotApplicable => {
            rgaa_core::DomainObservationState::Observed
        }
        CriterionStatus::Fail => rgaa_core::DomainObservationState::Issue,
        CriterionStatus::NeedsReview | CriterionStatus::NotTested | CriterionStatus::Error => {
            rgaa_core::DomainObservationState::NeedsReview
        }
    };
    DomainObservation {
        domain,
        subject_url: subject_url.to_owned(),
        source,
        state,
        detail,
        observed_at,
        complete: state != rgaa_core::DomainObservationState::NeedsReview,
        evidence_sha256: Some(evidence_sha256),
    }
}

fn observation_erreur_domaine(
    domain: AuditDomain,
    subject_url: &str,
    source: &str,
    error: String,
    observed_at: String,
    evidence_sha256: Option<String>,
) -> DomainObservation {
    DomainObservation {
        domain,
        subject_url: subject_url.to_owned(),
        source: source.to_owned(),
        state: rgaa_core::DomainObservationState::NeedsReview,
        detail: serde_json::json!({ "error": error }),
        observed_at,
        complete: false,
        evidence_sha256,
    }
}

/// The browser calls behind the traceurs and assistants IA domains; a seam so a test can count them.
trait CapteurPage {
    async fn analyse(
        &self,
        url: &str,
        observation: Option<Duration>,
        page_evidence: bool,
    ) -> Result<
        (
            rgaa_obscura::AnalysisPageCapture,
            Option<rgaa_audit_rgesn::page::PageEvidence>,
        ),
        String,
    >;
    /// One network capture, with the rendered HTML read in the same navigation.
    async fn reseau(
        &self,
        url: &str,
        page_evidence: bool,
    ) -> Result<
        (
            rgaa_obscura::NetworkCapture,
            Option<String>,
            Option<rgaa_audit_rgesn::page::PageEvidence>,
        ),
        String,
    >;
    /// Egress guard applied before an auditor reads a capture.
    async fn filtrer(
        &self,
        capture: rgaa_obscura::NetworkCapture,
    ) -> Result<rgaa_obscura::NetworkCapture, String>;
}

fn page_evidence_from_json(
    value: Option<&serde_json::Value>,
) -> Result<Option<rgaa_audit_rgesn::page::PageEvidence>, String> {
    value
        .map(rgaa_audit_rgesn::page::PageEvidence::depuis_json)
        .transpose()
        .map_err(|error| format!("preuve de page invalide : {error}"))
}

impl CapteurPage for ObscuraBridge {
    async fn analyse(
        &self,
        url: &str,
        observation: Option<Duration>,
        page_evidence: bool,
    ) -> Result<
        (
            rgaa_obscura::AnalysisPageCapture,
            Option<rgaa_audit_rgesn::page::PageEvidence>,
        ),
        String,
    > {
        if page_evidence {
            let script = rgaa_audit_rgesn::page::SCRIPT_PREUVE_PAGE;
            let (capture, evidence) = self
                .capture_observed_page_with_evidence(url, observation, script)
                .await
                .map_err(|error| error.to_string())?;
            let evidence = page_evidence_from_json(evidence.as_ref())?;
            Ok((capture, evidence))
        } else {
            self.capture_observed_page(url, observation)
                .await
                .map(|capture| (capture, None))
                .map_err(|error| error.to_string())
        }
    }

    async fn reseau(
        &self,
        url: &str,
        page_evidence: bool,
    ) -> Result<
        (
            rgaa_obscura::NetworkCapture,
            Option<String>,
            Option<rgaa_audit_rgesn::page::PageEvidence>,
        ),
        String,
    > {
        let script = if page_evidence {
            format!(
                "(() => ({{page: {}, html: document.documentElement.outerHTML}}))()",
                rgaa_audit_rgesn::page::SCRIPT_PREUVE_PAGE
            )
        } else {
            "document.documentElement.outerHTML".to_owned()
        };
        let (capture, result) = self
            .capture_network_with_evidence(url, Some(&rgaa_obscura::public_capture_host), &script)
            .await?;
        let html = result
            .as_ref()
            .and_then(|value| value.get("html"))
            .and_then(serde_json::Value::as_str)
            .or_else(|| result.as_ref().and_then(serde_json::Value::as_str))
            .map(str::to_owned);
        let page_evidence =
            page_evidence_from_json(result.as_ref().and_then(|value| value.get("page")))?;
        Ok((capture, html, page_evidence))
    }

    async fn filtrer(
        &self,
        mut capture: rgaa_obscura::NetworkCapture,
    ) -> Result<rgaa_obscura::NetworkCapture, String> {
        crate::egress::retain_public_requests(&mut capture)
            .await
            .map_err(|error| error.to_string())?;
        Ok(capture)
    }
}

#[derive(Default)]
struct CapturePage {
    analyse: Option<Result<rgaa_obscura::AnalysisPageCapture, String>>,
    reseau: Option<Result<rgaa_obscura::NetworkCapture, String>>,
    html: Option<String>,
    page_evidence: Option<rgaa_audit_rgesn::page::PageEvidence>,
}

/// At most one CDP navigation per page; the capture feeds every network domain.
async fn capturer_page(
    capteur: &impl CapteurPage,
    url: &str,
    plugins: bool,
    capture_reseau: bool,
    html: bool,
    page_evidence: bool,
    observation: Option<Duration>,
) -> CapturePage {
    let mut page = CapturePage::default();
    if plugins {
        let analyse = capteur.analyse(url, observation, page_evidence).await;
        if capture_reseau {
            page.reseau = Some(match &analyse {
                Ok((capture, _)) => capteur.filtrer(capture.network.clone()).await,
                Err(_) => match capteur.reseau(url, page_evidence).await {
                    Ok((capture, _, evidence)) => {
                        page.page_evidence = evidence;
                        capteur.filtrer(capture).await
                    }
                    Err(error) => Err(error),
                },
            });
        }
        if page.reseau.as_ref().is_none_or(|capture| capture.is_ok())
            && page.page_evidence.is_none()
        {
            page.page_evidence = analyse
                .as_ref()
                .ok()
                .and_then(|(_, evidence)| evidence.clone());
        }
        page.analyse = Some(analyse.map(|(capture, _)| capture));
    } else if capture_reseau || html {
        page.reseau = Some(match capteur.reseau(url, page_evidence).await {
            Ok((capture, rendu, preuve_page)) => {
                let capture = capteur.filtrer(capture).await;
                // A refused document means the HTML came from there too.
                page.html = rendu.filter(|_| capture.is_ok());
                page.page_evidence = preuve_page.filter(|_| capture.is_ok());
                capture
            }
            Err(error) => Err(error),
        });
    }
    page
}

/// Whether a domain reads the rendered HTML of the pages (assistants IA, contenu).
fn veut_html(domains: &[AuditDomain]) -> bool {
    domains.contains(&AuditDomain::AssistantsIa) || domains.contains(&AuditDomain::Contenu)
}

/// Contenu (F-AUD-11) observations over the visible text of already captured pages
/// (`None` = page not read). Assisté level: every finding is `needs_review` with its proof
/// (pages, excerpt, measure, text hash); an unread page is `needs_review` too, never a pass.
/// Never touches the RGAA score. Duplicates need several pages, so the caller passes them all.
fn observations_contenu(
    pages: Vec<(String, Option<String>)>,
    annee_reference: i32,
) -> Vec<DomainObservation> {
    const SOURCE: &str = "rgaa-audit-contenu";
    let observed_at = chrono::Utc::now().to_rfc3339();
    let mut observations = Vec::new();
    let mut lues = Vec::new();
    for (url, texte) in pages {
        match texte {
            Some(texte) => lues.push(rgaa_audit_contenu::Page { url, texte }),
            None => observations.push(observation_erreur_domaine(
                AuditDomain::Contenu,
                &url,
                SOURCE,
                "capture de la page impossible : texte non lu".into(),
                observed_at.clone(),
                None,
            )),
        }
    }
    match rgaa_audit_contenu::ContenuAuditor::auditer(&lues, annee_reference) {
        Ok(constats) => {
            // Plusieurs constats d'un même contrôle sur une même page (mentions, paires de
            // doublons) : un rang les distingue, sinon la déduplication par source les perdrait.
            let mut rangs = std::collections::HashMap::<(String, String), usize>::new();
            for constat in constats {
                let url = constat.preuve.pages.first().cloned().unwrap_or_default();
                let rang = rangs
                    .entry((url.clone(), constat.controle.clone()))
                    .or_default();
                let source = match *rang {
                    0 => format!("{SOURCE}:{}", constat.controle),
                    n => format!("{SOURCE}:{}#{n}", constat.controle),
                };
                *rang += 1;
                observations.push(observation_verdict(
                    AuditDomain::Contenu,
                    &url,
                    source,
                    constat.statut.clone(),
                    serde_json::json!(constat),
                    observed_at.clone(),
                    constat
                        .preuve
                        .empreintes
                        .first()
                        .cloned()
                        .unwrap_or_default(),
                ));
            }
        }
        Err(error) => observations.push(observation_erreur_domaine(
            AuditDomain::Contenu,
            lues.first().map_or("", |page| page.url.as_str()),
            SOURCE,
            error.to_string(),
            observed_at,
            None,
        )),
    }
    observations
}

/// Traceurs (F-AUD-7) and assistants IA (F-AUD-5) observations of one page.
fn observations_traceurs_assistants(
    url: &str,
    domains: &[AuditDomain],
    reseau: Option<&Result<rgaa_obscura::NetworkCapture, String>>,
    html: Option<&str>,
    page_evidence: Option<&rgaa_audit_rgesn::page::PageEvidence>,
) -> Vec<DomainObservation> {
    let observed_at = chrono::Utc::now().to_rfc3339();
    let erreur = |domain, source, detail: String| {
        observation_erreur_domaine(domain, url, source, detail, observed_at.clone(), None)
    };
    let echec_capture = match reseau {
        Some(Err(error)) => format!("capture de la page impossible : {error}"),
        _ => "capture de la page impossible".to_owned(),
    };
    let capture = reseau.and_then(|r| r.as_ref().ok());
    let mut observations = Vec::new();

    if domains.contains(&AuditDomain::Traceurs) {
        observations.push(match capture {
            Some(capture) => {
                let inventaire = rgaa_audit_traceurs::TraceursAuditor::auditer(capture);
                observation_verdict(
                    AuditDomain::Traceurs,
                    url,
                    format!("rgaa-audit-traceurs:{}", inventaire.controle),
                    inventaire.statut.clone(),
                    serde_json::json!(inventaire),
                    observed_at.clone(),
                    inventaire
                        .empreinte_capture
                        .trim_start_matches("sha256:")
                        .to_owned(),
                )
            }
            None => erreur(
                AuditDomain::Traceurs,
                "rgaa-audit-traceurs",
                echec_capture.clone(),
            ),
        });
    }

    if domains.contains(&AuditDomain::AssistantsIa) {
        use rgaa_audit_assistants_ia::{AuditeurAssistantsIa, Page, Referentiel};
        const SOURCE: &str = "rgaa-audit-assistants-ia";
        let verdicts = html.map(|html| {
            let requetes: Vec<String> = capture
                .iter()
                .flat_map(|capture| &capture.requests)
                .map(|requete| requete.url.clone())
                .collect();
            Referentiel::integre().and_then(|referentiel| {
                AuditeurAssistantsIa::auditer(
                    &referentiel,
                    &Page {
                        url,
                        html,
                        requetes: &requetes,
                    },
                )
            })
        });
        match verdicts {
            None => observations.push(erreur(
                AuditDomain::AssistantsIa,
                SOURCE,
                echec_capture.clone(),
            )),
            Some(Ok(verdicts)) if verdicts.is_empty() => observations.push(erreur(
                AuditDomain::AssistantsIa,
                SOURCE,
                "aucun widget d'assistant détecté dans le HTML : aucun verdict rendu".into(),
            )),
            Some(Ok(verdicts)) => observations.extend(verdicts.into_iter().map(|verdict| {
                observation_verdict(
                    AuditDomain::AssistantsIa,
                    url,
                    format!("{SOURCE}:{}", verdict.controle),
                    verdict.statut.clone(),
                    serde_json::json!(verdict),
                    observed_at.clone(),
                    verdict.empreinte_page.clone(),
                )
            })),
            Some(Err(error)) => {
                observations.push(erreur(AuditDomain::AssistantsIa, SOURCE, error.to_string()))
            }
        }
    }

    if domains.contains(&AuditDomain::Performance) || domains.contains(&AuditDomain::Rgesn) {
        match capture {
            Some(capture) => {
                let fingerprint = empreinte_detail(&serde_json::json!(capture));
                if domains.contains(&AuditDomain::Performance) {
                    let rapport = rgaa_audit_performance::AuditeurPerformance::auditer(capture);
                    observations.push(observation_verdict(
                        AuditDomain::Performance,
                        url,
                        format!("rgaa-audit-performance:{}", rapport.controle),
                        rapport.statut.clone(),
                        serde_json::json!(rapport),
                        observed_at.clone(),
                        fingerprint.clone(),
                    ));
                }
                if domains.contains(&AuditDomain::Rgesn) {
                    let rapport =
                        rgaa_audit_rgesn::RapportRgesn::auditer(Some(capture), page_evidence);
                    let empreinte_preuves = empreinte_detail(&serde_json::json!({
                        "capture": capture,
                        "page_evidence": page_evidence,
                    }));
                    observations.extend(rapport.criteres.into_iter().map(|critere| {
                        observation_verdict(
                            AuditDomain::Rgesn,
                            url,
                            format!("rgaa-audit-rgesn:{}", critere.id),
                            critere.statut.clone(),
                            serde_json::json!(critere),
                            observed_at.clone(),
                            empreinte_preuves.clone(),
                        )
                    }));
                }
            }
            None => {
                for (domain, source) in [
                    (AuditDomain::Performance, "rgaa-audit-performance"),
                    (AuditDomain::Rgesn, "rgaa-audit-rgesn"),
                ] {
                    if domains.contains(&domain) {
                        observations.push(erreur(domain, source, echec_capture.clone()));
                    }
                }
            }
        }
    }
    observations
}

async fn seo_robots_observations(urls: &[String]) -> Vec<DomainObservation> {
    seo_robots_collecte(urls).await.0
}

/// Les observations robots et sitemap, et les fichiers lus pour `rgaa-seo` (même collecte).
async fn seo_robots_collecte(
    urls: &[String],
) -> (Vec<DomainObservation>, crate::seo_controles::FichiersSite) {
    let mut fichiers = crate::seo_controles::FichiersSite::default();
    let now = chrono::Utc::now().to_rfc3339();
    let pages: Vec<&str> = urls.iter().map(String::as_str).collect();
    let collection = rgaa_collecteur_domaine::CollecteurDomaine::collecter_robots(&pages)
        .await
        .ok();
    let report = collection.as_ref().and_then(|collection| {
        rgaa_audit_lisibilite_ia::LisibiliteIaAuditor::auditer(collection).ok()
    });
    let observed_at = collection
        .as_ref()
        .map(|collection| collection.collectee_le.to_rfc3339())
        .unwrap_or(now);
    if let Some(collection) = collection.as_ref() {
        for file in &collection.preuve.fichiers {
            if let rgaa_collecteur_domaine::Lecture::Lue(r) = &file.reponse {
                fichiers.robots_txt.extend(crate::seo_controles::fichier_lu(
                    &file.url, None, r.statut, None, &r.contenu, !r.tronque,
                ));
            }
        }
    }
    let mut head_requests_used = 0usize;
    let mut observations: Vec<DomainObservation> =
        if let (Some(collection), Some(report)) = (collection.as_ref(), report.as_ref()) {
            report
                .verdicts
                .values()
                .flat_map(|verdict| {
                    verdict.pages.iter().map(|page| {
                    let state = etat_acces_robot(page.acces);
                    let file = collection.preuve.fichiers.iter().find(|file| {
                        url::Url::parse(&file.url)
                            .ok()
                            .zip(url::Url::parse(&page.url).ok())
                            .is_some_and(|(robots, page)| robots.origin() == page.origin())
                    });
                    let status = file.and_then(|f| match &f.reponse {
                        rgaa_collecteur_domaine::Lecture::Lue(response) => Some(response.statut),
                        _ => None,
                    });
                    let truncated = file.is_some_and(|f| {
                        matches!(&f.reponse,
            rgaa_collecteur_domaine::Lecture::Lue(response) if response.tronque)
                    });
                    let detail = serde_json::json!({
                        "page_url": page.url, "robot": verdict.robot, "control": verdict.controle,
                        "access": page.acces, "rule": page.motif,
                        "robots_url": file.map(|f| f.url.as_str()), "http_status": status,
                        "truncated": truncated,
                        "collection_sha256": collection.sha256,
                    });
                    DomainObservation {
                        domain: AuditDomain::Seo,
                        subject_url: page.url.clone(),
                        source: format!("robots.txt / {}", verdict.robot),
                        state: if truncated && state == "observed" {
                            "needs_review"
                        } else {
                            state
                        }
                        .into(),
                        detail: detail.clone(),
                        observed_at: observed_at.clone(),
                        complete: state != "unknown" && !truncated,
                        evidence_sha256: Some(empreinte_detail(&detail)),
                    }
                })
                })
                .collect()
        } else {
            let reason = if collection.is_some() {
                "preuve robots invalide"
            } else {
                "collecte robots impossible"
            };
            urls.iter()
                .map(|url| DomainObservation {
                    domain: AuditDomain::Seo,
                    subject_url: url.clone(),
                    source: "robots.txt / contrôles robots IA".into(),
                    state: "unknown".into(),
                    detail: serde_json::json!({"reason": reason}),
                    observed_at: observed_at.clone(),
                    complete: false,
                    evidence_sha256: collection.as_ref().map(|proof| proof.sha256.clone()),
                })
                .collect()
        };

    // Only the root origin's conventional sitemap is consulted; all discovered URLs are
    // constrained by the existing same-host helper and its 50-link cap.
    if let Some(root) = urls.first() {
        if let Ok(mut sitemap) = url::Url::parse(root) {
            sitemap.set_path("/sitemap.xml");
            sitemap.set_query(None);
            sitemap.set_fragment(None);
            let sitemap_url = sitemap.to_string();
            let robots_file = collection.as_ref().and_then(|collection| {
                collection.preuve.fichiers.iter().find(|file| {
                    url::Url::parse(&file.url)
                        .ok()
                        .zip(url::Url::parse(&sitemap_url).ok())
                        .is_some_and(|(a, b)| a.origin() == b.origin())
                })
            });
            let robots_policy_known = robots_file.is_some_and(|file| match &file.reponse {
                rgaa_collecteur_domaine::Lecture::Lue(response) => {
                    ((200..300).contains(&response.statut) && !response.tronque)
                        || matches!(response.statut, 404 | 410)
                }
                _ => false,
            });
            let robots = robots_file.and_then(|file| match &file.reponse {
                rgaa_collecteur_domaine::Lecture::Lue(response)
                    if (200..300).contains(&response.statut) && !response.tronque =>
                {
                    Some(response.contenu.as_str())
                }
                _ => None,
            });
            let sitemap_disallowed =
                robots.is_some_and(|text| sitemap_links::robots_disallows(text, sitemap.path()));
            let client = sitemap_links::audit_link_client();
            let sitemap_allowed = if rgaa_spider::public_http_url(&sitemap_url) {
                match client.as_ref() {
                    Ok(client) => client.validate_audit_probe_url(&sitemap_url).await.is_ok(),
                    Err(_) => false,
                }
            } else {
                false
            };
            if let Some(observation) = sitemap_policy_refusal_observation(
                &sitemap_url,
                robots_policy_known,
                sitemap_disallowed,
                &observed_at,
            ) {
                observations.push(observation);
            } else if sitemap_allowed {
                if let Ok(client) = client {
                    if let Ok(response) = client.get(&sitemap_url).send().await {
                        let status = response.status().as_u16();
                        let redirect = response
                            .headers()
                            .get(reqwest::header::LOCATION)
                            .and_then(|value| value.to_str().ok())
                            .map(str::to_owned);
                        let redirect_target = redirect
                            .as_deref()
                            .and_then(|location| {
                                url::Url::parse(&sitemap_url).ok()?.join(location).ok()
                            })
                            .map(|url| url.to_string());
                        let mut response = response;
                        let should_read = response.status().is_success();
                        let (bytes, mut complete, read_error) =
                            read_sitemap_body(&mut response, should_read).await;
                        // Une redirection n'est pas suivie ici : seul un 2xx complet est gardé.
                        fichiers.sitemaps.extend(crate::seo_controles::fichier_lu(
                            &sitemap_url,
                            None,
                            status,
                            response
                                .headers()
                                .get(reqwest::header::CONTENT_TYPE)
                                .and_then(|v| v.to_str().ok()),
                            &String::from_utf8_lossy(&bytes),
                            complete && read_error.is_none(),
                        ));
                        let mut links = Vec::new();
                        if status == 200 {
                            let (parsed, parsed_complete) = parse_sitemap_locs(&bytes);
                            links = parsed;
                            complete &= parsed_complete;
                        }
                        observations.push(DomainObservation {
                            domain: AuditDomain::Seo,
                            subject_url: sitemap_url.clone(),
                            source: "sitemap.xml".into(),
                            state: if status == 200 && complete { "observed" } else { "needs_review" }.into(),
                            detail: serde_json::json!({ "start_url": sitemap_url, "final_url": if (200..300).contains(&status) { Some(sitemap_url.clone()) } else { redirect_target.clone() }, "http_status": status, "redirect_chain": redirect_target.into_iter().collect::<Vec<_>>(), "candidate_count": links.len(), "complete": complete && status == 200, "read_error": read_error }),
                            observed_at: observed_at.clone(), complete: complete && status == 200,
                            evidence_sha256: None,
                        });
                        // A missing sitemap must not suppress status checks for
                        // pages already collected by the crawler.
                        // Prioritize audited pages so their GSC status and
                        // redirect evidence is available to the bounded
                        // Search Console cross-check. Sitemap discoveries
                        // share the same request cap.
                        let same_host_links =
                            sitemap_links::prioritized_links(&sitemap_url, urls, &links);
                        let link_cap = remaining_head_budget(
                            sitemap_links::link_cap_from_env(),
                            head_requests_used,
                        );
                        let mut public_links = Vec::with_capacity(link_cap);
                        for link in same_host_links.iter().take(link_cap) {
                            if robots_policy_known
                                && rgaa_spider::public_http_url(link)
                                && client.validate_audit_probe_url(link).await.is_ok()
                            {
                                public_links.push(link.clone());
                            }
                        }
                        let skipped_policy_unknown = if !robots_policy_known {
                            same_host_links.len().min(link_cap)
                        } else {
                            0
                        };
                        let skipped_egress = if robots_policy_known {
                            same_host_links
                                .len()
                                .min(link_cap)
                                .saturating_sub(public_links.len())
                        } else {
                            0
                        };
                        let check = sitemap_links::check_links(
                            &client,
                            &sitemap_url,
                            &public_links,
                            link_cap,
                            robots,
                        )
                        .await;
                        head_requests_used = head_requests_used.saturating_add(check.checked);
                        for (link, http_status, location) in check.statuses {
                            let page_auditee = urls.iter().any(|url| {
                                url::Url::parse(url).ok().is_some_and(|mut page| {
                                    page.set_fragment(None);
                                    page.as_str() == link
                                })
                            });
                            let redirect_target =
                                cible_redirection_http(&link, http_status, location.as_deref());
                            let final_url = if est_redirection_http(http_status) {
                                redirect_target.clone()
                            } else if http_status == 0 {
                                None
                            } else {
                                Some(link.clone())
                            };
                            let detail = serde_json::json!({
                                "start_url": link,
                                "final_url": final_url,
                                "http_status": http_status,
                                "redirect_chain": redirect_target.into_iter().collect::<Vec<_>>(),
                                "sitemap_url": (!page_auditee).then_some(&sitemap_url),
                            });
                            let complete = statut_http_complet(http_status, final_url.as_deref());
                            observations.push(DomainObservation {
                                domain: AuditDomain::Seo,
                                subject_url: link.clone(),
                                source: if page_auditee {
                                    "audit page HEAD"
                                } else {
                                    "sitemap link HEAD"
                                }
                                .into(),
                                state: etat_observation_lien(http_status, !page_auditee).into(),
                                detail: detail.clone(),
                                observed_at: observed_at.clone(),
                                complete,
                                evidence_sha256: complete.then(|| empreinte_detail(&detail)),
                            });
                        }
                        if !complete
                            || skipped_egress > 0
                            || skipped_policy_unknown > 0
                            || check.checked + check.skipped_by_robots
                                < check.candidates.min(check.cap)
                        {
                            observations.push(DomainObservation {
                                    domain: AuditDomain::Seo, subject_url: sitemap_url.clone(),
                                    source: "sitemap link check".into(), state: "needs_review".into(),
                                    detail: serde_json::json!({ "candidate_count": same_host_links.len().min(link_cap), "checked": check.checked, "skipped_by_robots": check.skipped_by_robots, "skipped_by_egress": skipped_egress, "skipped_policy_unknown": skipped_policy_unknown, "cap": check.cap }),
                                    observed_at: observed_at.clone(), complete: false, evidence_sha256: None,
                                });
                        }
                    } else {
                        observations.push(DomainObservation {
                            domain: AuditDomain::Seo, subject_url: sitemap_url.clone(),
                            source: "sitemap.xml".into(), state: "unknown".into(),
                            detail: serde_json::json!({ "reason": "collecte HTTP impossible", "start_url": sitemap_url }),
                            observed_at: observed_at.clone(), complete: false, evidence_sha256: None,
                        });
                    }
                }
            }
        }
    }
    // Audited page status evidence is independent of sitemap availability.
    // Reuse the same no-proxy, public-DNS client, robots gate, and shared cap.
    let cap = remaining_head_budget(sitemap_links::link_cap_from_env(), head_requests_used);
    if cap > 0 {
        if let (Some(root), Ok(client)) = (urls.first(), sitemap_links::audit_link_client()) {
            if let Ok(root_url) = url::Url::parse(root) {
                let already_observed: std::collections::HashSet<String> = observations
                    .iter()
                    .filter(|observation| {
                        matches!(
                            observation.source.as_str(),
                            "audit page HEAD" | "sitemap link HEAD"
                        )
                    })
                    .filter_map(|observation| {
                        url::Url::parse(&observation.subject_url)
                            .ok()
                            .map(|mut url| {
                                url.set_fragment(None);
                                url.to_string()
                            })
                    })
                    .collect();
                let mut by_origin: std::collections::BTreeMap<String, Vec<String>> =
                    std::collections::BTreeMap::new();
                let mut candidate_count = 0;
                let mut selected = std::collections::HashSet::with_capacity(cap);
                for page in urls {
                    if candidate_count >= cap {
                        break;
                    }
                    let Ok(mut page_url) = url::Url::parse(page) else {
                        continue;
                    };
                    page_url.set_fragment(None);
                    let normalized_page = page_url.to_string();
                    if already_observed.contains(&normalized_page)
                        || selected.contains(&normalized_page)
                    {
                        continue;
                    }
                    if page_url.host_str() != root_url.host_str()
                        || !rgaa_spider::public_http_url(&normalized_page)
                        || client
                            .validate_audit_probe_url(&normalized_page)
                            .await
                            .is_err()
                    {
                        continue;
                    }
                    selected.insert(normalized_page.clone());
                    by_origin
                        .entry(page_url.origin().ascii_serialization())
                        .or_default()
                        .push(normalized_page);
                    candidate_count += 1;
                }

                let mut remaining_cap = cap;
                for (origin, candidates) in by_origin {
                    if remaining_cap == 0 {
                        break;
                    }
                    let robots_file = collection.as_ref().and_then(|collection| {
                        collection.preuve.fichiers.iter().find(|file| {
                            url::Url::parse(&file.url).ok().is_some_and(|robots_url| {
                                robots_url.origin().ascii_serialization() == origin
                            })
                        })
                    });
                    let robots_policy_known = robots_file.is_some_and(|file| match &file.reponse {
                        rgaa_collecteur_domaine::Lecture::Lue(response) => {
                            ((200..300).contains(&response.statut) && !response.tronque)
                                || matches!(response.statut, 404 | 410)
                        }
                        _ => false,
                    });
                    if !robots_policy_known {
                        observations.push(DomainObservation {
                            domain: AuditDomain::Seo,
                            subject_url: origin,
                            source: "audit page HEAD policy".into(),
                            state: "needs_review".into(),
                            detail: serde_json::json!({
                                "reason": "robots.txt de cette origine absent ou incomplet",
                                "candidate_count": candidates.len(),
                            }),
                            observed_at: observed_at.clone(),
                            complete: false,
                            evidence_sha256: None,
                        });
                        continue;
                    }
                    let robots = robots_file.and_then(|file| match &file.reponse {
                        rgaa_collecteur_domaine::Lecture::Lue(response)
                            if (200..300).contains(&response.statut) && !response.tronque =>
                        {
                            Some(response.contenu.as_str())
                        }
                        _ => None,
                    });
                    let check = sitemap_links::check_audited_pages(
                        &client,
                        &origin,
                        &candidates,
                        remaining_cap,
                        robots,
                    )
                    .await;
                    remaining_cap = remaining_cap.saturating_sub(check.checked);
                    for (link, status, location) in check.statuses {
                        push_http_status_observation(
                            &mut observations,
                            &link,
                            status,
                            location.as_deref(),
                            "audit page HEAD",
                            None,
                            &observed_at,
                        );
                    }
                }
            }
        }
    }
    (observations, fichiers)
}

/// A01 is a recommendation (search bots) or a benchmark (training bots): blocking is the
/// site's choice, to be reviewed, never an `issue`.
fn etat_acces_robot(acces: rgaa_audit_lisibilite_ia::Acces) -> &'static str {
    match acces {
        rgaa_audit_lisibilite_ia::Acces::Autorise => "observed",
        rgaa_audit_lisibilite_ia::Acces::Bloque => "needs_review",
        rgaa_audit_lisibilite_ia::Acces::Inconnu => "unknown",
    }
}

/// Only an explicit 404/410 is an `issue` (T06, T11: Google indexes only 200). Any other 4xx,
/// a 5xx or an error stays to be reviewed; so does a sitemap-listed URL that redirects (T07,
/// a recommendation: Google suggests replacing it, never `issue`).
fn etat_observation_lien(http_status: u16, listee_dans_sitemap: bool) -> &'static str {
    if matches!(http_status, 404 | 410) {
        "issue"
    } else if http_status == 0
        || (400..600).contains(&http_status)
        || (listee_dans_sitemap && est_redirection_http(http_status))
    {
        "needs_review"
    } else {
        "observed"
    }
}

fn sitemap_policy_refusal_observation(
    sitemap_url: &str,
    robots_policy_known: bool,
    sitemap_disallowed: bool,
    observed_at: &str,
) -> Option<DomainObservation> {
    let reason = if !robots_policy_known {
        "robots.txt policy is unknown"
    } else if sitemap_disallowed {
        "robots.txt disallows sitemap retrieval"
    } else {
        return None;
    };
    Some(DomainObservation {
        domain: AuditDomain::Seo,
        subject_url: sitemap_url.to_owned(),
        source: "sitemap.xml".into(),
        state: "needs_review".into(),
        detail: serde_json::json!({ "start_url": sitemap_url, "reason": reason }),
        observed_at: observed_at.to_owned(),
        complete: false,
        evidence_sha256: None,
    })
}

/// `<loc>` values of a sitemap, XML-unescaped (`&amp;` in a query string is `&`).
fn remaining_head_budget(configured_cap: usize, requests_used: usize) -> usize {
    configured_cap.saturating_sub(requests_used)
}

fn parse_sitemap_locs(bytes: &[u8]) -> (Vec<String>, bool) {
    let mut links = Vec::new();
    let mut reader = quick_xml::Reader::from_reader(bytes);
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Start(tag)) if tag.name().as_ref() == b"loc" => {
                if let Ok(value) = reader.read_text(tag.name()) {
                    if let Ok(value) = value.decode() {
                        let text = quick_xml::escape::unescape(&value)
                            .map_or_else(|_| value.to_string(), |text| text.into_owned());
                        links.push(text.trim().to_owned());
                    }
                }
            }
            Ok(quick_xml::events::Event::Eof) => return (links, true),
            Err(_) => return (links, false),
            _ => {}
        }
    }
}

async fn read_sitemap_body(
    response: &mut reqwest::Response,
    should_read: bool,
) -> (Vec<u8>, bool, Option<String>) {
    let mut bytes = Vec::new();
    let mut complete = true;
    let mut read_error = None;
    if should_read {
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    let remaining = 2 * 1024 * 1024usize - bytes.len();
                    bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
                    if chunk.len() > remaining {
                        complete = false;
                        break;
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    complete = false;
                    read_error = Some(error.to_string());
                    break;
                }
            }
        }
    }
    (bytes, complete, read_error)
}

fn spider_status_observation(page: &rgaa_spider::PageSummary) -> DomainObservation {
    let status = page.status_code;
    let detail = serde_json::json!({
        "start_url": page.url,
        "final_url": null,
        "http_status": status,
        "redirect_chain": [],
        "html_truncated": page.truncated,
    });
    let complete = !page.truncated && (200..500).contains(&status) && !est_redirection_http(status);
    DomainObservation {
        domain: AuditDomain::Seo,
        subject_url: page.url.clone(),
        source: "spider HTTP response".into(),
        state: if page.truncated {
            "needs_review"
        } else {
            etat_observation_lien(status, false)
        }
        .into(),
        detail: detail.clone(),
        observed_at: chrono::Utc::now().to_rfc3339(),
        complete,
        evidence_sha256: complete.then(|| empreinte_detail(&detail)),
    }
}

fn est_redirection_http(status: u16) -> bool {
    matches!(status, 300 | 301 | 302 | 303 | 307 | 308)
}

fn cible_redirection_http(start_url: &str, status: u16, location: Option<&str>) -> Option<String> {
    if !est_redirection_http(status) {
        return None;
    }
    location
        .and_then(|location| url::Url::parse(start_url).ok()?.join(location).ok())
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.host().is_some())
        .map(|url| url.to_string())
}

fn statut_http_complet(status: u16, final_url: Option<&str>) -> bool {
    status != 0
        && match status {
            300..=303 | 307..=308 => final_url.is_some_and(|url| !url.is_empty()),
            304 => true,
            305..=399 => false,
            _ => true,
        }
}

fn push_http_status_observation(
    observations: &mut Vec<DomainObservation>,
    link: &str,
    status: u16,
    location: Option<&str>,
    source: &str,
    sitemap_url: Option<&str>,
    observed_at: &str,
) {
    let redirect_target = cible_redirection_http(link, status, location);
    let final_url = if est_redirection_http(status) {
        redirect_target.clone()
    } else if status == 0 {
        None
    } else {
        Some(link.to_owned())
    };
    let detail = serde_json::json!({
        "start_url": link,
        "final_url": final_url,
        "http_status": status,
        "redirect_chain": redirect_target.into_iter().collect::<Vec<_>>(),
        "sitemap_url": sitemap_url,
    });
    let complete = statut_http_complet(status, final_url.as_deref());
    observations.push(DomainObservation {
        domain: AuditDomain::Seo,
        subject_url: link.to_owned(),
        source: source.to_owned(),
        state: etat_observation_lien(status, sitemap_url.is_some()).into(),
        detail: detail.clone(),
        observed_at: observed_at.to_owned(),
        complete,
        evidence_sha256: complete.then(|| empreinte_detail(&detail)),
    });
}

fn empreinte_detail(detail: &serde_json::Value) -> String {
    rgaa_core::domain_observation_detail_sha256(detail)
}

fn seo_content_observation(url: &str, rendered: Option<&serde_json::Value>) -> DomainObservation {
    let rendered_content = rendered.and_then(crate::seo_content::rendered_page_content);
    let jsonld_bodies: Vec<(String, bool)> = rendered
        .and_then(|value| value.get("jsonld"))
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|block| {
            if let Some(text) = block.as_str() {
                Some((text.to_owned(), false))
            } else {
                Some((
                    block.get("text")?.as_str()?.to_owned(),
                    block
                        .get("truncated")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false),
                ))
            }
        })
        .collect();
    let jsonld = crate::seo_content::extract_json_ld_bodies(&jsonld_bodies);
    let captured = rendered_content.is_some();
    let rendered_truncated = rendered
        .map(crate::seo_content::rendered_truncation)
        .unwrap_or_default();
    DomainObservation {
        domain: AuditDomain::Seo,
        subject_url: url.to_owned(),
        source: "HTML brut/rendu et JSON-LD".into(),
        state: if captured { "needs_review" } else { "unknown" }.into(),
        detail: serde_json::json!({
            "rendered_content": rendered_content,
            "rendered_truncated": rendered_truncated,
            "json_ld": jsonld,
            "capture_available": captured,
        }),
        observed_at: chrono::Utc::now().to_rfc3339(),
        complete: false,
        evidence_sha256: None,
    }
}

fn compare_raw_and_rendered(
    observation: &mut DomainObservation,
    page: Option<&rgaa_spider::PageSummary>,
) {
    let rendered = observation
        .detail
        .get("rendered_content")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok());
    let rendered_truncated = observation
        .detail
        .get("rendered_truncated")
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default();
    let raw_content = page.map(|page| crate::seo_content::extract_page_content(&page.html));
    let raw_truncated = page.is_some_and(|page| page.truncated);
    let comparison = crate::seo_content::compare_page_content(
        raw_content,
        raw_truncated,
        rendered,
        rendered_truncated,
    );
    let capture_available = observation
        .detail
        .get("capture_available")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let json_ld_complete = observation.detail["json_ld"]["truncated_blocks"].as_u64() == Some(0);
    let state = if !capture_available || comparison.needs_review || !json_ld_complete {
        "needs_review"
    } else {
        "observed"
    };
    observation.state = state.into();
    observation.complete = state == "observed";
    observation.detail = serde_json::json!({
        "html_comparison": comparison,
        "json_ld": observation.detail.get("json_ld"),
        "raw_truncated": raw_truncated,
        "rendered_truncated": rendered_truncated,
        "raw_capture_available": page.is_some(),
        "rendered_capture_available": capture_available,
    });
}

async fn capture_seo_contexts(
    urls: &[String],
    include_html: bool,
) -> HashMap<String, serde_json::Value> {
    let result = ObscuraBridge::extract_page_context_batch_scoped(
        ObscuraBridge::from_env().binary_path().to_string(),
        urls.to_vec(),
        1,
        HashMap::new(),
        true,
        include_html,
    )
    .await;
    match result {
        Ok(mut contexts) => {
            crate::egress::retain_public_captures(&mut contexts).await;
            contexts
        }
        Err(error) => {
            tracing::warn!(error = %error, "SEO page-context capture failed");
            HashMap::new()
        }
    }
}

async fn llms_txt_observation(origin: &str) -> DomainObservation {
    llms_txt_collecte(origin).await.0
}

/// Traduit la collecte `llms.txt` en observation `seo` et en fichier lu pour `rgaa-seo`.
fn llms_txt_depuis_collecte(
    collection: rgaa_collecteur_domaine::CollecteLlmsTxt,
) -> (DomainObservation, Option<rgaa_seo::Fichier>) {
    let proof = collection.preuve;
    let state = match proof.etat {
        rgaa_collecteur_domaine::EtatLlmsTxt::Lu
            if proof
                .statut_http
                .is_some_and(|status| (200..300).contains(&status)) =>
        {
            "observed"
        }
        rgaa_collecteur_domaine::EtatLlmsTxt::Incomplet => "needs_review",
        rgaa_collecteur_domaine::EtatLlmsTxt::Echec
            if proof
                .statut_http
                .is_some_and(|status| matches!(status, 404 | 410)) =>
        {
            "needs_review"
        }
        rgaa_collecteur_domaine::EtatLlmsTxt::Echec => "unknown",
        rgaa_collecteur_domaine::EtatLlmsTxt::Lu => "needs_review",
    };
    let subject_url = proof
        .url_finale
        .clone()
        .unwrap_or(proof.url_demandee.clone());
    let fichier = proof.statut_http.and_then(|statut| {
        crate::seo_controles::fichier_lu(
            &proof.url_demandee,
            proof.url_finale.as_deref(),
            statut,
            collection.type_contenu.as_deref(),
            &collection.contenu,
            proof.complete,
        )
    });
    let observation = DomainObservation {
        domain: AuditDomain::Seo,
        subject_url,
        source: "llms.txt".into(),
        state: state.into(),
        detail: serde_json::to_value(&proof)
            .unwrap_or_else(|_| serde_json::json!({ "reason": "preuve non sérialisable" })),
        observed_at: proof.lue_le.to_rfc3339(),
        complete: proof.complete && (200..300).contains(&proof.statut_http.unwrap_or(0)),
        evidence_sha256: proof.sha256,
    };
    (observation, fichier)
}

/// L'observation `llms.txt` et le fichier lu pour `rgaa-seo` (même collecte).
async fn llms_txt_collecte(origin: &str) -> (DomainObservation, Option<rgaa_seo::Fichier>) {
    let fallback_url = url::Url::parse(origin)
        .ok()
        .and_then(|base| base.join("/llms.txt").ok())
        .map(|url| url.to_string())
        .unwrap_or_else(|| origin.to_owned());
    match rgaa_collecteur_domaine::collecter_llms_txt(origin).await {
        Ok(collection) => llms_txt_depuis_collecte(collection),
        Err(error) => (
            DomainObservation {
                domain: AuditDomain::Seo,
                subject_url: fallback_url,
                source: "llms.txt".into(),
                state: "unknown".into(),
                detail: serde_json::json!({ "reason": error.to_string() }),
                observed_at: chrono::Utc::now().to_rfc3339(),
                complete: false,
                evidence_sha256: None,
            },
            None,
        ),
    }
}

fn failed_page_result(url: &str, error: &str, audit_type: AuditType) -> PageResult {
    let criteria = RgaaCriteria::all()
        .iter()
        .filter(|criterion| audit_type.contains(criterion.id))
        .map(|criterion| CriterionResult {
            criterion_id: criterion.id.to_string(),
            title: criterion.title.to_string(),
            classification: criterion.classification,
            status: CriterionStatus::NotTested,
            violations: vec![],
            confidence: None,
            raw_confidence: None,
            justification: Some(format!("Page audit failed: {error}")),
            source: "audit-error".to_string(),
            citations: vec![],
            considered_sources: vec![],
            tests: vec![],
            automated_verdict: None,
            verdict_basis: Vec::new(),
            evidence: Vec::new(),
            confidence_calibration_version: None,
            review_required: false,
            review_reason: None,
            verified_status: None,
            review_events: Vec::new(),
        })
        .collect();
    PageResult {
        url: url.to_string(),
        title: None,
        criteria,
        compliance_rate: 0.0,
        crawl_depth: 0,
    }
}

/// Paths probed for the RGAA mandatory pages besides the home page, one entry
/// per kind (contact, legal notice, accessibility, help, site map, sign-in):
/// the first path that answers wins.
const PAGES_OBLIGATOIRES: [&[&str]; 6] = [
    &["/contact", "/contactez-nous", "/nous-contacter"],
    &["/mentions-legales"],
    &["/accessibilite", "/declaration-accessibilite"],
    &["/aide", "/help", "/faq"],
    &["/plan-du-site", "/sitemap", "/plan-site"],
    &[
        "/connexion",
        "/login",
        "/authentification",
        "/identification",
    ],
];

/// URLs of `urls` that are RGAA mandatory pages of `base_url`: the home page
/// or one of [`PAGES_OBLIGATOIRES`].
fn pages_obligatoires(base_url: &str, urls: &[String]) -> Vec<String> {
    let base = base_url.trim_end_matches('/');
    urls.iter()
        .filter(|url| {
            url.strip_prefix(base).is_some_and(|chemin| {
                let chemin = chemin.trim_end_matches('/');
                chemin.is_empty()
                    || PAGES_OBLIGATOIRES
                        .iter()
                        .flat_map(|p| p.iter())
                        .any(|p| *p == chemin)
            })
        })
        .cloned()
        .collect()
}

/// Page a guessed mandatory address resolves to, if it adds one: the address
/// itself when it answers, or where it redirects. `None` when it does not
/// answer, or leads to a page already in `seen` (a `/contact` that redirects to
/// the home page must not count the home page twice, #244 B4). The sample keeps
/// the guessed address, which `pages_obligatoires` recognises.
fn sample_page_for(
    test_url: &str,
    status: reqwest::StatusCode,
    location: Option<&str>,
    seen: &[String],
) -> Option<String> {
    let page = if status.is_success() {
        test_url.to_string()
    } else if status.is_redirection() {
        let guess = url::Url::parse(test_url).ok()?;
        let mut target = guess.join(location?).ok()?;
        // A redirect off the audited site (SSO, another host) is not a page of it.
        if target.origin() != guess.origin() {
            return None;
        }
        target.set_fragment(None);
        target.to_string()
    } else {
        return None;
    };
    // Only the path's trailing slash is insignificant: a query value keeps its own.
    let key = |raw: &str| match url::Url::parse(raw) {
        Ok(url) => format!(
            "{}{}?{}",
            url.origin().ascii_serialization(),
            url.path().trim_end_matches('/'),
            url.query().unwrap_or_default()
        ),
        Err(_) => raw.to_owned(),
    };
    (!seen.iter().any(|known| key(known) == key(&page))).then_some(page)
}

/// Discover RGAA mandatory 7 sample pages.
/// Returns URLs for: Accueil, Contact, Mentions légales, Accessibilité, Aide, Plan du site, Authentification (if exists),
/// plus the pages the fallback crawl fetched (with their HTML, for the template sample).
async fn discover_rgaa_sample_pages(
    base_url: &str,
    config: &CrawlConfig,
) -> Result<(Vec<String>, Vec<rgaa_spider::PageSummary>), String> {
    // Preserve configured proxies; direct and NO_PROXY connections use the
    // public-address resolver, while proxy destinations are checked preflight.
    let client = sitemap_links::audit_link_client_with_timeout(Duration::from_secs(5))
        .map_err(|e| e.to_string())?;

    let base = base_url.trim_end_matches('/');
    let mut pages = vec![base.to_string()]; // 1. Accueil
    let mut seen = pages.clone(); // where each sampled address leads
    let mut explorees = Vec::new();

    for paths in PAGES_OBLIGATOIRES {
        for path in paths {
            let test_url = format!("{}{}", base, path);
            if client.validate_audit_probe_url(&test_url).await.is_ok() {
                if let Ok(resp) = client.head(&test_url).send().await {
                    let location = resp
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|value| value.to_str().ok());
                    if let Some(resolved) =
                        sample_page_for(&test_url, resp.status(), location, &seen)
                    {
                        seen.push(resolved);
                        pages.push(test_url);
                        break;
                    }
                }
            }
        }
    }

    // Fallback: if < 7 pages, shallow spider crawl
    if pages.len() < 7 {
        let spider_args = CrawlSiteArgs {
            url: base.to_string(),
            max_pages: Some(20),
            max_depth: Some(1),
            respect_robots_txt: Some(config.respect_robots),
            concurrency_limit: None,
            request_delay_ms: None,
            request_timeout_ms: None,
            crawl_timeout_ms: None,
            retry_budget: None,
            url_blacklist: None,
        };
        if let Ok(output) = SpiderTool::new()
            .call(&mut rig_core::tool::ToolContext::new(), spider_args)
            .await
        {
            for page in &output.pages {
                if pages.len() >= config.max_pages.min(7) {
                    break;
                }
                if !pages.contains(&page.url) {
                    pages.push(page.url.clone());
                }
            }
            explorees = output.pages;
        }
    }

    pages.truncate(config.max_pages.min(7));
    Ok((pages, explorees))
}

/// One criterion row supports a legal conformance state only when a human
/// decided it, or when non-model evidence covers every catalog test. An
/// `agent-estimate` is a prediction and never counts as that proof.
fn criterion_has_decision(criterion: &CriterionResult) -> bool {
    use rgaa_report::verified_status_for;

    let decided = |status: &CriterionStatus| {
        matches!(
            status,
            CriterionStatus::Pass | CriterionStatus::Fail | CriterionStatus::NotApplicable
        )
    };
    if EnginePlan::primary(&criterion.criterion_id) == Some(PlanEngine::Human) {
        return match verified_status_for(criterion) {
            Some(CriterionStatus::Pass | CriterionStatus::NotApplicable) => {
                criterion.review_events.last().is_some()
            }
            Some(CriterionStatus::Fail) => true,
            _ => false,
        };
    }
    if criterion.classification == Classification::Manuel || criterion.review_required {
        return verified_status_for(criterion).as_ref().is_some_and(decided);
    }
    if criterion.review_events.last().is_some() {
        return verified_status_for(criterion).as_ref().is_some_and(decided);
    }
    match verified_status_for(criterion).unwrap_or(CriterionStatus::NeedsReview) {
        // A failure is an outcome: it cannot establish conformity, but it
        // settles the criterion as non-conforming rather than leaving it open.
        CriterionStatus::Fail => true,
        CriterionStatus::Pass | CriterionStatus::NotApplicable => {
            let Some(test_map) = RgaaCatalog::tests(&criterion.criterion_id) else {
                return is_deterministic_source(&criterion.source);
            };
            test_map.keys().all(|test_key| {
                criterion.tests.iter().any(|outcome| {
                    outcome.test_key == *test_key
                        && matches!(
                            outcome.status,
                            CriterionStatus::Pass | CriterionStatus::NotApplicable
                        )
                        && is_deterministic_source(&outcome.source)
                        && outcome
                            .evidence
                            .as_deref()
                            .is_some_and(|evidence| !evidence.trim().is_empty())
                })
            })
        }
        CriterionStatus::NeedsReview | CriterionStatus::NotTested | CriterionStatus::Error => false,
    }
}

/// Aggregate site-wide compliance per RGAA official rule:
/// A criterion is NonConforme for the entire site if it fails on ANY page of the sample.
/// Returns (taux_global, coverage_percent, etat_conformite).
///
/// `etat_conformite` is `incomplet` whenever any applicable criterion still
/// lacks a decision backed by proof or human review — even when every decided
/// criterion passes. The rate remains a measurement, never a conformance claim.
pub fn aggregate_site_compliance(page_results: &[PageResult]) -> (f64, f64, String) {
    use rgaa_report::verified_status_for;
    use std::collections::{HashMap, HashSet};

    // Group criterion results by criterion_id across all pages
    let mut criterion_statuses: HashMap<String, Vec<CriterionStatus>> = HashMap::new();
    let mut criterion_raw_statuses: HashMap<String, Vec<CriterionStatus>> = HashMap::new();
    let mut unresolved: HashSet<String> = HashSet::new();
    let mut raw_criteria = Vec::new();
    let mut validated_total = 0;
    let mut validated_executed = 0;

    for page in page_results {
        for criterion in &page.criteria {
            if criterion.source == rgaa_core::TRANSVERSE_REFERENCE_SOURCE {
                continue;
            }
            raw_criteria.push(criterion.clone());
            if !criterion_has_decision(criterion) {
                unresolved.insert(criterion.criterion_id.clone());
            }
            criterion_statuses
                .entry(criterion.criterion_id.clone())
                .or_default()
                .push(verified_status_for(criterion).unwrap_or(CriterionStatus::NeedsReview));
            criterion_raw_statuses
                .entry(criterion.criterion_id.clone())
                .or_default()
                .push(criterion.status.clone());
        }
    }

    // Apply RGAA rule: NC if ANY page has Fail/Error
    let mut conforme = 0;
    let mut non_conforme = 0;

    for (criterion_id, statuses) in criterion_statuses {
        // Count for coverage
        if let Some((_theme, cat)) = RgaaCatalog::by_id(&criterion_id) {
            if matches!(
                cat.automatable,
                Automatable::FullyAutomatable | Automatable::PartiallyAutomatable
            ) {
                validated_total += 1;
                if criterion_raw_statuses
                    .get(&criterion_id)
                    .is_some_and(|raw| rgaa_report::is_validated(raw))
                {
                    validated_executed += 1;
                }
            }
        }

        let has_fail_or_error = statuses
            .iter()
            .any(|s| matches!(s, CriterionStatus::Fail | CriterionStatus::Error));
        // Ara's rule (DOCUMENTATION.md), now also applied to the transverses
        // page: NC if NC anywhere, C if C or NA everywhere with at least one C.
        // A mixed Pass/NA set is therefore C, not an unresolved criterion.
        let all_pass_or_na = statuses
            .iter()
            .all(|s| matches!(s, CriterionStatus::Pass | CriterionStatus::NotApplicable));
        let at_least_one_pass = statuses.contains(&CriterionStatus::Pass);

        if has_fail_or_error {
            non_conforme += 1;
        } else if all_pass_or_na && at_least_one_pass {
            conforme += 1;
        } else {
            // All NA (excluded from denominator) or mixed with NeedsReview /
            // NotTested → NonTeste, also excluded from taux.
            continue;
        }
    }

    let taux_global = if conforme + non_conforme > 0 {
        (conforme as f64 / (conforme + non_conforme) as f64) * 100.0
    } else {
        0.0
    };

    let coverage_percent = if validated_total > 0 {
        (validated_executed as f64 / validated_total as f64) * 100.0
    } else {
        0.0
    };

    let report_state =
        rgaa_report::compute_metrics(&raw_criteria, &rgaa_report::RGAA_41).etat_conformite;
    let etat_conformite = if rgaa_report::RGAA_41.retrograde_si_non_teste
        && raw_criteria
            .iter()
            .any(|criterion| criterion.status == CriterionStatus::NotTested)
    {
        "non conforme".to_string()
    } else if !unresolved.is_empty() {
        "incomplet".to_string()
    } else {
        report_state
    };

    (taux_global, coverage_percent, etat_conformite)
}

/// Run the full per-URL audit pipeline against a browser bridge.
///
/// This is the single source of truth for the audit logic; both [`Orchestrator::run`]
/// and [`Orchestrator::run_batch`] route through it so a single URL produces
/// identical results regardless of entry point.
///
/// Takes owned values (not references) so the returned future is `Send` for
/// all lifetimes — required by `tokio::spawn` and `buffer_unordered`.
fn est_audit_domaines_uniquement(domains: &[AuditDomain]) -> bool {
    !domains.is_empty() && !domains.contains(&AuditDomain::A11y)
}

fn attacher_run_audit(
    audit: &mut AuditResult,
    organization_id: String,
    account_id: String,
    include_rgaa_run: bool,
    campaign_id: Option<&str>,
) -> bool {
    let had_run = audit.audit_run.is_some();
    let mut run = audit.audit_run.take().unwrap_or_else(|| {
        if include_rgaa_run {
            rgaa_core::AuditRun::from_rgaa_result(audit, organization_id, account_id)
        } else {
            rgaa_core::AuditRun::from_domain_only_result(audit, organization_id, account_id)
        }
    });
    let attached_count = |run: &rgaa_core::AuditRun| {
        run.observations
            .iter()
            .filter(|observation| observation.domain != "rgaa")
            .count()
    };
    let before = attached_count(&run);
    run.attach_domain_observations(audit);
    // A run built here is not in storage yet, whatever it holds.
    let mut changed = !had_run || attached_count(&run) > before;
    if let Some(id) = campaign_id {
        changed |= run.provenance.iter().any(|provenance| {
            provenance.domain != "rgaa" && provenance.campaign_id.as_deref() != Some(id)
        });
    }
    audit.audit_run = Some(match campaign_id {
        Some(id) => run.with_campaign(id),
        None => run,
    });
    changed
}

// First six indices follow AuditPhase::index.
const SEO_PHASE: usize = 6;
const SETUP_PHASE: usize = 7;
const PHASE_NAMES: [&str; 8] = [
    "axe",
    "gap_fix",
    "page_context",
    "agent_ia_assiste",
    "agent_partial",
    "merging",
    "seo",
    "setup",
];
static PHASE_NS: [std::sync::atomic::AtomicU64; PHASE_NAMES.len()] =
    [const { std::sync::atomic::AtomicU64::new(0) }; PHASE_NAMES.len()];

/// Process-wide elapsed times, with fixed labels independent of the URL or tenant.
pub fn phase_durations() -> impl Iterator<Item = (&'static str, std::time::Duration)> {
    PHASE_NAMES.into_iter().zip(&PHASE_NS).map(|(name, ns)| {
        (
            name,
            std::time::Duration::from_nanos(ns.load(std::sync::atomic::Ordering::Relaxed)),
        )
    })
}

struct PhaseTimer {
    index: usize,
    start: std::time::Instant,
}

impl PhaseTimer {
    fn start(index: usize) -> Self {
        Self {
            index,
            start: std::time::Instant::now(),
        }
    }
}

impl Drop for PhaseTimer {
    fn drop(&mut self) {
        PHASE_NS[self.index].fetch_add(
            self.start.elapsed().as_nanos() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

async fn measured_session(
    work: impl std::future::Future<Output = Result<AuditResult, String>>,
) -> Result<AuditResult, String> {
    // shortcut: session includes AI waits, instrument CDP for active browser time.
    let start = std::time::Instant::now();
    let (result, model_calls) = rgaa_agent::http::count_model_calls(work).await;
    let mut audit = result?;
    audit.cost = Some(rgaa_core::types::UrlCost {
        session_ms: start.elapsed().as_millis() as u64,
        model_calls,
    });
    Ok(audit)
}

/// Ceiling on one batch audit's wall-clock time (#42, user story 12).
///
/// Without it an audit stuck on an unresponsive page or LLM call holds one of
/// the [`MAX_CONCURRENT_AUDITS`] permits forever, and the batch never settles.
/// The value is provisional: the timeout contract is still open in #38.
/// `RGAA_AUDIT_TIMEOUT_SECS` overrides it; `0` disables the ceiling.
const DEFAULT_AUDIT_TIMEOUT: Duration = Duration::from_secs(30 * 60);

fn audit_timeout() -> Option<Duration> {
    let secs = std::env::var("RGAA_AUDIT_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok());
    match secs {
        Some(0) => None,
        Some(secs) => Some(Duration::from_secs(secs)),
        None => Some(DEFAULT_AUDIT_TIMEOUT),
    }
}

/// Fails `work` with a marked error once `limit` elapses, dropping it so the
/// audit's concurrency permit is released and the URL settles as failed.
async fn with_audit_deadline<T>(
    url: &str,
    limit: Option<Duration>,
    work: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let Some(limit) = limit else {
        return work.await;
    };
    tokio::time::timeout(limit, work).await.unwrap_or_else(|_| {
        tracing::error!(
            url,
            timeout_secs = limit.as_secs(),
            "audit exceeded its deadline"
        );
        Err(format!(
            "audit timeout: {url} exceeded {}s and was abandoned",
            limit.as_secs()
        ))
    })
}

/// Axe phase of one page: the `config.pre_scan_actions` (filling a field, say)
/// run first, so axe judges the page as the user leaves it. Returns axe's raw
/// violations JSON. Needs no agent, so it is testable without an API key.
async fn run_axe_phase(
    bridge: Arc<ObscuraBridge>,
    url: &str,
    exclusions: &HashMap<String, Vec<String>>,
    config: &CrawlConfig,
) -> Result<String, String> {
    let mut axe_by_url = bridge
        .run_axe_batch_with_pre_scan(
            vec![url.to_owned()],
            1,
            exclusions,
            &config.pre_scan_actions,
        )
        .await?;
    axe_by_url
        .remove(url)
        .ok_or_else(|| format!("axe-core produced no result for {url}"))
}

// Keep per-page audit identifiers explicit so concurrent pages stay isolated.
#[allow(clippy::too_many_arguments)]
async fn audit_one(
    agent: Arc<RgaaAgent>,
    tool_ctx: ToolContext,
    url: String,
    config: CrawlConfig,
    on_phase: Arc<dyn Fn(AuditPhase) + Send + Sync>,
    collect_full_seo: bool,
    // `kind:hash` signatures of the transverse blocks another page already
    // evaluates (#429): axe, the page context and the element-local gap-fix
    // rules leave them out.
    transverse_exclusions: Vec<String>,
    audit_id: Option<String>,
    audit_budget: AuditEstimateBudget,
) -> Result<AuditResult, String> {
    let seo_only = est_audit_domaines_uniquement(&config.domains);
    let mut timer = PhaseTimer::start(if seo_only { SEO_PHASE } else { SETUP_PHASE });
    let mut on_phase = |phase: AuditPhase| {
        timer = PhaseTimer::start(phase.index());
        on_phase(phase);
    };
    let audit_type = config.audit_type;
    if seo_only {
        let urls = [url.clone()];
        let veut_html = veut_html(&config.domains);
        let mut seo_html = None;
        let mut observations = if config.domains.contains(&AuditDomain::Seo) {
            let contexts = capture_seo_contexts(&urls, veut_html).await;
            let context = contexts.get(url.as_str());
            seo_html = context
                .and_then(|context| context.get("html"))
                .and_then(|html| html.as_str())
                .map(str::to_owned);
            let rendered = context.and_then(|context| context.get("seo_content"));
            let mut observations = seo_robots_observations(&urls).await;
            observations.push(seo_content_observation(&url, rendered));
            observations.push(llms_txt_observation(&url).await);
            observations
        } else {
            Vec::new()
        };
        let bridge = tool_ctx.session().lock().bridge();
        let page = capturer_page(
            &*bridge,
            &url,
            false,
            config.domains.iter().any(|domain| {
                matches!(
                    domain,
                    AuditDomain::Traceurs | AuditDomain::Performance | AuditDomain::Rgesn
                )
            }),
            veut_html && seo_html.is_none(),
            config.domains.contains(&AuditDomain::Rgesn),
            None,
        )
        .await;
        observations.extend(observations_traceurs_assistants(
            &url,
            &config.domains,
            page.reseau.as_ref(),
            seo_html.as_deref().or(page.html.as_deref()),
            page.page_evidence.as_ref(),
        ));
        if config.domains.contains(&AuditDomain::Contenu) {
            observations.extend(observations_contenu(
                vec![(
                    url.clone(),
                    seo_html
                        .as_deref()
                        .or(page.html.as_deref())
                        .map(crate::seo_content::texte_visible),
                )],
                chrono::Datelike::year(&chrono::Utc::now()),
            ));
        }
        return Ok(seo_only_audit(&url, observations, audit_type));
    }
    let audit_id = audit_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let page_id = uuid::Uuid::new_v4().to_string();
    let start = std::time::Instant::now();
    info!(url, audit_type = audit_type.as_str(), "Starting audit");

    // Extract the bridge Arc and release the parking_lot lock before any .await.
    // parking_lot::MutexGuard is not Send, so holding it across .await would
    // prevent buffer_unordered from spawning the future concurrently.
    let bridge = {
        let session_arc = tool_ctx.session().clone();
        let guard = session_arc.lock();
        let b = guard.bridge();
        drop(guard);
        b
    };

    // Single-element slice so every browser call below routes through the same
    // batch entry point multi-URL callers use — one live path, no per-page/
    // snippet one-off browser process spawns on the audit path.
    let urls = vec![url.clone()];

    // 1. Run axe-core
    on_phase(AuditPhase::Axe);
    info!("Running axe-core");
    let exclusions = if transverse_exclusions.is_empty() {
        HashMap::new()
    } else {
        HashMap::from([(url.clone(), transverse_exclusions.clone())])
    };
    let axe_violations = run_axe_phase(bridge.clone(), &url, &exclusions, &config).await?;
    let axe_results = AxeMapper::map(&axe_violations).map_err(|e| e.to_string())?;
    let mut axe_results: HashMap<_, _> = admit_routed_results(axe_results, "axe")
        .into_iter()
        .filter(|(id, _)| audit_type.contains(id))
        .collect();
    attach_complete_mechanism_passes(axe_results.values_mut());

    // 2. Run gap-fix rules for 10 false negatives
    on_phase(AuditPhase::GapFix);
    info!("Running gap-fix rules");
    // Only inject snippets for criteria in scope: an out-of-scope snippet is a
    // plugin call for a criterion this audit is not allowed to evaluate.
    let gap_snippets: HashMap<_, _> = routed_gap_fix_snippets()
        .into_iter()
        .filter(|(id, _)| audit_type.contains(id))
        .collect();
    // clippy's `--all-targets` (dev-profile) check reports the `&` here as a
    // needless borrow, but the actual `[profile.test]` build (cargo test /
    // nextest, and thus CI) requires it — `gap_snippets` alone fails to
    // type-check there with "expected `&HashMap<_, &_>`, found `HashMap<_,
    // &_>`". Keeping the borrow so the real test build stays green.
    #[allow(clippy::needless_borrow)]
    let mut gap_by_url = ObscuraBridge::run_gap_fix_batch_excluding(
        bridge.binary_path().to_string(),
        urls.clone(),
        gap_snippets
            .iter()
            .map(|(k, v)| (k.clone(), v.to_string()))
            .collect(),
        1,
        &transverse_exclusions,
    )
    .await?;
    let gap_js_results = gap_by_url.remove(url.as_str()).unwrap_or_default();
    let mut gap_results: HashMap<_, _> = GapFixRules::parse_results(&gap_js_results)
        .into_iter()
        .filter(|(id, _)| gap_fix_is_routed(id) && audit_type.contains(id))
        .collect();
    attach_complete_mechanism_passes(gap_results.values_mut());

    // Obscura keyboard actions are limited to Tab key-down/up events. The
    // observation is shared by criteria 12.8 and 12.9; no activation key or
    // pointer click is sent.
    let keyboard_is_routed = [
        ("12.8", "probe-12-8-tab-order"),
        ("12.9", "probe-12-9-keyboard-trap"),
    ]
    .iter()
    .any(|(criterion_id, mechanism)| {
        mechanism_is_routed_for_audit(audit_type, criterion_id, mechanism)
    });
    let keyboard_results = if keyboard_is_routed {
        match bridge.observe_keyboard(&url).await {
            Ok(observation) => {
                if observation.keyboard.status == "not_executable" {
                    GapFixRules::parse_keyboard_observation("not_executable", &[], 0)
                } else {
                    let issue_rules: Vec<String> = observation
                        .keyboard
                        .issues
                        .iter()
                        .map(|issue| issue.rule.clone())
                        .collect();
                    GapFixRules::parse_keyboard_observation(
                        &observation.keyboard.status,
                        &issue_rules,
                        observation.keyboard.igt_elements.len(),
                    )
                }
            }
            Err(error) => {
                tracing::warn!(url, error = %error, "Obscura keyboard probe failed; retain static review results");
                HashMap::new()
            }
        }
    } else {
        HashMap::new()
    };
    let keyboard_results: HashMap<_, _> = keyboard_results
        .into_iter()
        .filter(|(id, _)| audit_type.contains(id))
        .collect();

    // 13.1 redirects by script (#265): a hook installed before the page's scripts, then ~6 s
    // of observation without interaction. Only runs when the plan routes it.
    let redirect_is_routed =
        mechanism_is_routed_for_audit(audit_type, "13.1", "probe-13-1-script-redirect");
    let script_hook_results = if redirect_is_routed {
        match bridge
            .observe_with_hook(
                &url,
                rgaa_rules::script_hooks::REDIRECT_HOOK,
                rgaa_rules::script_hooks::REDIRECT_READ,
                std::time::Duration::from_millis(rgaa_rules::script_hooks::REDIRECT_OBSERVATION_MS),
            )
            .await
        {
            Ok(observation) => rgaa_rules::script_hooks::redirect_results(
                rgaa_rules::script_hooks::parse_redirect_observation(&observation).as_ref(),
            ),
            Err(error) => {
                tracing::warn!(url, error = %error, "Obscura redirect probe failed; 13.1 keeps its fallback");
                HashMap::new()
            }
        }
    } else {
        HashMap::new()
    };

    // 12.9 asynchronous refocus traps (#802): a sweep run in the page after load, which
    // the synchronous keydown sweep cannot do. Only a trap is reported.
    let refocus_is_routed =
        mechanism_is_routed_for_audit(audit_type, "12.9", "probe-12-9-refocus-trap");
    let refocus_results = if refocus_is_routed {
        match bridge
            .observe_with_hook(
                &url,
                rgaa_rules::script_hooks::REFOCUS_HOOK,
                rgaa_rules::script_hooks::REFOCUS_READ,
                std::time::Duration::from_millis(rgaa_rules::script_hooks::REFOCUS_OBSERVATION_MS),
            )
            .await
        {
            Ok(observation) => rgaa_rules::script_hooks::refocus_results(
                rgaa_rules::script_hooks::parse_refocus_observation(&observation).as_ref(),
            ),
            Err(error) => {
                tracing::warn!(url, error = %error, "Obscura refocus probe failed; 12.9 keeps its other mechanisms");
                HashMap::new()
            }
        }
    } else {
        HashMap::new()
    };

    // 13.2 popups without user action (#266), same hook infrastructure as 13.1.
    let popup_is_routed =
        mechanism_is_routed_for_audit(audit_type, "13.2", "probe-13-2-popup-hook");
    let popup_results = if popup_is_routed {
        match bridge
            .observe_with_hook(
                &url,
                rgaa_rules::script_hooks::POPUP_HOOK,
                rgaa_rules::script_hooks::REDIRECT_READ,
                std::time::Duration::from_millis(rgaa_rules::script_hooks::REDIRECT_OBSERVATION_MS),
            )
            .await
        {
            Ok(observation) => rgaa_rules::script_hooks::popup_results(
                rgaa_rules::script_hooks::parse_popup_observation(&observation).as_ref(),
            ),
            Err(error) => {
                tracing::warn!(url, error = %error, "Obscura popup probe failed; 13.2 keeps its fallback");
                HashMap::new()
            }
        }
    } else {
        HashMap::new()
    };

    // Listener inventory (#272): one hooked load covers 12.10, 13.10, 13.11 and 13.12.
    let listeners_are_routed = ["12.10", "13.10", "13.11", "13.12"]
        .iter()
        .any(|criterion_id| {
            mechanism_is_routed_for_audit(
                audit_type,
                criterion_id,
                &format!(
                    "probe-{}-listener-inventory",
                    criterion_id.replace('.', "-")
                ),
            )
        });
    let listener_results = if listeners_are_routed {
        match bridge
            .observe_with_hook(
                &url,
                rgaa_rules::script_hooks::LISTENER_HOOK,
                rgaa_rules::script_hooks::LISTENER_READ,
                std::time::Duration::from_millis(rgaa_rules::script_hooks::LISTENER_OBSERVATION_MS),
            )
            .await
        {
            Ok(observation) => rgaa_rules::script_hooks::listener_results(&observation),
            Err(error) => {
                tracing::warn!(url, error = %error, "Obscura listener inventory failed; criteria keep their fallback");
                HashMap::new()
            }
        }
    } else {
        HashMap::new()
    };

    // 13.9 portrait/landscape (#268): render at two viewports and compare the visible content.
    let orientation_is_routed =
        mechanism_is_routed_for_audit(audit_type, "13.9", "probe-13-9-orientation-render");
    let orientation_results = if orientation_is_routed {
        match bridge
            .observe_viewports(
                &url,
                rgaa_rules::script_hooks::ORIENTATION_HOOK,
                rgaa_rules::script_hooks::ORIENTATION_READ,
                &rgaa_rules::script_hooks::ORIENTATION_VIEWPORTS,
            )
            .await
        {
            Ok(snapshots) => rgaa_rules::script_hooks::orientation_results(
                rgaa_rules::script_hooks::parse_orientation_observation(&snapshots).as_ref(),
            ),
            Err(error) => {
                tracing::warn!(url, error = %error, "Obscura orientation probe failed; 13.9 keeps its fallback");
                HashMap::new()
            }
        }
    } else {
        HashMap::new()
    };

    // 10.11 reflow (#802): re-render at 320x256 and measure horizontal overflow there.
    let reflow_is_routed =
        mechanism_is_routed_for_audit(audit_type, "10.11", "probe-10-11-reflow-render");
    let reflow_results = if reflow_is_routed {
        match bridge
            .observe_viewports(
                &url,
                "",
                rgaa_rules::script_hooks::REFLOW_READ,
                &rgaa_rules::script_hooks::REFLOW_VIEWPORTS,
            )
            .await
        {
            Ok(snapshots) => rgaa_rules::script_hooks::reflow_results(
                rgaa_rules::script_hooks::parse_reflow_observation(&snapshots).as_ref(),
            ),
            Err(error) => {
                tracing::warn!(url, error = %error, "Obscura reflow probe failed; 10.11 keeps its fallback");
                HashMap::new()
            }
        }
    } else {
        HashMap::new()
    };

    // 13.8 automatic movement by script (#267): DOM mutations without interaction. CSS
    // animations are not detectable on Obscura 0.2.4 and are left to the existing mechanisms.
    let motion_is_routed =
        mechanism_is_routed_for_audit(audit_type, "13.8", "probe-13-8-script-motion");
    let motion_results = if motion_is_routed {
        match bridge
            .observe_with_hook_snapshot_limit(
                &url,
                rgaa_rules::script_hooks::MOTION_HOOK,
                rgaa_rules::script_hooks::MOTION_READ,
                std::time::Duration::from_millis(rgaa_rules::script_hooks::MOTION_OBSERVATION_MS),
                Some(rgaa_rules::script_hooks::MAX_MOTION_SNAPSHOT_BYTES),
            )
            .await
        {
            Ok(observation) => rgaa_rules::script_hooks::motion_results(
                rgaa_rules::script_hooks::parse_motion_observation(&observation).as_ref(),
            ),
            Err(error) => {
                tracing::warn!(url, error = %error, "Obscura motion probe failed; 13.8 keeps its fallback");
                HashMap::new()
            }
        }
    } else {
        HashMap::new()
    };

    // 13.7 flashes in media (#273): GIF/APNG fetched inside Obscura (its SSRF guard applies),
    // decoded here; CSS/script animation is only detected (review), never measured.
    let flash_is_routed = mechanism_is_routed_for_audit(audit_type, "13.7", "media-13-7-flash");
    let flash_results = if flash_is_routed {
        match bridge
            .observe_with_hook_snapshot_limit(
                &url,
                rgaa_obscura::flash_probe::FLASH_HOOK,
                rgaa_obscura::flash_probe::FLASH_READ,
                std::time::Duration::from_millis(rgaa_obscura::flash_probe::FLASH_OBSERVATION_MS),
                Some(rgaa_obscura::flash_probe::MAX_FLASH_SNAPSHOT_BYTES),
            )
            .await
        {
            Ok(observation) => rgaa_rules::script_hooks::flash_results(
                rgaa_obscura::flash_probe::flash_finding(&observation).as_ref(),
            ),
            Err(error) => {
                tracing::warn!(url, error = %error, "Obscura flash probe failed; 13.7 keeps its fallback");
                HashMap::new()
            }
        }
    } else {
        HashMap::new()
    };

    // 3. Extract page context for LLM evaluation prompts
    on_phase(AuditPhase::PageContext);
    info!("Extracting page context");
    let mut context_by_url = ObscuraBridge::extract_page_context_batch_scoped(
        bridge.binary_path().to_string(),
        urls.clone(),
        1,
        exclusions,
        config.domains.contains(&AuditDomain::Seo),
        veut_html(&config.domains),
    )
    .await?;
    crate::egress::retain_public_captures(&mut context_by_url).await;
    let raw_context = context_by_url
        .remove(url.as_str())
        .ok_or_else(|| format!("page context extraction produced no result for {url} (it is also missing when the browser ended on a non-public URL)"))?;
    let rendered_seo = raw_context.get("seo_content").cloned();
    let rendered_html = raw_context
        .get("html")
        .and_then(|html| html.as_str())
        .map(str::to_owned);
    let na_map = na_detection::detect_na(&raw_context);
    // A malformed page context must fail the audit, not silently evaluate as
    // an empty page — an all-empty PageContext would otherwise sail through
    // every criterion and produce green-looking verdicts over no real data.
    let page_context = parse_page_context(&url, raw_context)?;

    // 4. Request estimates only for unresolved criteria owned by Holo. Other
    // engines provide their own evidence; human-owned criteria remain open.
    on_phase(AuditPhase::AgentIaAssiste);
    let prior_results: Vec<CriterionResult> = axe_results
        .values()
        .chain(gap_results.values())
        .chain(keyboard_results.values())
        .chain(script_hook_results.values())
        .chain(popup_results.values())
        .chain(refocus_results.values())
        .chain(listener_results.values())
        .chain(orientation_results.values())
        .chain(reflow_results.values())
        .chain(motion_results.values())
        .chain(flash_results.values())
        .cloned()
        .collect();
    let estimate_results = request_holo_estimates(
        agent.as_ref(),
        &url,
        audit_type,
        &page_context,
        &prior_results,
        &na_map,
        LlmCoverage::from_env(),
        audit_budget.page(),
    )
    .instrument(tracing::info_span!("page_estimates", audit_id, page_id))
    .await;

    // Retain the progress event for consumers expecting six ordered phases;
    // this is bookkeeping only and intentionally issues no second Holo call.
    on_phase(AuditPhase::AgentPartial);

    // P-00 §7: the requested analysis plugins run after axe and the
    // deterministic probes. Their proofs set a status only through
    // `analysis_plugins::appliquer_preuves`.
    let capture_reseau = config.domains.contains(&AuditDomain::Traceurs)
        || config.domains.contains(&AuditDomain::Performance)
        || config.domains.contains(&AuditDomain::Rgesn);
    let observation = rgaa_plugins::default_registry().ok().and_then(|registry| {
        crate::analysis_plugins::duree_observation(&registry, &config.plugins, audit_type)
    });
    let page = capturer_page(
        &*bridge,
        &url,
        !config.plugins.is_empty() || crate::analysis_plugins::plugins_requis_dans(audit_type),
        capture_reseau,
        false,
        config.domains.contains(&AuditDomain::Rgesn),
        observation,
    )
    .await;
    let mut domain_observations = observations_traceurs_assistants(
        &url,
        &config.domains,
        page.reseau.as_ref(),
        rendered_html.as_deref(),
        page.page_evidence.as_ref(),
    );
    if config.domains.contains(&AuditDomain::Contenu) {
        domain_observations.extend(observations_contenu(
            vec![(
                url.clone(),
                rendered_html
                    .as_deref()
                    .map(crate::seo_content::texte_visible),
            )],
            chrono::Datelike::year(&chrono::Utc::now()),
        ));
    }
    let plugins = match &page.analyse {
        Some(capture) => {
            crate::analysis_plugins::lancer_sur_la_page(
                capture.as_ref().map_err(String::as_str),
                &url,
                &config.plugins,
                audit_type,
            )
            .await?
        }
        None => crate::analysis_plugins::ResultatPlugins::default(),
    };

    // 5. Merge results
    //
    // Precedence is decided by `merge::merge_results`, not by the order the
    // sources are listed here: an errored evaluation never overwrites a
    // verdict, and deterministic evidence outranks an LLM verdict. The order
    // below only fixes the order of `considered_sources` on each winner.
    on_phase(AuditPhase::Merging);
    let candidates = axe_results
        .into_iter()
        .chain(gap_results)
        .chain(keyboard_results)
        .chain(script_hook_results)
        .chain(popup_results)
        .chain(refocus_results)
        .chain(listener_results)
        .chain(orientation_results)
        .chain(reflow_results)
        .chain(motion_results)
        .chain(flash_results)
        .chain(estimate_results);
    let mut result = assemble_page_audit_with_missing_proofs(
        url,
        page_context.title,
        candidates,
        &na_map,
        start.elapsed().as_millis() as u64,
        audit_type,
        &plugins,
    );
    result.audit_id = audit_id;
    result.preuves_plugins = plugins.preuves;
    if config.domains.contains(&AuditDomain::Seo) {
        if collect_full_seo {
            let urls = [result.url.clone()];
            result.domain_observations = seo_robots_observations(&urls).await;
        }
        result
            .domain_observations
            .push(seo_content_observation(&result.url, rendered_seo.as_ref()));
        if collect_full_seo {
            result
                .domain_observations
                .push(llms_txt_observation(&result.url).await);
        }
    }
    result.domain_observations.extend(domain_observations);
    Ok(result)
}

/// Assisted criteria that an axe rule can fail outright (#181): an axe `Fail` on one of
/// them is kept as is and spares the model call for that criterion.
const AXE_DECIDED_AI_CRITERIA: [&str; 4] = ["2.1", "4.7", "8.10", "9.1"];

/// Skip plan for the transverse blocks of a sample: each page maps to the
/// `kind:hash` signatures another page of the sample already evaluates.
async fn transverse_exclusion_plan(urls: &[String]) -> HashMap<String, Vec<String>> {
    let scraped = ObscuraBridge::extract_page_context_batch(
        ObscuraBridge::from_env().binary_path().to_string(),
        urls.to_vec(),
        1,
    )
    .await;
    let mut contexts = match scraped {
        Ok(contexts) => contexts,
        Err(error) => {
            tracing::warn!(error = %error, "transverse pre-scan failed; every page is evaluated in full");
            return HashMap::new();
        }
    };
    crate::egress::retain_public_captures(&mut contexts).await;
    if !transverse_contexts_complete(urls, &contexts) {
        tracing::warn!("transverse pre-scan returned incomplete page contexts; every page is evaluated in full");
        return HashMap::new();
    }
    let page_landmarks = transverse::page_landmarks_from_contexts(urls, &contexts);
    let signatures = transverse::detect_transverse_landmarks(&page_landmarks);
    transverse::exclusion_plan(&page_landmarks, &signatures)
}

fn transverse_contexts_complete(
    urls: &[String],
    contexts: &HashMap<String, serde_json::Value>,
) -> bool {
    urls.iter().all(|url| {
        contexts.get(url).is_some_and(|context| {
            serde_json::from_value::<transverse::PageTransverseContext>(context.clone()).is_ok()
        })
    })
}

/// The two agent calls the estimate step makes; a seam so a test can count them.
trait EstimateAgent {
    fn allows_model_calls(&self) -> bool;
    async fn run_automatic_estimates(
        &self,
        criteria: &[Criterion],
        page_context: &PageContext,
        prior_results: &[CriterionResult],
        budget: PageEstimateBudget,
    ) -> HashMap<String, CriterionResult>;
}

impl EstimateAgent for RgaaAgent {
    fn allows_model_calls(&self) -> bool {
        RgaaAgent::allows_model_calls(self)
    }
    async fn run_automatic_estimates(
        &self,
        criteria: &[Criterion],
        page_context: &PageContext,
        prior_results: &[CriterionResult],
        budget: PageEstimateBudget,
    ) -> HashMap<String, CriterionResult> {
        RgaaAgent::run_automatic_estimates_with_budget(
            self,
            criteria,
            page_context,
            prior_results,
            budget,
        )
        .await
    }
}

/// Step 4 of a page audit: ask the agent for estimates on Holo's unresolved routes only.
#[allow(clippy::too_many_arguments)]
async fn request_holo_estimates(
    agent: &impl EstimateAgent,
    url: &str,
    audit_type: AuditType,
    page_context: &PageContext,
    prior_results: &[CriterionResult],
    na_map: &HashMap<&'static str, bool>,
    coverage: LlmCoverage,
    budget: PageEstimateBudget,
) -> HashMap<String, CriterionResult> {
    if !agent.allows_model_calls() {
        info!(url, "LLM mode is off: skip model estimates");
        return HashMap::new();
    }
    let mut holo_criteria = select_holo_candidates(audit_type, prior_results, coverage);
    if coverage == LlmCoverage::Owned {
        // #797: a criterion the page proves inapplicable (no table, form, image…)
        // is marked NotApplicable after the merge anyway; asking the model costs
        // tokens and an invented Fail would survive that marking.
        holo_criteria.retain(|criterion| na_map.get(criterion.id) != Some(&false));
    }
    info!(
        criteria = holo_criteria.len(),
        coverage = coverage.as_str(),
        "Queueing Holo automatic estimates"
    );
    agent
        .run_automatic_estimates(&holo_criteria, page_context, prior_results, budget)
        .await
}

/// Holo may estimate only its own unresolved criterion routes.
fn select_holo_candidates(
    audit_type: AuditType,
    prior_results: &[CriterionResult],
    coverage: LlmCoverage,
) -> Vec<Criterion> {
    if coverage == LlmCoverage::Exhaustive {
        // The second opinion has one exception (#181): on the assisted criteria axe
        // also decides, an axe `Fail` is final and the model only fills the undecided.
        let axe_failed = |id: &str| {
            AXE_DECIDED_AI_CRITERIA.contains(&id)
                && prior_results.iter().any(|result| {
                    result.criterion_id == id
                        && result.status == CriterionStatus::Fail
                        && result.source == "axe-core"
                })
        };
        return RgaaCriteria::all()
            .iter()
            .filter(|criterion| audit_type.contains(criterion.id))
            .filter(|criterion| !axe_failed(criterion.id))
            .cloned()
            .collect();
    }
    let settled: std::collections::HashSet<&str> = prior_results
        .iter()
        .filter(|result| {
            matches!(
                result.status,
                CriterionStatus::Pass | CriterionStatus::Fail | CriterionStatus::NotApplicable
            )
        })
        .map(|result| result.criterion_id.as_str())
        .collect();

    RgaaCriteria::all()
        .iter()
        .filter(|criterion| audit_type.contains(criterion.id))
        .filter(|criterion| EnginePlan::primary(criterion.id) == Some(PlanEngine::Holo))
        .filter(|criterion| !settled.contains(criterion.id))
        .cloned()
        .collect()
}

#[cfg(test)]
mod routing_tests {
    use super::*;

    #[tokio::test]
    async fn a_hung_audit_is_abandoned_with_a_marked_error() {
        let result: Result<(), String> = with_audit_deadline(
            "https://example.test/",
            Some(Duration::from_millis(20)),
            std::future::pending(),
        )
        .await;

        let error = result.expect_err("a hung audit must fail, not hang");
        assert!(error.starts_with("audit timeout: https://example.test/"));
    }

    #[tokio::test]
    async fn an_audit_within_its_deadline_or_without_one_is_untouched() {
        for limit in [Some(Duration::from_secs(5)), None] {
            let result = with_audit_deadline("https://example.test/", limit, async { Ok(7) }).await;
            assert_eq!(result, Ok(7));
        }
    }

    #[test]
    fn malformed_page_context_fails_before_llm_evaluation() {
        let error = parse_page_context(
            "https://example.test/",
            serde_json::json!({"headings": [{"level": "invalid", "text": "Heading"}]}),
        )
        .expect_err("malformed context must fail the page audit");

        assert!(error.contains("malformed page context for https://example.test/"));
    }

    fn collecte_llms(
        etat: rgaa_collecteur_domaine::EtatLlmsTxt,
        statut: Option<u16>,
        corps: &str,
        url_finale: Option<&str>,
    ) -> rgaa_collecteur_domaine::CollecteLlmsTxt {
        use rgaa_collecteur_domaine::{CollecteLlmsTxt, EtatLlmsTxt, PreuveLlmsTxt};
        let complete = etat == EtatLlmsTxt::Lu;
        let lu = !corps.is_empty();
        CollecteLlmsTxt {
            preuve: PreuveLlmsTxt {
                url_demandee: "https://exemple.fr/llms.txt".into(),
                url_finale: url_finale.map(str::to_owned),
                statut_http: statut,
                content_length: None,
                taille_decodee_octets: complete.then_some(corps.len() as u64),
                taille_decodee_minimale_octets: None,
                octets_conserves: corps.len(),
                sha256: lu.then(|| "abc123".to_string()),
                complete,
                etat,
                raison: None,
                lue_le: chrono::Utc::now(),
            },
            contenu: corps.into(),
            type_contenu: Some("text/plain".into()),
        }
    }

    #[test]
    fn llms_txt_expose_statut_url_finale_empreinte_et_ne_conclut_que_si_complet() {
        use rgaa_collecteur_domaine::EtatLlmsTxt::{Echec, Incomplet, Lu};
        let finale = "https://exemple.fr/ia/llms.txt";
        let cas = [
            (Lu, Some(200), "# Site", "observed", true, Some(finale)),
            (Lu, Some(204), "x", "observed", true, Some(finale)),
            (
                Incomplet,
                Some(200),
                "x",
                "needs_review",
                false,
                Some(finale),
            ),
            (
                Incomplet,
                Some(206),
                "x",
                "needs_review",
                false,
                Some(finale),
            ),
            (Echec, Some(404), "", "needs_review", false, Some(finale)),
            (Echec, Some(410), "", "needs_review", false, Some(finale)),
            (Echec, Some(500), "", "unknown", false, Some(finale)),
            (Echec, None, "", "unknown", false, None),
        ];
        for (etat, statut, corps, etat_attendu, complete, url_finale) in cas {
            let (obs, _) =
                llms_txt_depuis_collecte(collecte_llms(etat.clone(), statut, corps, url_finale));
            let nom = format!("{etat:?} {statut:?}");
            assert_eq!(obs.domain, AuditDomain::Seo, "{nom}");
            assert_eq!(obs.source, "llms.txt", "{nom}");
            assert_eq!(obs.state, etat_attendu.into(), "{nom}");
            assert_eq!(obs.complete, complete, "{nom}");
            assert_eq!(
                obs.subject_url,
                url_finale.unwrap_or("https://exemple.fr/llms.txt"),
                "{nom}"
            );
            assert_eq!(
                obs.detail["statut_http"],
                serde_json::json!(statut),
                "{nom}"
            );
            assert_eq!(obs.detail["octets_conserves"], corps.len(), "{nom}");
            assert_eq!(obs.evidence_sha256.is_some(), !corps.is_empty(), "{nom}");
            assert!(!obs.observed_at.is_empty(), "{nom}");
        }
    }

    #[test]
    fn a_guessed_address_redirecting_to_a_known_page_is_not_sampled_twice() {
        use reqwest::StatusCode;
        let pages = vec!["https://e.test".to_string()];
        let moved = StatusCode::MOVED_PERMANENTLY;
        // Redirect to the home page, relative or absolute: already sampled.
        assert_eq!(
            sample_page_for("https://e.test/contact", moved, Some("/"), &pages),
            None
        );
        assert_eq!(
            sample_page_for(
                "https://e.test/contact",
                moved,
                Some("https://e.test/#top"),
                &pages
            ),
            None
        );
        // Redirect to a new page: it resolves there (the guess stays sampled).
        assert_eq!(
            sample_page_for(
                "https://e.test/contact",
                moved,
                Some("/contact-us/"),
                &pages
            ),
            Some("https://e.test/contact-us/".to_string())
        );
        // Redirect off the site, without a usable Location, or a missing page: nothing.
        assert_eq!(
            sample_page_for(
                "https://e.test/contact",
                moved,
                Some("https://sso.test/login"),
                &pages
            ),
            None
        );
        assert_eq!(
            sample_page_for("https://e.test/contact", moved, None, &pages),
            None
        );
        assert_eq!(
            sample_page_for(
                "https://e.test/contact",
                StatusCode::NOT_FOUND,
                None,
                &pages
            ),
            None
        );
        // A trailing slash in a query value is significant: different pages.
        assert_eq!(
            sample_page_for(
                "https://e.test/mentions-legales",
                moved,
                Some("/page?section=legal/"),
                &["https://e.test/page?section=legal".to_string()]
            ),
            Some("https://e.test/page?section=legal/".to_string())
        );
        // A page that answers is sampled once.
        assert_eq!(
            sample_page_for("https://e.test/faq", StatusCode::OK, None, &pages),
            Some("https://e.test/faq".to_string())
        );
        assert_eq!(
            sample_page_for("https://e.test/", StatusCode::OK, None, &pages),
            None
        );
    }

    #[test]
    fn pages_obligatoires_reconnait_accueil_et_chemins_du_referentiel() {
        let urls: Vec<String> = [
            "https://e.test/",
            "https://e.test/contact/",
            "https://e.test/faq",
            "https://e.test/produit/1",
            "https://autre.test/contact",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            pages_obligatoires("https://e.test/", &urls),
            [
                "https://e.test/",
                "https://e.test/contact/",
                "https://e.test/faq"
            ]
        );
    }

    #[test]
    fn echantillon_propose_ne_couvre_que_les_pages_auditees() {
        let page = |url: &str| rgaa_spider::PageSummary {
            url: url.into(),
            html: "<main><h1>x</h1></main>".into(),
            links: Vec::new(),
            status_code: 200,
            truncated: false,
            headers: Default::default(),
            redirected_to: None,
        };
        let explorees = [
            page("https://e.test/"),
            page("https://e.test/a/1"),
            page("https://e.test/hors-plafond"),
        ];
        let urls: Vec<String> = explorees.iter().map(|p| p.url.clone()).collect();
        let e = proposer_echantillon_audite("https://e.test", &urls, &explorees, 2);
        let proposees: Vec<&str> = e.iter().map(|p| p.url.as_str()).collect();
        // Accueil obligatoire, puis le représentant du seul gabarit audité.
        assert_eq!(proposees, ["https://e.test/", "https://e.test/a/1"]);
    }

    #[test]
    fn json_ld_tronque_impose_une_revue_meme_si_le_html_est_identique() {
        let page = rgaa_spider::PageSummary {
            url: "https://example.test/".into(),
            status_code: 200,
            html: "<title>Accueil</title>".into(),
            truncated: false,
            links: Vec::new(),
            headers: Default::default(),
            redirected_to: None,
        };
        for truncated in [false, true] {
            let capture = serde_json::json!({"title":"Accueil", "headings":[],
                "jsonld":[{"text":r#"{"@type":"Organization"}"#, "truncated":truncated}]});
            let mut observation = seo_content_observation(&page.url, Some(&capture));
            compare_raw_and_rendered(&mut observation, Some(&page));
            assert_eq!(observation.complete, !truncated);
            assert_eq!(
                observation.state.as_str(),
                if truncated {
                    "needs_review"
                } else {
                    "observed"
                }
            );
            assert_eq!(
                observation.detail["json_ld"]["valid_blocks"],
                usize::from(!truncated)
            );
        }
    }

    #[test]
    fn domains_without_a11y_use_domain_only_routing() {
        assert!(est_audit_domaines_uniquement(&[AuditDomain::Seo]));
        assert!(est_audit_domaines_uniquement(&[
            AuditDomain::Seo,
            AuditDomain::Seo,
            AuditDomain::Securite,
        ]));
        assert!(est_audit_domaines_uniquement(&[AuditDomain::Securite]));
        assert!(!est_audit_domaines_uniquement(&[]));
        assert!(!est_audit_domaines_uniquement(&[
            AuditDomain::Seo,
            AuditDomain::A11y
        ]));
    }

    #[test]
    fn blocked_ai_robot_is_reviewed_never_an_issue() {
        use rgaa_audit_lisibilite_ia::Acces;
        assert_eq!(etat_acces_robot(Acces::Autorise), "observed");
        assert_eq!(etat_acces_robot(Acces::Bloque), "needs_review");
        assert_eq!(etat_acces_robot(Acces::Inconnu), "unknown");
    }

    #[test]
    fn link_status_maps_to_issue_only_when_explicitly_broken() {
        for (status, page, sitemap) in [
            (200, "observed", "observed"),
            (301, "observed", "needs_review"),
            (308, "observed", "needs_review"),
            (304, "observed", "observed"),
            (404, "issue", "issue"),
            (410, "issue", "issue"),
            (401, "needs_review", "needs_review"),
            (403, "needs_review", "needs_review"),
            (429, "needs_review", "needs_review"),
            (500, "needs_review", "needs_review"),
            (0, "needs_review", "needs_review"),
        ] {
            assert_eq!(etat_observation_lien(status, false), page, "{status}");
            assert_eq!(
                etat_observation_lien(status, true),
                sitemap,
                "{status} listée"
            );
        }
    }

    #[tokio::test]
    async fn measured_url_session_keeps_elapsed_time_without_model_calls() {
        let before = phase_durations().nth(SETUP_PHASE).unwrap().1;
        let audit = measured_session(async {
            let _phase = PhaseTimer::start(SETUP_PHASE);
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            Ok(seo_only_audit(
                "https://a.test",
                vec![],
                AuditType::default(),
            ))
        })
        .await
        .unwrap();
        let cost = audit.cost.unwrap();
        assert_eq!(cost.model_calls, 0);
        assert!(cost.session_ms >= 4);
        assert!(phase_durations().nth(SETUP_PHASE).unwrap().1 > before);
    }

    #[test]
    fn seo_only_audit_keeps_rgaa_counters_untouched() {
        let observation = DomainObservation {
            domain: AuditDomain::Seo,
            subject_url: "https://a.test/gone".into(),
            source: "sitemap link HEAD".into(),
            state: "issue".into(),
            detail: serde_json::json!({ "http_status": 404 }),
            observed_at: "2026-12-23T00:00:00Z".into(),
            complete: true,
            evidence_sha256: Some("x".into()),
        };
        let audit = seo_only_audit("https://a.test/", vec![observation], AuditType::Complet);
        assert_eq!(audit.domain_observations.len(), 1);
        assert!(audit.pages.is_empty() && audit.site_criteria.is_empty());
        assert_eq!(
            (audit.total_criteria, audit.passed, audit.failed, audit.na),
            (0, 0, 0, 0)
        );
        assert_eq!(audit.taux_global, 0.0);
    }

    #[test]
    fn requested_domain_observations_are_separate_and_do_not_change_rgaa_rates() {
        let observation = |domain, source: &str| DomainObservation {
            domain,
            subject_url: "https://a.test/".into(),
            source: source.into(),
            state: "observed".into(),
            detail: serde_json::json!({ "control": "fixture" }),
            observed_at: "2026-12-23T00:00:00Z".into(),
            complete: true,
            evidence_sha256: Some("fixture-sha256".into()),
        };
        let produced = vec![
            observation(AuditDomain::Securite, "rgaa-audit-securite"),
            observation(AuditDomain::Delivrabilite, "rgaa-audit-delivrabilite"),
            observation(AuditDomain::Obsolescence, "rgaa-audit-obsolescence"),
        ];
        let mut audit = seo_only_audit("https://a.test/", Vec::new(), AuditType::Complet);
        audit.total_criteria = 3;
        audit.passed = 2;
        audit.failed = 1;
        audit.overall_compliance = 66.67;
        audit.taux_global = 66.67;
        let taux_avant = (
            audit.total_criteria,
            audit.passed,
            audit.failed,
            audit.taux_global,
        );

        attacher_observations_domaines(
            &mut audit,
            &[AuditDomain::Securite, AuditDomain::Obsolescence],
            produced,
        );

        assert_eq!(
            audit
                .domain_observations
                .iter()
                .map(|observation| observation.domain)
                .collect::<Vec<_>>(),
            [AuditDomain::Securite, AuditDomain::Obsolescence]
        );
        assert_eq!(audit.domain_observations[0].source, "rgaa-audit-securite");
        assert!(audit.domain_observations[0].evidence_sha256.is_some());
        assert_eq!(
            (
                audit.total_criteria,
                audit.passed,
                audit.failed,
                audit.taux_global
            ),
            taux_avant
        );
    }

    #[tokio::test]
    async fn requested_domains_materialize_incomplete_results_without_rgaa_criteria() {
        let observations = collecter_observations_domaines(
            "file:///not-a-public-http-url",
            &[
                AuditDomain::Securite,
                AuditDomain::Delivrabilite,
                AuditDomain::Obsolescence,
            ],
        )
        .await;
        let mut audit = seo_only_audit(
            "file:///not-a-public-http-url",
            Vec::new(),
            AuditType::Complet,
        );

        attacher_observations_domaines(
            &mut audit,
            &[
                AuditDomain::Securite,
                AuditDomain::Delivrabilite,
                AuditDomain::Obsolescence,
            ],
            observations,
        );

        assert_eq!(audit.domain_observations.len(), 3);
        for domain in [
            AuditDomain::Securite,
            AuditDomain::Delivrabilite,
            AuditDomain::Obsolescence,
        ] {
            assert!(audit
                .domain_observations
                .iter()
                .any(|observation| observation.domain == domain));
        }
        assert!(audit.domain_observations.iter().all(|observation| {
            observation.source == "rgaa-collecteur-domaine"
                && observation.state == rgaa_core::DomainObservationState::NeedsReview
                && !observation.complete
        }));
        assert!(audit.pages.is_empty());
        assert_eq!(audit.total_criteria, 0);
        assert_eq!(audit.taux_global, 0.0);
    }

    #[test]
    fn deduplication_keeps_collection_failures_for_each_requested_domain() {
        let observation = |domain| DomainObservation {
            domain,
            subject_url: "https://example.test".into(),
            source: "rgaa-collecteur-domaine".into(),
            state: rgaa_core::DomainObservationState::NeedsReview,
            detail: serde_json::json!({"error": "collection failed"}),
            observed_at: "2026-12-29T00:00:00Z".into(),
            complete: false,
            evidence_sha256: None,
        };
        let mut observations = vec![
            observation(AuditDomain::Securite),
            observation(AuditDomain::Delivrabilite),
            observation(AuditDomain::Obsolescence),
            observation(AuditDomain::Delivrabilite),
        ];

        dedupliquer_observations_domaines(&mut observations);

        assert_eq!(observations.len(), 3);
        for domain in [
            AuditDomain::Securite,
            AuditDomain::Delivrabilite,
            AuditDomain::Obsolescence,
        ] {
            assert_eq!(
                observations
                    .iter()
                    .filter(|observation| observation.domain == domain)
                    .count(),
                1
            );
        }
    }

    #[test]
    fn unrequested_domain_observations_are_absent() {
        let observation = DomainObservation {
            domain: AuditDomain::Securite,
            subject_url: "https://a.test/".into(),
            source: "rgaa-audit-securite".into(),
            state: "observed".into(),
            detail: serde_json::json!({}),
            observed_at: "2026-12-23T00:00:00Z".into(),
            complete: true,
            evidence_sha256: Some("fixture-sha256".into()),
        };
        let mut audit = seo_only_audit("https://a.test/", Vec::new(), AuditType::Complet);

        attacher_observations_domaines(&mut audit, &[AuditDomain::Seo], vec![observation]);

        assert!(audit.domain_observations.is_empty());
    }

    #[test]
    fn empty_domains_keep_rgaa_routing() {
        assert!(!est_audit_domaines_uniquement(&[]));
    }

    fn requete(url: &str, third_party: bool) -> rgaa_obscura::NetworkRequest {
        rgaa_obscura::NetworkRequest {
            id: url.into(),
            url: url.into(),
            status: Some(200),
            resource_type: Some("Document".into()),
            transferred_bytes: None,
            decoded_bytes: None,
            third_party,
            response_headers: HashMap::new(),
            remote_ip: None,
            tls_protocol: None,
        }
    }

    fn capture_fixture() -> rgaa_obscura::NetworkCapture {
        rgaa_obscura::NetworkCapture {
            requests: vec![
                requete("https://a.test/", false),
                requete("https://www.google-analytics.com/g/collect", true),
            ],
            ..Default::default()
        }
    }

    fn rgaa_rates(audit: &AuditResult) -> (usize, usize, f64, f64) {
        (
            audit.total_criteria,
            audit.passed,
            audit.overall_compliance,
            audit.taux_global,
        )
    }

    fn audit_with(requested: &[AuditDomain], observations: Vec<DomainObservation>) -> AuditResult {
        let mut audit = seo_only_audit("https://a.test/", Vec::new(), AuditType::Complet);
        (audit.total_criteria, audit.passed) = (3, 2);
        (audit.overall_compliance, audit.taux_global) = (66.7, 66.7);
        let before = rgaa_rates(&audit);
        attacher_observations_domaines(&mut audit, requested, observations);
        assert_eq!(rgaa_rates(&audit), before);
        audit
    }

    #[test]
    fn traceurs_observation_comes_from_the_auditor() {
        let reseau = Ok(capture_fixture());
        let domains = [AuditDomain::Traceurs];
        let produced = observations_traceurs_assistants(
            "https://a.test/",
            &domains,
            Some(&reseau),
            None,
            None,
        );
        let audit = audit_with(&domains, produced.clone());
        let [observation] = audit.domain_observations.as_slice() else {
            panic!("one observation expected");
        };
        assert_eq!(
            observation.source,
            "rgaa-audit-traceurs:traceurs.avant-consentement"
        );
        assert_eq!(observation.state, rgaa_core::DomainObservationState::Issue);
        assert!(observation.complete && observation.evidence_sha256.is_some());
        assert!(audit_with(&[AuditDomain::Seo], produced)
            .domain_observations
            .is_empty());
        assert!(observations_traceurs_assistants(
            "https://a.test/",
            &[],
            Some(&reseau),
            None,
            None
        )
        .is_empty());
    }

    #[test]
    fn assistants_observations_come_from_the_auditor() {
        let html = r#"<iframe src="https://widget.intercom.io/frame"></iframe>"#;
        let domains = [AuditDomain::AssistantsIa];
        let produced =
            observations_traceurs_assistants("https://a.test/", &domains, None, Some(html), None);
        let audit = audit_with(&domains, produced.clone());
        assert_eq!(audit.domain_observations.len(), 3);
        assert!(audit.domain_observations.iter().all(|observation| {
            observation
                .source
                .starts_with("rgaa-audit-assistants-ia:ia.")
                && observation.evidence_sha256.is_some()
        }));
        assert!(audit_with(&[AuditDomain::Seo], produced)
            .domain_observations
            .is_empty());
    }

    #[test]
    fn contenu_observations_are_needs_review_with_proof_and_keep_distinct_sources() {
        let page = |url: &str, html: &str| {
            (
                url.to_owned(),
                Some(crate::seo_content::texte_visible(html)),
            )
        };
        let produced = observations_contenu(
            vec![
                page(
                    "https://a.test/aide",
                    "<p>Installez Flash Player ou Internet Explorer.</p><script>var x = 2030;</script>",
                ),
                (
                    "https://a.test/vide".to_owned(),
                    None,
                ),
            ],
            2026,
        );
        // Deux mentions périmées sur la même page + une page non lue.
        assert_eq!(produced.len(), 3);
        assert!(produced
            .iter()
            .all(|observation| observation.domain == AuditDomain::Contenu
                && observation.state == rgaa_core::DomainObservationState::NeedsReview
                && !observation.complete));
        let lues: Vec<_> = produced
            .iter()
            .filter(|observation| observation.evidence_sha256.is_some())
            .collect();
        assert_eq!(lues.len(), 2);
        assert_eq!(
            lues[0].source,
            "rgaa-audit-contenu:contenu.obsolescence.mentions"
        );
        assert_eq!(
            lues[1].source,
            "rgaa-audit-contenu:contenu.obsolescence.mentions#1"
        );
        assert!(lues[0].detail["preuve"]["extrait"]
            .as_str()
            .is_some_and(|extrait| extrait.contains("Flash Player")));
        let audit = audit_with(&[AuditDomain::Contenu], produced.clone());
        assert_eq!(audit.domain_observations.len(), produced.len());
        assert!(audit_with(&[AuditDomain::Seo], produced)
            .domain_observations
            .is_empty());
    }

    #[test]
    fn performance_observation_comes_from_the_auditor_without_changing_rgaa_rates() {
        let reseau = Ok(capture_fixture());
        let produced = observations_traceurs_assistants(
            "https://a.test/",
            &[AuditDomain::Performance],
            Some(&reseau),
            None,
            None,
        );
        let mut audit = audit_with(&[AuditDomain::Performance], produced);
        assert_eq!(audit.domain_observations.len(), 1);
        assert_eq!(
            audit.domain_observations[0].domain,
            AuditDomain::Performance
        );
        assert!(audit.domain_observations[0]
            .source
            .starts_with("rgaa-audit-performance:"));
        assert!(audit.domain_observations[0].evidence_sha256.is_some());
        assert!(attacher_run_audit(
            &mut audit,
            "org-1".into(),
            "account-1".into(),
            false,
            None
        ));
        let run = audit.audit_run.as_ref().expect("performance-only run");
        assert_eq!(run.observations.len(), 1);
        assert_eq!(run.observations[0].domain, "performance");
        assert_eq!(run.provenance[0].account_id, "account-1");
        assert!(!attacher_run_audit(
            &mut audit,
            "org-1".into(),
            "account-1".into(),
            false,
            None
        ));
        assert_eq!(rgaa_rates(&audit), (3, 2, 66.7, 66.7));
    }

    #[test]
    fn created_run_is_reported_changed_even_without_performance() {
        // CodeRabbit: a replay must persist a run built here, owner included.
        let mut audit = audit_with(&[AuditDomain::Seo], Vec::new());
        for include_rgaa_run in [false, true] {
            audit.audit_run = None;
            assert!(attacher_run_audit(
                &mut audit,
                "org-1".into(),
                "account-1".into(),
                include_rgaa_run,
                None
            ));
            let run = audit.audit_run.as_ref().expect("run");
            assert_eq!(run.account_id, "account-1");
            assert_eq!(
                run.captures.iter().any(|capture| capture.domain == "rgaa"),
                include_rgaa_run
            );
        }
    }

    #[test]
    fn rgesn_observations_come_from_the_auditor_without_changing_rgaa_rates() {
        let reseau = Ok(capture_fixture());
        let produced = observations_traceurs_assistants(
            "https://a.test/",
            &[AuditDomain::Rgesn],
            Some(&reseau),
            None,
            None,
        );
        let mut audit = audit_with(&[AuditDomain::Rgesn], produced);
        assert!(!audit.domain_observations.is_empty());
        assert!(audit.domain_observations.iter().all(|observation| {
            observation.domain == AuditDomain::Rgesn
                && observation.source.starts_with("rgaa-audit-rgesn:")
                && observation
                    .evidence_sha256
                    .as_ref()
                    .is_some_and(|hash| hash.len() == 64 && !hash.starts_with("sha256:"))
        }));
        // #1043: each observation is bound to the run with the declared RGESN version.
        assert!(attacher_run_audit(
            &mut audit,
            "org-1".into(),
            "account-1".into(),
            false,
            None
        ));
        let run = audit.audit_run.as_ref().expect("rgesn-only run");
        assert_eq!(run.observations.len(), audit.domain_observations.len());
        assert_eq!(run.provenance.len(), run.observations.len());
        assert!(run.captures.is_empty());
        for (record, provenance) in run.observations.iter().zip(&run.provenance) {
            assert_eq!(record.domain, "rgesn");
            assert_eq!(provenance.domain, "rgesn");
            assert_eq!(provenance.referential, "RGESN");
            assert_eq!(
                provenance.referential_version,
                rgaa_core::rgesn::RgesnCatalog::version()
            );
            assert_eq!(provenance.account_id, "account-1");
            assert!(provenance.is_consistent());
        }
        assert!(!attacher_run_audit(
            &mut audit,
            "org-1".into(),
            "account-1".into(),
            false,
            None
        ));
        assert_eq!(rgaa_rates(&audit), (3, 2, 66.7, 66.7));
    }

    #[test]
    fn rgesn_evidence_hash_covers_page_evidence() {
        let reseau = Ok(capture_fixture());
        let page_a = rgaa_audit_rgesn::page::PageEvidence {
            titre: Some("Page A".into()),
            ..Default::default()
        };
        let page_b = rgaa_audit_rgesn::page::PageEvidence {
            titre: Some("Page B".into()),
            ..Default::default()
        };
        let observations_a = observations_traceurs_assistants(
            "https://a.test/",
            &[AuditDomain::Rgesn],
            Some(&reseau),
            None,
            Some(&page_a),
        );
        let observations_b = observations_traceurs_assistants(
            "https://a.test/",
            &[AuditDomain::Rgesn],
            Some(&reseau),
            None,
            Some(&page_b),
        );
        let hash = |observations: &[DomainObservation]| {
            observations[0]
                .evidence_sha256
                .as_deref()
                .expect("RGESN observations have an evidence hash")
                .to_owned()
        };
        assert_ne!(hash(&observations_a), hash(&observations_b));
    }

    #[test]
    fn failed_capture_is_explicitly_reviewable() {
        let reseau = Err("boom".to_owned());
        let produced = observations_traceurs_assistants(
            "https://a.test/",
            &[
                AuditDomain::Traceurs,
                AuditDomain::AssistantsIa,
                AuditDomain::Performance,
                AuditDomain::Rgesn,
            ],
            Some(&reseau),
            None,
            None,
        );
        assert_eq!(produced.len(), 4);
        assert!(produced.iter().all(|observation| {
            observation.state == rgaa_core::DomainObservationState::NeedsReview
                && observation.detail["error"] == "capture de la page impossible : boom"
        }));
    }

    #[test]
    fn malformed_page_evidence_is_not_discarded() {
        let error = page_evidence_from_json(Some(&serde_json::json!({
            "viewport_largeur": "invalide"
        })))
        .expect_err("malformed evidence must fail");
        assert!(error.contains("preuve de page invalide"));
        assert!(page_evidence_from_json(None)
            .expect("missing optional evidence")
            .is_none());
    }

    #[derive(Default)]
    struct CapteurFactice {
        navigations: std::cell::Cell<usize>,
        analyse_ok: std::cell::Cell<bool>,
    }

    impl CapteurPage for CapteurFactice {
        async fn analyse(
            &self,
            _: &str,
            _: Option<Duration>,
            page_evidence: bool,
        ) -> Result<
            (
                rgaa_obscura::AnalysisPageCapture,
                Option<rgaa_audit_rgesn::page::PageEvidence>,
            ),
            String,
        > {
            self.navigations.set(self.navigations.get() + 1);
            if !self.analyse_ok.get() {
                return Err("factice".into());
            }
            Ok((
                rgaa_obscura::AnalysisPageCapture {
                    dom_snapshot: rgaa_analysis::DomSnapshot::default(),
                    ax_tree: rgaa_analysis::AxTree::default(),
                    screenshot: rgaa_analysis::RgbaImage::default(),
                    dpr: 1.0,
                    lang_declared: None,
                    network: capture_fixture(),
                    frames: Ok(Vec::new()),
                },
                page_evidence.then(rgaa_audit_rgesn::page::PageEvidence::default),
            ))
        }

        async fn reseau(
            &self,
            _: &str,
            page_evidence: bool,
        ) -> Result<
            (
                rgaa_obscura::NetworkCapture,
                Option<String>,
                Option<rgaa_audit_rgesn::page::PageEvidence>,
            ),
            String,
        > {
            self.navigations.set(self.navigations.get() + 1);
            Ok((
                capture_fixture(),
                None,
                page_evidence.then(rgaa_audit_rgesn::page::PageEvidence::default),
            ))
        }

        async fn filtrer(
            &self,
            capture: rgaa_obscura::NetworkCapture,
        ) -> Result<rgaa_obscura::NetworkCapture, String> {
            Ok(capture)
        }
    }

    #[tokio::test]
    async fn one_capture_per_page_whatever_is_requested() {
        for (plugins, capture_reseau, attendu) in [
            (true, true, 1),
            (true, false, 1),
            (false, true, 1),
            (false, false, 0),
        ] {
            let capteur = CapteurFactice::default();
            capteur.analyse_ok.set(true);
            let page = capturer_page(
                &capteur,
                "https://a.test/",
                plugins,
                capture_reseau,
                false,
                capture_reseau,
                None,
            )
            .await;
            assert_eq!(
                capteur.navigations.get(),
                attendu,
                "{plugins} {capture_reseau}"
            );
            assert_eq!(page.reseau.is_some(), capture_reseau);
            assert_eq!(page.page_evidence.is_some(), capture_reseau);
        }
    }

    #[tokio::test]
    async fn network_capture_survives_plugin_analysis_failure() {
        let capteur = CapteurFactice::default();
        let page = capturer_page(&capteur, "https://a.test/", true, true, false, true, None).await;
        assert!(page.analyse.is_some_and(|capture| capture.is_err()));
        assert!(page.reseau.is_some_and(|capture| capture.is_ok()));
        assert!(page.page_evidence.is_some());
        assert_eq!(capteur.navigations.get(), 2);
    }

    #[test]
    fn sitemap_head_requests_reduce_the_audited_page_budget() {
        assert_eq!(remaining_head_budget(5, 2), 3);
        assert_eq!(remaining_head_budget(5, 6), 0);
    }

    #[test]
    fn skipped_sitemap_policy_is_preserved_as_incomplete_evidence() {
        for (policy_known, disallowed, reason) in [
            (false, false, "robots.txt policy is unknown"),
            (true, true, "robots.txt disallows sitemap retrieval"),
        ] {
            let observation = sitemap_policy_refusal_observation(
                "https://example.test/sitemap.xml",
                policy_known,
                disallowed,
                "2026-12-13T00:00:00Z",
            )
            .expect("a refusal should be retained");

            assert_eq!(
                observation.state,
                rgaa_core::DomainObservationState::NeedsReview
            );
            assert!(!observation.complete);
            assert_eq!(observation.detail["reason"], reason);
        }
        assert!(sitemap_policy_refusal_observation(
            "https://example.test/sitemap.xml",
            true,
            false,
            "2026-12-13T00:00:00Z",
        )
        .is_none());
    }

    #[test]
    fn http_redirect_evidence_needs_a_valid_target_and_excludes_304() {
        let target = cible_redirection_http("https://example.test/old", 301, Some("/new"));
        assert_eq!(target.as_deref(), Some("https://example.test/new"));
        assert!(statut_http_complet(301, target.as_deref()));

        let missing_location = cible_redirection_http("https://example.test/old", 301, None);
        assert!(missing_location.is_none());
        assert!(!statut_http_complet(301, missing_location.as_deref()));

        assert!(cible_redirection_http("https://example.test/old", 304, Some("/new")).is_none());
        assert!(statut_http_complet(304, None));

        let mut observations = Vec::new();
        push_http_status_observation(
            &mut observations,
            "https://example.test/gone",
            410,
            None,
            "audit page HEAD",
            None,
            "2026-01-01T00:00:00Z",
        );
        assert_eq!(
            observations[0].state,
            rgaa_core::DomainObservationState::Issue
        );
        assert!(observations[0].complete);
        assert_eq!(observations[0].detail["http_status"], 410);
        let expected_hash = rgaa_core::domain_observation_detail_sha256(&observations[0].detail);
        assert_eq!(
            observations[0].evidence_sha256.as_deref(),
            Some(expected_hash.as_str())
        );
    }

    #[test]
    fn sitemap_locs_are_xml_unescaped() {
        let (links, complete) = parse_sitemap_locs(
            b"<urlset><url><loc>https://e.test/a?x=1&amp;y=2</loc></url></urlset>",
        );
        assert!(complete);
        assert_eq!(links, ["https://e.test/a?x=1&y=2"]);
    }

    #[tokio::test]
    async fn sitemap_body_read_error_is_incomplete() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test listener");
        let address = listener.local_addr().expect("listener address");
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept request");
            let mut request = [0; 1024];
            let _ = socket.read(&mut request).await;
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n<urlset><url><loc>https://example.test/</loc></url></urlset>",
                )
                .await
                .expect("write truncated response");
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build test client");
        let mut response = client
            .get(format!("http://{address}/sitemap.xml"))
            .send()
            .await
            .expect("receive response headers");
        let (body, complete, read_error) = read_sitemap_body(&mut response, true).await;

        assert!(!body.is_empty());
        assert!(!complete);
        assert!(read_error.is_some());
        server.await.expect("finish test server");
    }

    /// `RGAA_LLM_COVERAGE=exhaustive`: every criterion of the scope reaches the
    /// model, including those an engine already settled — the estimate is a
    /// second opinion, the merge keeps deterministic precedence.
    #[test]
    fn exhaustive_coverage_queues_every_scoped_criterion_even_when_settled() {
        let mut settled = vec![deterministic_result(
            "1.1",
            CriterionStatus::Fail,
            "axe-core",
        )];
        let mut reflow = deterministic_result("10.11", CriterionStatus::Fail, "automated");
        reflow.tests.push(TestOutcome {
            test_key: "1".into(),
            status: CriterionStatus::Fail,
            source: "automated".into(),
            evidence: Some("horizontal overflow at 320 CSS px".into()),
        });
        settled.push(reflow);
        let owned = select_holo_candidates(AuditType::Complet, &settled, LlmCoverage::Owned);
        let all = select_holo_candidates(AuditType::Complet, &settled, LlmCoverage::Exhaustive);
        assert_eq!(all.len(), 106);
        assert!(all.iter().any(|c| c.id == "1.1"));
        assert!(!owned.iter().any(|c| c.id == "1.1"));
        assert!(all.iter().any(|c| c.id == "10.11"));
        assert!(!owned.iter().any(|c| c.id == "10.11"));
        assert!(owned.len() < all.len());
        assert_eq!(
            select_holo_candidates(AuditType::Rapide, &[], LlmCoverage::Exhaustive).len(),
            25
        );
    }

    /// #181 / #1065: on the four assisted criteria axe also decides (2.1, 4.7, 8.10,
    /// 9.1) an axe `Fail` is kept and the model is not asked about that criterion,
    /// in `exhaustive` coverage too; with no axe `Fail` the model still fills the gap.
    #[test]
    fn an_axe_fail_on_an_ai_criterion_mapped_to_axe_skips_the_llm() {
        const AXE_AI_CRITERIA: [&str; 4] = ["2.1", "4.7", "8.10", "9.1"];
        let failed: Vec<CriterionResult> = AXE_AI_CRITERIA
            .iter()
            .map(|id| deterministic_result(id, CriterionStatus::Fail, "axe-core"))
            .collect();
        for coverage in [LlmCoverage::Owned, LlmCoverage::Exhaustive] {
            let queued = select_holo_candidates(AuditType::Complet, &failed, coverage);
            for id in AXE_AI_CRITERIA {
                assert!(
                    !queued.iter().any(|c| c.id == id),
                    "{id} has an axe Fail yet is queued for the model ({coverage:?})"
                );
            }
        }
        // No axe Fail: the model is still asked, so only the decided rows are skipped.
        let undecided = select_holo_candidates(AuditType::Complet, &[], LlmCoverage::Exhaustive);
        for id in AXE_AI_CRITERIA {
            assert!(undecided.iter().any(|c| c.id == id), "{id}");
        }
        // A non-Fail axe row does not skip the call either.
        let passed = [deterministic_result(
            "9.1",
            CriterionStatus::Pass,
            "axe-core",
        )];
        let queued = select_holo_candidates(AuditType::Complet, &passed, LlmCoverage::Exhaustive);
        assert!(queued.iter().any(|c| c.id == "9.1"));
    }

    /// #181 / #1065: a silent run — axe finds nothing, every probe is clean — never
    /// manufactures a `Pass` that no source could have contradicted. Only a mechanism
    /// that decides every test of its criterion may pass it; every other row stays
    /// `NotTested` or `NeedsReview`, among them 10.2, 10.11 and 10.14 now assisted.
    #[test]
    fn a_missing_plugin_proof_turns_a_pass_into_review_and_out_of_the_totals() {
        let pass: CriterionResult = serde_json::from_value(serde_json::json!({
            "criterion_id": "1.1", "title": "images", "classification": "Deterministe",
            "status": "pass", "violations": [], "confidence": 1.0, "justification": null,
            "source": "axe-core", "citations": [], "considered_sources": [], "tests": []
        }))
        .expect("criterion");
        let candidates = || vec![("1.1".to_owned(), pass.clone())];
        let url = || "https://example.test".to_owned();
        let sans = assemble_page_audit(
            url(),
            None,
            candidates(),
            &HashMap::new(),
            0,
            AuditType::Complet,
        );
        let manquante = crate::analysis_plugins::PreuveManquante {
            plugin: "images".into(),
            tests: vec!["1.1.1".into()],
            raison: "modèle absent".into(),
        };
        let avec = assemble_page_audit_with_missing_proofs(
            url(),
            None,
            candidates(),
            &HashMap::new(),
            0,
            AuditType::Complet,
            &crate::analysis_plugins::ResultatPlugins {
                preuves: Vec::new(),
                manquantes: vec![manquante],
            },
        );

        let statut = |audit: &AuditResult| {
            audit.pages[0]
                .criteria
                .iter()
                .find(|c| c.criterion_id == "1.1")
                .map(|c| (c.status.clone(), c.review_reason.clone()))
        };
        assert_eq!(statut(&sans).map(|s| s.0), Some(CriterionStatus::Pass));
        assert_eq!(
            statut(&avec),
            Some((
                CriterionStatus::NeedsReview,
                Some("preuve manquante (images : modèle absent)".to_owned())
            ))
        );
        assert_eq!(avec.passed + 1, sans.passed);
    }

    #[test]
    fn a_silent_run_never_passes_a_criterion_no_rule_can_decide() {
        let mut candidates: Vec<(String, CriterionResult)> = AxeMapper::map("[]")
            .expect("empty axe run maps")
            .into_iter()
            .collect();
        let clean_probes: HashMap<String, serde_json::Value> = RgaaCriteria::all()
            .iter()
            .map(|c| {
                (
                    c.id.to_string(),
                    serde_json::json!({"pass": true, "details": "", "nodes": 0}),
                )
            })
            .collect();
        candidates.extend(GapFixRules::parse_results(&clean_probes));
        let audit = assemble_page_audit(
            "https://example.test".to_owned(),
            None,
            candidates,
            &HashMap::new(),
            0,
            AuditType::Complet,
        );

        for row in &audit.pages[0].criteria {
            let (_, catalog) = RgaaCatalog::by_id(&row.criterion_id).expect("catalogued");
            let decided_by_axe = !catalog.axe_rules.is_empty()
                && catalog.axe_coverage == rgaa_core::catalog::AxeCoverage::Complete;
            if row.status == CriterionStatus::Pass {
                assert!(
                    decided_by_axe || GapFixRules::covers_whole_criterion(&row.criterion_id),
                    "{} is Pass although no complete mechanism decides it ({})",
                    row.criterion_id,
                    row.source
                );
            }
        }
        for id in ["10.2", "10.11", "10.14"] {
            let row = audit.pages[0]
                .criteria
                .iter()
                .find(|row| row.criterion_id == id)
                .expect("row exists");
            assert!(
                matches!(
                    row.status,
                    CriterionStatus::NotTested | CriterionStatus::NeedsReview
                ),
                "{id} came out {:?}",
                row.status
            );
            assert_eq!(row.classification, Classification::IaAssiste);
        }
    }

    use rgaa_core::types::Violation;

    fn deterministic_result(
        criterion_id: &str,
        status: CriterionStatus,
        source: &str,
    ) -> CriterionResult {
        let criterion = RgaaCriteria::find(criterion_id).expect("criterion exists");
        CriterionResult {
            criterion_id: criterion_id.to_string(),
            title: criterion.title.clone(),
            classification: criterion.classification,
            status,
            violations: Vec::<Violation>::new(),
            confidence: None,
            raw_confidence: None,
            justification: None,
            source: source.to_string(),
            citations: vec![],
            considered_sources: vec![],
            tests: vec![],
            automated_verdict: None,
            verdict_basis: Vec::new(),
            evidence: Vec::new(),
            confidence_calibration_version: None,
            review_required: false,
            review_reason: None,
            verified_status: None,
            review_events: Vec::new(),
        }
    }

    fn complete_prediction_set() -> Vec<CriterionResult> {
        let mut results: HashMap<String, CriterionResult> = RgaaCriteria::all()
            .iter()
            .map(|criterion| {
                let mut result = deterministic_result(
                    criterion.id,
                    CriterionStatus::NeedsReview,
                    "agent-estimate",
                );
                result.automated_verdict = Some(rgaa_core::AutomatedVerdict::Pass);
                (criterion.id.to_owned(), result)
            })
            .collect();

        for (criterion_id, test_key) in RgaaCatalog::all_test_keys() {
            let route = EnginePlan::route_test(&criterion_id, &test_key)
                .expect("every canonical test has a route");
            let source = if route.coverage == CoverageLevel::Complete {
                "axe-core"
            } else {
                "agent-estimate"
            };
            results
                .get_mut(&criterion_id)
                .expect("criterion belongs to catalog")
                .tests
                .push(TestOutcome {
                    test_key,
                    status: CriterionStatus::Pass,
                    source: source.into(),
                    evidence: None,
                });
        }
        results.into_values().collect()
    }

    fn complete_decision_set() -> Vec<CriterionResult> {
        let mut results = complete_prediction_set();
        for result in &mut results {
            result.status = CriterionStatus::Pass;
            result.source = "axe-core".into();
            result.evidence = vec![rgaa_core::EvidenceRef::new("dom", "sha256:proof")];
            for outcome in &mut result.tests {
                outcome.status = CriterionStatus::Pass;
                outcome.source = "axe-core".into();
                outcome.evidence = Some("dom node inspected".into());
            }
            if result.classification == Classification::Manuel
                || EnginePlan::primary(&result.criterion_id) == Some(PlanEngine::Human)
            {
                result.review_events.push(rgaa_core::ReviewEvent {
                    status: CriterionStatus::Pass,
                    author: "auditor".into(),
                    reviewed_at: "2026-11-30T10:00:00Z".into(),
                    reason: "reviewed".into(),
                    evidence: vec![rgaa_core::EvidenceRef::new("dom", "sha256:review")],
                    qualification: None,
                });
            }
        }
        results
    }

    /// Page criteria come out in catalog order on every run, so repeated
    /// audits of the same page serialize byte-identically (#43).
    #[test]
    fn page_criteria_follow_catalog_order_on_every_run() {
        let catalog: Vec<&str> = RgaaCriteria::all().iter().map(|c| c.id).collect();
        let runs: Vec<String> = (0..5)
            .map(|_| {
                let audit = assemble_page_audit(
                    "https://example.test".to_owned(),
                    None,
                    complete_decision_set()
                        .into_iter()
                        .rev()
                        .map(|result| (result.criterion_id.clone(), result)),
                    &HashMap::new(),
                    0,
                    AuditType::Complet,
                );
                let ids: Vec<&str> = audit.pages[0]
                    .criteria
                    .iter()
                    .map(|c| c.criterion_id.as_str())
                    .collect();
                let mut in_catalog_order = ids.clone();
                in_catalog_order.sort_by_key(|id| catalog.iter().position(|known| known == id));
                assert_eq!(ids, in_catalog_order);
                serde_json::to_string(&audit.pages[0]).expect("page serializes")
            })
            .collect();
        assert!(runs.windows(2).all(|pair| pair[0] == pair[1]));
    }

    /// Outcomes appended per catalog test follow the numeric test order, not
    /// the catalog `HashMap` order, which changes between processes (#43).
    #[test]
    fn inapplicable_criterion_lists_its_tests_in_numeric_order() {
        let mut result = complete_prediction_set()
            .into_iter()
            .find(|result| result.criterion_id == "1.1")
            .expect("1.1 is in the catalog");
        result.tests.clear();
        mark_deterministically_not_applicable(&mut result);
        let keys: Vec<u32> = result
            .tests
            .iter()
            .map(|test| test.test_key.parse().expect("numeric test key"))
            .collect();
        assert!(keys.len() > 1);
        assert!(keys.windows(2).all(|pair| pair[0] < pair[1]), "{keys:?}");
    }

    /// The plan routing must not shadow the manual / partially-automatable
    /// handling: a silent criterion stays `NeedsReview`, never `NotTested`.
    #[test]
    fn silent_manual_and_partially_automatable_criteria_need_review() {
        let audit = assemble_page_audit(
            "https://example.test".to_owned(),
            None,
            Vec::new(),
            &HashMap::new(),
            0,
            AuditType::Complet,
        );
        let mut checked = 0;
        for result in &audit.pages[0].criteria {
            let manual = result.classification == Classification::Manuel;
            let partial = RgaaCatalog::by_id(&result.criterion_id)
                .is_some_and(|(_, cat)| cat.automatable == Automatable::PartiallyAutomatable);
            if manual || partial {
                checked += 1;
                assert_eq!(
                    result.status,
                    CriterionStatus::NeedsReview,
                    "{} ({})",
                    result.criterion_id,
                    result.source
                );
            }
            if manual {
                assert_eq!(result.classification, Classification::Manuel);
            }
        }
        assert!(checked > 0);
    }

    /// A human-owned criterion that the catalog does not label `Manuel`
    /// (13.1, 13.7) keeps its catalog classification: the plan routes the
    /// verdict, it does not re-label the criterion.
    #[test]
    fn human_routed_criteria_keep_their_catalog_classification() {
        let audit = assemble_page_audit(
            "https://example.test".to_owned(),
            None,
            Vec::new(),
            &HashMap::new(),
            0,
            AuditType::Complet,
        );
        let mut checked = 0;
        for result in &audit.pages[0].criteria {
            if EnginePlan::primary(&result.criterion_id) != Some(PlanEngine::Human) {
                continue;
            }
            let catalog = RgaaCriteria::all()
                .iter()
                .find(|c| c.id == result.criterion_id)
                .expect("catalog entry");
            assert_eq!(result.classification, catalog.classification);
            checked += 1;
        }
        assert_eq!(checked, 8);
    }

    /// #428: a partial audit must not evaluate, count or report criteria
    /// outside its official 25/50-criterion scope.
    #[test]
    fn rapide_audit_only_assembles_its_25_criteria() {
        // Only the 25 in-scope criteria pass; every other criterion fails.
        // Model estimates are not verified even when all in-scope rows predict Pass.
        let candidates = complete_prediction_set()
            .into_iter()
            .map(|mut result| {
                let in_scope = rgaa_core::AuditType::Rapide.contains(&result.criterion_id);
                result.status = if in_scope {
                    CriterionStatus::Pass
                } else {
                    CriterionStatus::Fail
                };
                result.verified_status = Some(result.status.clone());
                (result.criterion_id.clone(), result)
            })
            .collect::<Vec<_>>();
        let audit = assemble_page_audit(
            "https://example.test".to_owned(),
            None,
            candidates,
            &HashMap::new(),
            0,
            rgaa_core::AuditType::Rapide,
        );

        assert_eq!(audit.audit_type, rgaa_core::AuditType::Rapide);
        assert_eq!(audit.total_criteria, 25);
        assert_eq!(audit.pages[0].criteria.len(), 25);
        assert!(audit.pages[0]
            .criteria
            .iter()
            .all(|c| rgaa_core::AuditType::Rapide.contains(&c.criterion_id)));
        assert!(validate_automatic_verdict_coverage(
            &audit.pages[0].criteria,
            rgaa_core::AuditType::Rapide
        )
        .is_ok());
        // A rapide audit is never a conformity declaration, even at 100 %.
        assert_eq!(audit.etat_conformite, "audit partiel");
        assert_eq!(audit.overall_compliance, 0.0);
        assert_eq!(audit.taux_global, 0.0);
    }

    #[test]
    fn silent_manual_and_partially_automatable_criteria_stay_needs_review() {
        // No candidate at all: every Manuel / PartiallyAutomatable criterion must keep
        // its pre-routing row (NeedsReview with the original justification).
        let audit = assemble_page_audit(
            "https://example.test".to_owned(),
            None,
            Vec::new(),
            &HashMap::new(),
            0,
            rgaa_core::AuditType::Complet,
        );
        let rows = audit.pages[0].criteria.iter().chain(&audit.site_criteria);
        let mut checked = 0;
        for row in rows {
            let expected = if row.classification == Classification::Manuel {
                Some("Manual verification required")
            } else if RgaaCatalog::by_id(&row.criterion_id)
                .is_some_and(|(_, cat)| cat.automatable == Automatable::PartiallyAutomatable)
            {
                Some("Partially automatable — human review required for uncovered portions")
            } else {
                None
            };
            if let Some(justification) = expected {
                checked += 1;
                assert_eq!(
                    row.status,
                    CriterionStatus::NeedsReview,
                    "{}",
                    row.criterion_id
                );
                assert_eq!(
                    row.justification.as_deref(),
                    Some(justification),
                    "{}",
                    row.criterion_id
                );
            }
        }
        assert!(checked > 0);
    }

    #[test]
    fn complementaire_audit_assembles_its_50_criteria_and_complet_all_106() {
        let candidates = complete_prediction_set()
            .into_iter()
            .map(|result| (result.criterion_id.clone(), result))
            .collect::<Vec<_>>();
        for (scope, expected) in [
            (rgaa_core::AuditType::Complementaire, 50),
            (rgaa_core::AuditType::Complet, 106),
        ] {
            let audit = assemble_page_audit(
                "https://example.test".to_owned(),
                None,
                candidates.clone(),
                &HashMap::new(),
                0,
                scope,
            );
            assert_eq!(audit.total_criteria, expected);
            // Site-level criteria are lifted out of the page into `site_criteria`.
            assert_eq!(
                audit.pages[0].criteria.len() + audit.site_criteria.len(),
                expected
            );
            // Without a site comparison, 12.1-12.5 are deliberately left unevaluated
            // (their automatic verdict is cleared), so they are the only gap allowed.
            let missing = validate_automatic_verdict_coverage(&audit.pages[0].criteria, scope)
                .err()
                .map(|error| error.missing_criterion_ids)
                .unwrap_or_default();
            assert!(
                missing
                    .iter()
                    .all(|id| rgaa_core::is_site_level_criterion(id)),
                "{scope:?} scope must be complete on its own criteria, missing {missing:?}"
            );
            if scope.allows_conformity_declaration() {
                assert_ne!(audit.etat_conformite, "audit partiel");
            } else {
                assert_eq!(
                    audit.etat_conformite, "audit partiel",
                    "{scope:?} must not claim conformance"
                );
            }
        }
    }

    #[test]
    fn only_unique_holo_primary_routes_without_a_deterministic_verdict_are_dispatched() {
        let determined = [deterministic_result(
            "1.2",
            CriterionStatus::Fail,
            "axe-core",
        )];

        let candidates = select_holo_candidates(
            rgaa_core::AuditType::Complet,
            &determined,
            LlmCoverage::Owned,
        );
        let ids: std::collections::HashSet<&str> =
            candidates.iter().map(|criterion| criterion.id).collect();

        assert_eq!(candidates.len(), 31);
        assert_eq!(ids.len(), candidates.len());
        assert!(!ids.contains("1.2"));
        assert!(ids.contains("3.1"));
        assert!(!ids.contains("4.2"));
    }

    /// Records every criterion list the estimate step sends to the model.
    struct FakeAgent {
        model_calls: bool,
        sent: std::sync::Mutex<Vec<Vec<String>>>,
    }

    impl FakeAgent {
        fn new(model_calls: bool) -> Self {
            Self {
                model_calls,
                sent: std::sync::Mutex::new(Vec::new()),
            }
        }
        fn sent(&self) -> Vec<Vec<String>> {
            self.sent.lock().expect("fake agent lock").clone()
        }
    }

    impl EstimateAgent for FakeAgent {
        fn allows_model_calls(&self) -> bool {
            self.model_calls
        }
        async fn run_automatic_estimates(
            &self,
            criteria: &[Criterion],
            _page_context: &PageContext,
            _prior_results: &[CriterionResult],
            _budget: PageEstimateBudget,
        ) -> HashMap<String, CriterionResult> {
            self.sent
                .lock()
                .expect("fake agent lock")
                .push(criteria.iter().map(|c| c.id.to_string()).collect());
            HashMap::new()
        }
    }

    fn empty_page_context() -> PageContext {
        PageContext {
            title: None,
            lang: None,
            headings: Vec::new(),
            images: Vec::new(),
            iframes: Vec::new(),
            links: Vec::new(),
            forms: Vec::new(),
            media: Vec::new(),
            navigation: Vec::new(),
            tables: Vec::new(),
        }
    }

    fn holo_ids_in_catalogue_order() -> Vec<String> {
        RgaaCriteria::all()
            .iter()
            .filter(|c| EnginePlan::primary(c.id) == Some(PlanEngine::Holo))
            .map(|c| c.id.to_string())
            .collect()
    }

    #[tokio::test]
    async fn fake_agent_receives_exactly_the_unresolved_holo_routes_in_catalogue_order() {
        let agent = FakeAgent::new(true);
        let all_holo = holo_ids_in_catalogue_order();
        assert_eq!(all_holo.len(), 32);

        request_holo_estimates(
            &agent,
            "https://example.test/",
            AuditType::Complet,
            &empty_page_context(),
            &[],
            &HashMap::new(),
            LlmCoverage::Owned,
            AuditEstimateBudget::new().page(),
        )
        .await;
        assert_eq!(agent.sent(), vec![all_holo.clone()]);

        // A definitive deterministic verdict removes its route; a non-Holo verdict changes nothing.
        let agent = FakeAgent::new(true);
        let settled = [
            deterministic_result("1.2", CriterionStatus::Fail, "axe-core"),
            deterministic_result("1.1", CriterionStatus::Pass, "axe-core"),
        ];
        request_holo_estimates(
            &agent,
            "https://example.test/",
            AuditType::Complet,
            &empty_page_context(),
            &settled,
            &HashMap::new(),
            LlmCoverage::Owned,
            AuditEstimateBudget::new().page(),
        )
        .await;
        let expected: Vec<String> = all_holo.into_iter().filter(|id| id != "1.2").collect();
        assert_eq!(agent.sent(), vec![expected]);
        assert!(agent.sent()[0]
            .iter()
            .all(|id| EnginePlan::primary(id) == Some(PlanEngine::Holo)));
    }

    /// #797: in `owned` coverage a criterion the page proves inapplicable is never
    /// sent to the model; `exhaustive` keeps its second opinion.
    #[tokio::test]
    async fn criteria_proved_inapplicable_are_not_sent_to_the_model() {
        let na_map = rgaa_core::na_detection::detect_na(&serde_json::json!({
            "images": [], "forms": [], "iframes": [], "media": [], "tables": [], "landmarks": []
        }));
        let agent = FakeAgent::new(true);
        request_holo_estimates(
            &agent,
            "https://example.test/",
            AuditType::Complet,
            &empty_page_context(),
            &[],
            &na_map,
            LlmCoverage::Owned,
            AuditEstimateBudget::new().page(),
        )
        .await;
        let sent = &agent.sent()[0];
        for id in ["1.3", "2.2", "4.9", "5.2", "11.9"] {
            assert!(
                !sent.contains(&id.to_string()),
                "{id} is inapplicable yet sent"
            );
        }
        assert!(sent.contains(&"8.6".to_string()));
        assert_eq!(sent.len(), 32 - 18);

        let agent = FakeAgent::new(true);
        request_holo_estimates(
            &agent,
            "https://example.test/",
            AuditType::Complet,
            &empty_page_context(),
            &[],
            &na_map,
            LlmCoverage::Exhaustive,
            AuditEstimateBudget::new().page(),
        )
        .await;
        assert!(agent.sent()[0].contains(&"5.2".to_string()));
    }

    #[tokio::test]
    async fn llm_mode_off_never_calls_the_fake_agent() {
        let agent = FakeAgent::new(false);

        let results = request_holo_estimates(
            &agent,
            "https://example.test/",
            AuditType::Complet,
            &empty_page_context(),
            &[],
            &HashMap::new(),
            LlmCoverage::Exhaustive,
            AuditEstimateBudget::new().page(),
        )
        .await;

        assert!(results.is_empty());
        assert!(agent.sent().is_empty());
    }

    #[test]
    fn holo_dispatch_respects_the_audit_scope() {
        let candidates = select_holo_candidates(AuditType::Rapide, &[], LlmCoverage::Owned);

        assert!(candidates
            .iter()
            .all(|criterion| AuditType::Rapide.contains(criterion.id)));
        assert!(candidates.len() < EnginePlan::owned_by(PlanEngine::Holo).len());
    }

    #[test]
    fn failed_page_is_retained_with_every_criterion_not_tested() {
        let page = failed_page_result(
            "https://example.test/forms",
            "navigation timed out",
            rgaa_core::AuditType::Complet,
        );

        assert_eq!(page.url, "https://example.test/forms");
        assert_eq!(page.criteria.len(), 106);
        assert!(page.criteria.iter().all(|criterion| {
            criterion.status == CriterionStatus::NotTested
                && criterion.source == "audit-error"
                && criterion
                    .justification
                    .as_deref()
                    .is_some_and(|reason| reason.contains("navigation timed out"))
        }));
    }

    #[test]
    fn automatic_verdict_coverage_requires_every_routed_test_outcome() {
        let error = validate_automatic_verdict_coverage(&[], rgaa_core::AuditType::Complet)
            .expect_err("an empty page result cannot cover the catalog");
        let human_routes = RgaaCriteria::all()
            .iter()
            .filter(|criterion| {
                criterion.classification == Classification::Manuel
                    || EnginePlan::primary(criterion.id) == Some(PlanEngine::Human)
            })
            .count();
        assert_eq!(
            error.missing_criterion_ids.len(),
            RgaaCriteria::count() - human_routes
        );
        assert!(error.missing_criterion_ids.iter().any(|id| id == "1.1"));
    }

    #[test]
    fn complete_routes_require_deterministic_test_evidence() {
        let mut results = complete_prediction_set();
        assert!(
            validate_automatic_verdict_coverage(&results, rgaa_core::AuditType::Complet).is_ok()
        );

        // 6.2 est l'une des trois routes encore complètes (6.2, 8.3, 8.5).
        let result = results
            .iter_mut()
            .find(|result| result.criterion_id == "6.2")
            .expect("criterion 6.2 exists");
        result.tests[0].source = "agent-estimate".into();

        let error = validate_automatic_verdict_coverage(&results, rgaa_core::AuditType::Complet)
            .expect_err("model estimates alone cannot close a complete route");
        assert_eq!(error.missing_criterion_ids, vec!["6.2"]);
    }

    #[test]
    fn aggregate_failure_without_a_test_key_keeps_the_audit_incomplete() {
        let mut results = complete_prediction_set();
        let result = results
            .iter_mut()
            .find(|result| result.criterion_id == "6.2")
            .expect("criterion 6.2 exists");
        result.status = CriterionStatus::Fail;

        let error = validate_automatic_verdict_coverage(&results, rgaa_core::AuditType::Complet)
            .expect_err("aggregate failure does not identify a test key");
        assert!(error.missing_criterion_ids.iter().any(|id| id == "6.2"));
    }

    #[test]
    fn machine_routed_criteria_need_an_automatic_prediction() {
        let mut results = complete_prediction_set();
        results
            .iter_mut()
            .find(|result| result.criterion_id == "1.1")
            .expect("criterion 1.1 exists")
            .automated_verdict = None;

        let error = validate_automatic_verdict_coverage(&results, rgaa_core::AuditType::Complet)
            .expect_err("missing model output must stay incomplete");
        assert_eq!(error.missing_criterion_ids, vec!["1.1"]);
    }

    #[test]
    // 6.2 reste une route complète : un `Pass` de mécanisme complet matérialise une
    // route par test.
    fn complete_mechanism_pass_materializes_routes_but_failure_does_not_guess_test_keys() {
        let mut results: HashMap<String, CriterionResult> = HashMap::new();
        let pass = deterministic_result("6.2", CriterionStatus::Pass, "axe-core");
        results.insert("6.2".into(), pass);
        let fail = deterministic_result("1.2", CriterionStatus::Fail, "gap-fix");
        results.insert("1.2".into(), fail);

        attach_complete_mechanism_passes(results.values_mut());

        assert_eq!(results["6.2"].tests.len(), 1);
        assert!(results["6.2"]
            .tests
            .iter()
            .all(|test| { test.status == CriterionStatus::Pass && test.source == "axe-core" }));
        assert!(results["1.2"].tests.is_empty());
    }

    /// 12.11 (#799): the behavioural probe's `pass` is admitted on the audit path and
    /// materializes the 12.11.1 test, while a review (e.g. `:hover` CSS) never does.
    #[test]
    fn criterion_12_11_pass_is_admitted_and_attached_but_a_review_is_not() {
        assert!(gap_fix_is_routed("12.11"));
        assert!(routed_gap_fix_snippets().contains_key("12.11"));
        let probe = |outcome: &str| {
            let raw = HashMap::from([(
                "12.11".to_string(),
                serde_json::json!({"outcome": outcome, "nodes": 1}),
            )]);
            let mut results = GapFixRules::parse_results(&raw);
            attach_complete_mechanism_passes(results.values_mut());
            results.remove("12.11").expect("12.11 result")
        };
        let pass = probe("pass");
        assert_eq!(pass.status, CriterionStatus::Pass);
        assert_eq!(pass.tests.len(), 1);
        assert_eq!(pass.tests[0].test_key, "1");
        let review = probe("review");
        assert_eq!(review.status, CriterionStatus::NeedsReview);
        assert!(review.tests.is_empty());
    }

    /// #252 theme 10: a mechanism only counts at runtime if its `{prefix}-{criterion}` id is
    /// in the route of each test it decides; otherwise `admit_routed_results` drops it.
    #[test]
    fn theme_10_mechanisms_are_routed_to_the_tests_they_decide() {
        for (criterion, test, ids) in [
            ("10.4", "1", &["gapfix-10-4"][..]),
            ("10.4", "2", &["axe-10-4", "gapfix-10-4"][..]),
            ("10.12", "1", &["axe-10-12", "gapfix-10-12"][..]),
        ] {
            let route = EnginePlan::route_test(criterion, test).expect("route exists");
            for id in ids {
                assert!(
                    route.mechanisms.iter().any(|m| m == id),
                    "{criterion}/{test}: {id}"
                );
            }
            assert_eq!(route.coverage, CoverageLevel::Partial, "{criterion}/{test}");
        }
        for criterion in ["10.4", "10.12"] {
            assert!(criterion_has_routed_mechanism(
                criterion,
                &mechanism_id("gapfix", criterion)
            ));
            assert!(routed_gap_fix_snippets().contains_key(criterion));
        }
    }

    /// #1140: a mechanism declared in `mechanisms.toml` but cited by no route never
    /// runs (or its result is dropped). Every active non-`site` mechanism must be
    /// routed, or be listed here as a known exception.
    #[test]
    fn every_registered_mechanism_is_routed_or_a_listed_exception() {
        // Not routed on master either, and outside the #1140 inventory: each needs
        // its own routing decision, not a silent drop. Remove an id once routed.
        const UNROUTED: [&str; 29] = [
            "axe-1-2",
            "axe-5-6",
            "axe-7-1",
            "axe-7-3",
            "axe-8-2",
            "axe-8-4",
            "axe-10-11",
            "axe-12-6",
            "gapfix-1-9",
            "probe-1-7-description-relevance",
            "probe-4-1",
            "probe-4-5",
            "probe-4-7",
            "probe-4-8",
            "probe-4-11",
            "probe-5-8",
            "probe-7-2-script-alternative",
            "probe-7-3",
            "probe-7-4",
            "probe-8-10",
            "probe-10-5",
            "probe-10-7",
            "probe-10-11",
            "probe-13-1",
            "probe-13-2",
            "probe-13-5",
            "probe-13-7",
            "probe-13-8",
            "probe-13-9",
        ];
        let mut unrouted = Vec::new();
        for mechanism in rgaa_core::MechanismRegistry::builtin().mechanisms() {
            if mechanism.kind == rgaa_core::MechanismKind::Site {
                continue;
            }
            let routed = criterion_has_routed_mechanism(&mechanism.criterion, &mechanism.id);
            let listed = UNROUTED.contains(&mechanism.id.as_str());
            assert!(
                !(routed && listed),
                "{} is routed: drop it from UNROUTED",
                mechanism.id
            );
            if !routed && !listed {
                unrouted.push(mechanism.id.clone());
            }
        }
        assert!(
            unrouted.is_empty(),
            "mechanisms cited by no route: {unrouted:?}"
        );

        let snippets = routed_gap_fix_snippets();
        for id in SNIPPET_PROBES {
            let criterion = rgaa_core::MechanismRegistry::builtin()
                .mechanisms()
                .iter()
                .find(|mechanism| mechanism.id == id)
                .map(|mechanism| mechanism.criterion.as_str())
                .unwrap_or_else(|| panic!("{id} is not registered"));
            assert!(
                snippets.contains_key(criterion),
                "{criterion} snippet ({id}) does not run"
            );
        }
        let admitted = admit_routed_results(
            ["3.3", "12.1", "12.4", "12.8"].map(|criterion| {
                (
                    criterion.to_string(),
                    deterministic_result(criterion, CriterionStatus::Fail, "axe-core"),
                )
            }),
            "axe",
        );
        assert_eq!(admitted.len(), 4);
    }

    #[test]
    fn route_plan_controls_mechanism_dispatch_and_result_admission() {
        assert!(criterion_has_routed_mechanism("1.1", "axe-1-1"));
        assert!(!criterion_has_routed_mechanism("1.2", "axe-1-2"));
        assert!(criterion_has_routed_mechanism("1.2", "gapfix-1-2"));
        for criterion in ["5.1", "5.5", "8.1", "8.9", "9.4", "11.6", "11.11"] {
            let id = mechanism_id("gapfix", criterion);
            assert!(criterion_has_routed_mechanism(criterion, &id), "{id}");
        }
        assert!(criterion_has_routed_mechanism("5.4", "axe-5-4"));
        assert!(criterion_has_routed_mechanism("5.4", "gapfix-5-4"));

        let admitted = admit_routed_results(
            [
                (
                    "1.1".to_string(),
                    deterministic_result("1.1", CriterionStatus::Fail, "axe-core"),
                ),
                (
                    "1.2".to_string(),
                    deterministic_result("1.2", CriterionStatus::Fail, "axe-core"),
                ),
            ],
            "axe",
        );
        assert_eq!(admitted.len(), 1);
        assert!(admitted.contains_key("1.1"));

        let snippets = routed_gap_fix_snippets();
        assert!(snippets.contains_key("1.1"));
        assert!(snippets.contains_key("1.2"));
        assert!(
            snippets.contains_key("10.1"),
            "10.1 est routé depuis gapfix-10-1"
        );
        assert!(!snippets.contains_key("1.9"));
        assert!(criterion_has_routed_mechanism(
            "12.8",
            "probe-12-8-tab-order"
        ));
        assert!(criterion_has_routed_mechanism(
            "12.9",
            "probe-12-9-keyboard-trap"
        ));
    }

    #[test]
    fn browser_probes_are_skipped_when_their_criteria_are_out_of_scope() {
        assert!(!mechanism_is_routed_for_audit(
            AuditType::Rapide,
            "13.1",
            "probe-13-1-script-redirect"
        ));
        assert!(mechanism_is_routed_for_audit(
            AuditType::Complementaire,
            "13.1",
            "probe-13-1-script-redirect"
        ));
        assert!(!mechanism_is_routed_for_audit(
            AuditType::Complementaire,
            "13.2",
            "probe-13-2-popup-hook"
        ));
        assert!(criterion_has_routed_mechanism("13.7", "media-13-7-flash"));
    }

    #[test]
    fn transverse_target_budget_is_applied_per_page() {
        let pages: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|url| {
                let mut criterion = deterministic_result("1.1", CriterionStatus::Fail, "axe-core");
                criterion.violations.push(rgaa_core::Violation {
                    rule_id: "image-alt".into(),
                    impact: "serious".into(),
                    description: "Missing alt".into(),
                    nodes_affected: 40,
                    nodes: Vec::new(),
                    targets: (0..40)
                        .map(|index| {
                            Some(rgaa_core::ViolationTarget {
                                page_url: None,
                                selector: format!("img:nth-child({index})"),
                                html: None,
                            })
                        })
                        .collect(),
                });
                PageResult {
                    url: url.into(),
                    title: None,
                    criteria: vec![criterion],
                    compliance_rate: 0.0,
                    crawl_depth: 0,
                }
            })
            .collect();

        let targets = transverse_target_selectors_by_url(&pages, AuditType::Complet);
        assert_eq!(
            targets["a"].len(),
            rgaa_obscura::MAX_TRANSVERSE_TARGETS_PER_PAGE
        );
        assert_eq!(
            targets["b"].len(),
            rgaa_obscura::MAX_TRANSVERSE_TARGETS_PER_PAGE
        );
    }

    #[test]
    fn multi_page_audit_is_complete_only_when_every_page_passes_coverage_gate() {
        let complete = PageResult {
            url: "https://example.test/complete".into(),
            title: None,
            criteria: complete_prediction_set(),
            compliance_rate: 0.0,
            crawl_depth: 0,
        };
        let mut incomplete = complete.clone();
        incomplete.url = "https://example.test/incomplete".into();
        incomplete
            .criteria
            .iter_mut()
            .find(|result| result.criterion_id == "4.3")
            .expect("criterion 4.3 exists")
            .automated_verdict = None;

        let scope = rgaa_core::AuditType::Complet;
        assert!(pages_have_complete_automatic_coverage(
            std::slice::from_ref(&complete),
            scope
        ));
        assert!(pages_have_complete_automatic_coverage(
            &[complete.clone(), complete.clone()],
            scope
        ));
        assert!(!pages_have_complete_automatic_coverage(
            &[complete, incomplete],
            scope
        ));
        assert!(!pages_have_complete_automatic_coverage(&[], scope));
    }

    #[test]
    fn keyed_site_failure_preserves_model_pass_and_is_counted_as_deterministic() {
        let mut results = complete_prediction_set();
        let result = results
            .iter_mut()
            .find(|result| result.criterion_id == "12.1")
            .expect("criterion 12.1 exists");
        let site_failure = site_comparison::SiteCriterionObservation {
            criterion_id: "12.1",
            status: CriterionStatus::Fail,
            details: "one observed page lacks a navigation system".into(),
            sampled_pages: 2,
            failed_pages: 0,
            sample_complete: true,
        };

        record_site_comparison_evidence(result, &site_failure);

        assert_eq!(result.status, CriterionStatus::Fail);
        assert_eq!(result.verified_status, Some(CriterionStatus::Fail));
        assert_eq!(
            result.automated_verdict,
            Some(rgaa_core::AutomatedVerdict::Pass)
        );
        assert!(result.verdict_basis.contains(&VerdictBasis::Deterministic));
        assert!(result
            .considered_sources
            .contains(&"site-comparison".into()));
        assert!(result.tests.iter().any(|outcome| {
            outcome.test_key == "1"
                && outcome.source == "site-comparison"
                && outcome.status == CriterionStatus::Fail
        }));
        assert_eq!(
            rgaa_core::reduce_test_outcomes(&result.tests, &["1".to_string()]),
            Some(CriterionStatus::Fail)
        );
        assert!(
            validate_automatic_verdict_coverage(&results, rgaa_core::AuditType::Complet).is_ok()
        );
    }

    #[test]
    fn unkeyed_site_failure_for_multi_test_criterion_keeps_coverage_incomplete() {
        let mut results = complete_prediction_set();
        let result = results
            .iter_mut()
            .find(|result| result.criterion_id == "12.4")
            .expect("criterion 12.4 exists");
        let site_failure = site_comparison::SiteCriterionObservation {
            criterion_id: "12.4",
            status: CriterionStatus::Fail,
            details: "site-wide sitemap placement signatures differ".into(),
            sampled_pages: 2,
            failed_pages: 0,
            sample_complete: true,
        };

        record_site_comparison_evidence(result, &site_failure);

        assert_eq!(result.status, CriterionStatus::Fail);
        assert_eq!(
            result.automated_verdict,
            Some(rgaa_core::AutomatedVerdict::Pass)
        );
        assert!(!result
            .tests
            .iter()
            .any(|outcome| outcome.source == "site-comparison"));
        let error = validate_automatic_verdict_coverage(&results, rgaa_core::AuditType::Complet)
            .expect_err("an unkeyed site failure cannot be closed by model rows");
        assert!(error.missing_criterion_ids.contains(&"12.4".to_string()));
    }

    #[test]
    fn site_needs_review_does_not_block_an_existing_mechanism_failure() {
        let mut results = complete_prediction_set();
        let result = results
            .iter_mut()
            .find(|result| result.criterion_id == "12.4")
            .expect("criterion 12.4 exists");
        result.status = CriterionStatus::Fail;
        result.source = "gap-fix".into();
        result.considered_sources.push("gap-fix".into());
        let site_review = site_comparison::SiteCriterionObservation {
            criterion_id: "12.4",
            status: CriterionStatus::NeedsReview,
            details: "target relevance still requires review".into(),
            sampled_pages: 2,
            failed_pages: 0,
            sample_complete: true,
        };

        record_site_comparison_evidence(result, &site_review);

        assert_eq!(result.status, CriterionStatus::Fail);
        assert!(result
            .considered_sources
            .contains(&"site-comparison".into()));
        assert!(result
            .justification
            .as_deref()
            .is_some_and(|text| text.contains("Site-level comparison returned NeedsReview:")));
        assert!(
            validate_automatic_verdict_coverage(&results, rgaa_core::AuditType::Complet).is_ok()
        );
    }

    #[test]
    fn deterministic_na_updates_verified_status_without_replacing_model_prediction() {
        let mut result =
            deterministic_result("4.2", CriterionStatus::NeedsReview, "agent-estimate");
        result.automated_verdict = Some(rgaa_core::AutomatedVerdict::Fail);
        result.verdict_basis = vec![VerdictBasis::ModelEstimate];

        mark_deterministically_not_applicable(&mut result);

        assert_eq!(result.status, CriterionStatus::NotApplicable);
        assert_eq!(result.verified_status, Some(CriterionStatus::NotApplicable));
        assert_eq!(
            result.automated_verdict,
            Some(rgaa_core::AutomatedVerdict::Fail)
        );
        assert!(result.verdict_basis.contains(&VerdictBasis::Deterministic));
        assert_eq!(result.tests.len(), RgaaCatalog::tests("4.2").unwrap().len());
    }

    /// #797: a criterion never sent to the model still gets an automatic verdict,
    /// otherwise the coverage check would leave the audit incomplete.
    #[test]
    fn deterministic_na_fills_a_missing_automatic_verdict() {
        let mut result = deterministic_result("11.2", CriterionStatus::NotTested, "none");
        result.automated_verdict = None;

        mark_deterministically_not_applicable(&mut result);

        assert_eq!(
            result.automated_verdict,
            Some(rgaa_core::AutomatedVerdict::NotApplicable)
        );
    }

    #[test]
    fn deterministic_na_never_erases_a_failure_or_a_human_decision() {
        let mut failed = deterministic_result("1.2", CriterionStatus::Fail, "axe-core");
        mark_deterministically_not_applicable(&mut failed);
        assert_eq!(failed.status, CriterionStatus::Fail);
        assert_eq!(failed.verified_status, None);
        assert!(failed.tests.is_empty());

        let mut reviewed = deterministic_result("1.2", CriterionStatus::Pass, "manual");
        reviewed.verified_status = Some(CriterionStatus::Pass);
        reviewed.review_events.push(rgaa_core::ReviewEvent {
            status: CriterionStatus::Pass,
            author: "auditor".into(),
            reviewed_at: "2026-11-30T09:00:00Z".into(),
            reason: "field is labelled".into(),
            evidence: vec![rgaa_core::EvidenceRef::new("dom", "sha256:test")],
            qualification: None,
        });
        mark_deterministically_not_applicable(&mut reviewed);
        assert_eq!(reviewed.status, CriterionStatus::Pass);
        assert_eq!(reviewed.verified_status, Some(CriterionStatus::Pass));
    }

    #[test]
    fn model_estimates_never_close_a_complete_route() {
        let estimate = TestOutcome {
            test_key: "1".into(),
            status: CriterionStatus::Pass,
            source: "agent-estimate".into(),
            evidence: None,
        };
        assert!(!outcome_is_allowed(&estimate, CoverageLevel::Complete));
        // A partial route may record the estimate as an automatic verdict,
        // but aggregation still requires proof or a human decision.
        assert!(outcome_is_allowed(&estimate, CoverageLevel::Partial));
    }

    #[test]
    fn manual_and_unsupported_tests_do_not_require_automatic_evidence() {
        let manual = RgaaCriteria::all()
            .iter()
            .find(|criterion| criterion.classification == Classification::Manuel)
            .expect("a manual criterion exists");
        let human = EnginePlan::owned_by(PlanEngine::Human)
            .first()
            .copied()
            .expect("a human-owned criterion exists");
        // 1.3 is Holo-owned (not human-owned) yet every one of its test routes
        // has no mechanism: the route itself is the human-review decision.
        let unsupported = EnginePlan::route_test("1.3", "1")
            .filter(|route| route.requires_human_review())
            .map(|_| "1.3")
            .expect("1.3 has only human-review routes");

        let mut results = complete_prediction_set();
        for id in [manual.id, human, unsupported] {
            let result = results
                .iter_mut()
                .find(|result| result.criterion_id == id)
                .expect("criterion exists");
            result.automated_verdict = None;
            result.tests.clear();
        }

        validate_automatic_verdict_coverage(&results, AuditType::Complet)
            .expect("human-owned routes need no automatic evidence");
    }

    #[test]
    fn failed_persistence_turns_a_successful_audit_into_a_failure() {
        let failed =
            outcome_after_persistence("https://example.test", Ok(42), Some(Err("disk full")));
        assert_eq!(
            failed,
            Err("failed to save audit for https://example.test: disk full".into())
        );
        assert_eq!(
            outcome_after_persistence("u", Ok(42), None::<Result<(), &str>>),
            Ok(42)
        );
        assert_eq!(
            outcome_after_persistence("u", Ok(42), Some(Ok::<(), &str>(()))),
            Ok(42)
        );
        assert_eq!(
            outcome_after_persistence::<i32, &str>(
                "u",
                Err("boom".to_owned()),
                None::<Result<(), &str>>,
            ),
            Err("boom".to_owned())
        );
    }

    #[test]
    fn site_state_is_incomplete_until_every_applicable_test_is_decided() {
        let mut reviewed =
            deterministic_result("1.2", CriterionStatus::NeedsReview, "agent-estimate");
        reviewed.verified_status = Some(CriterionStatus::Pass);
        reviewed.review_required = true;
        reviewed.review_events.push(rgaa_core::ReviewEvent {
            status: CriterionStatus::Pass,
            author: "auditor".into(),
            reviewed_at: "2026-11-30T09:00:00Z".into(),
            reason: "test performed".into(),
            evidence: vec![rgaa_core::EvidenceRef::new("dom", "sha256:review")],
            qualification: None,
        });
        reviewed.automated_verdict = Some(rgaa_core::AutomatedVerdict::Fail);
        let mut pages = vec![PageResult {
            url: "https://example.test".into(),
            title: None,
            criteria: vec![
                {
                    let mut result = deterministic_result("1.1", CriterionStatus::Pass, "axe-core");
                    result
                        .evidence
                        .push(rgaa_core::EvidenceRef::new("test", "sha256:pass"));
                    result
                },
                reviewed,
            ],
            compliance_rate: 100.0,
            crawl_depth: 0,
        }];
        let (rate, _, state) = aggregate_site_compliance(&pages);
        assert_eq!(rate, 100.0, "the human-reviewed 1.2 is counted as C");
        assert_eq!(state, "incomplet", "1.1 has no proof for its tests");

        pages[0].criteria[0].tests = RgaaCatalog::tests("1.1")
            .map(|tests| {
                tests
                    .keys()
                    .map(|key| TestOutcome {
                        test_key: key.clone(),
                        status: CriterionStatus::Pass,
                        source: "axe-core".into(),
                        evidence: Some("sha256:test".into()),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (_, _, state) = aggregate_site_compliance(&pages);
        assert_eq!(
            state, "totale",
            "human decision plus deterministic proof closes the site"
        );
        assert_eq!(
            pages[0].criteria[1].automated_verdict,
            Some(rgaa_core::AutomatedVerdict::Fail),
            "reviewing a criterion must not rewrite the automatic prediction"
        );
    }

    #[test]
    fn unresolved_review_keeps_a_site_incomplete_at_one_hundred_percent() {
        let mut automatic = deterministic_result("1.1", CriterionStatus::Pass, "axe-core");
        automatic.evidence = vec![rgaa_core::EvidenceRef::new("test", "sha256:pass")];
        let pages = vec![PageResult {
            url: "https://example.test".into(),
            title: None,
            criteria: vec![
                automatic,
                deterministic_result("1.2", CriterionStatus::NeedsReview, "agent-estimate"),
            ],
            compliance_rate: 100.0,
            crawl_depth: 0,
        }];
        let (rate, _, state) = aggregate_site_compliance(&pages);
        assert_eq!(rate, 100.0);
        assert_eq!(
            state, "incomplet",
            "an unresolved 1.2 blocks the legal state"
        );
    }

    #[test]
    fn human_reviewed_failure_counts_in_global_rate() {
        let mut automatic = deterministic_result("1.1", CriterionStatus::Pass, "axe-core");
        automatic.evidence = vec![rgaa_core::EvidenceRef::new("dom", "sha256:auto")];
        let mut manual = deterministic_result("1.2", CriterionStatus::Fail, "manual");
        manual.classification = Classification::Manuel;
        manual.review_required = true;
        manual.review_events.push(rgaa_core::ReviewEvent {
            status: CriterionStatus::Fail,
            author: "auditor".into(),
            reviewed_at: "2026-11-30T09:00:00Z".into(),
            reason: "alternative missing".into(),
            evidence: vec![rgaa_core::EvidenceRef::new("dom", "sha256:manual")],
            qualification: None,
        });
        let page = PageResult {
            url: "https://example.test".into(),
            title: None,
            criteria: vec![automatic, manual],
            compliance_rate: 0.0,
            crawl_depth: 0,
        };
        let pages = [page];
        let (rate, _, _) = aggregate_site_compliance(&pages);
        assert_eq!(rate, 50.0);
        assert!(!audit_scope_is_complete(&pages, AuditType::Complet));
    }

    #[test]
    fn valid_human_review_closes_automated_tests_that_remain_unresolved() {
        let mut criteria = complete_decision_set();
        {
            let reviewed = criteria
                .iter_mut()
                .find(|result| result.criterion_id == "1.2")
                .expect("criterion 1.2 exists");
            reviewed.automated_verdict = None;
            for outcome in &mut reviewed.tests {
                outcome.status = CriterionStatus::NeedsReview;
                outcome.evidence = None;
            }
        }
        let pages = [PageResult {
            url: "https://example.test".into(),
            title: None,
            criteria: criteria.clone(),
            compliance_rate: 100.0,
            crawl_depth: 0,
        }];
        assert!(!audit_scope_is_complete(&pages, AuditType::Complet));

        criteria
            .iter_mut()
            .find(|result| result.criterion_id == "1.2")
            .expect("criterion 1.2 exists")
            .review_events
            .push(rgaa_core::ReviewEvent {
                status: CriterionStatus::Pass,
                author: "auditor".into(),
                reviewed_at: "2026-11-30T11:00:00Z".into(),
                reason: "manual review resolves the remaining checks".into(),
                evidence: vec![rgaa_core::EvidenceRef::new("dom", "sha256:reviewed")],
                qualification: None,
            });
        let pages = [PageResult {
            url: "https://example.test".into(),
            title: None,
            criteria,
            compliance_rate: 100.0,
            crawl_depth: 0,
        }];
        assert!(audit_scope_is_complete(&pages, AuditType::Complet));
    }

    #[test]
    fn human_owned_not_applicable_requires_a_human_review_event() {
        let mut criteria = complete_decision_set();
        {
            let human = criteria
                .iter_mut()
                .find(|result| result.criterion_id == "4.2")
                .expect("criterion 4.2 exists");
            human.status = CriterionStatus::Fail;
            human.review_events.clear();
            assert!(
                criterion_has_decision(human),
                "a verified failure remains a decision"
            );
            human.status = CriterionStatus::NotApplicable;
        }
        let pages = [PageResult {
            url: "https://example.test".into(),
            title: None,
            criteria: criteria.clone(),
            compliance_rate: 100.0,
            crawl_depth: 0,
        }];
        assert!(!audit_scope_is_complete(&pages, AuditType::Complet));

        criteria
            .iter_mut()
            .find(|result| result.criterion_id == "4.2")
            .expect("criterion 4.2 exists")
            .review_events
            .push(rgaa_core::ReviewEvent {
                status: CriterionStatus::NotApplicable,
                author: "auditor".into(),
                reviewed_at: "2026-11-30T11:00:00Z".into(),
                reason: "confirmed not applicable".into(),
                evidence: vec![rgaa_core::EvidenceRef::new("dom", "sha256:reviewed")],
                qualification: None,
            });
        let pages = [PageResult {
            url: "https://example.test".into(),
            title: None,
            criteria,
            compliance_rate: 100.0,
            crawl_depth: 0,
        }];
        assert!(audit_scope_is_complete(&pages, AuditType::Complet));
    }

    #[test]
    fn reviewed_transverse_reference_completes_source_page_and_sparse_virtual_page() {
        let mut criteria = complete_decision_set();
        let mut transverse_criterion = criteria
            .iter()
            .find(|criterion| criterion.criterion_id == "1.1")
            .expect("criterion 1.1 exists")
            .clone();
        let mut pending_transverse = transverse_criterion.clone();
        pending_transverse.status = CriterionStatus::NeedsReview;
        pending_transverse.review_required = true;
        pending_transverse.review_events.clear();
        let pending_page = PageResult {
            url: rgaa_core::TRANSVERSE_PAGE_URL.into(),
            title: None,
            criteria: vec![pending_transverse],
            compliance_rate: 0.0,
            crawl_depth: 0,
        };
        let complete_source = PageResult {
            url: "https://example.test".into(),
            title: None,
            criteria: criteria.clone(),
            compliance_rate: 100.0,
            crawl_depth: 0,
        };
        assert!(!audit_scope_is_complete(
            &[complete_source.clone(), pending_page],
            AuditType::Complet
        ));
        transverse_criterion.review_required = false;
        transverse_criterion
            .review_events
            .push(rgaa_core::ReviewEvent {
                status: CriterionStatus::Pass,
                author: "auditor".into(),
                reviewed_at: "2026-12-03T10:00:00Z".into(),
                reason: "shared header reviewed".into(),
                evidence: vec![rgaa_core::EvidenceRef::new("dom", "sha256:header")],
                qualification: None,
            });
        let reference = criteria
            .iter_mut()
            .find(|criterion| criterion.criterion_id == "1.1")
            .expect("criterion 1.1 exists");
        reference.status = CriterionStatus::NeedsReview;
        reference.source = rgaa_core::TRANSVERSE_REFERENCE_SOURCE.into();
        reference.automated_verdict = None;
        reference.verdict_basis.clear();
        reference.evidence.clear();
        reference.tests.clear();
        reference.review_required = false;
        reference.review_events.clear();

        let source = PageResult {
            url: "https://example.test".into(),
            title: None,
            criteria,
            compliance_rate: 100.0,
            crawl_depth: 0,
        };
        let transverse = PageResult {
            url: rgaa_core::TRANSVERSE_PAGE_URL.into(),
            title: None,
            criteria: vec![transverse_criterion],
            compliance_rate: 100.0,
            crawl_depth: 0,
        };
        assert!(!audit_scope_is_complete(
            std::slice::from_ref(&source),
            AuditType::Complet
        ));
        assert!(audit_scope_is_complete(
            &[source, transverse],
            AuditType::Complet
        ));
    }

    #[test]
    fn incomplete_transverse_contexts_disable_exclusions() {
        let urls = vec![
            "https://example.test/a".to_owned(),
            "https://example.test/b".to_owned(),
        ];
        let valid = serde_json::json!({"transverse_landmarks": []});
        assert!(!transverse_contexts_complete(
            &urls,
            &HashMap::from([(urls[0].clone(), valid.clone())])
        ));
        assert!(!transverse_contexts_complete(
            &urls,
            &HashMap::from([
                (urls[0].clone(), valid),
                (
                    urls[1].clone(),
                    serde_json::json!({"transverse_landmarks": "broken"})
                ),
            ])
        ));
    }

    #[test]
    fn raw_and_rendered_observation_cites_page_and_fields_deterministically() {
        let page = rgaa_spider::PageSummary {
            url: "https://example.test/a".into(),
            html: "<title>T</title><main>texte</main>".into(),
            links: vec![],
            status_code: 200,
            truncated: false,
            headers: Default::default(),
            redirected_to: None,
        };
        let rendered = serde_json::json!({
            "title": "T",
            "headings": [{"level": 1, "text": "Ajout JS"}],
            "main_text": "texte",
            "jsonld": [{"text": "{\"@type\":\"Organization\"}", "truncated": false}]
        });
        let observe = |truncated: bool| {
            let mut page = page.clone();
            page.truncated = truncated;
            let mut observation = seo_content_observation(&page.url, Some(&rendered));
            compare_raw_and_rendered(&mut observation, Some(&page));
            observation
        };
        let (a, b) = (observe(false), observe(false));
        assert_eq!(a.subject_url, "https://example.test/a");
        assert_eq!(a.detail, b.detail);
        assert_eq!(a.state, rgaa_core::DomainObservationState::Observed);
        assert_eq!(
            a.detail["html_comparison"]["fields"][1]["state"],
            "rendu_seulement"
        );
        assert_eq!(a.detail["json_ld"]["types"][0], "Organization");

        let tronque = observe(true);
        assert_eq!(
            tronque.state,
            rgaa_core::DomainObservationState::NeedsReview
        );
        assert!(!tronque.complete);
    }
}

/// #31 — le remplissage de pré-scan de `CrawlConfig` atteint la phase axe de l'orchestrateur.
/// Sans clé ni réseau : fixtures en loopback, Obscura et axe embarqué, aucun agent.
#[cfg(test)]
mod prescan_fill_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    const PAGES: &[(&str, &str)] = &[
        (
            "/for-id.html",
            r#"<label for="nom">Nom</label><input id="nom" type="text">"#,
        ),
        ("/unlabeled.html", r#"<input id="nom" type="text">"#),
    ];

    fn serve() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let path = request.split_whitespace().nth(1).unwrap_or("/");
                let response = match PAGES.iter().find(|(p, _)| *p == path) {
                    Some((_, body)) => {
                        let html = format!(
                            "<!doctype html><html lang=\"fr\"><head><title>t</title></head>\
                             <body><main>{body}</main></body></html>"
                        );
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                             Content-Length: {}\r\nConnection: close\r\n\r\n{html}",
                            html.len()
                        )
                    }
                    None => {
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_string()
                    }
                };
                let _ = stream.write_all(response.as_bytes());
            }
        });
        port
    }

    fn label_findings(axe_json: &str) -> usize {
        let value: serde_json::Value = serde_json::from_str(axe_json).expect("axe JSON");
        let violations = value.get("violations").unwrap_or(&value);
        violations
            .as_array()
            .expect("violations array")
            .iter()
            .filter(|violation| violation["id"] == "label")
            .count()
    }

    #[tokio::test]
    async fn crawl_config_pre_scan_fill_reaches_the_axe_phase_and_keeps_label_findings() {
        if !rgaa_test_corpus::e2e::enabled("prescan_fill_tests") {
            return;
        }
        rgaa_test_corpus::e2e::allow_private_network();
        let port = serve();
        let mut bridge = ObscuraBridge::from_env()
            .with_ephemeral_port()
            .expect("port CDP libre");
        bridge.start_server().await.expect("serveur Obscura");
        let bridge = Arc::new(bridge);

        let fill = |selector: &str| CrawlConfig {
            pre_scan_actions: vec![rgaa_obscura::PreScanAction::Fill {
                selector: selector.into(),
                value: "Ada \"Lovelace\"".into(),
            }],
            ..CrawlConfig::default()
        };
        let findings = |page: &'static str, config: CrawlConfig| {
            let bridge = Arc::clone(&bridge);
            async move {
                let url = format!("http://127.0.0.1:{port}/{page}.html");
                let json = run_axe_phase(bridge, &url, &HashMap::new(), &config)
                    .await
                    .unwrap_or_else(|error| panic!("{page} : phase axe en échec : {error}"));
                label_findings(&json)
            }
        };

        assert_eq!(
            findings("for-id", fill("#nom")).await,
            0,
            "for/id + fill ne doit pas lever de finding label"
        );
        // Témoin négatif : le même remplissage sur un champ sans étiquette lève `label`.
        assert!(
            findings("unlabeled", fill("#nom")).await > 0,
            "le témoin sans étiquette doit lever un finding label"
        );
        // Preuve que l'action est bien exécutée : un sélecteur absent fait échouer la page,
        // il n'est pas ignoré en silence.
        let missing = run_axe_phase(
            Arc::clone(&bridge),
            &format!("http://127.0.0.1:{port}/for-id.html"),
            &HashMap::new(),
            &fill("#absent"),
        )
        .await;
        assert!(missing.is_err(), "un remplissage sans cible doit échouer");
    }
}
