//! Per-call cost counters (#122).
//!
//! Every model call the agent makes emits one `tracing` event on the
//! [`TARGET`] target carrying tokens, latency and tool-call counts for the
//! criteria that call evaluated, so a cost drift is visible in production
//! without re-running an audit. Only counts and identifiers are recorded:
//! never the prompt, the page content, the reply or any credential.
//!
//! Each call also runs inside one `rgaa.criterion` span on the same target,
//! carrying the same counters as `rgaa.*` attributes, so an OpenTelemetry
//! layer (`rgaa-cli`, when `OTEL_EXPORTER_OTLP_ENDPOINT` is set) exports one
//! observation per criterion, parent of rig's own `gen_ai` model-call spans.

use rig_agent::agent::{Agent, PromptResponse};
use rig_agent::completion::PromptError;
use rig_core::message::{AssistantContent, Message};
use std::time::{Duration, Instant};
use tracing::Instrument;

/// `tracing` target every cost event is emitted on; filter on it to route or
/// drop them, e.g. `RUST_LOG=rgaa_agent::metrics=info`.
pub const TARGET: &str = "rgaa_agent::metrics";

/// Copies readable reasoning text into a separate diagnostic value only when
/// explicitly enabled. It is never included in the audit output or tracing.
/// Opaque encrypted and redacted provider payloads are intentionally skipped.
pub fn capture_thinking(response: &PromptResponse, enabled: bool) -> Vec<String> {
    if !enabled {
        return Vec::new();
    }

    response
        .content
        .iter()
        .filter_map(|content| match content {
            AssistantContent::Reasoning(reasoning) if !reasoning.redacted => {
                Some(reasoning.text.clone())
            }
            _ => None,
        })
        .collect()
}

/// What one agent run cost. A run is one `prompt` call: it may span several
/// model calls when the model reaches for a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CallMetrics {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    /// Completion requests the run made (1 + one per tool round).
    pub model_calls: u64,
    /// Tool invocations the model requested across the run.
    pub tool_calls: u64,
    pub latency_ms: u64,
}

impl CallMetrics {
    /// Reads the counters off a finished run.
    ///
    /// `total_tokens` falls back to input + output when the provider reports
    /// no total, so the figure is never silently zero for a call that cost
    /// something. A provider that reports no usage at all yields zeros, which
    /// is the honest reading rather than an estimate.
    pub fn from_response(response: &PromptResponse, elapsed: Duration) -> Self {
        let tool_calls = response
            .messages
            .iter()
            .map(|m| match m {
                Message::Assistant(assistant) => assistant
                    .content
                    .iter()
                    .filter(|c| matches!(c, AssistantContent::ToolCall(_)))
                    .count() as u64,
                _ => 0,
            })
            .sum();
        Self::from_parts(
            response.usage.input_tokens.unwrap_or_default(),
            response.usage.output_tokens.unwrap_or_default(),
            response.usage.total_tokens.unwrap_or_default(),
            response.completion_calls.len() as u64,
            tool_calls,
            elapsed,
        )
    }

    pub fn from_parts(
        input_tokens: u64,
        output_tokens: u64,
        total_tokens: u64,
        model_calls: u64,
        tool_calls: u64,
        elapsed: Duration,
    ) -> Self {
        Self {
            input_tokens,
            output_tokens,
            total_tokens: if total_tokens == 0 {
                input_tokens.saturating_add(output_tokens)
            } else {
                total_tokens
            },
            model_calls,
            tool_calls,
            latency_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        }
    }

    /// Adds another run's counters, saturating; latency is summed, so it is
    /// the time spent in model calls, not wall time under concurrency.
    pub fn saturating_add(self, other: Self) -> Self {
        Self {
            input_tokens: self.input_tokens.saturating_add(other.input_tokens),
            output_tokens: self.output_tokens.saturating_add(other.output_tokens),
            total_tokens: self.total_tokens.saturating_add(other.total_tokens),
            model_calls: self.model_calls.saturating_add(other.model_calls),
            tool_calls: self.tool_calls.saturating_add(other.tool_calls),
            latency_ms: self.latency_ms.saturating_add(other.latency_ms),
        }
    }

    /// Emits the per-page summary of every estimate batch of one page (#797),
    /// so the IA cost of an audit is the sum of these events, one per page.
    pub fn emit_page_summary(&self, criteria_count: usize, batches: usize, failed_batches: usize) {
        tracing::info!(
            target: "rgaa_agent::metrics",
            criteria_count,
            batches,
            failed_batches,
            latency_ms = self.latency_ms,
            model_calls = self.model_calls,
            tool_calls = self.tool_calls,
            input_tokens = self.input_tokens,
            output_tokens = self.output_tokens,
            total_tokens = self.total_tokens,
            "page estimate cost"
        );
    }

    /// Writes the counters onto a `rgaa.criterion` span (see [`criterion_span`]).
    pub fn record_on(&self, span: &tracing::Span) {
        span.record("rgaa.outcome", "ok");
        span.record("rgaa.latency_ms", self.latency_ms);
        span.record("rgaa.model_calls", self.model_calls);
        span.record("rgaa.tool_calls", self.tool_calls);
        span.record("rgaa.input_tokens", self.input_tokens);
        span.record("rgaa.output_tokens", self.output_tokens);
        span.record("rgaa.total_tokens", self.total_tokens);
    }

    /// Emits the cost event for a call that returned a reply.
    pub fn emit_ok(&self, criteria: &str, tier: &str) {
        tracing::info!(
            target: "rgaa_agent::metrics",
            criteria,
            tier,
            outcome = "ok",
            latency_ms = self.latency_ms,
            model_calls = self.model_calls,
            tool_calls = self.tool_calls,
            input_tokens = self.input_tokens,
            output_tokens = self.output_tokens,
            total_tokens = self.total_tokens,
            "model call cost"
        );
    }
}

/// Emits the cost event for a call that failed: only the latency is known,
/// the provider reported no usage.
pub fn emit_error(criteria: &str, tier: &str, elapsed: Duration) {
    tracing::info!(
        target: "rgaa_agent::metrics",
        criteria,
        tier,
        outcome = "error",
        latency_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        "model call cost"
    );
}

/// The span one measured call runs in. Counters are `rgaa.*`, not
/// `gen_ai.usage.*`: rig's child spans already carry the usage per model
/// call, and repeating it here would double the cost a trace backend sums.
pub fn criterion_span(criteria: &str, tier: &str) -> tracing::Span {
    tracing::info_span!(
        target: "rgaa_agent::metrics",
        "rgaa.criterion",
        rgaa.criteria = criteria,
        rgaa.tier = tier,
        rgaa.outcome = tracing::field::Empty,
        rgaa.latency_ms = tracing::field::Empty,
        rgaa.model_calls = tracing::field::Empty,
        rgaa.tool_calls = tracing::field::Empty,
        rgaa.input_tokens = tracing::field::Empty,
        rgaa.output_tokens = tracing::field::Empty,
        rgaa.total_tokens = tracing::field::Empty,
    )
}

/// Runs one prompt on `agent` and emits its cost event.
///
/// Behaves exactly like `agent.prompt(..)`: same loop, same reply, same error.
/// Every model call in the crate goes through here so none escapes the
/// counters; `criteria` names what the call evaluated (comma-separated for a
/// batch) and `tier` is a label such as `"tactical"` or `"reasoning"`.
pub async fn measured_prompt(
    agent: &Agent,
    tier: &str,
    prompt: &str,
    criteria: &str,
) -> Result<String, Box<PromptError>> {
    measured_prompt_with_diagnostics(agent, tier, prompt, criteria, false)
        .await
        .map(|(output, _)| output)
}

/// [`measured_prompt`] that also hands back the counters it emitted, so a
/// caller can total them. A failed call reports only its latency.
pub async fn measured_prompt_with_metrics(
    agent: &Agent,
    tier: &str,
    prompt: &str,
    criteria: &str,
) -> (Result<String, Box<PromptError>>, CallMetrics) {
    let started = Instant::now();
    let span = criterion_span(criteria, tier);
    match agent.prompt(prompt).run().instrument(span.clone()).await {
        Ok(response) => {
            let metrics = CallMetrics::from_response(&response, started.elapsed());
            metrics.record_on(&span);
            metrics.emit_ok(criteria, tier);
            (Ok(response.output()), metrics)
        }
        Err(e) => {
            let elapsed = started.elapsed();
            span.record("rgaa.outcome", "error");
            span.record(
                "rgaa.latency_ms",
                u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
            );
            emit_error(criteria, tier, elapsed);
            let metrics = CallMetrics::from_parts(0, 0, 0, 0, 0, elapsed);
            (Err(Box::new(e)), metrics)
        }
    }
}

/// Runs a measured prompt and optionally returns readable reasoning text in a
/// separate diagnostic value. The opt-in data never enters the audit output
/// or tracing events.
pub async fn measured_prompt_with_diagnostics(
    agent: &Agent,
    tier: &str,
    prompt: &str,
    criteria: &str,
    capture_thinking: bool,
) -> Result<(String, Vec<String>), Box<PromptError>> {
    let started = Instant::now();
    let span = criterion_span(criteria, tier);
    let result = agent.prompt(prompt).run().instrument(span.clone()).await;
    match result {
        Ok(response) => {
            let metrics = CallMetrics::from_response(&response, started.elapsed());
            metrics.record_on(&span);
            metrics.emit_ok(criteria, tier);
            let thinking = self::capture_thinking(&response, capture_thinking);
            Ok((response.output(), thinking))
        }
        Err(e) => {
            let elapsed = started.elapsed();
            span.record("rgaa.outcome", "error");
            span.record(
                "rgaa.latency_ms",
                u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
            );
            emit_error(criteria, tier, elapsed);
            Err(Box::new(e))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinking_capture_is_opt_in_and_separate_from_output() {
        let mut response =
            PromptResponse::new("{\"verdict\":\"pass\"}", rig_core::completion::Usage::new());
        response.content = vec![
            AssistantContent::Reasoning(rig_core::message::Reasoning {
                text: "private draft".into(),
                redacted: false,
                native: None,
            }),
            AssistantContent::Reasoning(rig_core::message::Reasoning {
                text: "opaque".into(),
                redacted: true,
                native: None,
            }),
            AssistantContent::text("{\"verdict\":\"pass\"}"),
        ];

        assert!(capture_thinking(&response, false).is_empty());
        assert_eq!(capture_thinking(&response, true), ["private draft"]);
        assert_eq!(response.output(), "{\"verdict\":\"pass\"}");
    }

    /// Collects every field recorded on spans, by name, as debug text.
    #[derive(Clone, Default)]
    struct Fields(std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>);
    impl tracing::field::Visit for Fields {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0
                .lock()
                .unwrap()
                .push((field.name().to_owned(), format!("{value:?}")));
        }
    }
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Fields {
        fn on_new_span(
            &self,
            attrs: &tracing::span::Attributes<'_>,
            _: &tracing::span::Id,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            attrs.record(&mut self.clone());
        }
        fn on_record(
            &self,
            _: &tracing::span::Id,
            values: &tracing::span::Record<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            values.record(&mut self.clone());
        }
    }

    #[test]
    fn criterion_span_carries_the_counters_and_nothing_else() {
        use tracing_subscriber::layer::SubscriberExt;
        let fields = Fields::default();
        let subscriber = tracing_subscriber::registry().with(fields.clone());
        tracing::subscriber::with_default(subscriber, || {
            let span = criterion_span("1.1,1.2", "tactical");
            CallMetrics::from_parts(120, 30, 0, 2, 1, Duration::from_millis(250)).record_on(&span);
        });
        let got = fields.0.lock().unwrap().clone();
        let get = |k: &str| got.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("rgaa.criteria"), Some("\"1.1,1.2\""));
        assert_eq!(get("rgaa.tier"), Some("\"tactical\""));
        assert_eq!(get("rgaa.total_tokens"), Some("150"));
        assert_eq!(get("rgaa.tool_calls"), Some("1"));
        assert_eq!(get("rgaa.latency_ms"), Some("250"));
        // Only identifiers and counts: no prompt, reply or usage double count.
        assert!(got.iter().all(|(n, _)| n.starts_with("rgaa.")), "{got:?}");
    }

    #[test]
    fn criterion_span_records_error_outcome_and_latency() {
        use tracing_subscriber::layer::SubscriberExt;
        let fields = Fields::default();
        let subscriber = tracing_subscriber::registry().with(fields.clone());
        tracing::subscriber::with_default(subscriber, || {
            let span = criterion_span("1.1", "tactical");
            span.record("rgaa.outcome", "error");
            span.record("rgaa.latency_ms", 250_u64);
        });
        let got = fields.0.lock().unwrap().clone();
        let get = |k: &str| got.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("rgaa.outcome"), Some("\"error\""));
        assert_eq!(get("rgaa.latency_ms"), Some("250"));
    }

    #[test]
    fn total_falls_back_to_input_plus_output() {
        let m = CallMetrics::from_parts(120, 30, 0, 1, 0, Duration::from_millis(250));
        assert_eq!(m.total_tokens, 150);
        assert_eq!(m.latency_ms, 250);
    }

    #[test]
    fn a_reported_total_is_kept() {
        let m = CallMetrics::from_parts(120, 30, 400, 2, 1, Duration::ZERO);
        assert_eq!(m.total_tokens, 400);
        assert_eq!((m.model_calls, m.tool_calls), (2, 1));
    }

    #[test]
    fn no_usage_reported_stays_zero() {
        let m = CallMetrics::from_parts(0, 0, 0, 1, 0, Duration::from_secs(1));
        assert_eq!(m.total_tokens, 0);
        assert_eq!(m.latency_ms, 1000);
    }

    #[test]
    fn page_totals_add_every_batch_and_saturate() {
        let a = CallMetrics::from_parts(100, 20, 0, 1, 0, Duration::from_millis(10));
        let b = CallMetrics::from_parts(50, 5, 0, 2, 1, Duration::from_millis(30));
        let sum = [a, b]
            .into_iter()
            .fold(CallMetrics::default(), CallMetrics::saturating_add);
        assert_eq!(
            (sum.input_tokens, sum.output_tokens, sum.total_tokens),
            (150, 25, 175)
        );
        assert_eq!(
            (sum.model_calls, sum.tool_calls, sum.latency_ms),
            (3, 1, 40)
        );
        let max = CallMetrics::from_parts(u64::MAX, 0, 0, 0, 0, Duration::ZERO);
        assert_eq!(max.saturating_add(a).input_tokens, u64::MAX);
    }

    #[test]
    fn latency_saturates_instead_of_wrapping() {
        let m = CallMetrics::from_parts(0, 0, 0, 0, 0, Duration::MAX);
        assert_eq!(m.latency_ms, u64::MAX);
    }
}
