use crate::config::AgentConfig;
use crate::criteria_defs::VISUAL_CRITERIA;
use crate::error::AgentError;
use crate::metrics::CallMetrics;
use crate::prompts::{page_discovery_preamble, PromptBuilder};
use crate::ratelimit::{ModelTier, Ratelimiter};
use crate::verify::{
    map_automatic_response, map_verdict, skipped_automatic_results, unresolved_automatic_results,
};
use rgaa_core::{
    Classification, Criterion, CriterionResult, CriterionStatus, LlmProvenance, ResponseFormat,
};
use rgaa_holo::{HoloClient, HoloResponse, PageContext};
use rgaa_spider::SpiderTool;
use rig_agent::agent::{Agent, AgentBuilder};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Consecutive LLM call failures (across the whole shared agent, not just
/// one audit) before the circuit breaker trips and further calls fail loud
/// instead of being attempted.
const CIRCUIT_BREAKER_THRESHOLD: u32 = 5;

/// How long the breaker stays open before letting a single trial call
/// through again (half-open). A transient blip (an API-side 404, a dropped
/// connection, a local backend hiccup) shouldn't permanently fail the rest
/// of a multi-hour audit — only a trial call that *also* fails re-opens it
/// for another cooldown window.
const CIRCUIT_BREAKER_COOLDOWN: Duration = Duration::from_secs(60);

/// Picks the model tier for `criterion_id`: criteria that need visual
/// understanding (see [`VISUAL_CRITERIA`]) route to the reasoning tier,
/// everything else to the cheaper tactical tier.
fn tier_for(criterion_id: &str) -> ModelTier {
    if VISUAL_CRITERIA.contains(&criterion_id) {
        ModelTier::Reasoning
    } else {
        ModelTier::Tactical
    }
}

fn batches_by_tier(criteria: &[Criterion]) -> Vec<(Vec<Criterion>, ModelTier)> {
    let (tactical, reasoning): (Vec<_>, Vec<_>) = criteria
        .iter()
        .cloned()
        .partition(|criterion| tier_for(criterion.id) == ModelTier::Tactical);
    let mut tactical = tactical.chunks(BATCH_SIZE);
    let mut reasoning = reasoning.chunks(BATCH_SIZE);
    let mut batches = Vec::new();
    loop {
        match (tactical.next(), reasoning.next()) {
            (None, None) => break,
            (tactical, reasoning) => {
                if let Some(batch) = tactical {
                    batches.push((batch.to_vec(), ModelTier::Tactical));
                }
                if let Some(batch) = reasoning {
                    batches.push((batch.to_vec(), ModelTier::Reasoning));
                }
            }
        }
    }
    batches
}

fn failed_batch(results: &HashMap<String, CriterionResult>) -> bool {
    results
        .values()
        .all(|result| result.automated_verdict.is_none())
}

/// Batch evaluation response from the LLM
#[derive(Deserialize, Debug, Clone)]
struct BatchEvaluationResponse {
    /// Echoed back by the model — the batch prompt asks for it explicitly.
    /// Results are matched on this, never on array position: a model that
    /// reorders or omits an element would otherwise have its verdict recorded
    /// against a different RGAA criterion.
    #[serde(default)]
    criterion_id: String,
    verdict: String,
    confidence: f64,
    justification: String,
}

/// Maps one batch reply onto exactly the requested criteria. Missing or
/// duplicated IDs are unresolved; they must never trigger another Holo call.
fn map_batch_responses(
    criteria: &[Criterion],
    responses: &[BatchEvaluationResponse],
) -> HashMap<String, CriterionResult> {
    let requested: std::collections::HashSet<&str> =
        criteria.iter().map(|criterion| criterion.id).collect();
    let mut by_id: HashMap<&str, &BatchEvaluationResponse> = HashMap::new();
    let mut duplicated = std::collections::HashSet::new();

    for response in responses {
        let id = response.criterion_id.trim();
        if !requested.contains(id) {
            continue;
        }
        if by_id.insert(id, response).is_some() {
            duplicated.insert(id);
        }
    }

    let mut results = HashMap::with_capacity(criteria.len());
    for criterion in criteria {
        let response = by_id
            .get(criterion.id)
            .copied()
            .filter(|_| !duplicated.contains(criterion.id));
        let result = if let Some(response) = response {
            let verdict = map_verdict(&HoloResponse {
                verdict: response.verdict.clone(),
                confidence: response.confidence,
                justification: response.justification.clone(),
            });
            CriterionResult {
                criterion_id: criterion.id.to_string(),
                title: criterion.title.to_string(),
                classification: criterion.classification,
                status: verdict,
                violations: vec![],
                confidence: None,
                raw_confidence: Some(response.confidence),
                justification: Some(response.justification.clone()),
                source: "agent-batch".to_string(),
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
        } else {
            CriterionResult {
                criterion_id: criterion.id.to_string(),
                title: criterion.title.to_string(),
                classification: criterion.classification,
                status: CriterionStatus::NeedsReview,
                violations: vec![],
                confidence: None,
                raw_confidence: None,
                justification: Some(
                    "Holo batch response has no unique answer for this criterion".to_string(),
                ),
                source: "agent-batch-incomplete".to_string(),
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
        };
        results.insert(criterion.id.to_string(), result);
    }
    results
}

fn unresolved_batch_results(
    criteria: &[Criterion],
    reason: &str,
) -> HashMap<String, CriterionResult> {
    criteria
        .iter()
        .map(|criterion| {
            (
                criterion.id.to_string(),
                CriterionResult {
                    criterion_id: criterion.id.to_string(),
                    title: criterion.title.to_string(),
                    classification: criterion.classification,
                    status: CriterionStatus::NotTested,
                    violations: vec![],
                    confidence: None,
                    raw_confidence: None,
                    justification: Some(reason.to_string()),
                    source: "agent-error".to_string(),
                    citations: vec![],
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: Vec::new(),
                    evidence: Vec::new(),
                    confidence_calibration_version: None,
                    review_required: true,
                    review_reason: Some("llm_unavailable".to_string()),
                    verified_status: None,
                    review_events: Vec::new(),
                },
            )
        })
        .collect()
}

/// Extracts the outermost JSON array from `text`.
///
/// Models routinely wrap the array in a ```json fence or a sentence of prose,
/// which makes a bare `serde_json::from_str` on the whole reply fail.
fn extract_json_array(text: &str) -> Option<&str> {
    let start = text.find('[')?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (offset, c) in text[start..].char_indices() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[start..=start + offset]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Number of criteria to evaluate per batch LLM call.
/// Default: 5 (balances prompt size vs. number of API calls).
const BATCH_SIZE: usize = 5;
/// Criteria in the RGAA 4.1.2 catalog; a test pins it to `RgaaCriteria::all()`.
const CATALOG_CRITERIA: usize = 106;
/// Model tiers [`batches_by_tier`] chunks apart.
const MODEL_TIERS: usize = 2;
/// Completions one page may spend. Each tier chunks on its own, so each adds at
/// most one partial batch: a page holding the whole catalog needs at most
/// `sum(ceil(n_tier / BATCH_SIZE)) <= (N + tiers * (BATCH_SIZE - 1)) / BATCH_SIZE`
/// completions (22 for 106 criteria). The cap stays, at exactly that bound.
const MAX_COMPLETIONS_PER_PAGE: usize =
    (CATALOG_CRITERIA + MODEL_TIERS * (BATCH_SIZE - 1)) / BATCH_SIZE;

/// Shared completion counter for one multi-page audit.
///
/// The audit cap is proportional to the pages audited: `pages *
/// MAX_COMPLETIONS_PER_PAGE`, so an audit in which every page stays within its
/// own cap is never cut by the audit cap (a fixed 70 cut a 4th full page).
#[derive(Clone)]
pub struct AuditEstimateBudget {
    calls: Arc<Mutex<usize>>,
    audit_cap: usize,
}

impl Default for AuditEstimateBudget {
    fn default() -> Self {
        Self::new()
    }
}

impl AuditEstimateBudget {
    /// Creates a completion budget for a single-page audit.
    #[must_use]
    pub fn new() -> Self {
        Self::for_pages(1)
    }

    /// Creates a budget sized for an audit of `pages` pages (at least one).
    #[must_use]
    pub fn for_pages(pages: usize) -> Self {
        Self::with_audit_cap(pages.max(1) * MAX_COMPLETIONS_PER_PAGE)
    }

    /// As [`Self::for_pages`], with an explicit audit cap — to exercise the cap.
    #[must_use]
    pub fn with_audit_cap(audit_cap: usize) -> Self {
        Self {
            calls: Arc::default(),
            audit_cap,
        }
    }

    /// Creates a page counter that also draws from this audit's shared cap.
    #[must_use]
    pub fn page(&self) -> PageEstimateBudget {
        PageEstimateBudget {
            page_calls: Arc::new(Mutex::new(0)),
            page_cap: MAX_COMPLETIONS_PER_PAGE,
            audit_calls: Arc::clone(&self.calls),
            audit_cap: self.audit_cap,
        }
    }

    /// As [`Self::page`], with a lower per-page cap — to exercise the cap.
    #[must_use]
    pub fn page_with_cap(&self, page_cap: usize) -> PageEstimateBudget {
        PageEstimateBudget {
            page_cap,
            ..self.page()
        }
    }
}

/// Completion budget for one page within an audit.
#[derive(Clone)]
pub struct PageEstimateBudget {
    page_calls: Arc<Mutex<usize>>,
    page_cap: usize,
    audit_calls: Arc<Mutex<usize>>,
    audit_cap: usize,
}

impl PageEstimateBudget {
    fn try_reserve_completion(&self) -> bool {
        let mut page_calls = self.page_calls.lock().unwrap_or_else(|e| e.into_inner());
        if *page_calls >= self.page_cap {
            return false;
        }
        let mut audit_calls = self.audit_calls.lock().unwrap_or_else(|e| e.into_inner());
        if *audit_calls >= self.audit_cap {
            return false;
        }
        *page_calls += 1;
        *audit_calls += 1;
        true
    }
}

/// RGAA agentic evaluator for IA-assistée criteria.
///
/// Holds one agent per [`ModelTier`] — the tactical tier for most criteria,
/// the reasoning tier for the visual/hard ones [`tier_for`] routes there —
/// each on the model its `RGAA_LLM_MODEL_TACTICAL` / `RGAA_LLM_MODEL_REASONING`
/// variable names, both against the provider resolved by
/// [`rgaa_core::LlmSettings`]. When neither tier is overridden the two
/// agents run the same model, which is the single-model setup this used to
/// hardcode. Token-bucket rate limiting is applied per tier. Conversation
/// memory and vector retrieval are available via [`LanceDbMemory`] and
/// [`LanceDbVectorStore`] but are not yet integrated into the evaluation path.
#[derive(Clone)]
pub struct RgaaAgent {
    mode: rgaa_core::LlmMode,
    /// Agent for [`ModelTier::Tactical`].
    tactical: Agent,
    /// Agent for [`ModelTier::Reasoning`]; the same model as `tactical`
    /// unless the operator set a reasoning-specific one.
    reasoning: Agent,
    /// As `tactical` / `reasoning`, but carrying the configured
    /// `response_format` — for the single-criterion prompt, whose reply is one
    /// verdict object. The batch prompt answers with an array, which these
    /// agents' schema would forbid, so it stays on `tactical` / `reasoning`.
    single_tactical: Agent,
    single_reasoning: Agent,
    /// One-shot agents for automatic estimates. The page context is already
    /// supplied in the prompt, so these agents must not start a second crawl.
    automatic_tactical: Agent,
    automatic_reasoning: Agent,
    /// What a tactical-tier call records as having run with. Captured at
    /// build time from the same [`AgentConfig::params`] the agents were
    /// built from, so it cannot drift from what is on the wire.
    provenance_tactical: LlmProvenance,
    /// As `provenance_tactical`, for the reasoning tier.
    provenance_reasoning: LlmProvenance,
    rate_limiter: Arc<Ratelimiter>,
    agent_concurrency: usize,
    /// Shared across every clone (and every concurrent task spawned from
    /// `run_ia_assiste`/`run_partially_automatable`) so a real outage trips
    /// the breaker for the whole audit, not just one task's local retries.
    consecutive_failures: Arc<AtomicU32>,
    /// When the breaker last tripped (or last re-tripped on a failed
    /// half-open trial); `None` while closed. Gates the half-open retry in
    /// [`Self::breaker_open`].
    tripped_at: Arc<Mutex<Option<Instant>>>,
}

impl RgaaAgent {
    /// Estimate every supplied criterion, including human routes, in bounded batches.
    ///
    /// Borrows the input and renders page context once. Transport failures and
    /// invalid responses return unresolved entries for every affected ID; model
    /// predictions remain separate from verified verdicts and raw confidence
    /// remains uncalibrated. Prior results provide context, never default verdicts.
    #[tracing::instrument(skip_all, fields(criteria_count = criteria.len()))]
    pub async fn run_automatic_estimates(
        &self,
        criteria: &[Criterion],
        page_context: &PageContext,
        prior_results: &[CriterionResult],
    ) -> HashMap<String, CriterionResult> {
        self.run_automatic_estimates_with_budget(
            criteria,
            page_context,
            prior_results,
            AuditEstimateBudget::new().page(),
        )
        .await
    }

    /// Like [`Self::run_automatic_estimates`], while sharing per-page and
    /// per-audit completion limits with the other pages in the same audit.
    pub async fn run_automatic_estimates_with_budget(
        &self,
        criteria: &[Criterion],
        page_context: &PageContext,
        prior_results: &[CriterionResult],
        budget: PageEstimateBudget,
    ) -> HashMap<String, CriterionResult> {
        use futures::stream::{self, StreamExt};
        let rendered = Arc::new(PromptBuilder::render_context(page_context));
        let prior_results = Arc::new(prior_results.to_vec());
        let batches = batches_by_tier(criteria);
        let outcome = stream::iter(batches)
            .map(|(batch, tier)| {
                let rendered = Arc::clone(&rendered);
                let prior_results = Arc::clone(&prior_results);
                let budget = budget.clone();
                async move {
                    let ids = batch
                        .iter()
                        .map(|criterion| criterion.id)
                        .collect::<Vec<_>>()
                        .join(",");
                    if self.breaker_open() {
                        let results = skipped_automatic_results(&batch, "automatic estimate circuit breaker is open");
                        return (results, CallMetrics::default(), true);
                    }
                    let prompt = PromptBuilder::build_automatic_from_rendered(&batch, &rendered, &prior_results);
                    self.rate_limiter.acquire(tier).await;
                    if !budget.try_reserve_completion() {
                        // Never a silent drop: each criterion comes back as a
                        // skipped needs-review result, and the log names them.
                        tracing::warn!(criteria = %ids, page_cap = budget.page_cap, audit_cap = budget.audit_cap, "completion cap reached: criteria not sent to the model");
                        let reason = format!(
                            "completion cap reached (page cap {}, audit cap {}): criterion not sent to the model",
                            budget.page_cap, budget.audit_cap
                        );
                        let results = skipped_automatic_results(&batch, &reason);
                        return (results, CallMetrics::default(), true);
                    }
                    let (reply, metrics) = self.prompt_automatic_measured(tier, &prompt, &ids).await;
                    let results = match reply {
                        Ok(response) => {
                            self.record_success();
                            // Same contract as the batch path below: models wrap
                            // the array in a ```json fence or a line of prose, so
                            // parse the extracted array first and fall back to the
                            // raw reply. Without this a fenced reply fails the
                            // whole batch on ordinary provider output, not only
                            // on an outage, and every criterion in it becomes
                            // agent-estimate-incomplete with no verdict.
                            let json = extract_json_array(&response).unwrap_or(&response);
                            map_automatic_response(&batch, json)
                        }
                        Err(error) => {
                            self.record_failure();
                            tracing::warn!(criteria = %ids, error = %error, "automatic estimate failed");
                            unresolved_automatic_results(&batch, "automatic estimate provider call failed")
                        }
                    };
                    let failed = failed_batch(&results);
                    (results, metrics, failed)
                }
            })
            .buffer_unordered(self.agent_concurrency)
            .fold(
                (HashMap::with_capacity(criteria.len()), CallMetrics::default(), 0usize, 0usize),
                |(mut results, total, batches, failed_batches), (batch, metrics, failed)| async move {
                    results.extend(batch);
                    (results, total.saturating_add(metrics), batches + 1, failed_batches + usize::from(failed))
                },
            )
            .await;
        let (results, total, batches, failed_batches) = outcome;
        total.emit_page_summary(criteria.len(), batches, failed_batches);
        results
    }

    /// Builds the agent and rate limiter.
    ///
    /// # Errors
    /// Returns [`AgentError`] if the OpenAI-compatible client or the rate
    /// limiter fails to initialize.
    #[tracing::instrument(skip_all)]
    pub async fn new(config: &AgentConfig) -> Result<Self, AgentError> {
        if config.agent_concurrency == 0 {
            return Err(AgentError::Config("agent_concurrency must be > 0".into()));
        }
        // 1. One OpenAI-compatible client for the configured provider —
        //    MyIA, OpenAI, Groq, a local Ollama, anything in
        //    `rgaa_core::PROVIDERS`. Both tiers share it: they differ by
        //    model, not by endpoint.
        let client = rig_core::providers::openai::OpenAIConfig::new(config.api_key.clone())
            .with_base_url(&config.base_url)
            .with_route(rig_core::providers::openai::Route::Chat)
            .connect(config.http_client()?.clone());

        // 2. Create rate limiter from config (tactical/reasoning RPM)
        let rate_limiter = Arc::new(Ratelimiter::new(config.tactical_rpm, config.reasoning_rpm));

        // 3. Build one agent per tier. When both tiers resolve to the same
        //    model this builds the same agent twice, which is cheap — no
        //    request is issued until `prompt`.
        //
        //    A rig agent carries one fixed body for every prompt it serves,
        //    and `evaluate_batch` answers with an *array* of verdicts while
        //    `evaluate_criterion` answers with one verdict object. So
        //    `response_format` goes only on the separate `single_*` agents
        //    below; the batch agents get the body without it. The thinking
        //    switches and the sampling parameters have no such conflict and
        //    are sent identically by every agent.
        let params = config.params;
        let extra_body = params.extra_body_without_response_format();
        let single_extra_body = params.extra_body();
        let build_agent = |model: &str, extra_body: &serde_json::Map<String, serde_json::Value>| {
            let mut builder = AgentBuilder::new(client.completion(model));
            // Temperature and top_p are alternative sampling controls.
            if params.top_p.is_none() {
                builder = builder.temperature(params.temperature);
            }
            builder = builder.max_tokens(u64::from(params.max_tokens));
            if !extra_body.is_empty() {
                builder = builder.additional_params(serde_json::Value::Object(extra_body.clone()));
            }
            builder
                .preamble(
                    "You are an RGAA accessibility expert. Evaluate criteria and provide verdicts.",
                )
                .append_preamble(&page_discovery_preamble())
                .tool(SpiderTool::new())
                // Without this, rig-agent's implicit budget is a single model
                // call (see rig-agent's `default_max_turns` docs); a model that
                // reaches for `crawl_site` instead of answering directly then
                // has no turn left to read the tool result and produce a
                // verdict, and fails with MaxTurnsError. Use the configured
                // budget so models that need more than one tool round can still
                // return an evidence-based verdict.
                .default_max_turns(config.max_turns)
                .build()
        };
        let build_automatic_agent = |model: &str| {
            let mut builder = AgentBuilder::new(client.completion(model));
            if params.top_p.is_none() {
                builder = builder.temperature(params.temperature);
            }
            builder = builder.max_tokens(u64::from(params.max_tokens));
            if !extra_body.is_empty() {
                builder = builder.additional_params(serde_json::Value::Object(extra_body.clone()));
            }
            builder
                .preamble(
                    "You are an RGAA accessibility expert. Evaluate only the supplied page evidence and criteria. Do not browse or crawl; return the requested JSON verdicts.",
                )
                .default_max_turns(1)
                .build()
        };

        // `response_format` is the configured value: it constrains the
        // single-criterion calls; batch calls send none (see above).
        let provenance_tactical = config.provenance(config.model_tactical());
        let provenance_reasoning = config.provenance(config.model_reasoning());

        tracing::info!(
            provider = %config.provider,
            base_url = %config.base_url,
            model_tactical = %config.model_tactical(),
            model_reasoning = %config.model_reasoning(),
            temperature = ?params.top_p.is_none().then_some(params.temperature),
            max_tokens = params.max_tokens,
            enable_thinking = ?params.enable_thinking,
            tactical_rpm = config.tactical_rpm,
            reasoning_rpm = config.reasoning_rpm,
            agent_concurrency = config.agent_concurrency,
            "LLM route configured"
        );
        if params.response_format != ResponseFormat::None {
            tracing::info!(
                response_format = params.response_format.as_str(),
                "response_format applies to single-criterion calls; \
                 batch prompts answer with an array and send none"
            );
        }

        Ok(Self {
            mode: config.mode,
            tactical: build_agent(config.model_tactical(), &extra_body),
            reasoning: build_agent(config.model_reasoning(), &extra_body),
            single_tactical: build_agent(config.model_tactical(), &single_extra_body),
            single_reasoning: build_agent(config.model_reasoning(), &single_extra_body),
            automatic_tactical: build_automatic_agent(config.model_tactical()),
            automatic_reasoning: build_automatic_agent(config.model_reasoning()),
            provenance_tactical,
            provenance_reasoning,
            rate_limiter,
            // Floored at 1 independently of `AgentConfig::from_env`, which
            // already drops a zero: the field is public, so a hand-built
            // config could still carry one, and `buffer_unordered(0)` never
            // polls its source stream — the audit would hang rather than fail.
            agent_concurrency: config.agent_concurrency.max(1),
            consecutive_failures: Arc::new(AtomicU32::new(0)),
            tripped_at: Arc::new(Mutex::new(None)),
        })
    }

    /// Whether the resolved audit configuration permits model requests.
    #[must_use]
    pub fn allows_model_calls(&self) -> bool {
        self.mode.allows_model_calls()
    }

    /// What a call on `tier` runs with: effective model, temperature, token
    /// budget, thinking flag and output constraint.
    ///
    /// A bake-off run records this next to its verdicts; without it, a
    /// comparison between two models cannot be re-read later for *which*
    /// parameters produced it.
    ///
    /// Describes single-criterion calls, the only ones sent with a
    /// `response_format`; see [`Self::batch_provenance`] for batch calls.
    #[must_use]
    pub fn provenance(&self, tier: ModelTier) -> &LlmProvenance {
        match tier {
            ModelTier::Tactical => &self.provenance_tactical,
            ModelTier::Reasoning => &self.provenance_reasoning,
        }
    }

    /// As [`Self::provenance`], for batch and automatic-estimate calls, which
    /// answer with an array and so never carry a `response_format`.
    #[must_use]
    pub fn batch_provenance(&self, tier: ModelTier) -> LlmProvenance {
        let mut provenance = self.provenance(tier).clone();
        provenance.response_format = ResponseFormat::None.as_str().to_string();
        provenance
    }

    /// Runs one prompt on `tier`'s agent and emits its cost event (#122).
    /// `criteria` names what the call evaluated, comma-separated; a batch
    /// call is recorded once for the whole batch, not split per criterion.
    async fn prompt_measured(
        &self,
        tier: ModelTier,
        prompt: &str,
        criteria: &str,
    ) -> Result<String, Box<rig_agent::completion::PromptError>> {
        let tier_name = match tier {
            ModelTier::Tactical => "tactical",
            ModelTier::Reasoning => "reasoning",
        };
        crate::metrics::measured_prompt(self.agent_for(tier), tier_name, prompt, criteria).await
    }

    /// As [`Self::prompt_measured`], for a prompt answered by one verdict
    /// object — on the agent that carries the configured `response_format`.
    async fn prompt_single_measured(
        &self,
        tier: ModelTier,
        prompt: &str,
        criterion: &str,
    ) -> Result<String, Box<rig_agent::completion::PromptError>> {
        let (agent, tier_name) = match tier {
            ModelTier::Tactical => (&self.single_tactical, "tactical"),
            ModelTier::Reasoning => (&self.single_reasoning, "reasoning"),
        };
        crate::metrics::measured_prompt(agent, tier_name, prompt, criterion).await
    }

    /// Runs an automatic estimate on the one-shot agent that cannot launch a
    /// redundant site crawl, while recording the same per-batch cost event.
    /// The counters come back too, for the per-page summary (#797).
    async fn prompt_automatic_measured(
        &self,
        tier: ModelTier,
        prompt: &str,
        criteria: &str,
    ) -> (
        Result<String, Box<rig_agent::completion::PromptError>>,
        CallMetrics,
    ) {
        let tier_name = match tier {
            ModelTier::Tactical => "tactical",
            ModelTier::Reasoning => "reasoning",
        };
        crate::metrics::measured_prompt_with_metrics(
            self.automatic_agent_for(tier),
            tier_name,
            prompt,
            criteria,
        )
        .await
    }

    /// The agent bound to `tier`'s model.
    fn agent_for(&self, tier: ModelTier) -> &Agent {
        match tier {
            ModelTier::Tactical => &self.tactical,
            ModelTier::Reasoning => &self.reasoning,
        }
    }

    fn automatic_agent_for(&self, tier: ModelTier) -> &Agent {
        match tier {
            ModelTier::Tactical => &self.automatic_tactical,
            ModelTier::Reasoning => &self.automatic_reasoning,
        }
    }

    /// True when the shared circuit breaker is open — repeated provider failures have
    /// already been observed, so further calls fail loud instead of piling
    /// more failed requests (and NeedsReview filler) onto a dead upstream.
    ///
    /// The breaker is half-open once [`CIRCUIT_BREAKER_COOLDOWN`] has
    /// elapsed since it tripped: this returns `false` for a single trial
    /// call (racing concurrent callers may each see `false` and each spend
    /// a call, which is acceptable — `buffer_unordered` callers run at
    /// concurrency 1), and [`Self::record_failure`] re-arms the cooldown if
    /// that trial also fails.
    fn breaker_open(&self) -> bool {
        if self.consecutive_failures.load(Ordering::Acquire) < CIRCUIT_BREAKER_THRESHOLD {
            return false;
        }
        let tripped_at = *self.tripped_at.lock().expect("tripped_at mutex poisoned");
        match tripped_at {
            Some(t) => t.elapsed() < CIRCUIT_BREAKER_COOLDOWN,
            None => false,
        }
    }

    fn record_success(&self) {
        self.consecutive_failures.store(0, Ordering::Release);
        *self.tripped_at.lock().expect("tripped_at mutex poisoned") = None;
    }

    /// Records a failure and returns the new consecutive-failure count.
    fn record_failure(&self) -> u32 {
        let failures = self.consecutive_failures.fetch_add(1, Ordering::AcqRel) + 1;
        if failures >= CIRCUIT_BREAKER_THRESHOLD {
            *self.tripped_at.lock().expect("tripped_at mutex poisoned") = Some(Instant::now());
        }
        failures
    }

    /// Evaluates a single IA-assistée criterion against the given page context.
    ///
    /// Renders `page_context` and builds the evaluator prompt with
    /// [`PromptBuilder`]; prefer [`Self::run_ia_assiste`] when evaluating
    /// several criteria against the same page, which renders the context
    /// once and reuses it. Queries the configured model on the tier [`tier_for`]
    /// picks for this criterion, and maps the structured [`HoloResponse`] to
    /// a [`CriterionStatus`] via [`map_verdict`]. On model failure the
    /// criterion is flagged [`CriterionStatus::NeedsReview`] with the error
    /// captured in the justification; if the shared circuit breaker is
    /// already open, no call is attempted and the criterion is flagged
    /// [`CriterionStatus::Error`] instead.
    #[tracing::instrument(skip_all)]
    pub async fn evaluate_criterion(
        &self,
        criterion: &Criterion,
        page_context: &PageContext,
    ) -> CriterionResult {
        let rendered_context = PromptBuilder::render_context(page_context);
        self.evaluate_criterion_rendered(criterion, &rendered_context)
            .await
    }

    /// As [`Self::evaluate_criterion`], but takes an already-rendered page
    /// context (see [`PromptBuilder::render_context`]) instead of rendering
    /// it fresh — the shape `run_ia_assiste` uses to render once per URL.
    async fn evaluate_criterion_rendered(
        &self,
        criterion: &Criterion,
        rendered_context: &str,
    ) -> CriterionResult {
        if self.breaker_open() {
            tracing::warn!(
                criterion = criterion.id,
                "circuit breaker open; skipping LLM call"
            );
            return CriterionResult {
                criterion_id: criterion.id.to_string(),
                title: criterion.title.to_string(),
                classification: Classification::IaAssiste,
                status: CriterionStatus::Error,
                violations: vec![],
                confidence: None,
                raw_confidence: None,
                justification: Some(
                    "llm_unavailable: circuit breaker open after consecutive failures".to_string(),
                ),
                source: "agent-circuit-breaker".to_string(),
                citations: vec![],
                considered_sources: vec![],
                tests: vec![],
                automated_verdict: None,
                verdict_basis: Vec::new(),
                evidence: Vec::new(),
                confidence_calibration_version: None,
                review_required: true,
                review_reason: Some("llm_unavailable".to_string()),
                verified_status: None,
                review_events: Vec::new(),
            };
        }

        let prompt = PromptBuilder::build_from_rendered(criterion.id, rendered_context);

        let tier = tier_for(criterion.id);
        self.rate_limiter.acquire(tier).await;

        match self
            .prompt_single_measured(tier, prompt.as_str(), criterion.id)
            .await
        {
            Ok(response) => {
                self.record_success();
                let parsed = HoloClient::extract_json(&response).unwrap_or_else(|| HoloResponse {
                    verdict: "na".to_string(),
                    confidence: 0.0,
                    justification: response.clone(),
                });
                let status = map_verdict(&parsed);
                CriterionResult {
                    criterion_id: criterion.id.to_string(),
                    title: criterion.title.to_string(),
                    classification: Classification::IaAssiste,
                    status,
                    violations: vec![],
                    confidence: None,
                    raw_confidence: Some(parsed.confidence),
                    justification: Some(parsed.justification),
                    source: "agent".to_string(),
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
            Err(e) => {
                let failures = self.record_failure();
                if failures >= CIRCUIT_BREAKER_THRESHOLD {
                    tracing::warn!(
                        consecutive_failures = failures,
                        "LLM circuit breaker tripped"
                    );
                }
                tracing::warn!(criterion = criterion.id, error = %e, "evaluation failed");
                CriterionResult {
                    criterion_id: criterion.id.to_string(),
                    title: criterion.title.to_string(),
                    classification: Classification::IaAssiste,
                    status: CriterionStatus::NeedsReview,
                    violations: vec![],
                    confidence: None,
                    raw_confidence: None,
                    justification: Some(format!("llm_unavailable: {e}")),
                    source: "agent-error".to_string(),
                    citations: vec![],
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: Vec::new(),
                    evidence: Vec::new(),
                    confidence_calibration_version: None,
                    review_required: true,
                    review_reason: Some("llm_unavailable".to_string()),
                    verified_status: None,
                    review_events: Vec::new(),
                }
            }
        }
    }

    /// Evaluates every criterion in `criteria`, returning a result map keyed by
    /// criterion id.
    ///
    /// Renders `page_context` once and reuses it across every criterion
    /// (rather than re-rendering per criterion) since all of them evaluate
    /// the same page. Uses bounded concurrency with the internal rate
    /// limiter, tiered per criterion by [`tier_for`], to avoid overwhelming
    /// the configured LLM provider while keeping evaluations parallel.
    ///
    /// Criteria are evaluated in batches of `BATCH_SIZE` to reduce the number
    /// of LLM API calls.
    pub async fn run_ia_assiste(
        self: std::sync::Arc<Self>,
        criteria: Vec<Criterion>,
        page_context: PageContext,
    ) -> HashMap<String, CriterionResult> {
        use futures::stream::{self, StreamExt};

        let rendered_context = Arc::new(PromptBuilder::render_context(&page_context));

        // Grouped by tier before chunking, so a batch never mixes tiers and
        // `tier_for`'s routing survives: forcing `Tactical` on every batch sent
        // the visual criteria to the cheap model and billed the wrong bucket.
        let mut tactical: Vec<Criterion> = Vec::new();
        let mut reasoning: Vec<Criterion> = Vec::new();
        for criterion in criteria {
            match tier_for(criterion.id) {
                ModelTier::Tactical => tactical.push(criterion),
                ModelTier::Reasoning => reasoning.push(criterion),
            }
        }

        let batches: Vec<(Vec<Criterion>, ModelTier)> = tactical
            .chunks(BATCH_SIZE)
            .map(|c| (c.to_vec(), ModelTier::Tactical))
            .chain(
                reasoning
                    .chunks(BATCH_SIZE)
                    .map(|c| (c.to_vec(), ModelTier::Reasoning)),
            )
            .collect();

        // Batches run concurrently up to `agent_concurrency` — awaiting them
        // one by one meant the configured concurrency was never used on this
        // path, which is the whole point of batching here.
        let concurrency = self.agent_concurrency;
        stream::iter(batches)
            .map(|(batch, tier)| {
                let self_ = self.clone();
                let rendered_context = rendered_context.clone();
                async move { self_.evaluate_batch(batch, rendered_context, tier).await }
            })
            .buffer_unordered(concurrency)
            .fold(HashMap::new(), |mut acc, batch_results| async move {
                acc.extend(batch_results);
                acc
            })
            .await
    }

    /// Evaluate a batch of criteria with a single LLM call
    async fn evaluate_batch(
        self: std::sync::Arc<Self>,
        criteria: Vec<Criterion>,
        rendered_context: Arc<String>,
        tier: ModelTier,
    ) -> HashMap<String, CriterionResult> {
        if criteria.is_empty() {
            return HashMap::new();
        }
        let criterion_ids: Vec<&str> = criteria.iter().map(|c| c.id).collect();

        // Build batch prompt
        let prompt = PromptBuilder::build_batch_from_rendered(&criterion_ids, &rendered_context);

        // The breaker gates the batch path too: without this, every batch of
        // a dead upstream spent a request and only the per-criterion fallback
        // ever tripped it, so other callers kept hammering it.
        if self.breaker_open() {
            tracing::warn!(criteria = ?criterion_ids, "circuit breaker open; skipping batch call");
            return unresolved_batch_results(&criteria, "Holo circuit breaker is open");
        }

        // Rate limit
        self.rate_limiter.acquire(tier).await;

        // Call LLM
        let response = match self
            .prompt_measured(tier, prompt.as_str(), &criterion_ids.join(","))
            .await
        {
            Ok(response) => {
                self.record_success();
                response
            }
            Err(e) => {
                let failures = self.record_failure();
                if failures >= CIRCUIT_BREAKER_THRESHOLD {
                    tracing::warn!(consecutive_failures = failures, "circuit breaker tripped");
                }
                tracing::warn!(criteria = ?criterion_ids, error = %e, "batch evaluation failed");
                return unresolved_batch_results(
                    &criteria,
                    &format!("Holo batch call failed: {e}"),
                );
            }
        };

        // Parse the batch response, keyed by the `criterion_id` the prompt
        // asks the model to echo. The array is extracted from the reply first
        // because models wrap it in a ```json fence or a line of prose.
        let batch_responses: Vec<BatchEvaluationResponse> = extract_json_array(&response)
            .and_then(|array| serde_json::from_str(array).ok())
            .or_else(|| serde_json::from_str(&response).ok())
            .unwrap_or_default();

        let results = map_batch_responses(&criteria, &batch_responses);
        let incomplete = results
            .values()
            .filter(|result| result.source == "agent-batch-incomplete")
            .count();
        if incomplete > 0 {
            tracing::warn!(
                missing_or_ambiguous = incomplete,
                of = criteria.len(),
                "Holo batch response was incomplete; unresolved criteria need review"
            );
        }
        results
    }

    /// Evaluates PartiallyAutomatable criteria that require human review.
    ///
    /// Unlike IA_ASSISTE criteria which may be fully machine-evaluated,
    /// PartiallyAutomatable criteria need human judgment on the portions
    /// not covered by automated checks. Results are marked [`CriterionStatus::NeedsReview`].
    pub async fn run_partially_automatable(
        self: std::sync::Arc<Self>,
        criteria: Vec<Criterion>,
        page_context: PageContext,
    ) -> HashMap<String, CriterionResult> {
        use futures::stream::{self, StreamExt};

        let rendered_context = Arc::new(PromptBuilder::render_context(&page_context));
        let concurrency = self.agent_concurrency;
        let results = stream::iter(criteria)
            .map(|criterion| {
                let self_ = self.clone();
                let rendered_context = rendered_context.clone();
                async move {
                    let result = self_
                        .evaluate_criterion_for_human_review(&criterion, &rendered_context)
                        .await;
                    (criterion.id.to_string(), result)
                }
            })
            .buffer_unordered(concurrency)
            .collect::<HashMap<_, _>>()
            .await;

        results
    }

    /// Evaluates a criterion where human review is required, from an
    /// already-rendered page context — see [`PromptBuilder::render_context`].
    async fn evaluate_criterion_for_human_review(
        &self,
        criterion: &Criterion,
        rendered_context: &str,
    ) -> CriterionResult {
        if self.breaker_open() {
            tracing::warn!(
                criterion = criterion.id,
                "circuit breaker open; skipping LLM call"
            );
            return CriterionResult {
                criterion_id: criterion.id.to_string(),
                title: criterion.title.to_string(),
                classification: criterion.classification,
                status: CriterionStatus::Error,
                violations: vec![],
                confidence: None,
                raw_confidence: None,
                justification: Some(
                    "llm_unavailable: circuit breaker open after consecutive failures".to_string(),
                ),
                source: "agent-circuit-breaker".to_string(),
                citations: vec![],
                considered_sources: vec![],
                tests: vec![],
                automated_verdict: None,
                verdict_basis: Vec::new(),
                evidence: Vec::new(),
                confidence_calibration_version: None,
                review_required: true,
                review_reason: Some("llm_unavailable".to_string()),
                verified_status: None,
                review_events: Vec::new(),
            };
        }

        let prompt = PromptBuilder::build_from_rendered(criterion.id, rendered_context);

        let tier = tier_for(criterion.id);
        self.rate_limiter.acquire(tier).await;

        match self
            .prompt_single_measured(tier, prompt.as_str(), criterion.id)
            .await
        {
            Ok(response) => {
                self.record_success();
                let parsed = HoloClient::extract_json(&response).unwrap_or_else(|| HoloResponse {
                    verdict: "na".to_string(),
                    confidence: 0.0,
                    justification: response.clone(),
                });
                let _ = map_verdict(&parsed);
                CriterionResult {
                    criterion_id: criterion.id.to_string(),
                    title: criterion.title.to_string(),
                    classification: criterion.classification,
                    status: CriterionStatus::NeedsReview,
                    violations: vec![],
                    confidence: None,
                    raw_confidence: Some(parsed.confidence),
                    justification: Some(parsed.justification),
                    source: "agent".to_string(),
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
            Err(e) => {
                let failures = self.record_failure();
                if failures >= CIRCUIT_BREAKER_THRESHOLD {
                    tracing::warn!(
                        consecutive_failures = failures,
                        "LLM circuit breaker tripped"
                    );
                }
                tracing::warn!(criterion = criterion.id, error = %e, "evaluation failed");
                CriterionResult {
                    criterion_id: criterion.id.to_string(),
                    title: criterion.title.to_string(),
                    classification: criterion.classification,
                    status: CriterionStatus::NeedsReview,
                    violations: vec![],
                    confidence: None,
                    raw_confidence: None,
                    justification: Some(format!("llm_unavailable: {e}")),
                    source: "agent-error".to_string(),
                    citations: vec![],
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: Vec::new(),
                    evidence: Vec::new(),
                    confidence_calibration_version: None,
                    review_required: true,
                    review_reason: Some("llm_unavailable".to_string()),
                    verified_status: None,
                    review_events: Vec::new(),
                }
            }
        }
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;

    #[test]
    fn page_budget_allows_its_cap_and_rejects_the_next_completion() {
        let page = AuditEstimateBudget::new().page();
        for _ in 0..MAX_COMPLETIONS_PER_PAGE {
            assert!(page.try_reserve_completion());
        }
        assert!(!page.try_reserve_completion());
    }

    #[test]
    fn audit_budget_allows_seventy_completions_across_pages() {
        let audit = AuditEstimateBudget::with_audit_cap(70);
        for _ in 0..7 {
            let page = audit.page_with_cap(10);
            for _ in 0..10 {
                assert!(page.try_reserve_completion());
            }
        }
        assert!(!audit.page().try_reserve_completion());
    }

    #[test]
    fn audit_cap_scales_with_pages_so_full_pages_are_all_covered() {
        // 5 pages each holding the whole catalog: 5 * 22 = 110 > the old 70.
        let pages = 5;
        let audit = AuditEstimateBudget::for_pages(pages);
        for _ in 0..pages {
            let page = audit.page();
            for _ in 0..MAX_COMPLETIONS_PER_PAGE {
                assert!(page.try_reserve_completion());
            }
            assert!(!page.try_reserve_completion(), "page cap still applies");
        }
        assert!(!audit.page().try_reserve_completion(), "audit cap kept");
    }

    #[test]
    fn page_cap_covers_a_page_with_every_catalog_criterion() {
        assert_eq!(CATALOG_CRITERIA, rgaa_core::RgaaCriteria::all().len());
        let batches = batches_by_tier(rgaa_core::RgaaCriteria::all());
        assert!(
            batches.len() <= MAX_COMPLETIONS_PER_PAGE,
            "{} batches > cap {MAX_COMPLETIONS_PER_PAGE}",
            batches.len()
        );
        let sent: usize = batches.iter().map(|(batch, _)| batch.len()).sum();
        assert_eq!(sent, CATALOG_CRITERIA);
        // Worst case for any split between the two tiers.
        for tactical in 0..=CATALOG_CRITERIA {
            let needed =
                tactical.div_ceil(BATCH_SIZE) + (CATALOG_CRITERIA - tactical).div_ceil(BATCH_SIZE);
            assert!(needed <= MAX_COMPLETIONS_PER_PAGE, "split {tactical}");
        }
    }

    #[test]
    fn budget_exhaustion_keeps_criteria_in_needs_review() {
        let criterion = rgaa_core::RgaaCriteria::find("1.1")
            .expect("1.1 is in the catalog")
            .clone();
        let result = unresolved_automatic_results(&[criterion], "budget exhausted");
        let result = result.get("1.1").expect("requested criterion is retained");
        assert_eq!(result.status, CriterionStatus::NeedsReview);
        assert_eq!(result.justification.as_deref(), Some("budget exhausted"));
    }

    #[test]
    fn skipped_estimate_has_its_own_source_unlike_a_failed_call() {
        let criterion = rgaa_core::RgaaCriteria::find("1.1")
            .expect("1.1 is in the catalog")
            .clone();
        let skipped =
            skipped_automatic_results(std::slice::from_ref(&criterion), "budget exhausted");
        assert_eq!(skipped["1.1"].source, "agent-estimate-skipped");
        assert_eq!(skipped["1.1"].status, CriterionStatus::NeedsReview);
        let failed = unresolved_automatic_results(&[criterion], "provider call failed");
        assert_eq!(failed["1.1"].source, "agent-estimate-incomplete");
    }

    fn parse(text: &str) -> Vec<BatchEvaluationResponse> {
        extract_json_array(text)
            .and_then(|a| serde_json::from_str(a).ok())
            .or_else(|| serde_json::from_str(text).ok())
            .unwrap_or_default()
    }

    #[test]
    fn failed_batch_means_no_usable_automated_verdicts() {
        let criteria = [
            rgaa_core::RgaaCriteria::find("1.1")
                .expect("1.1 is in the catalog")
                .clone(),
            rgaa_core::RgaaCriteria::find("3.1")
                .expect("3.1 is in the catalog")
                .clone(),
        ];
        let unresolved = map_automatic_response(&criteria, "[]");
        assert!(failed_batch(&unresolved));

        let usable = map_automatic_response(
            &criteria,
            r#"[{"criterion_id":"1.1","verdict":"pass","confidence":0.9,"justification":"ok"},{"criterion_id":"3.1","verdict":"fail","confidence":0.8,"justification":"ko"}]"#,
        );
        assert!(!failed_batch(&usable));

        let partial = map_automatic_response(
            &criteria,
            r#"[{"criterion_id":"1.1","verdict":"pass","confidence":0.9,"justification":"ok"}]"#,
        );
        assert!(!failed_batch(&partial));
    }

    #[test]
    fn extracts_the_array_from_a_fenced_reply() {
        // The usual shape of a model reply: prose, a ```json fence, more prose.
        let reply = "Voici mon analyse :\n```json\n[{\"criterion_id\":\"1.1\",\
                     \"verdict\":\"pass\",\"confidence\":0.9,\"justification\":\"ok\"}]\n```\nFin.";
        let parsed = parse(reply);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].criterion_id, "1.1");
        assert_eq!(parsed[0].verdict, "pass");
    }

    #[test]
    fn extracts_a_bare_array_too() {
        let reply =
            r#"[{"criterion_id":"3.1","verdict":"fail","confidence":0.5,"justification":"x"}]"#;
        assert_eq!(parse(reply)[0].criterion_id, "3.1");
    }

    #[test]
    fn a_bracket_inside_a_string_does_not_end_the_array() {
        let reply = r#"[{"criterion_id":"1.1","verdict":"fail","confidence":0.5,
                        "justification":"le texte ] et [ sont cités"}]"#;
        let parsed = parse(reply);
        assert_eq!(parsed.len(), 1);
        assert!(parsed[0].justification.contains(']'));
    }

    #[test]
    fn nothing_parsable_yields_no_responses_rather_than_a_wrong_one() {
        assert!(parse("Je n'ai pas pu évaluer ces critères.").is_empty());
        assert!(parse("").is_empty());
    }

    /// The mapping rule this whole rewrite exists for: a reordered or partial
    /// batch must never land a verdict on the wrong criterion.
    #[test]
    fn responses_are_matched_by_id_not_by_position() {
        let reply = r#"[
            {"criterion_id":"3.1","verdict":"fail","confidence":0.8,"justification":"contraste"},
            {"criterion_id":"1.1","verdict":"pass","confidence":0.9,"justification":"alt ok"}
        ]"#;
        let parsed = parse(reply);
        let by_id: HashMap<&str, &BatchEvaluationResponse> = parsed
            .iter()
            .map(|r| (r.criterion_id.as_str(), r))
            .collect();

        // Positional mapping would have given 1.1 the "fail" meant for 3.1.
        assert_eq!(by_id["1.1"].verdict, "pass");
        assert_eq!(by_id["3.1"].verdict, "fail");
    }

    #[test]
    fn a_criterion_absent_from_the_response_has_no_entry() {
        // It must fall through to individual evaluation, not be defaulted to
        // "na" — a verdict the model never gave.
        let reply =
            r#"[{"criterion_id":"1.1","verdict":"pass","confidence":0.9,"justification":"ok"}]"#;
        let parsed = parse(reply);
        let by_id: HashMap<&str, &BatchEvaluationResponse> = parsed
            .iter()
            .map(|r| (r.criterion_id.as_str(), r))
            .collect();
        assert!(by_id.contains_key("1.1"));
        assert!(!by_id.contains_key("3.1"));
    }

    #[test]
    fn automatic_batches_separate_tiers_and_keep_all_criteria() {
        let criteria: Vec<_> = ["1.1", "3.1", "1.2", "1.3", "1.4", "1.5", "1.6", "1.8"]
            .iter()
            .map(|id| {
                rgaa_core::RgaaCriteria::find(id)
                    .expect("catalog criterion")
                    .clone()
            })
            .collect();
        let batches = batches_by_tier(&criteria);
        let ids: Vec<_> = batches
            .iter()
            .map(|(batch, tier)| {
                (
                    *tier,
                    batch
                        .iter()
                        .map(|criterion| criterion.id)
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            ids,
            vec![
                (ModelTier::Tactical, vec!["1.1", "1.2", "1.4", "1.5", "1.6"]),
                (ModelTier::Reasoning, vec!["3.1", "1.3"]),
                (ModelTier::Tactical, vec!["1.8"]),
            ]
        );
    }

    #[test]
    fn criteria_split_into_batches_keep_their_tier() {
        // 1.1 is textual, 3.1 needs the visual model: grouping by tier first is
        // what stops a batch from being billed and answered on the wrong one.
        assert_eq!(tier_for("3.1"), ModelTier::Reasoning);
        assert_eq!(tier_for("1.1"), ModelTier::Tactical);
    }

    #[test]
    fn missing_batch_answers_become_review_results_without_individual_fallback() {
        let criteria = [
            rgaa_core::RgaaCriteria::find("1.1")
                .expect("1.1 is in the catalog")
                .clone(),
            rgaa_core::RgaaCriteria::find("3.1")
                .expect("3.1 is in the catalog")
                .clone(),
        ];
        let responses = parse(
            r#"[{"criterion_id":"1.1","verdict":"pass","confidence":0.9,"justification":"alt présent"}]"#,
        );

        let results = map_batch_responses(&criteria, &responses);

        assert_eq!(results.len(), 2);
        assert_eq!(results["1.1"].status, CriterionStatus::Pass);
        assert_eq!(results["3.1"].status, CriterionStatus::NeedsReview);
        assert_eq!(results["3.1"].source, "agent-batch-incomplete");
        assert!(results["3.1"]
            .justification
            .as_deref()
            .is_some_and(|reason| reason.contains("no unique answer")));
    }

    #[test]
    fn duplicate_batch_answers_are_unresolved_instead_of_retried_individually() {
        let criteria = [rgaa_core::RgaaCriteria::find("1.1")
            .expect("1.1 is in the catalog")
            .clone()];
        let responses = parse(
            r#"[
                {"criterion_id":"1.1","verdict":"pass","confidence":0.9,"justification":"first"},
                {"criterion_id":"1.1","verdict":"fail","confidence":0.9,"justification":"second"}
            ]"#,
        );

        let results = map_batch_responses(&criteria, &responses);

        assert_eq!(results["1.1"].status, CriterionStatus::NeedsReview);
        assert_eq!(results["1.1"].source, "agent-batch-incomplete");
    }
}
