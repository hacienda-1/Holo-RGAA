//! Reproducible comparison trials of completion settings (issue #559).
//!
//! A [`TrialPlan`] is a fixed set of [`TrialCase`]s replayed once on the
//! baseline route (the environment as configured) and once per
//! [`TrialVariant`]. A variant overrides exactly one `RGAA_LLM_*` variable,
//! so each run differs from the baseline by one parameter, and its settings
//! are resolved through [`LlmSettings::from_env_with`] — the same validation
//! an audit gets (Mistral's refusal of the thinking keys included).
//!
//! The output keeps audit results and diagnostics apart: [`TrialRecord`]s
//! carry the verdict and what the call ran with; thinking text, captured only
//! on request, goes to [`ThinkingDiagnostic`]s that expire.
//!
//! Manual run against the Mistral API: `docs/mistral-large-comparaison.md`.

use crate::cassette::prompt_fingerprint;
use crate::chat::ChatBackend;
use crate::transport::{HoloResponse, TokenUsage};
use rgaa_core::{LlmProvenance, LlmSettings, RgaaError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Label of the run made on the unmodified environment.
pub const BASELINE: &str = "baseline";

/// Variables a variant may override: sampling, budget and model knobs.
/// Route variables (provider, URL, key, mode) are excluded so a variant can
/// never send the trial somewhere else.
const VARIABLE_KNOBS: &[&str] = &[
    "RGAA_LLM_MODEL",
    "RGAA_LLM_TEMPERATURE",
    "RGAA_LLM_TOP_P",
    "RGAA_LLM_FREQUENCY_PENALTY",
    "RGAA_LLM_PRESENCE_PENALTY",
    "RGAA_LLM_SEED",
    "RGAA_LLM_MAX_TOKENS",
    "RGAA_LLM_MAX_OUTPUT_TOKENS",
    "RGAA_LLM_REASONING_EFFORT",
    "RGAA_LLM_RESPONSE_FORMAT",
    "RGAA_LLM_ENABLE_THINKING",
];

/// One prompt, replayed unchanged in every run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrialCase {
    pub id: String,
    /// RGAA criterion the prompt evaluates, e.g. `1.1`.
    pub criterion: String,
    pub prompt: String,
}

/// One run that differs from the baseline by a single variable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrialVariant {
    pub label: String,
    /// Exactly one `RGAA_LLM_*` variable and its value.
    pub set: BTreeMap<String, String>,
}

fn trial_error(message: String) -> RgaaError {
    RgaaError::Llm {
        message,
        code: Some("TRIAL_PLAN".to_string()),
    }
}

fn default_retention_hours() -> u64 {
    24
}

/// A fixed case set and the runs to replay it on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrialPlan {
    pub cases: Vec<TrialCase>,
    #[serde(default)]
    pub variants: Vec<TrialVariant>,
    /// Keep the model's thinking text as a separate, expiring diagnostic.
    #[serde(default)]
    pub capture_thinking: bool,
    /// How long a [`ThinkingDiagnostic`] is kept (default 24 h).
    #[serde(default = "default_retention_hours")]
    pub thinking_retention_hours: u64,
}

impl TrialPlan {
    /// Parses and validates a plan.
    ///
    /// # Errors
    /// [`RgaaError::Llm`] on malformed JSON or an invalid plan.
    pub fn from_json(json: &str) -> Result<Self, RgaaError> {
        let plan: Self =
            serde_json::from_str(json).map_err(|e| trial_error(format!("trial plan: {e}")))?;
        plan.validate()?;
        Ok(plan)
    }

    /// Checks that the case set is non-empty with unique ids, and that each
    /// variant has a unique label and overrides exactly one allowed variable.
    ///
    /// # Errors
    /// [`RgaaError::Llm`] naming the first problem found.
    pub fn validate(&self) -> Result<(), RgaaError> {
        let err = |m: String| Err(trial_error(format!("trial plan: {m}")));
        if self.cases.is_empty() {
            return err("no cases".into());
        }
        let mut ids = HashSet::new();
        if let Some(c) = self.cases.iter().find(|c| !ids.insert(&c.id)) {
            return err(format!("duplicate case id `{}`", c.id));
        }
        let mut labels = HashSet::from([BASELINE]);
        for v in &self.variants {
            if !labels.insert(v.label.as_str()) {
                return err(format!("duplicate run label `{}`", v.label));
            }
            if v.set.len() != 1 {
                return err(format!(
                    "variant `{}` sets {} variables; vary exactly one at a time",
                    v.label,
                    v.set.len()
                ));
            }
            if let Some(key) = v.set.keys().find(|k| !VARIABLE_KNOBS.contains(&k.as_str())) {
                return err(format!(
                    "variant `{}` cannot set `{key}` (allowed: {})",
                    v.label,
                    VARIABLE_KNOBS.join(", ")
                ));
            }
        }
        Ok(())
    }
}

/// Audit-side result of one case in one run. Never holds thinking text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrialRecord {
    pub run: String,
    /// The variable this run overrides (empty for the baseline).
    pub set: BTreeMap<String, String>,
    pub case_id: String,
    pub criterion: String,
    /// Proves every run saw the same prompt.
    pub prompt_fingerprint: String,
    /// Model, endpoint and effective parameters sent.
    pub provenance: LlmProvenance,
    /// Model the API says answered, when it said.
    pub served_model: Option<String>,
    pub verdict: Option<HoloResponse>,
    pub error: Option<String>,
    pub usage: Option<TokenUsage>,
    /// Wall-clock time of the call, retries included.
    pub latency_ms: u64,
}

/// Thinking text of one call, kept apart from the audit results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThinkingDiagnostic {
    pub run: String,
    pub case_id: String,
    pub thinking: String,
    /// Unix time after which this diagnostic must be discarded.
    pub expires_at_unix: u64,
}

impl ThinkingDiagnostic {
    /// Drops every diagnostic whose retention has elapsed at `now_unix`.
    pub fn purge_expired(diagnostics: &mut Vec<Self>, now_unix: u64) {
        diagnostics.retain(|d| d.expires_at_unix > now_unix);
    }
}

/// Everything a trial produced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrialReport {
    pub records: Vec<TrialRecord>,
    pub diagnostics: Vec<ThinkingDiagnostic>,
}

/// Current Unix time in seconds.
#[must_use]
pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Replays `plan` on the baseline route read through `env`, then once per
/// variant. A failed call is recorded and the trial goes on; only a variant
/// whose settings do not resolve aborts it, before any call of that run.
///
/// # Errors
/// [`RgaaError`] when the plan is invalid or a run's settings or backend
/// cannot be built.
pub async fn run_trial(
    plan: &TrialPlan,
    env: impl Fn(&str) -> Option<String>,
) -> Result<TrialReport, RgaaError> {
    plan.validate()?;
    let baseline = TrialVariant {
        label: BASELINE.to_string(),
        set: BTreeMap::new(),
    };
    let expires_at_unix = now_unix() + plan.thinking_retention_hours * 3600;
    let mut report = TrialReport::default();
    for run in std::iter::once(&baseline).chain(&plan.variants) {
        let settings = LlmSettings::from_env_with(|k| run.set.get(k).cloned().or_else(|| env(k)))
            .map_err(|e| trial_error(format!("run `{}`: {e}", run.label)))?;
        let mut backend = ChatBackend::new(&settings)?;
        if plan.capture_thinking {
            backend = backend.with_thinking_diagnostics();
        }
        let provenance = backend.provenance();
        for case in &plan.cases {
            let started = Instant::now();
            let outcome = backend.evaluate_traced(&case.prompt).await;
            let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            let mut record = TrialRecord {
                run: run.label.clone(),
                set: run.set.clone(),
                case_id: case.id.clone(),
                criterion: case.criterion.clone(),
                prompt_fingerprint: prompt_fingerprint(&case.prompt),
                provenance: provenance.clone(),
                served_model: None,
                verdict: None,
                error: None,
                usage: None,
                latency_ms,
            };
            match outcome {
                Ok(c) => {
                    record.served_model = c.served_model;
                    record.usage = c.usage;
                    record.verdict = Some(c.response);
                    if let Some(thinking) = c.thinking {
                        report.diagnostics.push(ThinkingDiagnostic {
                            run: run.label.clone(),
                            case_id: case.id.clone(),
                            thinking,
                            expires_at_unix,
                        });
                    }
                }
                Err(e) => record.error = Some(e.to_string()),
            }
            report.records.push(record);
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::spawn_mock_server;

    fn plan(variants: &str) -> String {
        format!(
            r#"{{"cases":[{{"id":"a","criterion":"1.1","prompt":"p1"}},{{"id":"b","criterion":"3.2","prompt":"p2"}}],"variants":{variants}}}"#
        )
    }

    #[test]
    fn a_variant_must_vary_exactly_one_allowed_variable() {
        assert!(TrialPlan::from_json(&plan(
            r#"[{"label":"hi","set":{"RGAA_LLM_REASONING_EFFORT":"high"}}]"#
        ))
        .is_ok());
        for bad in [
            r#"[{"label":"two","set":{"RGAA_LLM_TOP_P":"0.9","RGAA_LLM_SEED":"1"}}]"#,
            r#"[{"label":"none","set":{}}]"#,
            r#"[{"label":"route","set":{"RGAA_LLM_BASE_URL":"https://evil"}}]"#,
            r#"[{"label":"baseline","set":{"RGAA_LLM_SEED":"1"}}]"#,
        ] {
            assert!(TrialPlan::from_json(&plan(bad)).is_err(), "{bad}");
        }
        assert!(TrialPlan::from_json(r#"{"cases":[]}"#).is_err());
    }

    #[test]
    fn expired_diagnostics_are_purged() {
        let d = |t| ThinkingDiagnostic {
            run: "r".into(),
            case_id: "c".into(),
            thinking: "t".into(),
            expires_at_unix: t,
        };
        let mut diags = vec![d(10), d(20)];
        ThinkingDiagnostic::purge_expired(&mut diags, 15);
        assert_eq!(diags, vec![d(20)]);
    }

    fn env(base_url: String) -> impl Fn(&str) -> Option<String> {
        move |k| match k {
            "RGAA_LLM_PROVIDER" => Some("ollama".into()),
            "RGAA_LLM_MODEL" => Some("m".into()),
            "RGAA_LLM_BASE_URL" => Some(base_url.clone()),
            _ => None,
        }
    }

    #[tokio::test]
    async fn every_run_replays_the_same_cases_and_records_what_it_sent() {
        let server = spawn_mock_server(
            r#"{"model":"served-m","usage":{"prompt_tokens":3,"completion_tokens":4,"total_tokens":7},"choices":[{"message":{"content":"{\"verdict\":\"pass\",\"confidence\":0.9,\"justification\":\"ok\"}"}}]}"#,
        );
        let plan = TrialPlan::from_json(&plan(r#"[{"label":"seed","set":{"RGAA_LLM_SEED":"7"}}]"#))
            .unwrap();
        let report = run_trial(&plan, env(server.url())).await.unwrap();

        assert_eq!(report.records.len(), 4);
        assert!(report.diagnostics.is_empty());
        let (base, seed) = report.records.split_at(2);
        for (b, s) in base.iter().zip(seed) {
            assert_eq!(b.case_id, s.case_id);
            assert_eq!(b.prompt_fingerprint, s.prompt_fingerprint);
        }
        assert_eq!(base[0].provenance.seed, None);
        assert_eq!(seed[0].provenance.seed, Some(7));
        assert_eq!(seed[0].run, "seed");
        assert_eq!(seed[0].served_model.as_deref(), Some("served-m"));
        assert_eq!(seed[0].usage.and_then(|u| u.total_tokens), Some(7));
        assert_eq!(
            seed[0].verdict.as_ref().map(|v| v.verdict.as_str()),
            Some("pass")
        );
        assert!(server.last_request().contains("\"random_seed\":7"));
    }

    #[tokio::test]
    async fn thinking_is_captured_apart_only_when_asked() {
        let fixture = include_str!("../tests/fixtures/mistral-thinking.json");
        let server = spawn_mock_server(fixture);
        let mut plan = TrialPlan::from_json(&plan("[]")).unwrap();
        plan.capture_thinking = true;
        plan.thinking_retention_hours = 1;
        let report = run_trial(&plan, env(server.url())).await.unwrap();

        assert_eq!(report.diagnostics.len(), 2);
        let d = &report.diagnostics[0];
        assert!(d.thinking.starts_with("Brouillon"));
        assert!(d.expires_at_unix <= now_unix() + 3600);
        // The audit side keeps the final verdict, never the draft.
        let r = serde_json::to_string(&report.records).unwrap();
        assert!(!r.contains("Brouillon"), "{r}");
    }

    #[tokio::test]
    async fn an_invalid_variant_aborts_before_its_calls() {
        let server = spawn_mock_server(r#"{"verdict":"na","confidence":1,"justification":"x"}"#);
        let plan = TrialPlan::from_json(&plan(
            r#"[{"label":"bad","set":{"RGAA_LLM_REASONING_EFFORT":"none"}}]"#,
        ))
        .unwrap();
        let err = run_trial(&plan, env(server.url())).await.unwrap_err();
        assert!(err.to_string().contains("run `bad`"), "{err}");
    }
}
