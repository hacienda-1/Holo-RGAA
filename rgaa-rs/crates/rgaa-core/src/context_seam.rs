// SPDX-License-Identifier: MIT

//! Read side of the RGAA context seam: an external MCP server or tool writes a
//! versioned `rgaa.context/v1` JSON file; the orchestrator attaches it to the
//! crawl via `CrawlConfig::context_path` and the loader validates it. The
//! loader is deliberately strict about the schema version (pinned constant)
//! and deliberately non-fatal: a missing, corrupt or wrong-version file is a
//! typed rejection in the audit output — it never silently disappears and it
//! never breaks the audit run. No dependency on the writer: only the pinned
//! wire shape travels across the seam.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The pinned schema version. Any other value is a typed rejection — a newer
/// context release must not be misread as v1 data.
pub const RGAA_CONTEXT_SCHEMA: &str = "rgaa.context/v1";

/// Bounded context: the snapshot is informational, so its read side stays
/// small.
pub const MAX_RIVAL_SCORES: usize = 20;
const MAX_STRING: usize = 200;

/// One competitor score entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CompetitorScore {
    /// Competitor identifier (domain or name).
    pub competitor: String,
    /// Conformance score (0.0 to 1.0).
    pub score: f64,
    /// Number of criteria evaluated.
    pub criteria_evaluated: usize,
    /// Number of criteria passing.
    pub criteria_passed: usize,
}

/// Platform-specific quirk or limitation affecting evaluation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlatformQuirk {
    /// Platform identifier (e.g., "meta", "google", "apple").
    pub platform: String,
    /// Human-readable description of the quirk.
    pub description: String,
    /// Criteria IDs affected by this quirk.
    #[serde(default)]
    pub affected_criteria: Vec<String>,
}

/// Browser version information for context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BrowserVersion {
    /// Browser name (e.g., "chrome", "firefox", "safari").
    pub browser: String,
    /// Version string (e.g., "131.0.0").
    pub version: String,
    /// Engine version if applicable (e.g., "webkit", "blink", "gecko").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
}

/// The validated context attached to an audit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Context {
    /// Always `rgaa.context/v1` — the loader refuses anything else.
    pub schema: String,
    /// Competitor conformance scores for comparative context.
    #[serde(default)]
    pub competitor_scores: Vec<CompetitorScore>,
    /// Platform-specific quirks affecting evaluation.
    #[serde(default)]
    pub platform_quirks: Vec<PlatformQuirk>,
    /// Browser versions used or observed during evaluation.
    #[serde(default)]
    pub browser_versions: Vec<BrowserVersion>,
    /// Timestamp when this context was generated (RFC3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated_at: Option<String>,
    /// Caveats or limitations of this context.
    #[serde(default)]
    pub caveats: Vec<String>,
}

/// The audit's context attachment: either the validated context or the typed
/// rejection reason. Both variants are visible in the tool output; neither
/// alters the audit verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ContextStatus {
    Loaded(Context),
    Rejected {
        path: String,
        reason: String,
        /// Always the pinned version, so the caller can compare.
        expected_schema: String,
    },
}

/// The raw v1 wire shape (read side): unknown extra fields are allowed so
/// v1-point releases of the context writer stay readable; the schema version
/// is required.
#[derive(Debug, Deserialize)]
struct RawContextV1 {
    schema: String,
    #[serde(default)]
    competitor_scores: Vec<RawCompetitorScore>,
    #[serde(default)]
    platform_quirks: Vec<RawPlatformQuirk>,
    #[serde(default)]
    browser_versions: Vec<RawBrowserVersion>,
    #[serde(default)]
    generated_at: Option<String>,
    #[serde(default)]
    caveats: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawCompetitorScore {
    competitor: String,
    #[serde(default)]
    score: f64,
    #[serde(default)]
    criteria_evaluated: usize,
    #[serde(default)]
    criteria_passed: usize,
}

#[derive(Debug, Deserialize)]
struct RawPlatformQuirk {
    platform: String,
    description: String,
    #[serde(default)]
    affected_criteria: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawBrowserVersion {
    browser: String,
    version: String,
    #[serde(default)]
    engine: Option<String>,
}

fn clean(text: &str) -> String {
    text.trim().chars().take(MAX_STRING).collect()
}

/// Loads and validates the context at `path`. Never panics, never fabricates:
/// every failure is a `Rejected` with the exact reason.
pub fn load(path: &str) -> ContextStatus {
    let path = clean(path);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            return ContextStatus::Rejected {
                path,
                reason: format!("unreadable: {error}"),
                expected_schema: RGAA_CONTEXT_SCHEMA.to_string(),
            };
        }
    };
    let raw: RawContextV1 = match serde_json::from_str(&text) {
        Ok(raw) => raw,
        Err(error) => {
            return ContextStatus::Rejected {
                path,
                reason: format!("invalid JSON: {error}"),
                expected_schema: RGAA_CONTEXT_SCHEMA.to_string(),
            };
        }
    };
    if raw.schema != RGAA_CONTEXT_SCHEMA {
        return ContextStatus::Rejected {
            path,
            reason: format!("schema `{}` is not `{}`", raw.schema, RGAA_CONTEXT_SCHEMA),
            expected_schema: RGAA_CONTEXT_SCHEMA.to_string(),
        };
    }
    let competitor_scores = raw
        .competitor_scores
        .into_iter()
        .take(MAX_RIVAL_SCORES)
        .filter(|score| !score.competitor.trim().is_empty())
        .map(|score| CompetitorScore {
            competitor: clean(&score.competitor),
            score: score.score.clamp(0.0, 1.0),
            criteria_evaluated: score.criteria_evaluated,
            criteria_passed: score.criteria_passed.min(score.criteria_evaluated),
        })
        .collect();
    let platform_quirks = raw
        .platform_quirks
        .into_iter()
        .take(MAX_RIVAL_SCORES)
        .filter(|quirk| !quirk.platform.trim().is_empty() && !quirk.description.trim().is_empty())
        .map(|quirk| PlatformQuirk {
            platform: clean(&quirk.platform),
            description: clean(&quirk.description),
            affected_criteria: quirk
                .affected_criteria
                .into_iter()
                .take(MAX_RIVAL_SCORES)
                .map(|c| clean(&c))
                .filter(|c| !c.is_empty())
                .collect(),
        })
        .collect();
    let browser_versions = raw
        .browser_versions
        .into_iter()
        .take(MAX_RIVAL_SCORES)
        .filter(|v| !v.browser.trim().is_empty() && !v.version.trim().is_empty())
        .map(|v| BrowserVersion {
            browser: clean(&v.browser),
            version: clean(&v.version),
            engine: v.engine.map(|e| clean(&e)).filter(|e| !e.is_empty()),
        })
        .collect();
    ContextStatus::Loaded(Context {
        schema: RGAA_CONTEXT_SCHEMA.to_string(),
        competitor_scores,
        platform_quirks,
        browser_versions,
        generated_at: raw.generated_at.map(|stamp| clean(&stamp)),
        caveats: raw
            .caveats
            .into_iter()
            .take(MAX_RIVAL_SCORES)
            .map(|c| clean(&c))
            .filter(|c| !c.is_empty())
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)] // tests may expect; request paths return errors (workspace policy)

    use super::*;

    /// Writes a test context to a unique temp path and returns it.
    fn temp_context(body: &str) -> String {
        let path = std::env::temp_dir().join(format!(
            "rgaa-context-seam-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::write(&path, body).expect("fixture writes");
        path.to_string_lossy().to_string()
    }

    const VALID: &str = r#"{
        "schema": "rgaa.context/v1",
        "competitor_scores": [
            {"competitor": "example.com", "score": 0.85, "criteria_evaluated": 106, "criteria_passed": 90},
            {"competitor": "rival.org", "score": 0.72, "criteria_evaluated": 106, "criteria_passed": 76}
        ],
        "platform_quirks": [
            {"platform": "meta", "description": "Dynamic content blocks axe-core", "affected_criteria": ["1.1", "1.2"]}
        ],
        "browser_versions": [
            {"browser": "chrome", "version": "131.0.0", "engine": "blink"},
            {"browser": "firefox", "version": "133.0", "engine": "gecko"}
        ],
        "generated_at": "2026-12-27T10:00:00Z",
        "caveats": ["limited_sample", "meta_quirk"]
    }"#;

    #[test]
    fn valid_context_loads_pinned_and_bounded() {
        let status = load(&temp_context(VALID));
        let ContextStatus::Loaded(context) = status else {
            panic!("valid context must load");
        };
        assert_eq!(context.schema, "rgaa.context/v1");
        assert_eq!(context.competitor_scores.len(), 2);
        assert_eq!(context.competitor_scores[0].competitor, "example.com");
        assert_eq!(context.competitor_scores[0].score, 0.85);
        assert_eq!(context.platform_quirks.len(), 1);
        assert_eq!(context.platform_quirks[0].platform, "meta");
        assert_eq!(context.browser_versions.len(), 2);
        assert_eq!(context.browser_versions[0].browser, "chrome");
        assert_eq!(context.caveats, vec!["limited_sample", "meta_quirk"]);
    }

    #[test]
    fn missing_file_is_a_typed_rejection_not_a_panic() {
        let status = load("/nonexistent/rgaa-context-seam/nope.json");
        let ContextStatus::Rejected { reason, expected_schema, .. } = status else {
            panic!("missing file must be rejected");
        };
        assert!(reason.starts_with("unreadable"));
        assert_eq!(expected_schema, "rgaa.context/v1");
    }

    #[test]
    fn corrupt_json_is_rejected_with_the_parse_reason() {
        let status = load(&temp_context("{\"schema\": "));
        let ContextStatus::Rejected { reason, .. } = status else {
            panic!("corrupt json must be rejected");
        };
        assert!(reason.starts_with("invalid JSON"));
    }

    #[test]
    fn wrong_schema_version_is_rejected_even_if_parseable() {
        let body = VALID.replace("rgaa.context/v1", "rgaa.context/v2");
        let status = load(&temp_context(&body));
        let ContextStatus::Rejected { reason, expected_schema, .. } = status else {
            panic!("v2 must be rejected");
        };
        assert!(reason.contains("rgaa.context/v2"));
        assert_eq!(expected_schema, "rgaa.context/v1", "the pinned version travels with the rejection");
    }

    #[test]
    fn bounds_are_enforced_on_the_read_side() {
        let mut scores = String::from("[");
        for index in 0..30 {
            scores.push_str(&format!(
                r#"{{"competitor": "c{index}", "score": 0.5, "criteria_evaluated": 10, "criteria_passed": 5}}"#
            ));
            if index < 29 {
                scores.push(',');
            }
        }
        scores.push(']');
        let body = format!(
            r#"{{"schema": "rgaa.context/v1", "competitor_scores": {scores}}}"#
        );
        let status = load(&temp_context(&body));
        let ContextStatus::Loaded(context) = status else {
            panic!("bounded context must load");
        };
        assert_eq!(context.competitor_scores.len(), MAX_RIVAL_SCORES);
    }

    #[test]
    fn score_clamped_to_valid_range() {
        let body = r#"{"schema": "rgaa.context/v1", "competitor_scores": [{"competitor": "test", "score": 1.5, "criteria_evaluated": 10, "criteria_passed": 15}]}"#;
        let status = load(&temp_context(body));
        let ContextStatus::Loaded(context) = status else {
            panic!("must load");
        };
        assert_eq!(context.competitor_scores[0].score, 1.0);
        assert_eq!(context.competitor_scores[0].criteria_passed, 10);
    }

    #[test]
    fn empty_competitor_is_filtered() {
        let body = r#"{"schema": "rgaa.context/v1", "competitor_scores": [{"competitor": "", "score": 0.5, "criteria_evaluated": 10, "criteria_passed": 5}, {"competitor": "valid", "score": 0.8, "criteria_evaluated": 10, "criteria_passed": 8}]}"#;
        let status = load(&temp_context(body));
        let ContextStatus::Loaded(context) = status else {
            panic!("must load");
        };
        assert_eq!(context.competitor_scores.len(), 1);
        assert_eq!(context.competitor_scores[0].competitor, "valid");
    }
}