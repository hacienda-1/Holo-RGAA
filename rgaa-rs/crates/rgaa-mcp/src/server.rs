use crate::tools::*;
use rmcp::{tool, tool_handler, tool_router, ErrorData, ServerHandler};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{env, path::PathBuf, sync::Arc};

pub type ScreenshotWriter = Arc<dyn Fn(&[u8]) -> Result<(), String> + Send + Sync>;

use rgaa_core::{AuditType, CrawlConfig};
use rgaa_license::LicenseGate;
use rgaa_orchestrator::Orchestrator;

use crate::groups::{gating_group, GroupGate, LicenseGroups};
use crate::license::{denial_error_data_for_tool, tool_license, LicenseOutcome, ToolLicense};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AnalyzeRequest {
    pub url: String,
    #[serde(default)]
    pub config: AnalyzeConfigInput,
    #[serde(default)]
    pub viewport_width: Option<u32>,
    #[serde(default)]
    pub viewport_height: Option<u32>,
}

impl AnalyzeRequest {
    /// Validates that the URL is a valid http/https URL and returns the request if valid.
    pub fn malformed(url: &str) -> Result<Self, McpFailure> {
        let request = Self {
            url: url.into(),
            config: Default::default(),
            viewport_width: None,
            viewport_height: None,
        };
        request.to_domain().map(|_| request)
    }

    /// Converts MCP AnalyzeRequest to domain AnalyzeRequest, validating and mapping fields.
    ///
    /// Validates viewport consistency, maps pre_scan_actions, cookies, screenshot config,
    /// advanced_rules, needs_review_policy, and igt_tools to domain types.
    fn to_domain(
        &self,
    ) -> Result<(rgaa_obscura::AnalyzeRequest, Option<ScreenshotWriter>), McpFailure> {
        if self.viewport_height.is_some() && self.viewport_width.is_none() {
            return Err(McpFailure::invalid(
                "viewportHeight requires viewportWidth to be set",
            ));
        }
        let config = &self.config;
        let mut screenshot_writer: Option<ScreenshotWriter> = None;
        let actions = config
            .pre_scan_actions
            .iter()
            .map(|action| match action {
                PreScanActionInput::Click { selector } => rgaa_obscura::PreScanAction::Click {
                    selector: selector.clone(),
                },
                PreScanActionInput::Fill { selector, value } => rgaa_obscura::PreScanAction::Fill {
                    selector: selector.clone(),
                    value: value.clone(),
                },
                PreScanActionInput::WaitFor { selector, state } => {
                    rgaa_obscura::PreScanAction::WaitFor {
                        selector: selector.clone(),
                        state: match *state {
                            crate::tools::WaitForState::Visible => {
                                rgaa_obscura::WaitForState::Visible
                            }
                            crate::tools::WaitForState::Attached => {
                                rgaa_obscura::WaitForState::Attached
                            }
                            crate::tools::WaitForState::Hidden => {
                                rgaa_obscura::WaitForState::Hidden
                            }
                            crate::tools::WaitForState::Detached => {
                                rgaa_obscura::WaitForState::Detached
                            }
                        },
                    }
                }
            })
            .collect();
        let domain = rgaa_obscura::AnalyzeRequest {
            url: self.url.clone(),
            config: rgaa_obscura::AnalyzeConfig {
                profile: config.profile.clone(),
                viewport: rgaa_obscura::Viewport {
                    width: self.viewport_width.unwrap_or(config.viewport_width),
                    height: self.viewport_height.unwrap_or(config.viewport_height),
                },
                selector: config.selector.clone(),
                pre_scan_actions: actions,
                cookie_references: config
                    .cookies
                    .iter()
                    .map(|cookie| rgaa_obscura::CookieReference::from(cookie.clone()))
                    .collect(),
                screenshot: match &config.screenshot {
                    Some(screenshot) => {
                        let mut screenshot = screenshot.clone();
                        if let Some(path) = screenshot.save_to.as_deref() {
                            let (resolved, output) =
                                crate::tools::path_guard::output_file_path(path)?;
                            screenshot.save_to = Some(resolved.to_string_lossy().into_owned());
                            screenshot_writer = Some(Arc::new(move |bytes| output.write(bytes)));
                        }
                        screenshot.into()
                    }
                    None => Default::default(),
                },
                advanced_rule_policy: config
                    .advanced_rules
                    .as_ref()
                    .map(|v| match v.as_str() {
                        "thorough" | "standard" => rgaa_obscura::AdvancedRulePolicy::Enabled,
                        _ => rgaa_obscura::AdvancedRulePolicy::Disabled,
                    })
                    .unwrap_or_default(),
                needs_review_policy: config
                    .needs_review_policy
                    .clone()
                    .map(Into::into)
                    .unwrap_or_default(),
                igt_tools: config.igt_tools.clone().unwrap_or_default(),
                timeout_ms: config.timeout_ms.unwrap_or(30_000),
                retry_limit: config.retry_limit.unwrap_or(0),
                concurrency: 1,
            },
        };
        domain
            .validate()
            .map_err(|error| McpFailure::invalid(error.to_string()))?;
        Ok((domain, screenshot_writer))
    }
}

/// Input of `run_analysis_plugin`. There is deliberately no status field.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunAnalysisPluginInput {
    pub url: String,
    pub plugin: String,
    /// Absent or explicit `null` becomes `{}` so `PluginOptions` keeps its defaults.
    #[serde(
        default = "default_plugin_options",
        deserialize_with = "deserialize_plugin_options"
    )]
    pub options: serde_json::Value,
}

fn default_plugin_options() -> serde_json::Value {
    serde_json::json!({})
}

fn deserialize_plugin_options<'de, D>(deserializer: D) -> Result<serde_json::Value, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.unwrap_or_else(default_plugin_options))
}

/// Proofs only: a verdict would violate R-P1.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunAnalysisPluginResponse {
    pub preuves: Vec<rgaa_analysis::Preuve>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ListAnalysisPluginsResponse {
    pub plugins: Vec<rgaa_analysis::PluginInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RemediationRequest {
    pub issues: Vec<RemediationIssueInput>,
}

impl RemediationRequest {
    pub fn validate_issue_count(count: usize) -> Result<(), McpFailure> {
        (1..=25)
            .contains(&count)
            .then_some(())
            .ok_or_else(|| McpFailure::invalid("issues must contain between 1 and 25 items"))
    }
}

/// Arguments for `get_test_methodology`: one RGAA test key, e.g. `"1.2.3"`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GetTestMethodologyRequest {
    pub test: String,
}

/// `get_test_methodology` response: the official method for the test, taken
/// from `RGAA/methodologies.json` (DISIC/accessibilite.numerique.gouv.fr) at
/// the pinned commit. `methodology` is `None` when the key is not an RGAA test.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GetTestMethodologyResponse {
    pub test: String,
    pub methodology: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CatalogSearchInput {
    /// Reference catalog (currently `rgaa`).
    #[serde(default = "default_catalog_referentiel")]
    pub referentiel: String,
    /// Optional result family: `criteres`, `methodologies`, or `moteurs`.
    #[serde(default = "default_catalog_type")]
    pub type_resultat: String,
    /// Exact criterion ID or test key, depending on `type_resultat`.
    #[serde(default)]
    pub critere: Option<String>,
    /// Exact primary engine (`AxeCore`, `Deterministic`, `Holo`, `Human`) or plugin ID.
    #[serde(default)]
    pub moteur: Option<String>,
    /// Exact referential version.
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

fn default_catalog_referentiel() -> String {
    "rgaa".to_owned()
}
fn default_catalog_type() -> String {
    "criteres".to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GuidedTestRequest {
    pub test: GuidedTestInput,
}

#[derive(Debug, Clone)]
pub struct McpFailure {
    code: ErrorCode,
    message: String,
}

impl McpFailure {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::InvalidInput,
            message: message.into(),
        }
    }
    pub fn policy(message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::PolicyDenied,
            message: message.into(),
        }
    }
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::UnsupportedConfiguration,
            message: message.into(),
        }
    }
    pub fn execution(message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::ExecutionFailed,
            message: message.into(),
        }
    }
    pub fn incomplete(message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::IncompleteResult,
            message: message.into(),
        }
    }
    pub fn empty(message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::EmptyResult,
            message: message.into(),
        }
    }
    pub fn code(&self) -> &'static str {
        self.code.as_str()
    }
    /// Map a domain error from the audit pipeline to its MCP failure class.
    /// Egress and licence failures map to `PolicyDenied`.
    #[allow(dead_code)]
    fn from_rgaa_error(err: rgaa_core::RgaaError) -> Self {
        use rgaa_core::RgaaError;
        match err {
            RgaaError::CriterionNotFound(_)
            | RgaaError::InvalidCriterion(_)
            | RgaaError::MissingId(_)
            | RgaaError::MissingField(_)
            | RgaaError::DuplicateFindingId(_)
            | RgaaError::InvalidStatus(_)
            | RgaaError::InvalidBundleFingerprint
            | RgaaError::NonConformityNotFound(_)
            | RgaaError::Analysis { .. } => Self::invalid(err.to_string()),
            RgaaError::UnsupportedSchemaVersion(_) => Self::unsupported(err.to_string()),
            RgaaError::EaaProfile(_) => Self::execution(err.to_string()),
            RgaaError::IncompleteEvidence(_) => Self::incomplete(err.to_string()),
            RgaaError::Egress(_) | RgaaError::License(_) => Self::policy(err.to_string()),
            RgaaError::Llm { .. }
            | RgaaError::RateLimited { .. }
            | RgaaError::Timeout { .. }
            | RgaaError::Crawl(_)
            | RgaaError::Browser(_)
            | RgaaError::AxeCore(_)
            | RgaaError::Holo3(_)
            | RgaaError::Media(_)
            | RgaaError::Storage(_)
            | RgaaError::Http(_) => Self::execution(err.to_string()),
        }
    }
    pub fn into_error_data(self) -> ErrorData {
        let message = format!("{}: {}", self.code.as_str(), redact(&self.message));
        let data = Some(serde_json::json!({ "code": self.code.as_str() }));
        match self.code {
            ErrorCode::InvalidInput
            | ErrorCode::UnsupportedConfiguration
            | ErrorCode::EmptyResult => ErrorData::invalid_params(message, data),
            _ => ErrorData::internal_error(message, data),
        }
    }
}

async fn validate_analyze_egress(url: &str) -> Result<(), McpFailure> {
    rgaa_orchestrator::egress::validate_audit_url(url)
        .await
        .map_err(|_| McpFailure::policy("URL must resolve only to a public address"))
}

fn require_final_url(final_url: Option<&str>) -> Result<&str, McpFailure> {
    final_url.ok_or_else(|| McpFailure::policy("browser did not report the final URL"))
}

const SECRET_KEYS: &[&str] = &[
    "password",
    "passwd",
    "pwd",
    "secret",
    "token",
    "cookie",
    "authorization",
    "api_key",
    "apikey",
    "api-key",
    "access_key",
    "access_token",
    "client_secret",
    "session",
];

pub(crate) fn redact(input: &str) -> String {
    let input = redact_url_userinfo(input);
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0;
    while cursor < input.len() {
        match next_secret_value_from(&input, cursor) {
            Some((start, end)) => {
                output.push_str(&input[cursor..start]);
                output.push_str("[REDACTED]");
                cursor = end;
            }
            None => {
                output.push_str(&input[cursor..]);
                break;
            }
        }
    }
    output
}

fn redact_values(input: &str, secrets: &std::collections::BTreeMap<String, String>) -> String {
    let mut message = input.to_owned();
    for value in secrets.values().filter(|value| !value.is_empty()) {
        message = message.replace(value, "[REDACTED]");
    }
    redact(&message)
}

fn redact_json_values(
    value: &mut serde_json::Value,
    secrets: &std::collections::BTreeMap<String, String>,
) {
    match value {
        serde_json::Value::String(text) => {
            for secret in secrets.values().filter(|secret| !secret.is_empty()) {
                *text = text.replace(secret, "[REDACTED]");
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                redact_json_values(item, secrets);
            }
        }
        serde_json::Value::Object(items) => {
            for item in items.values_mut() {
                redact_json_values(item, secrets);
            }
        }
        _ => {}
    }
}

fn redact_url_userinfo(input: &str) -> String {
    let mut result = input.to_string();
    let Some(scheme_end) = result.find("://") else {
        return result;
    };
    let auth_start = scheme_end + 3;
    let authority_end = result[auth_start..]
        .find(['/', '?', '#'])
        .map(|i| auth_start + i)
        .unwrap_or(result.len());
    if let Some(at) = result[auth_start..authority_end].rfind('@') {
        let userinfo_end = auth_start + at;
        if result[auth_start..userinfo_end].contains(':') {
            result.replace_range(auth_start..userinfo_end, "[REDACTED]");
        }
    }
    result
}

fn next_secret_value_from(input: &str, from_offset: usize) -> Option<(usize, usize)> {
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut best: Option<(usize, usize)> = None;
    for key in SECRET_KEYS {
        let mut search = from_offset;
        while let Some(rel) = lower[search..].find(key) {
            let abs = search + rel;
            let boundary_ok = abs == 0 || !is_ident(bytes[abs - 1]);
            let after = abs + key.len();
            if boundary_ok && after < bytes.len() {
                let mut j = after;
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                    j += 1;
                }
                if j < bytes.len() && matches!(bytes[j], b'=' | b':') {
                    let candidate = secret_value_range(input, j + 1);
                    if best.is_none_or(|(start, _)| candidate.0 < start) {
                        best = Some(candidate);
                    }
                }
            }
            search = after.max(abs + 1);
        }
    }
    best
}

fn secret_value_range(input: &str, value_start: usize) -> (usize, usize) {
    let bytes = input.as_bytes();
    let mut value = value_start;
    while value < bytes.len() && matches!(bytes[value], b' ' | b'\t') {
        value += 1;
    }
    for scheme in ["bearer", "basic"] {
        if starts_with_ci(input, value, scheme) {
            let after = value + scheme.len();
            if after >= bytes.len() || !is_ident(bytes[after]) {
                let mut token_start = after;
                while token_start < bytes.len() && matches!(bytes[token_start], b' ' | b'\t') {
                    token_start += 1;
                }
                return (token_start, token_until_delimiter(input, token_start));
            }
        }
    }
    (value_start, value_end(input, value_start))
}

fn token_until_delimiter(input: &str, start: usize) -> usize {
    let bytes = input.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | b',' | b'}' | b']' | b'"' | b'\'' | b'\n' | b'\r' => break,
            _ => i += 1,
        }
    }
    i
}

fn starts_with_ci(input: &str, at: usize, word: &str) -> bool {
    input
        .as_bytes()
        .get(at..at.saturating_add(word.len()))
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(word.as_bytes()))
}

fn value_end(input: &str, start: usize) -> usize {
    let bytes = input.as_bytes();
    let mut start = start;
    while start < bytes.len() && matches!(bytes[start], b' ' | b'\t') {
        start += 1;
    }
    if start >= bytes.len() {
        return start;
    }
    if matches!(bytes[start], b'"' | b'\'') {
        let quote = bytes[start];
        let mut i = start + 1;
        while i < bytes.len() {
            if bytes[i] == quote && bytes[i - 1] != b'\\' {
                return i + 1;
            }
            i += 1;
        }
        return bytes.len();
    }
    token_until_delimiter(input, start)
}

fn is_ident(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

pub trait AnalyzeService: Send + Sync {
    fn analyze(
        &self,
        request: rgaa_obscura::AnalyzeRequest,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<rgaa_obscura::AnalyzePageResult, McpFailure>>
                + Send
                + '_,
        >,
    >;

    fn analyze_with_screenshot_writer(
        &self,
        request: rgaa_obscura::AnalyzeRequest,
        _screenshot_writer: Option<ScreenshotWriter>,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<rgaa_obscura::AnalyzePageResult, McpFailure>>
                + Send
                + '_,
        >,
    > {
        self.analyze(request)
    }
}

pub trait RemediationService: Send + Sync {
    fn remediate(
        &self,
        issues: Vec<rgaa_remediation::RemediationIssue>,
    ) -> Result<Vec<rgaa_remediation::RemediationOutcome>, McpFailure>;
}

pub trait GuidedService: Send + Sync {
    fn run(
        &self,
        test: rgaa_obscura::GuidedTest,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<rgaa_obscura::GuidedRunResult, McpFailure>>
                + Send
                + '_,
        >,
    >;

    /// Replay a page state and re-run axe-core on it (#514). Services without
    /// a browser keep the default: the replay is then `unverified`.
    fn replay(
        &self,
        _request: rgaa_obscura::StateReplayRequest,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<rgaa_obscura::StateReplay, McpFailure>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async { Err(McpFailure::execution("state replay is not available")) })
    }
}

pub trait AuditOrchestrationService: Send + Sync {
    fn run_audit(
        &self,
        url: &str,
        config: &CrawlConfig,
        audit_type: AuditType,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<rgaa_core::AuditResult, String>> + Send + '_>,
    >;

    /// Audits every URL of a campaign (#1038), reporting each outcome through
    /// `observer` as it lands. The default runs the URLs one after the other
    /// through [`Self::run_audit`]; the production service overrides it with
    /// the orchestrator's bounded fan-out.
    fn run_batch(
        &self,
        urls: Vec<String>,
        config: CrawlConfig,
        observer: rgaa_orchestrator::BatchObserver,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async move {
            for url in urls {
                let outcome = self.run_audit(&url, &config, config.audit_type).await;
                observer(&url, outcome.as_ref().map_err(String::as_str));
            }
            Ok(())
        })
    }
}

/// A dossier operation (#562) run on the Local SQLite store, returning the JSON the tool answers.
pub type LocalStoreOp = Box<
    dyn FnOnce(
            &rgaa_local_store::Storage,
        ) -> Result<serde_json::Value, rgaa_local_store::StorageError>
        + Send,
>;

const DOSSIERS_LOCAL_SEULEMENT: &str =
    "les dossiers de mission ne sont pris en charge que par le stockage Local pour l'instant";

/// Persistence behind `audit_url` and `get_audit_result` (ADR 0009).
pub trait AuditStorageService: Send + Sync {
    /// Stores a finished audit under its own `audit_id`. An `Err` is reported
    /// to the caller as `stored: false` with the message as `storage_error`;
    /// it never fails the audit itself.
    fn save_audit<'a>(
        &'a self,
        audit: &'a rgaa_core::AuditResult,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>>;

    fn get_audit(
        &self,
        audit_id: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Option<rgaa_core::AuditResult>, String>>
                + Send
                + '_,
        >,
    >;

    fn list_audits(
        &self,
        limit: usize,
        offset: usize,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<rgaa_local_store::AuditSummary>, String>>
                + Send
                + '_,
        >,
    >;

    /// Appends a review decision on a stored audit (append-only, ADR 0009: the
    /// audit itself is never rewritten). Only the Local backend records them yet.
    fn append_review_decision<'a>(
        &'a self,
        _audit_id: &'a str,
        _decision: &'a rgaa_core::ReviewDecision,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Err(DECISIONS_NON_PRISES_EN_CHARGE.to_owned()) })
    }

    /// Review decisions on `audit_id`, in the order they were appended.
    fn review_decisions<'a>(
        &'a self,
        _audit_id: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<rgaa_core::ReviewDecision>, String>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async { Err(DECISIONS_NON_PRISES_EN_CHARGE.to_owned()) })
    }
    /// Runs a dossier operation (#562) on the Local store. Only the Local backend has dossiers.
    fn local_store<'a>(
        &'a self,
        _op: LocalStoreOp,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<serde_json::Value, String>> + Send + 'a>,
    > {
        Box::pin(async { Err(DOSSIERS_LOCAL_SEULEMENT.to_owned()) })
    }

    /// Stores a campaign batch (#1038) as the JSON its owner serialised, so it
    /// outlives the process. `expires_at` is unix seconds.
    fn save_batch<'a>(
        &'a self,
        _batch_id: &'a str,
        _record: String,
        _expires_at: i64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Err(NO_BATCH_STORAGE.to_owned()) })
    }

    fn get_batch<'a>(
        &'a self,
        _batch_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<String>, String>> + Send + 'a>,
    > {
        Box::pin(async { Err(NO_BATCH_STORAGE.to_owned()) })
    }
}

/// `organization_id` of the `audit_run` that `a11y.audit_url` binds: the MCP server
/// serves a single agency and has no organization of its own (#1167).
pub const ORGANISATION_MONO_AGENCE: &str = "local";

/// What [`ToolServer::comptes_des_audits_cibles`] resolved for one call (#1160).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditsCibles {
    /// The owning account of each targeted audit; `None`: unbound or not stored.
    pub comptes: Vec<Option<String>>,
    pub action: crate::autorisation::Action,
    /// The previous audit a `reaudit` without `reference_audit_id` compares with.
    pub reference_implicite: Option<String>,
}

/// Runs a dossier operation and maps its failure: a refused input is `INVALID_INPUT`.
async fn dossier_op(
    storage: &dyn AuditStorageService,
    op: LocalStoreOp,
) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
    storage
        .local_store(op)
        .await
        .map(rmcp::handler::server::wrapper::Json)
        .map_err(|e| {
            // The store words a refused input `invalid dossier: ...` and an unknown id `not found: ...`.
            let failure = if e.contains("invalid dossier:") || e.contains("not found: ") {
                McpFailure::invalid(e)
            } else {
                McpFailure::execution(e)
            };
            failure.into_error_data()
        })
}

async fn stored_audit(
    storage: &dyn AuditStorageService,
    audit_id: &str,
) -> Result<Option<rgaa_core::AuditResult>, ErrorData> {
    storage
        .get_audit(audit_id)
        .await
        .map_err(|e| McpFailure::execution(e).into_error_data())
}

/// The audit stored just before `audit_id` on the same URL (history is newest first).
async fn previous_audit_id(
    storage: &dyn AuditStorageService,
    audit_id: &str,
    url: &str,
) -> Result<Option<String>, String> {
    const PAGE: usize = 200;
    let mut current: Option<(chrono::DateTime<chrono::Utc>, String)> = None;
    let mut offset = 0;
    loop {
        let page = storage.list_audits(PAGE, offset).await?;
        for summary in &page {
            // The Instance API stores the id lowercase while the audit keeps its own case.
            if summary.id.eq_ignore_ascii_case(audit_id) {
                current = Some((summary.created_at, summary.id.clone()));
                continue;
            }
            // Compare with the current audit's sort key, not its position: a save between
            // two pages shifts OFFSET and replays newer rows on the next page.
            if let Some((at, id)) = &current {
                if summary.url == url && (summary.created_at, &summary.id) < (*at, id) {
                    return Ok(Some(summary.id.clone()));
                }
            }
        }
        if page.len() < PAGE {
            return Ok(None);
        }
        offset += PAGE;
    }
}

const NO_BATCH_STORAGE: &str = "no batch storage is configured for this server";

/// Backends without an append-only decision log (Instance, none) say so explicitly.
const DECISIONS_NON_PRISES_EN_CHARGE: &str =
    "ce stockage n'enregistre pas encore les décisions de revue (Mode Local uniquement)";

/// Analysis plugins are exposed through this narrow seam so the tool schema
/// can be tested without a browser (P-00 §7).
pub trait AnalysisService: Send + Sync {
    fn list(&self) -> Vec<rgaa_analysis::PluginInfo>;
    fn run(
        &self,
        url: &str,
        plugin: &str,
        options: &serde_json::Value,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<rgaa_analysis::Preuve>, McpFailure>>
                + Send
                + '_,
        >,
    >;
}

/// Default service: the registry built from the plugins linked into this binary.
pub struct RegistryAnalysisService {
    registry: Result<rgaa_analysis::Registry, String>,
    bridge: Arc<LazyObscuraBridge>,
}

impl RegistryAnalysisService {
    /// Builds the registry once, at service construction.
    #[must_use]
    pub fn new() -> Self {
        Self::with_bridge(Arc::new(LazyObscuraBridge::new(
            rgaa_obscura::ObscuraBridge::from_env(),
        )))
    }

    #[must_use]
    pub fn with_bridge(bridge: Arc<LazyObscuraBridge>) -> Self {
        Self {
            registry: rgaa_plugins::default_registry().map_err(|error| error.to_string()),
            bridge,
        }
    }
}

impl Default for RegistryAnalysisService {
    fn default() -> Self {
        Self::new()
    }
}

impl AnalysisService for RegistryAnalysisService {
    fn list(&self) -> Vec<rgaa_analysis::PluginInfo> {
        match &self.registry {
            Ok(registry) => registry.list(),
            Err(error) => {
                tracing::error!(error = %error, "registre des plugins d'analyse indisponible");
                Vec::new()
            }
        }
    }

    fn run(
        &self,
        url: &str,
        plugin: &str,
        options: &serde_json::Value,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<rgaa_analysis::Preuve>, McpFailure>>
                + Send
                + '_,
        >,
    > {
        let url = url.to_owned();
        let plugin_id = plugin.to_owned();
        let options = options.clone();
        let bridge = Arc::clone(&self.bridge);
        Box::pin(async move {
            let registry = self.registry.as_ref().map_err(|error| {
                McpFailure::execution(format!("registre des plugins indisponible : {error}"))
            })?;
            let plugin = registry.get(&plugin_id).ok_or_else(|| {
                McpFailure::invalid(format!("plugin d'analyse inconnu : {plugin_id}"))
            })?;
            // Only `motion` watches the page over time (`duree_s`, 10 s by default).
            let observation = (plugin_id == "motion").then(|| {
                options
                    .get("duree_s")
                    .and_then(serde_json::Value::as_u64)
                    .map_or(
                        rgaa_obscura::DEFAULT_OBSERVATION,
                        std::time::Duration::from_secs,
                    )
            });
            let capture = bridge.capture_analysis_page(&url, observation).await?;
            let frames = capture.frames.map_err(|error| {
                McpFailure::execution(format!("observation de la page impossible : {error}"))
            })?;
            let mut dom_json: serde_json::Value = serde_json::from_str(&capture.dom_snapshot.json)
                .map_err(|error| {
                    McpFailure::execution(format!("capture DOM invalide : {error}"))
                })?;
            if plugin_id == "images" {
                if let Some(images) = dom_json.get("images_for_plugins").cloned() {
                    dom_json["images"] = images;
                }
            }
            let dom_snapshot = rgaa_analysis::DomSnapshot::new(dom_json.to_string());
            let resource_fetcher =
                rgaa_obscura::SameOriginResourceFetcher::new(&url).map_err(McpFailure::invalid)?;
            run_analysis_on_capture(
                plugin,
                &url,
                &options,
                &dom_snapshot,
                &capture.ax_tree,
                &capture.screenshot,
                capture.dpr,
                capture.lang_declared.as_deref(),
                &resource_fetcher,
                &frames,
            )
            .await
            .map_err(|error| McpFailure::execution(error.to_string()))
        })
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_analysis_on_capture(
    plugin: &dyn rgaa_analysis::AnalysisPlugin,
    url: &str,
    options: &serde_json::Value,
    dom_snapshot: &rgaa_analysis::DomSnapshot,
    ax_tree: &rgaa_analysis::AxTree,
    screenshot: &rgaa_analysis::RgbaImage,
    dpr: f32,
    lang_declared: Option<&str>,
    resources: &dyn rgaa_analysis::ResourceFetcher,
    frames: &[rgaa_analysis::Frame],
) -> rgaa_analysis::Result<Vec<rgaa_analysis::Preuve>> {
    let capture = rgaa_analysis::PageCapture {
        url,
        dom_snapshot,
        ax_tree: Some(ax_tree),
        screenshot: Some(screenshot),
        dpr,
        resources,
        lang_declared,
        frames,
    };
    rgaa_analysis::run_plugin_on_capture(plugin, &capture, options).await
}

pub struct LazyObscuraBridge {
    bridge: tokio::sync::Mutex<rgaa_obscura::ObscuraBridge>,
}

impl LazyObscuraBridge {
    pub fn new(bridge: rgaa_obscura::ObscuraBridge) -> Self {
        Self {
            bridge: tokio::sync::Mutex::new(bridge),
        }
    }

    async fn ensure_started(
        &self,
    ) -> Result<tokio::sync::MutexGuard<'_, rgaa_obscura::ObscuraBridge>, McpFailure> {
        let mut guard = self.bridge.lock().await;
        if guard.server_is_running().map_err(|error| {
            McpFailure::unsupported(format!("obscura browser service unavailable: {error}"))
        })? {
            return Ok(guard);
        }
        guard.stop_server().await;
        guard.start_server().await.map_err(|error| {
            McpFailure::unsupported(format!("obscura browser service unavailable: {error}"))
        })?;
        Ok(guard)
    }

    async fn capture_analysis_page(
        &self,
        url: &str,
        observation: Option<std::time::Duration>,
    ) -> Result<rgaa_obscura::AnalysisPageCapture, McpFailure> {
        self.ensure_started()
            .await?
            .capture_observed_page(url, observation)
            .await
            .map_err(classify_obscura_error)
    }

    pub(crate) async fn capture_network_with_evidence(
        &self,
        url: &str,
        host_is_public: &(dyn Fn(&str) -> bool + Sync),
        script: &str,
    ) -> Result<(rgaa_obscura::NetworkCapture, Option<serde_json::Value>), McpFailure> {
        self.ensure_started()
            .await?
            .capture_network_with_evidence(url, Some(host_is_public), script)
            .await
            .map_err(McpFailure::execution)
    }
}

fn classify_obscura_error(error: rgaa_obscura::ObscuraError) -> McpFailure {
    match &error {
        rgaa_obscura::ObscuraError::Validation(_) => McpFailure::invalid(error.to_string()),
        rgaa_obscura::ObscuraError::UnsupportedConfiguration(_) => {
            McpFailure::unsupported(error.to_string())
        }
        rgaa_obscura::ObscuraError::PolicyDenied(_) => McpFailure::policy(error.to_string()),
        rgaa_obscura::ObscuraError::ProcessStartup(_) => McpFailure::unsupported(error.to_string()),
        _ => McpFailure::execution(error.to_string()),
    }
}

pub struct ObscuraAnalyzeService {
    bridge: Arc<LazyObscuraBridge>,
}

impl ObscuraAnalyzeService {
    pub fn new(bridge: Arc<LazyObscuraBridge>) -> Self {
        Self { bridge }
    }
}

impl AnalyzeService for ObscuraAnalyzeService {
    fn analyze(
        &self,
        request: rgaa_obscura::AnalyzeRequest,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<rgaa_obscura::AnalyzePageResult, McpFailure>>
                + Send
                + '_,
        >,
    > {
        self.analyze_with_screenshot_writer(request, None)
    }

    fn analyze_with_screenshot_writer(
        &self,
        request: rgaa_obscura::AnalyzeRequest,
        screenshot_writer: Option<ScreenshotWriter>,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<rgaa_obscura::AnalyzePageResult, McpFailure>>
                + Send
                + '_,
        >,
    > {
        let bridge = Arc::clone(&self.bridge);
        Box::pin(async move {
            let guard = bridge.ensure_started().await?;
            let writer = move |_: &str, bytes: &[u8]| {
                screenshot_writer
                    .as_ref()
                    .map_or(Ok(()), |writer| writer(bytes))
            };
            guard
                .analyze_with_screenshot_writer(&request, Some(&writer))
                .await
                .map_err(classify_obscura_error)
        })
    }
}

pub struct RemediationServiceImpl {
    policy: rgaa_remediation::RemediationPolicy,
    source_root: Option<PathBuf>,
}

impl Default for RemediationServiceImpl {
    fn default() -> Self {
        Self {
            policy: Default::default(),
            source_root: env::var_os("RGAA_SOURCE_ROOT").map(PathBuf::from),
        }
    }
}

impl RemediationService for RemediationServiceImpl {
    fn remediate(
        &self,
        issues: Vec<rgaa_remediation::RemediationIssue>,
    ) -> Result<Vec<rgaa_remediation::RemediationOutcome>, McpFailure> {
        let mut outcomes = Vec::with_capacity(issues.len());
        for mut issue in issues {
            if let Some(root) = &self.source_root {
                match rgaa_remediation::read_server_source(root, &issue) {
                    Ok(source) => issue.element_html = source,
                    Err(error) => {
                        // A bad source location must not discard the other issues'
                        // proposals: report this issue alone and keep going.
                        let (code, message) = match error {
                            rgaa_remediation::RemediationError::NeedsReview { reason, .. } => {
                                (rgaa_remediation::RemediationErrorCode::NeedsReview, reason)
                            }
                            error => (
                                rgaa_remediation::RemediationErrorCode::NeedsReview,
                                error.to_string(),
                            ),
                        };
                        outcomes.push(rgaa_remediation::RemediationOutcome::Error(
                            rgaa_remediation::RemediationErrorInfo {
                                issue_id: issue.id.clone(),
                                code,
                                message,
                            },
                        ));
                        continue;
                    }
                }
            }
            let framework = match issue.framework {
                Some(framework) => framework,
                None => rgaa_remediation::detect_framework(&issue.element_html)
                    .unwrap_or(rgaa_remediation::Framework::React),
            };
            let batch = rgaa_remediation::remediate(
                &[issue],
                &self.policy,
                rgaa_remediation::adapter_for(framework),
            )
            .map_err(|error| McpFailure::execution(error.to_string()))?;
            outcomes.extend(batch);
        }
        Ok(outcomes)
    }
}

pub struct ObscuraGuidedService {
    bridge: Arc<LazyObscuraBridge>,
}

impl ObscuraGuidedService {
    pub fn new(bridge: Arc<LazyObscuraBridge>) -> Self {
        Self { bridge }
    }
}

impl GuidedService for ObscuraGuidedService {
    fn run(
        &self,
        test: rgaa_obscura::GuidedTest,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<rgaa_obscura::GuidedRunResult, McpFailure>>
                + Send
                + '_,
        >,
    > {
        let bridge = Arc::clone(&self.bridge);
        Box::pin(async move {
            let guard = bridge.ensure_started().await?;
            guard
                .run_guided_test(&test)
                .await
                .map_err(classify_obscura_error)
        })
    }

    fn replay(
        &self,
        request: rgaa_obscura::StateReplayRequest,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<rgaa_obscura::StateReplay, McpFailure>>
                + Send
                + '_,
        >,
    > {
        let bridge = Arc::clone(&self.bridge);
        Box::pin(async move {
            let guard = bridge.ensure_started().await?;
            guard
                .replay_state(&request)
                .await
                .map_err(classify_obscura_error)
        })
    }
}

pub struct OrchestrationService {
    orchestrator: Orchestrator,
}

impl OrchestrationService {
    pub fn new() -> Self {
        Self {
            orchestrator: Orchestrator::new(),
        }
    }
}

impl Default for OrchestrationService {
    fn default() -> Self {
        Self::new()
    }
}

impl AuditOrchestrationService for OrchestrationService {
    fn run_audit(
        &self,
        url: &str,
        config: &CrawlConfig,
        audit_type: AuditType,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<rgaa_core::AuditResult, String>> + Send + '_>,
    > {
        let url = url.to_string();
        let mut config = config.clone();
        config.audit_type = audit_type;
        Box::pin(async move { self.orchestrator.run_crawl_and_audit(&url, &config).await })
    }

    fn run_batch(
        &self,
        urls: Vec<String>,
        config: CrawlConfig,
        observer: rgaa_orchestrator::BatchObserver,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async move {
            self.orchestrator
                .run_batch_observed(&urls, &config, observer)
                .await
                .map(|_| ())
        })
    }
}

/// No backend: nothing is stored, and `audit_url` says so (`stored: false`).
pub struct NoOpStorageService;

impl AuditStorageService for NoOpStorageService {
    fn save_audit<'a>(
        &'a self,
        _audit: &'a rgaa_core::AuditResult,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Err("no audit storage is configured for this server".to_owned()) })
    }

    fn get_audit(
        &self,
        _audit_id: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Option<rgaa_core::AuditResult>, String>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async move { Ok(None) })
    }

    fn list_audits(
        &self,
        _limit: usize,
        _offset: usize,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<rgaa_local_store::AuditSummary>, String>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async { Err("no audit storage is configured for this server".to_owned()) })
    }
}

/// Mode Local (ADR 0009): the SQLite database the TUI and `rgaa history`
/// already use, so an audit run from an agent shows up there too.
pub struct LocalAuditStorage {
    db_path: Result<std::path::PathBuf, String>,
    read_only: bool,
}

impl LocalAuditStorage {
    pub fn new(db_path: std::path::PathBuf) -> Self {
        Self {
            db_path: Ok(db_path),
            read_only: false,
        }
    }

    /// `~/.rgaa/audits.db` opened for reading only (migration source): the
    /// database is never created, initialised or written.
    pub fn read_only_from_home() -> Self {
        Self {
            read_only: true,
            ..Self::from_home()
        }
    }

    /// `~/.rgaa/audits.db`. A missing home directory is not fatal at startup:
    /// every save then reports it as `storage_error`.
    pub fn from_home() -> Self {
        Self {
            db_path: rgaa_local_store::default_db_path().map_err(|e| e.to_string()),
            read_only: false,
        }
    }

    /// SQLite is blocking: each call opens its own connection off the
    /// async workers.
    async fn with_store<T: Send + 'static>(
        &self,
        op: impl FnOnce(&rgaa_local_store::Storage) -> Result<T, rgaa_local_store::StorageError>
            + Send
            + 'static,
    ) -> Result<T, String> {
        let path = self.db_path.clone()?;
        let read_only = self.read_only;
        tokio::task::spawn_blocking(move || {
            let store = if read_only {
                rgaa_local_store::Storage::open_read_only(&path)?
            } else {
                rgaa_local_store::Storage::new(&path)?
            };
            op(&store)
        })
        .await
        .map_err(|e| format!("local audit storage task failed: {e}"))?
        .map_err(|e| format!("local audit storage: {e}"))
    }
}

impl AuditStorageService for LocalAuditStorage {
    fn save_audit<'a>(
        &'a self,
        audit: &'a rgaa_core::AuditResult,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        let audit = audit.clone();
        Box::pin(async move {
            self.with_store(move |store| store.save_audit(&audit).map(|_| ()))
                .await
        })
    }

    fn get_audit(
        &self,
        audit_id: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Option<rgaa_core::AuditResult>, String>>
                + Send
                + '_,
        >,
    > {
        let audit_id = audit_id.to_owned();
        Box::pin(async move {
            self.with_store(move |store| store.get_audit(&audit_id))
                .await
        })
    }

    fn list_audits(
        &self,
        limit: usize,
        offset: usize,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<rgaa_local_store::AuditSummary>, String>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async move {
            self.with_store(move |store| store.list_audits(limit, offset))
                .await
        })
    }

    fn local_store<'a>(
        &'a self,
        op: LocalStoreOp,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<serde_json::Value, String>> + Send + 'a>,
    > {
        Box::pin(async move { self.with_store(op).await })
    }

    fn append_review_decision<'a>(
        &'a self,
        audit_id: &'a str,
        decision: &'a rgaa_core::ReviewDecision,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        let (audit_id, decision) = (audit_id.to_owned(), decision.clone());
        Box::pin(async move {
            self.with_store(move |store| store.append_review_decision(&audit_id, &decision))
                .await
        })
    }

    fn save_batch<'a>(
        &'a self,
        batch_id: &'a str,
        record: String,
        expires_at: i64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        let batch_id = batch_id.to_owned();
        Box::pin(async move {
            self.with_store(move |store| store.save_batch(&batch_id, &record, expires_at))
                .await
        })
    }

    fn review_decisions<'a>(
        &'a self,
        audit_id: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<rgaa_core::ReviewDecision>, String>>
                + Send
                + 'a,
        >,
    > {
        let audit_id = audit_id.to_owned();
        Box::pin(async move {
            self.with_store(move |store| store.review_decisions_for_audit(&audit_id))
                .await
        })
    }

    fn get_batch<'a>(
        &'a self,
        batch_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<String>, String>> + Send + 'a>,
    > {
        let batch_id = batch_id.to_owned();
        Box::pin(async move {
            self.with_store(move |store| store.get_batch(&batch_id))
                .await
        })
    }
}

/// Mode Instance backed by the authenticated `/v1/audits` API.
pub struct InstanceAuditStorage {
    client: reqwest::Client,
    base_url: reqwest::Url,
    api_key: String,
}

const INSTANCE_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

impl InstanceAuditStorage {
    pub fn new(base_url: &str, api_key: String) -> Result<Self, String> {
        let mut base_url =
            reqwest::Url::parse(base_url).map_err(|_| "invalid RGAA_INSTANCE_URL".to_owned())?;
        if !matches!(base_url.scheme(), "http" | "https")
            || base_url.host_str().is_none()
            || !base_url.username().is_empty()
            || base_url.password().is_some()
            || api_key.trim().is_empty()
        {
            return Err("invalid Instance storage configuration".to_owned());
        }
        if !base_url.path().ends_with('/') {
            let path = format!("{}/", base_url.path());
            base_url.set_path(&path);
        }
        let client = reqwest::Client::builder()
            .timeout(INSTANCE_REQUEST_TIMEOUT)
            .build()
            .map_err(|_| "instance_http_client_initialization_failed".to_owned())?;
        Ok(Self {
            client,
            base_url,
            api_key,
        })
    }

    pub fn from_env() -> Result<Self, String> {
        let base_url = std::env::var("RGAA_INSTANCE_URL")
            .map_err(|_| "instance_storage_not_configured".to_owned())?;
        let api_key = std::env::var("RGAA_INSTANCE_API_KEY")
            .ok()
            .filter(|key| !key.trim().is_empty())
            .or_else(|| {
                keyring::Entry::new("rgaa", "instance_api_key")
                    .ok()?
                    .get_password()
                    .ok()
            })
            .ok_or_else(|| "instance_storage_credentials_missing".to_owned())?;
        Self::new(&base_url, api_key)
    }

    fn endpoint(&self, parts: &[&str]) -> Result<reqwest::Url, String> {
        let mut url = self.base_url.clone();
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| "invalid Instance API base URL".to_owned())?;
            segments.pop_if_empty();
            segments.extend(["v1", "audits"]);
            segments.extend(parts.iter().copied());
        }
        Ok(url)
    }

    async fn fetch_audit(&self, audit_id: &str) -> Result<Option<rgaa_core::AuditResult>, String> {
        let url = self.endpoint(&[audit_id])?;
        let response = self
            .client
            .get(url)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(|_| "instance_backend_unavailable".to_owned())?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(instance_http_error(response.status()));
        }
        response
            .json()
            .await
            .map(Some)
            .map_err(|_| "instance_invalid_response".to_owned())
    }

    async fn write_audit(&self, audit: &rgaa_core::AuditResult) -> Result<(), String> {
        let url = self.endpoint(&[])?;
        let response = self
            .client
            .post(url)
            .bearer_auth(&self.api_key)
            .json(audit)
            .send()
            .await;
        match response {
            Ok(response) if response.status().is_success() => Ok(()),
            Ok(response) if response.status() == reqwest::StatusCode::CONFLICT => {
                Err("content_conflict".to_owned())
            }
            Ok(response) if response.status().is_client_error() => {
                Err(instance_http_error(response.status()))
            }
            Ok(_) | Err(_) => match self.fetch_audit(&audit.audit_id).await {
                Ok(Some(stored)) if matches!((serde_json::to_value(&stored), serde_json::to_value(audit)), (Ok(stored), Ok(expected)) if stored == expected) => {
                    Ok(())
                }
                Ok(Some(_)) => Err("content_conflict".to_owned()),
                Ok(None) => Err("instance_backend_unavailable".to_owned()),
                Err(_) => Err("outcome_unknown".to_owned()),
            },
        }
    }
}

struct UnavailableAuditStorage(String);

impl AuditStorageService for UnavailableAuditStorage {
    fn save_audit<'a>(
        &'a self,
        _audit: &'a rgaa_core::AuditResult,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        let error = self.0.clone();
        Box::pin(async move { Err(error.to_owned()) })
    }

    fn get_audit(
        &self,
        _audit_id: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Option<rgaa_core::AuditResult>, String>>
                + Send
                + '_,
        >,
    > {
        let error = self.0.clone();
        Box::pin(async move { Err(error.to_owned()) })
    }

    fn list_audits(
        &self,
        _limit: usize,
        _offset: usize,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<rgaa_local_store::AuditSummary>, String>>
                + Send
                + '_,
        >,
    > {
        let error = self.0.clone();
        Box::pin(async move { Err(error.to_owned()) })
    }
}

/// Selects one backend at process startup. Instance misconfiguration never falls back to Local.
pub fn configured_audit_storage() -> Arc<dyn AuditStorageService> {
    if std::env::var("RGAA_STORAGE_MODE").is_ok_and(|mode| mode.eq_ignore_ascii_case("instance")) {
        return match InstanceAuditStorage::from_env() {
            Ok(storage) => Arc::new(storage),
            Err(error) => Arc::new(UnavailableAuditStorage(error)),
        };
    }
    Arc::new(LocalAuditStorage::from_home())
}

fn instance_http_error(status: reqwest::StatusCode) -> String {
    match status {
        reqwest::StatusCode::UNAUTHORIZED => "authentication_or_license_refused".to_owned(),
        reqwest::StatusCode::FORBIDDEN => "scope_refused".to_owned(),
        reqwest::StatusCode::PAYMENT_REQUIRED => "license_refused".to_owned(),
        reqwest::StatusCode::TOO_MANY_REQUESTS => "quota_exhausted".to_owned(),
        _ => format!("instance_http_{}", status.as_u16()),
    }
}

impl AuditStorageService for InstanceAuditStorage {
    fn save_audit<'a>(
        &'a self,
        audit: &'a rgaa_core::AuditResult,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move { self.write_audit(audit).await })
    }

    fn get_audit(
        &self,
        audit_id: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Option<rgaa_core::AuditResult>, String>>
                + Send
                + '_,
        >,
    > {
        let audit_id = audit_id.to_owned();
        Box::pin(async move { self.fetch_audit(&audit_id).await })
    }

    fn list_audits(
        &self,
        limit: usize,
        offset: usize,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<rgaa_local_store::AuditSummary>, String>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async move {
            let mut url = self.endpoint(&[])?;
            url.query_pairs_mut()
                .append_pair("limit", &limit.clamp(1, 200).to_string())
                .append_pair("offset", &offset.to_string());
            let response = self
                .client
                .get(url)
                .bearer_auth(&self.api_key)
                .send()
                .await
                .map_err(|_| "instance_backend_unavailable".to_owned())?;
            if !response.status().is_success() {
                return Err(instance_http_error(response.status()));
            }
            response
                .json()
                .await
                .map_err(|_| "instance_invalid_response".to_owned())
        })
    }
}

fn outcome_issue_id(outcome: &rgaa_remediation::RemediationOutcome) -> &str {
    match outcome {
        rgaa_remediation::RemediationOutcome::Ok(guidance) => &guidance.issue_id,
        rgaa_remediation::RemediationOutcome::Error(error) => &error.issue_id,
    }
}

fn validate_outcomes(
    input_ids: &[String],
    outcomes: &[rgaa_remediation::RemediationOutcome],
) -> Result<(), McpFailure> {
    if outcomes.len() != input_ids.len() {
        return Err(McpFailure::incomplete(
            "remediation returned a different number of outcomes than inputs",
        ));
    }
    for (index, outcome) in outcomes.iter().enumerate() {
        if outcome_issue_id(outcome) != input_ids[index] {
            return Err(McpFailure::incomplete(
                "remediation outcomes are not correlated with input issues",
            ));
        }
    }
    Ok(())
}

fn to_json_value<T: Serialize>(
    value: &T,
) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
    serde_json::to_value(value)
        .map(rmcp::handler::server::wrapper::Json)
        .map_err(|e| ErrorData::internal_error(format!("serialize batch response: {e}"), None))
}

pub struct ToolServer {
    analyze_service: Arc<dyn AnalyzeService>,
    remediation_service: Arc<dyn RemediationService>,
    guided_service: Arc<dyn GuidedService>,
    audit_service: Arc<dyn AuditOrchestrationService>,
    storage_service: Arc<dyn AuditStorageService>,
    rgesn_bridge: Arc<LazyObscuraBridge>,
    analysis_service: Arc<dyn AnalysisService>,
    license: Arc<LicenseGate>,
    group_gate: Arc<dyn GroupGate>,
    capability_profile: crate::registry::CapabilityProfile,
    seo_import_provider: Arc<dyn crate::tools::seo::SeoImportProvider>,
}

impl ToolServer {
    /// #1160: the owning account of every stored audit a call targets (see
    /// [`crate::autorisation::audits_cibles_outil`]), with the action required on each. An
    /// audit without an `audit_run` binding, or an id that is not stored, counts as `None`.
    /// A `reaudit` without `reference_audit_id` also resolves the previous audit it would
    /// compare with, and returns its id so the caller pins it: the tool then reads exactly
    /// the audit that was checked.
    pub async fn comptes_des_audits_cibles(
        &self,
        tool: &str,
        arguments: &serde_json::Value,
    ) -> Result<Option<AuditsCibles>, String> {
        let Some((ids, action)) = crate::autorisation::audits_cibles_outil(tool, arguments) else {
            return Ok(None);
        };
        let storage = self.storage_service.as_ref();
        let implicite = matches!(tool, "reaudit" | "a11y.reaudit")
            && arguments
                .get("reference_audit_id")
                .is_none_or(serde_json::Value::is_null);
        let mut cibles = AuditsCibles {
            comptes: Vec::with_capacity(ids.len() + 1),
            action,
            reference_implicite: None,
        };
        for (position, id) in ids.iter().enumerate() {
            let audit = storage.get_audit(id).await?;
            // #1202: a replay also declares its account; an audit of another one is refused.
            let declare = matches!(tool, "verify_replay" | "a11y.verify_replay").then(|| {
                arguments
                    .get("account_id")
                    .and_then(serde_json::Value::as_str)
            });
            cibles.comptes.push(
                audit
                    .as_ref()
                    .and_then(crate::autorisation::compte_de_l_audit)
                    .filter(|compte| declare.is_none_or(|declare| declare == Some(*compte)))
                    .map(str::to_owned),
            );
            let Some(audit) = audit.filter(|_| implicite && position == 0) else {
                continue;
            };
            if let Some(precedent) = previous_audit_id(storage, &audit.audit_id, &audit.url).await?
            {
                let precedent_audit = storage.get_audit(&precedent).await?;
                cibles.comptes.push(
                    precedent_audit
                        .as_ref()
                        .and_then(crate::autorisation::compte_de_l_audit)
                        .map(str::to_owned),
                );
                cibles.reference_implicite = Some(precedent);
            }
        }
        Ok(Some(cibles))
    }

    /// #1160: `a11y.list_audits` in identity mode. Only audits bound to an account that
    /// `visible` admits are listed, newest first; `limit` and `offset` count those audits
    /// only. An audit without an `audit_run` binding is never listed.
    pub async fn list_audits_visibles(
        &self,
        input: ListAuditsInput,
        visible: &(dyn Fn(&str) -> bool + Sync),
    ) -> Result<Vec<AuditSummaryDto>, ErrorData> {
        // shortcut: reads every stored audit to find its account; add the account to the
        // summaries if a history grows past a few thousand audits.
        const PAGE: usize = 200;
        self.admit("a11y.list_audits")?;
        let storage = self.storage_service.as_ref();
        let failure = |e: String| McpFailure::execution(e).into_error_data();
        let limit = input.limit.clamp(1, 200);
        let mut skipped = 0;
        let mut listed = Vec::new();
        let mut offset = 0;
        // Sort key of the last scanned row: a save between two pages shifts OFFSET and
        // replays rows already scanned, which this skips (same rule as `previous_audit_id`).
        let mut last: Option<(chrono::DateTime<chrono::Utc>, String)> = None;
        loop {
            let page = storage.list_audits(PAGE, offset).await.map_err(failure)?;
            let full = page.len() == PAGE;
            for summary in page {
                let key = (summary.created_at, summary.id.clone());
                if last.as_ref().is_some_and(|last| &key >= last) {
                    continue;
                }
                last = Some(key);
                let audit = storage.get_audit(&summary.id).await.map_err(failure)?;
                if !audit
                    .as_ref()
                    .and_then(crate::autorisation::compte_de_l_audit)
                    .is_some_and(visible)
                {
                    continue;
                }
                if skipped < input.offset {
                    skipped += 1;
                    continue;
                }
                listed.push(AuditSummaryDto::from(summary));
                if listed.len() == limit {
                    return Ok(listed);
                }
            }
            if !full {
                return Ok(listed);
            }
            offset += PAGE;
        }
    }

    /// Canonical names declared in the unique registry (#1036).
    #[must_use]
    pub const fn tool_names() -> &'static [&'static str] {
        crate::registry::CANONICAL_NAMES
    }

    pub fn new(
        analyze: Arc<dyn AnalyzeService>,
        remediation: Arc<dyn RemediationService>,
        guided: Arc<dyn GuidedService>,
        audit: Arc<dyn AuditOrchestrationService>,
        storage: Arc<dyn AuditStorageService>,
    ) -> Self {
        Self::new_with_analysis(
            analyze,
            remediation,
            guided,
            audit,
            storage,
            Arc::new(RegistryAnalysisService::new()),
        )
    }

    pub fn new_with_analysis(
        analyze: Arc<dyn AnalyzeService>,
        remediation: Arc<dyn RemediationService>,
        guided: Arc<dyn GuidedService>,
        audit: Arc<dyn AuditOrchestrationService>,
        storage: Arc<dyn AuditStorageService>,
        analysis: Arc<dyn AnalysisService>,
    ) -> Self {
        let license = Arc::new(LicenseGate::from_env(
            false,
            crate::license::upgrade_url_from_env(),
        ));
        Self {
            analyze_service: analyze,
            remediation_service: remediation,
            guided_service: guided,
            audit_service: audit,
            storage_service: storage,
            rgesn_bridge: Arc::new(LazyObscuraBridge::new(
                rgaa_obscura::ObscuraBridge::from_env().with_deferred_ephemeral_port(),
            )),
            analysis_service: analysis,
            // Local default: tier gating from the installed licence, no
            // quota (a counter in a user-writable file is not enforceable on
            // the user's own machine). The hosted HTTP server replaces it
            // with a metering gate through `with_license`.
            license: Arc::clone(&license),
            group_gate: Arc::new(LicenseGroups::new(Arc::clone(&license))),
            // Embedded callers keep the full registry. Production entry points select a profile.
            capability_profile: crate::registry::CapabilityProfile::Developer,
            seo_import_provider: Arc::new(crate::tools::seo::NoSeoImports),
        }
    }

    /// Replaces the licence gate every tool call is checked against.
    pub fn with_license(mut self, gate: Arc<LicenseGate>) -> Self {
        self.group_gate = Arc::new(LicenseGroups::new(Arc::clone(&gate)));
        self.license = gate;
        self
    }

    pub fn license(&self) -> &Arc<LicenseGate> {
        &self.license
    }

    /// Replaces the installed-plugin/licence gate used for tool discovery.
    pub fn with_group_gate(mut self, gate: Arc<dyn GroupGate>) -> Self {
        self.group_gate = gate;
        self
    }

    /// Selects the discovery and dispatch profile independently of licence gates.
    pub fn with_capability_profile(mut self, profile: crate::registry::CapabilityProfile) -> Self {
        self.capability_profile = profile;
        self
    }

    /// Whether a canonical tool or compatibility alias belongs to this server profile.
    pub fn allows_tool(&self, name: &str) -> bool {
        crate::registry::entry(name).map_or(
            // Dispatch still accepts bare legacy names the registry does not know:
            // only the unrestricted profile lets them through.
            self.capability_profile == crate::registry::CapabilityProfile::Developer,
            |entry| self.capability_profile.includes(entry),
        )
    }

    /// The refusal both transports return for a tool outside this server's profile (#1049).
    pub fn profile_refusal(&self, name: &str) -> Result<(), ErrorData> {
        if self.allows_tool(name) {
            return Ok(());
        }
        Err(ErrorData::invalid_params(
            format!("tool is not available in the configured capability profile: {name}"),
            None,
        ))
    }

    /// Searches the embedded RGAA reference catalog with stable ordering and bounded pagination.
    pub fn catalog_search(
        &self,
        input: CatalogSearchInput,
    ) -> Result<serde_json::Value, McpFailure> {
        const VERSION: &str = "4.1.2";
        let CatalogSearchInput {
            referentiel,
            type_resultat,
            critere,
            moteur,
            version,
            limit,
            offset,
        } = input;
        if referentiel != "rgaa" || version.as_deref().is_some_and(|v| v != VERSION) {
            return Err(McpFailure::invalid("unsupported referentiel or version"));
        }
        let limit = limit.unwrap_or(100);
        let offset = offset.unwrap_or(0);
        if !(1..=500).contains(&limit) || offset > 1_000_000 {
            return Err(McpFailure::invalid(
                "pagination is outside the allowed bounds",
            ));
        }
        let criteria = rgaa_core::RgaaCriteria::all();
        let items: Vec<serde_json::Value> = match type_resultat.as_str() {
            "criteres" => criteria.iter().filter_map(|c| {
                let engine = rgaa_core::EnginePlan::primary(c.id).map(|e| format!("{e:?}"))?;
                (critere.as_deref().is_none_or(|id| id == c.id) && moteur.as_deref().is_none_or(|m| m == engine))
                    .then(|| serde_json::json!({"id":c.id,"titre":c.title,"classification":format!("{:?}",c.classification),"moteur":engine}))
            }).collect(),
            "methodologies" => rgaa_core::RgaaMethodologies::all().iter().filter_map(|(test, steps)| {
                let criterion = test.rsplit_once('.').map(|(id, _)| id)?;
                let engine = rgaa_core::EnginePlan::primary(criterion).map(|e| format!("{e:?}"))?;
                (critere.as_deref().is_none_or(|id| id == test || id == criterion)
                    && moteur.as_deref().is_none_or(|m| m == engine))
                    .then(|| serde_json::json!({"test":test,"critere":criterion,"moteur":engine,"etapes":steps,"source_commit":rgaa_core::METHODOLOGIES_COMMIT}))
            }).collect(),
            "moteurs" => {
                let mut plugins = self.analysis_service.list();
                plugins.sort_by(|a, b| a.id.cmp(&b.id));
                plugins.into_iter().filter(|plugin| {
                critere.as_deref().is_none_or(|id| plugin.tests.iter().any(|test| test == id || test.starts_with(&format!("{id}."))))
                    && moteur.as_deref().is_none_or(|id| id == plugin.id)
                }).map(|plugin| serde_json::json!({"id":plugin.id,"version_moteur":plugin.version,"tests":plugin.tests,"type":plugin.kind,"modeles":plugin.models,"commande":plugin.commande,"sha256_executable":plugin.sha256_executable})).collect()
            }
            _ => return Err(McpFailure::invalid("type_resultat must be criteres, methodologies, or moteurs")),
        };
        let total = items.len();
        Ok(
            serde_json::json!({"referentiel":referentiel,"version":VERSION,"type":type_resultat,"total":total,"limit":limit,"offset":offset,"items":items.into_iter().skip(offset).take(limit).collect::<Vec<_>>() }),
        )
    }

    /// Replaces the account-scoped, read-only provider used to enrich SEO snapshots.
    pub fn with_seo_import_provider(
        mut self,
        provider: Arc<dyn crate::tools::seo::SeoImportProvider>,
    ) -> Self {
        self.seo_import_provider = provider;
        self
    }

    /// Returns only canonical tools covered by the installed plugins/licence.
    pub fn available_tool_names(&self) -> Vec<&'static str> {
        crate::registry::TOOLS
            .iter()
            .filter(|entry| self.capability_profile.includes(entry))
            .filter(|entry| entry.is_available(self.group_gate.as_ref()))
            .map(|entry| entry.name)
            .collect()
    }

    /// The canonical MCP tools (with their registered schemas), minus those whose
    /// group is not enabled. Legacy aliases are excluded by construction (#1035).
    pub fn available_tools(&self) -> Vec<rmcp::model::Tool> {
        let router = Self::tool_router();
        crate::registry::TOOLS
            .iter()
            .filter(|entry| self.capability_profile.includes(entry))
            .filter(|entry| entry.is_available(self.group_gate.as_ref()))
            .filter_map(|entry| entry.route_in(&router))
            .collect()
    }

    /// The licence decision for one call of `tool`. Consumes quota when the
    /// tool is metered and the call is admitted; a refusal consumes nothing.
    ///
    /// The tool methods call this themselves, so call it directly only to
    /// ask, never before calling a tool (that would meter twice).
    pub fn check_tool(&self, tool: &str) -> Option<LicenseOutcome> {
        let (feature, cost) = match tool_license(tool)? {
            ToolLicense::Exempt => return Some(LicenseOutcome::Exempt),
            ToolLicense::Access(feature) => (feature, 0),
            ToolLicense::Metered(feature, units) => (feature, units),
        };
        Some(match self.license.check(feature, cost) {
            Ok(admission) => LicenseOutcome::Admitted(admission),
            Err(denial) => LicenseOutcome::Denied(denial),
        })
    }

    /// The check at the top of every tool method.
    fn admit(&self, tool: &'static str) -> Result<(), ErrorData> {
        let Some(outcome) = self.check_tool(tool) else {
            // A tool without a licence class is a wiring bug: refuse rather
            // than run it unmetered.
            return Err(
                McpFailure::policy(format!("no licence class for tool `{tool}`")).into_error_data(),
            );
        };
        let refused = match &outcome {
            LicenseOutcome::Denied(denial) => {
                tracing::info!(
                    tool,
                    code = denial.error.code(),
                    tier = %denial.tier,
                    "licence refused tool call"
                );
                Some(denial_error_data_for_tool(tool, denial))
            }
            LicenseOutcome::Exempt | LicenseOutcome::Admitted(_) => None,
        };
        crate::license::record(outcome);
        refused.map_or(Ok(()), Err)
    }
}

/// Why a corrected file's page did not make it into the diff.
enum FileFailure {
    TimedOut,
    Failed(String),
}

impl ToolServer {
    /// Re-analyse one page through the injected [`AnalyzeService`] under a
    /// hard time budget.
    ///
    /// The timeout is applied here, around the service call, rather than
    /// being passed to the analyzer as a config value: an analyzer that
    /// hangs before it reads its own config would ignore the latter, which
    /// is exactly the case the budget exists for.
    async fn verify_one_page(
        &self,
        url: &str,
        budget: std::time::Duration,
    ) -> Result<Vec<rgaa_core::Finding>, FileFailure> {
        let request = AnalyzeRequest {
            url: url.to_string(),
            config: Default::default(),
            viewport_width: None,
            viewport_height: None,
        };
        let (domain, screenshot_writer) = match request.to_domain() {
            Ok(domain) => domain,
            Err(failure) => return Err(FileFailure::Failed(failure.message)),
        };
        if let Err(failure) = validate_analyze_egress(&domain.url).await {
            return Err(FileFailure::Failed(failure.message));
        }
        let analysis = async {
            let result = self
                .analyze_service
                .analyze_with_screenshot_writer(domain, screenshot_writer)
                .await?;
            validate_analyze_egress(require_final_url(result.final_url.as_deref())?).await?;
            Ok::<_, McpFailure>(result)
        };
        match tokio::time::timeout(budget, analysis).await {
            Err(_) => Err(FileFailure::TimedOut),
            Ok(Err(failure)) => Err(FileFailure::Failed(failure.message)),
            Ok(Ok(result)) => Ok(result.findings),
        }
    }
}

macro_rules! tool_router_impl {
    ($($extra_tool:item)*) => {
        #[tool_router(vis = "pub")]
        impl ToolServer {
            $($extra_tool)*
                #[tool(name = "seo.list_controls", description = "Read the versioned reference list of deterministic SEO, AEO, GEO, structured-data and RGAA-crosswalk controls: stable ID, family, data source, nature (exigence, recommandation or repere) and which engine evaluates it.")]
                pub fn seo_list_controls(&self) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("seo.list_controls")?;
                    crate::tools::seo::seo_list_controls().map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "seo.evaluate", description = "Evaluate every deterministic SEO/AEO/GEO/schema control on a frozen snapshot (captured pages, robots.txt, sitemaps, Search Console, GA4, CrUX, PageSpeed and Trends exports). Pure and replayable: the same snapshot yields the same report and SHA-256. Verdicts are conforme, non_conforme, a_revoir, rien_a_signaler, non_evalue or non_applicable; only an exigence can be non_conforme; no aggregated score. Search queries only appear as SHA-256 fingerprints.")]
                pub async fn seo_evaluate(&self, request: rmcp::handler::server::wrapper::Parameters<EvaluateSeoInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("seo.evaluate")?;
                    let input = request.0;
                    // Évaluation CPU : hors des fils du runtime, qui servent les autres requêtes.
                    tokio::task::spawn_blocking(move || crate::tools::seo::seo_evaluate(input))
                        .await
                        .map_err(|e| McpFailure::execution(format!("évaluation SEO interrompue : {e}")))
                        .and_then(|r| r)
                        .map(rmcp::handler::server::wrapper::Json)
                        .map_err(McpFailure::into_error_data)
                }
                #[tool(name = "seo.snapshot_on_audit_run", description = "Freeze and deterministically evaluate a bounded SEO snapshot inside the shared global audit run. SEO observations are separate from RGAA findings and compliance rates; absent Search Console, GA4, PSI, CrUX and Matomo inputs remain explicit.")]
                pub async fn seo_snapshot_on_audit_run(&self, request: rmcp::handler::server::wrapper::Parameters<SeoSnapshotInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("seo.snapshot_on_audit_run")?;
                    let input = request.0;
                    crate::tools::seo::validate_seo_site(&input.snapshot)
                        .map_err(McpFailure::into_error_data)?;
                    let resolved = self.seo_import_provider
                        .resolve_binding(&input.run_id)
                        .await
                        .map_err(|e| McpFailure::execution(format!("liaison audit run : {e}")))
                        .map_err(McpFailure::into_error_data)?;
                    let binding = crate::tools::seo::validate_run_binding(&input, resolved)
                        .map_err(McpFailure::into_error_data)?;
                    let imports = self.seo_import_provider
                        .import(&binding.account_id)
                        .await
                        .map_err(|e| McpFailure::execution(format!("import SEO : {e}")))
                        .map_err(McpFailure::into_error_data)?;
                    let result = tokio::task::spawn_blocking(move || crate::tools::seo::seo_snapshot(input, binding, imports))
                        .await
                        .map_err(|e| McpFailure::execution(format!("instantané SEO interrompu : {e}")).into_error_data())?
                        .map_err(McpFailure::into_error_data)?;
                    Ok(rmcp::handler::server::wrapper::Json(result))
                }
                #[tool(name = "seo.collect_performance", description = "Collect PageSpeed Insights (mobile and desktop: performance, SEO, accessibility audits) and CrUX field data (URL, then origin) for one public URL with the agency Google API key, and return the `psi`, `crux` and `crux_absents` snapshot sections to merge before `seo.evaluate`. Reads no client data.")]
                pub async fn seo_collect_performance(&self, request: rmcp::handler::server::wrapper::Parameters<CollectPerformanceInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("seo.collect_performance")?;
                    crate::tools::seo::seo_collect_performance(request.0).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "eaa.get_profile", description = "Read the embedded EAA e-commerce profile and its sources. The profile is a technical draft and records no operator applicability, conformity or presumption.")]
                pub fn eaa_get_profile(&self) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("eaa.get_profile")?;
                    get_eaa_profile().map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "eaa.get_requirement", description = "Read one requirement, its registered review controls and technical crosswalk entry from the embedded EAA draft profile. This read-only tool makes no operator applicability or conformity decision.")]
                pub fn eaa_get_requirement(&self, request: rmcp::handler::server::wrapper::Parameters<GetEaaRequirementInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("eaa.get_requirement")?;
                    get_eaa_requirement(request.0).map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "a11y.rgesn_audit", description = "Audit RGESN des 78 critères sur une URL publique ou depuis une capture JSON de fixture, avec rattachement facultatif à un audit_run. La capture URL inclut réseau et preuve de page en un seul passage. Aucun score n'est calculé ; les critères incomplets restent à revoir.")]
                pub async fn a11y_rgesn_audit(&self, request: rmcp::handler::server::wrapper::Parameters<RgesnAuditInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("a11y.rgesn_audit")?;
                    let input = request.0;
                    let trusted = crate::tools::rgesn::trusted_binding(&input, self.seo_import_provider.as_ref())
                        .await
                        .map_err(McpFailure::into_error_data)?;
                    crate::tools::rgesn_audit_run(input, &self.rgesn_bridge, trusted).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.cartographier_compte_client", description = "Cartographier les actifs d'un compte client en lecture seule.")]
                pub async fn cartographier_compte_client(&self, request: rmcp::handler::server::wrapper::Parameters<CompteClientInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("compte.cartographier_compte_client")?;
                    compte_client_read(request.0, "cartographie").await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.auditer_compte_client", description = "Auditer les groupes actifs d'un compte client.")]
                pub async fn auditer_compte_client(&self, request: rmcp::handler::server::wrapper::Parameters<AuditerCompteClientInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("compte.auditer_compte_client")?;
                    let input = request.0;
                    validate_account_id(&input.compte_id).map_err(McpFailure::into_error_data)?;
                    if let Err(error) = Arc::clone(&self.license)
                        .track_followed_account_async(input.compte_id.clone()).await
                    {
                        tracing::warn!(%error, "monthly followed-account count was not saved");
                    }
                    auditer_compte_client(input).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.opportunites_compte_client", description = "Lire les opportunités déterministes d'un compte client.")]
                pub async fn opportunites_compte_client(&self, request: rmcp::handler::server::wrapper::Parameters<CompteClientInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("compte.opportunites_compte_client")?;
                    compte_client_read(request.0, "opportunites").await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.veille_ecarts", description = "Lire les écarts de veille d'un compte client.")]
                pub async fn veille_ecarts(&self, request: rmcp::handler::server::wrapper::Parameters<CompteClientInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("compte.veille_ecarts")?;
                    compte_client_read(request.0, "veille/ecarts").await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.list_comptes_clients", description = "List agency accounts with bounded pagination; includes status and follow-up end date.")]
                pub async fn compte_list(&self, request: rmcp::handler::server::wrapper::Parameters<CompteListInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    let input = request.0;
                    if input.limit.is_some_and(|n| n == 0 || n > 500) || input.offset.is_some_and(|n| n > 1_000_000) { return Err(McpFailure::invalid("pagination is outside the allowed bounds").into_error_data()); }
                    let query = format!("?limit={}&offset={}", input.limit.unwrap_or(100), input.offset.unwrap_or(0));
                    let value = compte_request(reqwest::Method::GET, &format!("/v1/comptes{query}"), None).await.map_err(McpFailure::into_error_data)?;
                    Ok(rmcp::handler::server::wrapper::Json(value))
                }
                #[tool(name = "compte.get_compte_client", description = "Read one agency account, including its status and whether a mandate is recorded.")]
                pub async fn compte_get(&self, request: rmcp::handler::server::wrapper::Parameters<CompteGetInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    validate_account_id(&request.0.id).map_err(McpFailure::into_error_data)?;
                    let value = compte_request(reqwest::Method::GET, &format!("/v1/comptes/{}", request.0.id), None).await.map_err(McpFailure::into_error_data)?;
                    Ok(rmcp::handler::server::wrapper::Json(value))
                }
                #[tool(name = "compte.creer_compte_client", description = "Create an account as a prospect. Conversion to client remains a human action.")]
                pub async fn compte_create(&self, request: rmcp::handler::server::wrapper::Parameters<CompteCreateInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    let nom = request.0.nom.trim();
                    if nom.is_empty() || nom.chars().count() > 200 { return Err(McpFailure::invalid("account name must contain 1 to 200 characters").into_error_data()); }
                    let value = compte_request(reqwest::Method::POST, "/v1/comptes", Some(serde_json::json!({"nom": nom}))).await.map_err(McpFailure::into_error_data)?;
                    Ok(rmcp::handler::server::wrapper::Json(value))
                }
                #[tool(name = "compte.ajouter_actif", description = "Add a URL, domain or repository asset to an account.")]
                pub async fn compte_add_asset(&self, request: rmcp::handler::server::wrapper::Parameters<CompteAddAssetInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    let input = request.0;
                    validate_account_id(&input.compte_id).map_err(McpFailure::into_error_data)?;
                    if !matches!(input.type_actif.as_str(), "url" | "domaine" | "depot") || input.valeur.trim().is_empty() || input.valeur.chars().count() > 2048 { return Err(McpFailure::invalid("invalid account asset").into_error_data()); }
                    if input.type_actif == "url" { validate_account_url(&input.valeur).map_err(McpFailure::into_error_data)?; }
                    let value = compte_request(reqwest::Method::POST, &format!("/v1/comptes/{}/actifs", input.compte_id), Some(serde_json::json!({"type_actif": input.type_actif, "valeur": input.valeur}))).await.map_err(McpFailure::into_error_data)?;
                    Ok(rmcp::handler::server::wrapper::Json(value))
                }
                #[tool(name = "compte.importer_comptes_clients", description = "Import up to 1000 accounts from a URL list or one-column CSV.")]
                pub async fn compte_import(&self, request: rmcp::handler::server::wrapper::Parameters<CompteImportInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    let input = request.0;
                    validate_compte_import(&input).map_err(McpFailure::into_error_data)?;
                    let value = compte_request(reqwest::Method::POST, "/v1/comptes/import", Some(serde_json::to_value(input).map_err(|_| McpFailure::invalid("invalid import input").into_error_data())?)).await.map_err(McpFailure::into_error_data)?;
                    Ok(rmcp::handler::server::wrapper::Json(value))
                }
                #[tool(name = "compte.brief_de_compte", description = "Assemble the deterministic Markdown account brief from the instance account record, structured current and previous observations, and caller references to opportunity rules, assets and evidence hashes. Opportunities, offers and validated prices are resolved from the instance catalogue; caller-supplied offer, price and validation fields are rejected. With a catalogue the brief also proposes packages priced from validated catalogue prices only. `format` selects markdown (default), html or pdf (tagged PDF, base64); html and pdf carry the agency brand from RGAA_COMPTE_MARQUE, validated like the reports (4.5:1 contrast).")]
                pub async fn compte_brief(&self, request: rmcp::handler::server::wrapper::Parameters<CompteBriefInput>) -> Result<String, ErrorData> {
                    compte_brief(request.0).await.map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.proposer_levier", description = "Propose adding, changing or removing a regulatory lever, with the consulted page and its date. The proposal stays pending: it never changes the published registry until a human reviewer approves it outside MCP with `rgaa leviers approve`.")]
                pub async fn compte_proposer_levier(&self, request: rmcp::handler::server::wrapper::Parameters<CompteProposerLevierInput>) -> Result<rmcp::handler::server::wrapper::Json<CompteProposerLevierResponse>, ErrorData> {
                    compte_proposer_levier(request.0).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte_proposer_recherche", description = "Propose an Auto Research plan from a structured site description, with a deterministic cost estimate and the finalized 28-day period. Unknown fields (price, status, validation) are rejected; this tool never approves a plan and the proposal is not persisted until the storage contract lands. A human reviewer approves it outside MCP.")]
                pub async fn compte_proposer_recherche(&self, request: rmcp::handler::server::wrapper::Parameters<CompteProposerRechercheInput>) -> Result<rmcp::handler::server::wrapper::Json<CompteProposerRechercheResponse>, ErrorData> {
                    self.admit("compte_proposer_recherche")?;
                    compte_proposer_recherche(request.0).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte_demander_validation", description = "Create a pending human validation request; this tool never decides, approves, signs or receives a token.")]
                pub async fn compte_demander_validation(&self, request: rmcp::handler::server::wrapper::Parameters<CompteDemanderValidationInput>) -> Result<rmcp::handler::server::wrapper::Json<CompteDemanderValidationResponse>, ErrorData> {
                    compte_demander_validation(request.0).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.verifier_catalogue", description = "Vérifie un brouillon de catalogue d'agence et sa provenance, passés en texte TOML : offres, prix absents et violations (source manquante, validation écrite). Lecture seule : ne valide aucune offre.")]
                pub async fn compte_verifier_catalogue(&self, request: rmcp::handler::server::wrapper::Parameters<CompteVerifierCatalogueInput>) -> Result<rmcp::handler::server::wrapper::Json<CompteVerifierCatalogueResponse>, ErrorData> {
                    compte_verifier_catalogue(request.0).map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.verifier_rapport", description = "Vérifie l’empreinte canonique du rapport, la présence d’empreintes de preuves, le compte lié et la fraîcheur des versions des sources avant la revue humaine.")]
                pub async fn compte_verifier_rapport(&self, request: rmcp::handler::server::wrapper::Parameters<CompteVerifierRapportInput>) -> Result<rmcp::handler::server::wrapper::Json<CompteVerifierRapportResponse>, ErrorData> {
                    compte_verifier_rapport(request.0).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.importer_piece", description = "Importer une pièce (PDF, document bureautique, image) du répertoire d'import dans un dossier de mission : type réel vérifié, taille limitée, exécutables et macros refusés, empreinte SHA-256, doublon détecté, nouvelle version sans écraser la précédente. La pièce reste une référence non analysée tant qu'aucun contrôle n'a tourné et ne compte jamais comme vérifiée à l'import.")]
                pub async fn compte_importer_piece(&self, request: rmcp::handler::server::wrapper::Parameters<ImporterPieceInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("compte.importer_piece")?;
                    importer_piece(request.0).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.connecteur_connecter", description = "Demander le consentement OAuth en lecture seule d'un compte client, puis finaliser avec le state et le code de retour.")]
                pub async fn connecteur_connecter(&self, request: rmcp::handler::server::wrapper::Parameters<ConnectorConnectInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("compte.connecteur_connecter")?;
                    crate::tools::connector_context::connect(request.0).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::execution).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.connecteur_lister", description = "Lister les connexions actives et les observations importées d'un compte client.")]
                pub async fn connecteur_lister(&self, request: rmcp::handler::server::wrapper::Parameters<ConnectorAccountInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("compte.connecteur_lister")?;
                    crate::tools::connector_context::list(request.0).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::execution).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.connecteur_importer", description = "Importer une période datée de Search Console ou GA4 en lecture seule et conserver sa provenance dans le compte.")]
                pub async fn connecteur_importer(&self, request: rmcp::handler::server::wrapper::Parameters<ConnectorImportInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("compte.connecteur_importer")?;
                    crate::tools::connector_context::import(request.0).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::execution).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.connecteur_inspecter", description = "Inspecter une observation et sa provenance dans le compte propriétaire.")]
                pub async fn connecteur_inspecter(&self, request: rmcp::handler::server::wrapper::Parameters<ConnectorInspectInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("compte.connecteur_inspecter")?;
                    crate::tools::connector_context::inspect(request.0).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::execution).map_err(McpFailure::into_error_data)
                }
                #[tool(name = "compte.connecteur_revoquer", description = "Révoquer la connexion fournisseur d'un compte client.")]
                pub async fn connecteur_revoquer(&self, request: rmcp::handler::server::wrapper::Parameters<ConnectorRevokeInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("compte.connecteur_revoquer")?;
                    crate::tools::connector_context::revoke(request.0).await.map(rmcp::handler::server::wrapper::Json).map_err(McpFailure::execution).map_err(McpFailure::into_error_data)
                }
                #[tool(
                    name = "a11y.analyze",
                    description = "Analyze a URL for RGAA accessibility findings. Returns detailed per-criterion findings with criterion_id, status (Pass/Fail/NeedsReview/NotTested/NotApplicable/Error), source (axe-core/gap-fix/agent/manual), evidence, and justification. Note: Both Manuel and PartiellementAutomatable criteria map to NeedsReview status — watch this single status for human-review items."
                )]
                pub async fn analyze(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<AnalyzeRequest>,
                ) -> Result<rmcp::handler::server::wrapper::Json<AnalyzeResponse>, ErrorData> {
                    self.admit("a11y.analyze")?;
                    let (domain, screenshot_writer) = request
                        .0
                        .to_domain()
                        .map_err(McpFailure::into_error_data)?;
                    validate_analyze_egress(&domain.url)
                        .await
                        .map_err(McpFailure::into_error_data)?;
                    let result = self
                        .analyze_service
                        .analyze_with_screenshot_writer(domain, screenshot_writer)
                        .await
                        .map_err(McpFailure::into_error_data)?;
                    let final_url = require_final_url(result.final_url.as_deref())
                        .map_err(McpFailure::into_error_data)?;
                    validate_analyze_egress(final_url)
                        .await
                        .map_err(McpFailure::into_error_data)?;
                    if !result.completed && result.errors.is_empty() {
                        return Err(
                            McpFailure::incomplete("analysis returned incomplete empty result")
                                .into_error_data(),
                        );
                    }
                    Ok(rmcp::handler::server::wrapper::Json(
                        AnalyzeResponse::try_from_result(result)
                            .map_err(|error| McpFailure::execution(error.to_string()).into_error_data())?,
                    ))
                }

                #[tool(
                    name = "a11y.remediate",
                    description = "Create approval-gated remediation guidance for accessibility issues."
                )]
                pub fn remediate(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<RemediationRequest>,
                ) -> Result<rmcp::handler::server::wrapper::Json<RemediationResponse>, ErrorData> {
                    self.admit("a11y.remediate")?;
                    let inputs = request.0.issues;
                    RemediationRequest::validate_issue_count(inputs.len())
                        .map_err(McpFailure::into_error_data)?;
                    let input_ids: Vec<String> = inputs.iter().map(|issue| issue.id.clone()).collect();
                    let issues: Vec<rgaa_remediation::RemediationIssue> =
                        inputs.into_iter().map(Into::into).collect();
                    let outcomes = self
                        .remediation_service
                        .remediate(issues)
                        .map_err(McpFailure::into_error_data)?;
                    validate_outcomes(&input_ids, &outcomes).map_err(McpFailure::into_error_data)?;
                    Ok(rmcp::handler::server::wrapper::Json(RemediationResponse {
                        outcomes: outcomes.into_iter().map(Into::into).collect(),
                    }))
                }

                #[tool(
                    name = "a11y.igt",
                    description = "[DEPRECATED] Use `analyze` with `config.igt_tools: [\"keyboard\"]` instead. Run a bounded, reproducible intelligent guided accessibility test (keyboard navigation). Reports keyboard-trap after 5 consecutive tabs on the same element. Sets status: incomplete with terminated_reason: ExecutionError on CDP failures."
                )]
                pub async fn igt(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<GuidedTestRequest>,
                ) -> Result<rmcp::handler::server::wrapper::Json<GuidedTestResponse>, ErrorData> {
                    self.admit("a11y.igt")?;
                    let test: rgaa_obscura::GuidedTest = request.0.test.into();
                    let result = self
                        .guided_service
                        .run(test)
                        .await
                        .map_err(McpFailure::into_error_data)?;
                    Ok(rmcp::handler::server::wrapper::Json(
                        GuidedTestResponse::from(result),
                    ))
                }

                #[tool(
                    name = "a11y.audit_url",
                    description = "Run an RGAA audit on a URL using the orchestrator pipeline. `audit_type` selects the scope: rapide (25 criteria), complementaire (50) or complet (106, the default). `timeout_ms` sets the maximum duration for crawling and auditing (positive integer; default: 600000 ms / 10 minutes; maximum: 86400000 ms / 24 hours). Only in-scope criteria are evaluated — a rapide audit makes no LLM call for the other 81. Returns a summary (audit_id, audit_type, taux_global, etat_conformite), sampled_page_urls, and `stored`: when true the full result can be read back with `get_audit_result` using `audit_id`; when false, `storage_error` says why it was not saved. A rapide audit never yields a conformity declaration. IMPORTANT: This returns a summary only — for per-criterion details with evidence, use the `analyze` tool on URLs from sampled_page_urls."
                )]
                pub async fn audit_url(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<AuditUrlInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<AuditUrlResult>, ErrorData> {
                    let input = request.0;
                    // Before `admit` and the crawl: a refused domain consumes no quota (#627).
                    for feature in input.domain_features() {
                        if let Err(denial) = self.license.check(feature, 0) {
                            tracing::info!(feature = feature.as_str(), tier = %denial.tier, "licence refused audit domain");
                            return Err(denial_error_data_for_tool("a11y.audit_url", &denial));
                        }
                    }
                    if let Some(config) = &input.config {
                        rgaa_orchestrator::analysis_plugins::verifier_demandes(&config.plugins)
                            .map_err(|error| McpFailure::invalid(error).into_error_data())?;
                    }
                    self.admit("a11y.audit_url")?;
                    let timeout_ms = resolve_audit_url_timeout(input.timeout_ms)
                        .map_err(McpFailure::into_error_data)?;
                    let deadline = tokio::time::Instant::now()
                        + std::time::Duration::from_millis(timeout_ms);
                    let compte_id = input
                        .compte_id
                        .as_deref()
                        .map(|id| {
                            uuid::Uuid::parse_str(id.trim())
                                .map(|id| id.to_string())
                                .map_err(|_| McpFailure::invalid("compte_id must be a UUID").into_error_data())
                        })
                        .transpose()?;
                    let config = input.config.unwrap_or_default().into();
                    let mut result = run_audit_with_timeout(
                        timeout_ms,
                        self.audit_service
                            .run_audit(&input.url, &config, input.audit_type),
                    )
                        .await
                        .map_err(|e| McpFailure::execution(e).into_error_data())?;
                    // #1167: the account the HTTP boundary authorized owns the stored audit.
                    if let Some(compte_id) = compte_id {
                        result.audit_run = Some(rgaa_core::AuditRun::from_result_for_domains(
                            &result,
                            &config.domains,
                            ORGANISATION_MONO_AGENCE,
                            compte_id,
                        ));
                    }
                    // A failed save keeps the result in this response and says why
                    // the id is not relisible (ADR 0009, NF-U3).
                    let storage_error = match tokio::time::timeout_at(
                        deadline,
                        self.storage_service.save_audit(&result),
                    )
                    .await
                    {
                        Ok(result) => result.err(),
                        Err(_) => Some("storage_timeout".to_owned()),
                    };
                    if let Some(error) = &storage_error {
                        tracing::warn!(audit_id = %result.audit_id, error = %error, "audit not stored");
                    }
                    let mut summary = AuditUrlResult::from(result);
                    summary.stored = storage_error.is_none();
                    summary.storage_error = storage_error;
                    Ok(rmcp::handler::server::wrapper::Json(summary))
                }

                #[tool(
                    name = "a11y.get_audit_result",
                    description = "Retrieve a previously run audit by the `audit_id` that `audit_url` returned with `stored: true`. Returns the status of every criterion (`pages[].criteria`, plus `site_criteria` for the set-of-pages criteria), or null when no audit with that ID is stored. Evidence per criterion stays in `analyze`."
                )]
                pub async fn get_audit_result(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<GetAuditInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<Option<AuditResultDto>>, ErrorData> {
                    self.admit("a11y.get_audit_result")?;
                    let result = self
                        .storage_service
                        .get_audit(&request.0.audit_id)
                        .await
                        .map_err(|e| McpFailure::execution(e).into_error_data())?;
                    Ok(rmcp::handler::server::wrapper::Json(
                        result.map(AuditResultDto::from),
                    ))
                }

                #[tool(
                    name = "a11y.list_audits",
                    description = "List audit summaries newest first. limit is clamped to 1..=200 and offset to a non-negative value."
                )]
                pub async fn list_audits(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<ListAuditsInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<Vec<AuditSummaryDto>>, ErrorData> {
                    self.admit("a11y.list_audits")?;
                    let input = request.0;
                    let results = self.storage_service
                        .list_audits(input.limit.clamp(1, 200), input.offset)
                        .await
                        .map_err(|e| McpFailure::execution(e).into_error_data())?;
                    Ok(rmcp::handler::server::wrapper::Json(
                        results.into_iter().map(AuditSummaryDto::from).collect(),
                    ))
                }

                #[tool(
                    name = "a11y.valider_echantillon",
                    description = "Record the auditor's decision on the page sample proposed for a stored audit (`echantillon_propose` in `get_audit_result`): `decision: accepter` keeps the proposal; `decision: remplacer` replaces it with `urls` and requires a `justification`. The audit itself is never rewritten: the decision is appended to a separate log, tied to the audit_id and to the fingerprint of the audit read. Returns the sample now in force (`etat`: propose, valide, remplace or perime) and `urls_non_auditees`, the retained URLs this audit did not cover. Until a decision is recorded, the declaration states that the sample is not validated. Local storage only for now."
                )]
                pub async fn valider_echantillon(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<ValiderEchantillonInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<ValiderEchantillonOutput>, ErrorData> {
                    self.admit("a11y.valider_echantillon")?;
                    let input = request.0;
                    let execution = |e: String| McpFailure::execution(e).into_error_data();
                    let invalid = |e: String| McpFailure::invalid(e).into_error_data();
                    let decision = input.decision().map_err(invalid)?;
                    let audit = self
                        .storage_service
                        .get_audit(&input.audit_id)
                        .await
                        .map_err(execution)?
                        .ok_or_else(|| invalid(format!("aucun audit stocké sous l'identifiant {}", input.audit_id)))?;
                    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
                    let decision = rgaa_core::decider_echantillon(&audit, &decision, &input.auteur, &now)
                        .map_err(|e| invalid(e.to_string()))?;
                    self.storage_service
                        .append_review_decision(&audit.audit_id, &decision)
                        .await
                        .map_err(execution)?;
                    let journal = self
                        .storage_service
                        .review_decisions(&audit.audit_id)
                        .await
                        .map_err(execution)?;
                    let echantillon = rgaa_core::echantillon_retenu(&audit, &journal);
                    Ok(rmcp::handler::server::wrapper::Json(ValiderEchantillonOutput {
                        audit_id: audit.audit_id.clone(),
                        urls_non_auditees: echantillon.non_auditees(&audit),
                        echantillon,
                    }))
                }

                #[tool(
                    name = "dossier.creer",
                    description = "Create a mission dossier (client, site, authorised scope) at the `cadrage` stage and return it with its `id`: the durable, resumable record that audits and human decisions are attached to. `referentiel_version` defaults to RGAA 4.1.2; `declared_actor` is free text declared by the caller, never an authenticated identity. Local storage only for now."
                )]
                pub async fn dossier_creer(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<DossierCreerInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("dossier.creer")?;
                    dossier_op(self.storage_service.as_ref(), crate::tools::dossier::creer(request.0)).await
                }

                #[tool(
                    name = "dossier.lister",
                    description = "List mission dossiers, most recently updated first (limit clamped to 1..=200), to resume one after a restart. Local storage only for now."
                )]
                pub async fn dossier_lister(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<DossierListerInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("dossier.lister")?;
                    dossier_op(self.storage_service.as_ref(), crate::tools::dossier::lister(request.0)).await
                }

                #[tool(
                    name = "dossier.rattacher_audit",
                    description = "Attach a stored audit (`audit_id`) to a dossier as a snapshot, so a re-audit is a second snapshot of the same dossier. The audit itself is referenced, never copied or rewritten; attaching it twice changes nothing. An unknown dossier or audit is refused. Returns the dossier's snapshots. Local storage only for now."
                )]
                pub async fn dossier_rattacher_audit(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<DossierRattacherInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("dossier.rattacher_audit")?;
                    dossier_op(self.storage_service.as_ref(), crate::tools::dossier::rattacher_audit(request.0)).await
                }

                #[tool(
                    name = "dossier.journal",
                    description = "Read a dossier to resume it: the dossier (current stage, versions), its audit snapshots and its full event journal, oldest first (creation, stage changes, snapshots linked, decisions with actor, reason and evidence). Local storage only for now."
                )]
                pub async fn dossier_journal(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<DossierRefInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("dossier.journal")?;
                    dossier_op(self.storage_service.as_ref(), crate::tools::dossier::journal(request.0)).await
                }

                #[tool(
                    name = "dossier.changer_etape",
                    description = "Set the dossier's current workflow stage explicitly and append the before/after event to its journal. This records the chosen stage; it does not check or assert that the stage's work is complete. `etape` uses one of the snake_case EtapeDossier values. Local storage only for now."
                )]
                pub async fn dossier_changer_etape(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<DossierEtapeInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("dossier.changer_etape")?;
                    dossier_op(self.storage_service.as_ref(), crate::tools::dossier::changer_etape(request.0)).await
                }

                #[tool(
                    name = "dossier.lister_pieces",
                    description = "List the files provided to a dossier, every version, oldest first, with SHA-256, size, type, processing status and reason, provenance, description and the piece replaced, never the file content. A piece not analysed is never counted as verified. An unknown dossier is refused. Local storage only for now."
                )]
                pub async fn dossier_lister_pieces(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<DossierRefInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("dossier.lister_pieces")?;
                    dossier_op(self.storage_service.as_ref(), crate::tools::dossier::lister_pieces(request.0)).await
                }

                #[tool(
                    name = "a11y.reaudit",
                    description = "Compare a stored audit (`audit_id`) with the previous stored audit of the same URL, or with `reference_audit_id` when given. Nothing is re-run: both audits are read from the audit history. Returns each finding as corrigée / toujours présente / régressée / nouvelle, counts per criterion and per page (site-wide elements under `transverses`), the matching rate, both conformity rates, and the reviewer decisions of the initial audit proposed for unchanged criteria (never applied). Fails with a clear message when either audit is not stored or no previous audit of that URL exists."
                )]
                pub async fn reaudit(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<ReauditInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<rgaa_remediation::reaudit::Reaudit>, ErrorData> {
                    self.admit("a11y.reaudit")?;
                    let input = request.0;
                    let storage = self.storage_service.as_ref();
                    let courant = stored_audit(storage, &input.audit_id)
                        .await?
                        .ok_or_else(|| McpFailure::invalid(format!("audit introuvable : {}", input.audit_id)).into_error_data())?;
                    let initial = match input.reference_audit_id {
                        Some(reference) => stored_audit(storage, &reference)
                            .await?
                            .ok_or_else(|| McpFailure::invalid(format!("audit de référence introuvable : {reference}")).into_error_data())?,
                        None => {
                            let reference = previous_audit_id(storage, &courant.audit_id, &courant.url)
                                .await
                                .map_err(|e| McpFailure::execution(e).into_error_data())?
                                .ok_or_else(|| McpFailure::invalid(format!(
                                    "aucun audit précédent de {} n'est enregistré : passez reference_audit_id",
                                    courant.url
                                )).into_error_data())?;
                            stored_audit(storage, &reference)
                                .await?
                                .ok_or_else(|| McpFailure::invalid(format!("audit de référence introuvable : {reference}")).into_error_data())?
                        }
                    };
                    let bundle = |audit: rgaa_core::AuditResult| {
                        rgaa_core::AuditBundle::try_from(audit)
                            .map_err(|e| McpFailure::execution(e.to_string()).into_error_data())
                    };
                    let comparaison = rgaa_remediation::reaudit::reaudit(&bundle(initial)?, &bundle(courant)?);
                    Ok(rmcp::handler::server::wrapper::Json(comparaison))
                }

                #[tool(
                    name = "audit.batch_run",
                    description = "Start a multi-page audit campaign in ONE call and return its stable `batch_id`; do not call `a11y.audit_url` page by page. Pass `urls` (1 to 1000), optionally `compte_id`, `audit_type`, the `sampling` declaration (how the pages were chosen), `excluded_pages` (each with a reason) and a `webhook` (`url` + `secret`) to be notified with a signed POST when the campaign settles (the secret is never returned or logged). The audits run in the background and the campaign is stored, so it survives a restart for 24 hours. Poll `audit.batch_status`, then read `audit.batch_result`. Metered at one unit per URL."
                )]
                pub async fn audit_batch_run(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<BatchRunInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("audit.batch_run")?;
                    let request = request
                        .0
                        .into_request()
                        .await
                        .map_err(McpFailure::into_error_data)?;
                    // One unit per URL, all or nothing, after validation so a malformed
                    // request costs nothing (same rule as `POST /v1/batches`).
                    let cost = u32::try_from(request.urls.len()).unwrap_or(u32::MAX);
                    match self.license.check(rgaa_license::Feature::Batch, cost) {
                        Ok(admission) => crate::license::record(LicenseOutcome::Admitted(admission)),
                        Err(denial) => {
                            let refused = denial_error_data_for_tool("audit.batch_run", &denial);
                            crate::license::record(LicenseOutcome::Denied(denial));
                            return Err(refused);
                        }
                    }
                    let response = crate::tools::batch::launch(
                        Arc::clone(&self.audit_service),
                        Arc::clone(&self.storage_service),
                        request,
                    )
                    .await
                    .map_err(McpFailure::into_error_data)?;
                    to_json_value(&response)
                }

                #[tool(
                    name = "audit.batch_status",
                    description = "Progress of a campaign started by `audit.batch_run`: state (running, completed, failed), counts, and for every URL its own state, audit_id and error. A failed URL stays listed with its error; excluded pages keep their declared reason. Pass `compte_id` when the batch was started with one."
                )]
                pub async fn audit_batch_status(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<BatchRefInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("audit.batch_status")?;
                    let record = crate::tools::batch::load(self.storage_service.as_ref(), &request.0)
                        .await
                        .map_err(McpFailure::into_error_data)?;
                    to_json_value(&record.status_response())
                }

                #[tool(
                    name = "audit.batch_result",
                    description = "Final aggregated result of a COMPLETED campaign: per-URL results, failures, `untested_urls`, `excluded_pages`, `coverage_percent`, `completion_status`, `declaration_allowed`, the declared `sampling`, findings grouped across URLs (`grouped_findings`), site-wide criteria decided once (`transverse_criteria`) and cross-domain `domain_observations`. `taux_global_moyen` is an average over the audited URLs only: read it with `coverage_percent`, never alone. A conformity declaration is allowed only when `declaration_allowed` is true. A running or failed campaign is refused: read `audit.batch_status` instead."
                )]
                pub async fn audit_batch_result(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<BatchRefInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("audit.batch_result")?;
                    let record = crate::tools::batch::load(self.storage_service.as_ref(), &request.0)
                        .await
                        .map_err(McpFailure::into_error_data)?;
                    if record.state != rgaa_api::batch::BatchState::Completed {
                        return Err(McpFailure::incomplete(format!(
                            "batch {} is {:?}: no final result; read audit.batch_status",
                            record.batch_id, record.state
                        ))
                        .into_error_data());
                    }
                    to_json_value(&record.results_response())
                }

                #[tool(
                    name = "depot.source_map",
                    description = "Relocate browser findings to the template that produced them. Takes a source_root directory, inline source_files ({path, content, framework?}, e.g. unsaved buffers; either or both) and findings carrying a CSS selector and/or the element's outerHTML, and returns a source_location (file, line, column, snippet) per mapped finding. Matching is a best-effort literal search — the browser reports the rendered DOM while the repository holds templates, so there is no exact inverse. Supports React JSX, Vue SFC, Angular and vanilla HTML. Findings that stay ambiguous are returned in `unmappable` with a reason instead of a guessed location; always check `confidence` and `matched_on` before editing."
                )]
                pub async fn source_map(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<SourceMapRequest>,
                ) -> Result<rmcp::handler::server::wrapper::Json<SourceMapResponse>, ErrorData> {
                    self.admit("depot.source_map")?;
                    let request = request.0;
                    SourceMapRequest::validate_finding_count(request.findings.len())
                        .map_err(McpFailure::into_error_data)?;

                    // The scan walks directories and reads files synchronously. Run
                    // directly, it occupies a Tokio worker for its whole duration without
                    // ever yielding, so a scan on a slow filesystem stalls unrelated
                    // requests and the SSE progress stream on the same worker.
                    let response = tokio::task::spawn_blocking(move || {
                        crate::tools::source_map::map_request(&request)
                    })
                    .await
                    .map_err(|error| {
                        McpFailure::execution(format!("source_map scan task failed: {error}")).into_error_data()
                    })?
                    .map_err(McpFailure::into_error_data)?;
                    Ok(rmcp::handler::server::wrapper::Json(response))
                }

                #[tool(
                    name = "a11y.verify_replay",
                    description = "Verify one fix by replaying the reference state with Obscura: same final URL, viewport and typed actions, then axe-core re-run on the reached state. Requires `audit_id` and its `account_id`; in HTTP identity mode the audit must be bound to that account and the caller needs a Lire grant on it. Returns `target` (fixed, persisting, needs_review, or unverified with its reason) and `new_findings` on the same page and state. Missing authentication secrets are requested before replay; supplied `secrets` and `fill_values` are used for this call only and never returned or persisted."
                )]
                pub async fn verify_replay(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<VerifyReplayRequest>,
                ) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("a11y.verify_replay")?;
                    let input = request.0;
                    // The HTTP boundary skips blank ids, so they must never reach a replay.
                    if input.audit_id.trim().is_empty() || input.account_id.trim().is_empty() {
                        return Err(McpFailure::invalid("audit_id and account_id must not be blank")
                            .into_error_data());
                    }
                    let private_values = input
                        .secrets
                        .values()
                        .chain(input.fill_values.values())
                        .enumerate()
                        .map(|(index, value)| (index.to_string(), value.clone()))
                        .collect::<std::collections::BTreeMap<_, _>>();
                    let invalid = |what: &str, error: serde_json::Error| {
                        McpFailure::invalid(format!("{what}: {error}")).into_error_data()
                    };
                    let reference: rgaa_remediation::ReplayReference =
                        serde_json::from_value(input.reference)
                            .map_err(|e| invalid("reference is not a ReplayReference", e))?;
                    let finding: rgaa_core::Finding = serde_json::from_value(input.reference_finding)
                        .map_err(|e| invalid("reference_finding is not a Finding", e))?;
                    let page_findings = input
                        .reference_findings
                        .into_iter()
                        .map(serde_json::from_value)
                        .collect::<Result<Vec<rgaa_core::Finding>, _>>()
                        .map_err(|e| invalid("reference_findings must be Findings", e))?;
                    check_reference_finding(&reference, &finding)
                        .map_err(|message| McpFailure::invalid(message).into_error_data())?;
                    let missing = missing_secrets(&reference, &input.secrets);
                    if !missing.is_empty() {
                        return Ok(rmcp::handler::server::wrapper::Json(serde_json::json!({
                            "target": rgaa_remediation::TargetOutcome::Unverified(
                                rgaa_remediation::UnverifiedReason::AuthMissing
                            ),
                            "new_findings": [],
                            "required_secrets": missing
                        })));
                    }
                    for url in navigation_urls(&reference) {
                        validate_analyze_egress(url)
                            .await
                            .map_err(McpFailure::into_error_data)?;
                    }
                    let budget = std::time::Duration::from_millis(
                        input
                            .timeout_ms
                            .unwrap_or(DEFAULT_REPLAY_TIMEOUT_MS)
                            .clamp(1, MAX_REPLAY_TIMEOUT_MS),
                    );
                    // The budget is enforced inside the browser session so its tab is
                    // always closed; this outer bound only backstops connect and close.
                    let backstop = budget + std::time::Duration::from_secs(60);
                    let replay = match replay_request(&reference, &input.fill_values, &input.secrets, budget) {
                        Err(message) => Err(message),
                        Ok(steps) => match tokio::time::timeout(backstop, self.guided_service.replay(steps)).await {
                            Err(_) => Ok(rgaa_obscura::StateReplay {
                                run: rgaa_obscura::GuidedRunResult {
                                    terminated_reason: rgaa_obscura::TerminationReason::Timeout,
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                            Ok(Err(failure)) => Err(redact_values(&failure.message, &private_values)),
                            Ok(Ok(replay)) => Ok(replay),
                        },
                    };
                    // A redirect out of the public web voids the replay, like `verify_fix`.
                    if let Some(url) = replay.as_ref().ok().and_then(|r| r.final_url.as_deref()) {
                        validate_analyze_egress(url)
                            .await
                            .map_err(McpFailure::into_error_data)?;
                    }
                    let message = replay.as_ref().err().cloned();
                    let supplied_secret_names = reference.required_secrets().to_vec();
                    let outcome = replay_outcome(
                        &reference,
                        &finding,
                        replay,
                        supplied_secret_names,
                        input.reviewer_resolved,
                    );
                    let verification =
                        rgaa_remediation::verify_replay(&reference, &finding, &page_findings, &outcome);
                    let mut value = serde_json::to_value(verification).map_err(|e| {
                        McpFailure::execution(format!("serialize verify_replay: {e}")).into_error_data()
                    })?;
                    if let Some(message) = message {
                        value["message"] = serde_json::Value::String(message);
                    }
                    redact_json_values(&mut value, &private_values);
                    Ok(rmcp::handler::server::wrapper::Json(value))
                }

                #[tool(
                    name = "a11y.verify_fix",
                    description = "Re-verify corrected files against a reference audit bundle. Re-runs the same analysis used by `analyze` on each corrected file's page and diffs the result against the reference with the shared baseline comparison, returning findings as fixed / remaining / new, plus `unverified` for pages that could not be re-analysed. Citations from the reference audit's criterion verdicts travel with each finding. Each page gets at most 30s."
                )]
                pub async fn verify_fix(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<VerifyFixRequest>,
                ) -> Result<rmcp::handler::server::wrapper::Json<VerifyFixResponse>, ErrorData> {
                    self.admit("a11y.verify_fix")?;
                    let input = request.0;
                    if input.files.is_empty() || input.files.len() > MAX_FILES {
                        return Err(McpFailure::invalid(format!(
                            "files must contain between 1 and {MAX_FILES} items"
                        ))
                        .into_error_data());
                    }
                    let reference: rgaa_core::AuditBundle = serde_json::from_value(input.reference_audit)
                        .map_err(|error| {
                            McpFailure::invalid(format!("reference_audit is not an AuditBundle: {error}"))
                                .into_error_data()
                        })?;

                    // Clamp rather than reject: the ceiling is a safety property of this
                    // server, not a caller preference, and a caller asking for longer
                    // should still get an answer.
                    let budget = std::time::Duration::from_millis(
                        input
                            .per_file_timeout_ms
                            .unwrap_or(MAX_PER_FILE_TIMEOUT_MS)
                            .clamp(1, MAX_PER_FILE_TIMEOUT_MS),
                    );

                    // Several corrected files routinely live behind one page. Analysing
                    // per distinct URL keeps one browser run per page and, more
                    // importantly, stops the same page's findings entering the diff
                    // twice — duplicates would inflate every category.
                    let mut outcomes: Vec<(String, Result<Vec<rgaa_core::Finding>, FileFailure>)> = Vec::new();
                    for file in &input.files {
                        if outcomes.iter().any(|(url, _)| url == &file.url) {
                            continue;
                        }
                        let outcome = self.verify_one_page(&file.url, budget).await;
                        outcomes.push((file.url.clone(), outcome));
                    }

                    let mut scope = VerificationScope {
                        verified_urls: std::collections::HashSet::new(),
                        unverified_urls: std::collections::HashSet::new(),
                    };
                    let mut current_findings = Vec::new();
                    for (url, outcome) in &outcomes {
                        match outcome {
                            Ok(findings) => {
                                scope.verified_urls.insert(url.clone());
                                current_findings.extend(findings.iter().cloned());
                            }
                            Err(_) => {
                                scope.unverified_urls.insert(url.clone());
                            }
                        }
                    }

                    let files = input
                        .files
                        .iter()
                        .map(|file| {
                            let outcome = outcomes
                                .iter()
                                .find(|(url, _)| url == &file.url)
                                .map(|(_, outcome)| outcome);
                            let (status, message) = match outcome {
                                Some(Ok(_)) | None => (FileVerificationStatus::Verified, None),
                                Some(Err(FileFailure::TimedOut)) => (
                                    FileVerificationStatus::TimedOut,
                                    Some(format!("re-analysis exceeded {} ms", budget.as_millis())),
                                ),
                                Some(Err(FileFailure::Failed(message))) => {
                                    (FileVerificationStatus::Failed, Some(redact(message)))
                                }
                            };
                            FileVerificationDto {
                                path: file.path.clone(),
                                url: file.url.clone(),
                                status,
                                message,
                            }
                        })
                        .collect();

                    Ok(rmcp::handler::server::wrapper::Json(categorize(
                        &reference,
                        &scope,
                        current_findings,
                        files,
                    )))
                }

                #[tool(
                    name = "catalog.search",
                    description = "Search the versioned RGAA reference catalog. Explicit filters: referentiel (rgaa), type_resultat (criteres, methodologies, moteurs), critere, moteur, version (4.1.2), limit and offset. Results are stable and include referentiel version."
                )]
                pub fn catalog_search_tool(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<CatalogSearchInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
                    self.admit("catalog.search")?;
                    self.catalog_search(request.0)
                        .map(rmcp::handler::server::wrapper::Json)
                        .map_err(McpFailure::into_error_data)
                }

                #[tool(
                    name = "a11y.list_criteria",
                    description = "List all 106 RGAA criteria with their IDs, titles, and classifications."
                )]
                pub fn list_criteria(
                    &self,
                ) -> Result<rmcp::handler::server::wrapper::Json<ListCriteriaResponse>, ErrorData> {
                    self.admit("catalog.search")?;
                    let criteria = rgaa_core::RgaaCriteria::all()
                        .iter()
                        .map(|c| CriterionDto {
                            id: c.id.to_string(),
                            title: c.title.clone(),
                            classification: format!("{:?}", c.classification),
                        })
                        .collect();
                    Ok(rmcp::handler::server::wrapper::Json(ListCriteriaResponse {
                        criteria,
                    }))
                }

                #[tool(
                    name = "a11y.get_test_methodology",
                    description = "Return the official RGAA test method for one test key (e.g. \"1.2.3\"): the numbered verification steps from RGAA/methodologies.json (DISIC/accessibilite.numerique.gouv.fr, pinned commit). Skills cite this instead of describing a method from memory. Returns `methodology: null` when the key is not an RGAA 4.1.2 test."
                )]
                pub fn get_test_methodology(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<GetTestMethodologyRequest>,
                ) -> Result<rmcp::handler::server::wrapper::Json<GetTestMethodologyResponse>, ErrorData> {
                    self.admit("catalog.search")?;
                    let test = request.0.test;
                    let methodology = rgaa_core::RgaaMethodologies::get(&test);
                    Ok(rmcp::handler::server::wrapper::Json(
                        GetTestMethodologyResponse {
                            test,
                            methodology: methodology.map(|steps| steps.to_string()),
                            source: format!(
                                "RGAA/methodologies.json @ DISIC/accessibilite.numerique.gouv.fr commit {}",
                                rgaa_core::METHODOLOGIES_COMMIT
                            ),
                        },
                    ))
                }

                #[tool(
                    name = "a11y.list_analysis_plugins",
                    description = "List compiled analysis plugins with their versions, RGAA tests, required models and presence. Sidecars show their exact command and executable digest. Plugins produce proofs, never statuses."
                )]
                pub fn list_analysis_plugins(
                    &self,
                ) -> Result<rmcp::handler::server::wrapper::Json<ListAnalysisPluginsResponse>, ErrorData> {
                    self.admit("catalog.search")?;
                    Ok(rmcp::handler::server::wrapper::Json(
                        ListAnalysisPluginsResponse {
                            plugins: self.analysis_service.list(),
                        },
                    ))
                }

                #[tool(
                    name = "a11y.run_analysis_plugin",
                    description = "Run one analysis plugin on a URL and return its Preuve values (measurements, artefacts, hashes). No status or verdict is returned: the orchestrator and a human reviewer decide (R-P1)."
                )]
                pub async fn run_analysis_plugin(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<RunAnalysisPluginInput>,
                ) -> Result<rmcp::handler::server::wrapper::Json<RunAnalysisPluginResponse>, ErrorData> {
                    let input = request.0;
                    let preuves = self
                        .analysis_service
                        .run(&input.url, &input.plugin, &input.options)
                        .await
                        .map_err(McpFailure::into_error_data)?;
                    Ok(rmcp::handler::server::wrapper::Json(
                        RunAnalysisPluginResponse { preuves },
                    ))
                }

                #[tool(
                    name = "a11y.lint_static",
                    description = "Lint HTML, JSX/TSX or Vue source for accessibility defects without a browser: missing img alt, unlabelled form controls, nameless buttons and links. Returns line/column, rule, severity and a fix hint per finding, against a selectable profile (rgaa-4.1, wcag-2.1-aa, section-508). Sub-millisecond per file, so it suits an edit loop — it is a first pass over source, NOT a conformance verdict: use `analyze` on a rendered page for that. Pass `source_files` to have the files read from disk and findings mapped onto their real paths."
                )]
                pub fn lint_static(
                    &self,
                    request: rmcp::handler::server::wrapper::Parameters<LintStaticRequest>,
                ) -> Result<rmcp::handler::server::wrapper::Json<LintStaticResponse>, ErrorData> {
                    self.admit("a11y.lint_static")?;
                    let report = request.0.run().map_err(McpFailure::into_error_data)?;
                    Ok(rmcp::handler::server::wrapper::Json(report))
                }

                // Compatibility aliases kept for one release; canonical names carry a domain prefix.
                #[tool(name = "analyze", description = "[DEPRECATED] Use a11y.analyze.")]
                pub async fn alias_analyze(&self, request: rmcp::handler::server::wrapper::Parameters<AnalyzeRequest>) -> Result<rmcp::handler::server::wrapper::Json<AnalyzeResponse>, ErrorData> { self.analyze(request).await }
                #[tool(name = "remediate", description = "[DEPRECATED] Use a11y.remediate.")]
                pub fn alias_remediate(&self, request: rmcp::handler::server::wrapper::Parameters<RemediationRequest>) -> Result<rmcp::handler::server::wrapper::Json<RemediationResponse>, ErrorData> { self.remediate(request) }
                #[tool(name = "igt", description = "[DEPRECATED] Use a11y.igt.")]
                pub async fn alias_igt(&self, request: rmcp::handler::server::wrapper::Parameters<GuidedTestRequest>) -> Result<rmcp::handler::server::wrapper::Json<GuidedTestResponse>, ErrorData> { self.igt(request).await }
                #[tool(name = "audit_url", description = "[DEPRECATED] Use a11y.audit_url.")]
                pub async fn alias_audit_url(&self, request: rmcp::handler::server::wrapper::Parameters<AuditUrlInput>) -> Result<rmcp::handler::server::wrapper::Json<AuditUrlResult>, ErrorData> { self.audit_url(request).await }
                #[tool(name = "get_audit_result", description = "[DEPRECATED] Use a11y.get_audit_result.")]
                pub async fn alias_get_audit_result(&self, request: rmcp::handler::server::wrapper::Parameters<GetAuditInput>) -> Result<rmcp::handler::server::wrapper::Json<Option<AuditResultDto>>, ErrorData> { self.get_audit_result(request).await }
                #[tool(name = "list_audits", description = "[DEPRECATED] Use a11y.list_audits.")]
                pub async fn alias_list_audits(&self, request: rmcp::handler::server::wrapper::Parameters<ListAuditsInput>) -> Result<rmcp::handler::server::wrapper::Json<Vec<AuditSummaryDto>>, ErrorData> { self.list_audits(request).await }
                #[tool(name = "source_map", description = "[DEPRECATED] Use depot.source_map.")]
                pub async fn alias_source_map(&self, request: rmcp::handler::server::wrapper::Parameters<SourceMapRequest>) -> Result<rmcp::handler::server::wrapper::Json<SourceMapResponse>, ErrorData> { self.source_map(request).await }
                #[tool(name = "verify_fix", description = "[DEPRECATED] Use a11y.verify_fix.")]
                pub async fn alias_verify_fix(&self, request: rmcp::handler::server::wrapper::Parameters<VerifyFixRequest>) -> Result<rmcp::handler::server::wrapper::Json<VerifyFixResponse>, ErrorData> { self.verify_fix(request).await }
                #[tool(name = "list_criteria", description = "[DEPRECATED] Use a11y.list_criteria.")]
                pub fn alias_list_criteria(&self) -> Result<rmcp::handler::server::wrapper::Json<ListCriteriaResponse>, ErrorData> { self.list_criteria() }
                #[tool(name = "get_test_methodology", description = "[DEPRECATED] Use a11y.get_test_methodology.")]
                pub fn alias_get_test_methodology(&self, request: rmcp::handler::server::wrapper::Parameters<GetTestMethodologyRequest>) -> Result<rmcp::handler::server::wrapper::Json<GetTestMethodologyResponse>, ErrorData> { self.get_test_methodology(request) }
                #[tool(name = "list_analysis_plugins", description = "[DEPRECATED] Use a11y.list_analysis_plugins.")]
                pub fn alias_list_analysis_plugins(&self) -> Result<rmcp::handler::server::wrapper::Json<ListAnalysisPluginsResponse>, ErrorData> { self.list_analysis_plugins() }
                #[tool(name = "run_analysis_plugin", description = "[DEPRECATED] Use a11y.run_analysis_plugin.")]
                pub async fn alias_run_analysis_plugin(&self, request: rmcp::handler::server::wrapper::Parameters<RunAnalysisPluginInput>) -> Result<rmcp::handler::server::wrapper::Json<RunAnalysisPluginResponse>, ErrorData> { self.run_analysis_plugin(request).await }
                #[tool(name = "lint_static", description = "[DEPRECATED] Use a11y.lint_static.")]
                pub fn alias_lint_static(&self, request: rmcp::handler::server::wrapper::Parameters<LintStaticRequest>) -> Result<rmcp::handler::server::wrapper::Json<LintStaticResponse>, ErrorData> { self.lint_static(request) }
                #[tool(name = "compte_list", description = "[DEPRECATED] Use compte.list_comptes_clients.")]
                pub async fn alias_compte_list(&self, request: rmcp::handler::server::wrapper::Parameters<CompteListInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> { self.compte_list(request).await }
                #[tool(name = "compte_get", description = "[DEPRECATED] Use compte.get_compte_client.")]
                pub async fn alias_compte_get(&self, request: rmcp::handler::server::wrapper::Parameters<CompteGetInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> { self.compte_get(request).await }
                #[tool(name = "compte_create", description = "[DEPRECATED] Use compte.creer_compte_client.")]
                pub async fn alias_compte_create(&self, request: rmcp::handler::server::wrapper::Parameters<CompteCreateInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> { self.compte_create(request).await }
                #[tool(name = "compte_add_asset", description = "[DEPRECATED] Use compte.ajouter_actif.")]
                pub async fn alias_compte_add_asset(&self, request: rmcp::handler::server::wrapper::Parameters<CompteAddAssetInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> { self.compte_add_asset(request).await }
                #[tool(name = "compte_import", description = "[DEPRECATED] Use compte.importer_comptes_clients.")]
                pub async fn alias_compte_import(&self, request: rmcp::handler::server::wrapper::Parameters<CompteImportInput>) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> { self.compte_import(request).await }
                #[tool(name = "compte_brief", description = "[DEPRECATED] Use compte.brief_de_compte.")]
                pub async fn alias_compte_brief(&self, request: rmcp::handler::server::wrapper::Parameters<CompteBriefInput>) -> Result<String, ErrorData> { self.compte_brief(request).await }
                #[tool(name = "compte_proposer_levier", description = "[DEPRECATED] Use compte.proposer_levier.")]
                pub async fn alias_compte_proposer_levier(&self, request: rmcp::handler::server::wrapper::Parameters<CompteProposerLevierInput>) -> Result<rmcp::handler::server::wrapper::Json<CompteProposerLevierResponse>, ErrorData> { self.compte_proposer_levier(request).await }
        }
    };
}

#[cfg(not(feature = "dev-explore"))]
tool_router_impl!();

#[cfg(feature = "dev-explore")]
tool_router_impl! {
        /// Dev-only exploration hints. Never a verdict, finding or evidence.
        #[tool(
            name = "explore",
            description = "Explore a URL with the pinned Obscura substrate via agent-browser. Returns exploration_hints only: no verdict, no finding, no evidence. Candidates require reproduction through the audit tools before any status changes."
        )]
        pub async fn explore(
            &self,
            request: rmcp::handler::server::wrapper::Parameters<ExploreRequest>,
        ) -> Result<rmcp::handler::server::wrapper::Json<serde_json::Value>, ErrorData> {
            let replay_context = request.0.clone();
            let replay_plan = replay_context
                .finding_id
                .as_ref()
                .map(|finding_id| {
                    let target = rgaa_explore::ExplorationTarget {
                        finding_id: finding_id.clone(),
                        url: replay_context.url.clone(),
                        selector: replay_context.target_selector.clone(),
                        role: replay_context.target_role.clone(),
                        name: replay_context.target_name.clone(),
                    };
                    rgaa_explore::ReplayableExploration::prepare(
                        target,
                        replay_context.actions.clone().unwrap_or_default(),
                    )
                })
                .transpose()
                .map_err(|error| McpFailure::invalid(error).into_error_data())?;
            let options = request
                .0
                .into_options()
                .map_err(|error| McpFailure::invalid(error).into_error_data())?;
            let result = rgaa_explore::explore(options)
                .await
                .map_err(|error| McpFailure::execution(error.to_string()).into_error_data())?;
            let value = if let Some(plan) = replay_plan {
                let trace = rgaa_explore::ReplayableExploration::from_plan(
                    &result,
                    plan,
                    replay_context.viewport.and_then(|v| (v.len() == 2).then_some((v[0], v[1]))),
                );
                serde_json::to_value(trace)
            } else {
                serde_json::to_value(result)
            }
                .map_err(|error| McpFailure::execution(error.to_string()).into_error_data())?;
            Ok(rmcp::handler::server::wrapper::Json(value))
        }
}

#[tool_handler]
impl ServerHandler for ToolServer {
    async fn list_tools(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ListToolsResult, ErrorData> {
        let supports_cache_hints = context
            .protocol_version()
            .is_some_and(|version| version >= rmcp::model::ProtocolVersion::V_2026_07_28);
        let tools = self.available_tools();
        Ok(rmcp::model::ListToolsResult {
            result_type: Some(rmcp::model::ResultType::COMPLETE),
            tools,
            meta: None,
            next_cursor: None,
            ttl_ms: supports_cache_hints.then_some(0),
            cache_scope: supports_cache_hints.then_some(rmcp::model::CacheScope::Public),
        })
    }

    // Same profile refusal as the HTTP transport; the generated `call_tool`
    // would route straight to the router and ignore the profile (#1049).
    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, ErrorData> {
        self.profile_refusal(request.name.as_ref())?;
        let router = Self::tool_router();
        // Same wording as the HTTP dispatch's fallback arm (rmcp says "tool not found").
        if !router.has_route(request.name.as_ref()) {
            return Err(ErrorData::invalid_params(
                format!("unknown tool: {}", request.name),
                None,
            ));
        }
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        let response = router.call(tcc).await?;
        // rmcp 3.x turns undecodable arguments into an `isError` result; HTTP
        // answers JSON-RPC -32602 (fixed by `tests/http_transport.rs`), so
        // restore it here for one contract on both transports (#1049).
        if let rmcp::model::CallToolResponse::Complete(result) = &response {
            let message = result
                .content
                .first()
                .and_then(rmcp::model::ContentBlock::as_text)
                .map(|text| text.text.as_str());
            if let (Some(true), Some(message)) = (result.is_error, message) {
                if message.starts_with("failed to deserialize parameters:") {
                    return Err(ErrorData::invalid_params(message.to_owned(), None));
                }
            }
        }
        Ok(response)
    }

    fn get_tool(&self, name: &str) -> Option<rmcp::model::Tool> {
        if !self.allows_tool(name) {
            return None;
        }
        match gating_group(name) {
            Some(group) if !self.group_gate.enabled(group) => None,
            _ => Self::tool_router().get(name).cloned(),
        }
    }
}

async fn run_audit_with_timeout<T>(
    timeout_ms: u64,
    audit: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), audit)
        .await
        .map_err(|_| format!("audit_url timed out after {timeout_ms} ms"))?
}

fn resolve_audit_url_timeout(timeout_ms: Option<u64>) -> Result<u64, McpFailure> {
    match timeout_ms {
        Some(0) => Err(McpFailure::invalid("timeout_ms must be greater than 0")),
        Some(timeout_ms) if timeout_ms > crate::tools::MAX_AUDIT_URL_TIMEOUT_MS => Err(
            McpFailure::invalid("timeout_ms must not exceed 24 hours (86400000 ms)"),
        ),
        Some(timeout_ms) => Ok(timeout_ms),
        None => Ok(crate::tools::DEFAULT_AUDIT_URL_TIMEOUT_MS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[tokio::test]
    async fn audit_url_timeout_stops_a_slow_audit() {
        struct DropFlag(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }

        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let audit_dropped = Arc::clone(&dropped);
        let result = run_audit_with_timeout(1, async {
            let _drop_flag = DropFlag(audit_dropped);
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            Ok::<_, String>(())
        })
        .await;
        assert_eq!(result.unwrap_err(), "audit_url timed out after 1 ms");
        assert!(dropped.load(Ordering::Acquire));
    }

    #[test]
    fn audit_url_rejects_zero_timeout_as_invalid_input() {
        let error = resolve_audit_url_timeout(Some(0)).unwrap_err();
        assert_eq!(error.code(), "INVALID_INPUT");
        assert_eq!(error.message, "timeout_ms must be greater than 0");
    }

    #[test]
    fn audit_url_rejects_timeout_above_24_hours_as_invalid_input() {
        for timeout_ms in [crate::tools::MAX_AUDIT_URL_TIMEOUT_MS + 1, u64::MAX] {
            let error = resolve_audit_url_timeout(Some(timeout_ms)).unwrap_err();
            assert_eq!(error.code(), "INVALID_INPUT");
            assert_eq!(
                error.message,
                "timeout_ms must not exceed 24 hours (86400000 ms)"
            );
        }
        assert_eq!(
            resolve_audit_url_timeout(Some(crate::tools::MAX_AUDIT_URL_TIMEOUT_MS))
                .expect("maximum timeout is accepted"),
            crate::tools::MAX_AUDIT_URL_TIMEOUT_MS
        );
    }

    #[test]
    fn audit_url_timeout_defaults_to_the_documented_limit() {
        assert_eq!(
            resolve_audit_url_timeout(None).expect("default timeout"),
            crate::tools::DEFAULT_AUDIT_URL_TIMEOUT_MS
        );
    }

    #[tokio::test]
    #[cfg(target_os = "linux")]
    async fn lazy_obscura_restarts_after_server_is_stopped() {
        if std::env::var("RUN_E2E").ok().as_deref() != Some("1") {
            assert_ne!(
                std::env::var("RGAA_E2E_REQUIRED").ok().as_deref(),
                Some("1"),
                "RUN_E2E=1 is required for this browser test"
            );
            eprintln!("lazy_obscura_restarts_after_server_is_stopped skipped (RUN_E2E != 1)");
            return;
        }
        std::env::set_var("OBSCURA_ALLOW_PRIVATE_NETWORK", "1");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("local fixture listener");
        let address = listener.local_addr().expect("fixture address");
        let fixture = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.expect("fixture connection");
                use tokio::io::AsyncWriteExt;
                let body = "<!doctype html><html lang=\"en\"><title>Lifecycle</title><main><h1>Pool restart</h1><p>Fixture</p></main></html>";
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });
        let lazy = Arc::new(LazyObscuraBridge::new(
            rgaa_obscura::ObscuraBridge::from_env().with_deferred_ephemeral_port(),
        ));
        let service = ObscuraAnalyzeService::new(Arc::clone(&lazy));
        let request = rgaa_obscura::AnalyzeRequest {
            url: format!("http://{address}/"),
            config: rgaa_obscura::AnalyzeConfig::default(),
        };

        let first = service
            .analyze(request.clone())
            .await
            .expect("first analyze succeeds");
        assert!(first.completed, "analyze failed: {:?}", first.errors);
        let (parent, workers) = {
            fn children_of(pid: u32) -> Vec<u32> {
                std::fs::read_dir(format!("/proc/{pid}/task"))
                    .expect("process threads")
                    .filter_map(Result::ok)
                    .flat_map(|thread| {
                        std::fs::read_to_string(thread.path().join("children"))
                            .unwrap_or_default()
                            .split_whitespace()
                            .filter_map(|child| child.parse::<u32>().ok())
                            .collect::<Vec<_>>()
                    })
                    .collect()
            }

            let parent_pid = std::process::id();
            let server_pid = children_of(parent_pid)
                .into_iter()
                .find(|pid| {
                    std::fs::read_to_string(format!("/proc/{pid}/cmdline")).is_ok_and(|cmdline| {
                        cmdline.contains("serve") && cmdline.contains("--port")
                    })
                })
                .expect("Obscura server child");
            let workers = children_of(server_pid);
            assert!(!workers.is_empty(), "expected Obscura workers");
            (server_pid, workers)
        };
        let killed = std::process::Command::new("kill")
            .args(["-KILL", &parent.to_string()])
            .status()
            .expect("kill Obscura server");
        assert!(killed.success(), "could not kill Obscura server {parent}");
        // `kill` only sends the signal: until the process has exited, the bridge
        // rightly sees it as running and does not restart it.
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while lazy
                .bridge
                .lock()
                .await
                .server_is_running()
                .expect("poll killed server")
            {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("killed Obscura server did not exit");

        let restarted = service
            .analyze(request)
            .await
            .expect("analyze succeeds after pool restart");
        assert!(
            restarted.completed,
            "analyze failed: {:?}",
            restarted.errors
        );
        for pid in std::iter::once(parent).chain(workers) {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while std::time::Instant::now() < deadline {
                let stopped = std::fs::read_to_string(format!("/proc/{pid}/stat"))
                    .map(|stat| stat.contains(") Z"))
                    .unwrap_or(true);
                if stopped {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            assert!(
                std::fs::read_to_string(format!("/proc/{pid}/stat"))
                    .map(|stat| stat.contains(") Z"))
                    .unwrap_or(true),
                "old Obscura process {pid} survived restart"
            );
        }
        let mut bridge = lazy.bridge.lock().await;
        bridge.stop_server().await;
        assert!(!bridge.server_is_running().expect("cleaned server"));
        fixture.abort();
    }

    #[test]
    fn missing_final_url_is_denied() {
        let failure = require_final_url(None).unwrap_err();
        assert_eq!(failure.code(), "POLICY_DENIED");
    }

    #[test]
    fn remediation_source_error_does_not_abort_other_issues() {
        let root = std::env::temp_dir().join(format!(
            "rgaa-mcp-source-errors-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock")
                .as_nanos()
        ));
        std::fs::create_dir(&root).expect("create temporary source root");
        std::fs::write(root.join("good.html"), "<button></button>").expect("write source");
        let service = RemediationServiceImpl {
            policy: rgaa_remediation::RemediationPolicy::default(),
            source_root: Some(root.clone()),
        };
        let issue = |id: &str, file: &str, line: u32| rgaa_remediation::RemediationIssue {
            id: id.into(),
            rule: "button-name".into(),
            element_html: String::new(),
            page_url: "https://example.test".into(),
            source_locations: vec![rgaa_remediation::SourceLocation {
                file: file.into(),
                line,
                column: None,
            }],
            summary: "button has no accessible name".into(),
            remediation: "add an accessible name".into(),
            criteria: vec!["RGAA-7.1".into()],
            framework: Some(rgaa_remediation::Framework::Html),
        };
        let outcomes = service
            .remediate(vec![
                issue("missing", "missing.html", 1),
                issue("out-of-range", "good.html", 3),
                issue("valid", "good.html", 1),
            ])
            .expect("batch continues despite per-issue source errors");
        std::fs::remove_dir_all(&root).expect("remove temporary source root");

        assert_eq!(outcomes.len(), 3);
        assert!(matches!(
            &outcomes[0],
            rgaa_remediation::RemediationOutcome::Error(error)
                if error.issue_id == "missing"
                    && error.code == rgaa_remediation::RemediationErrorCode::NeedsReview
                    && error.message.contains("source file is unavailable")
        ));
        assert!(matches!(
            &outcomes[1],
            rgaa_remediation::RemediationOutcome::Error(error)
                if error.issue_id == "out-of-range"
                    && error.code == rgaa_remediation::RemediationErrorCode::NeedsReview
                    && error.message.contains("outside the file")
        ));
        assert!(matches!(
            &outcomes[2],
            rgaa_remediation::RemediationOutcome::Ok(guidance)
                if guidance.issue_id == "valid"
        ));
    }

    struct CaptureProbe;

    #[async_trait::async_trait]
    impl rgaa_analysis::AnalysisPlugin for CaptureProbe {
        fn id(&self) -> &'static str {
            "capture-probe"
        }
        fn version(&self) -> &'static str {
            "test"
        }
        fn tests(&self) -> Vec<rgaa_analysis::QualifiedId> {
            rgaa_analysis::QualifiedId::rgaa_tests(&["1.1.1"])
        }

        async fn analyze(
            &self,
            page: &rgaa_analysis::PageCapture<'_>,
            _options: &rgaa_analysis::PluginOptions,
        ) -> rgaa_analysis::Result<Vec<rgaa_analysis::Preuve>> {
            Ok(vec![rgaa_analysis::Preuve {
                plugin: self.id().to_owned(),
                version_plugin: self.version().to_owned(),
                version_modele: None,
                tests: vec!["1.1.1".parse().unwrap()],
                sujet: rgaa_analysis::Subject::Page,
                portee: rgaa_analysis::Portee::Mesuree,
                mesures: serde_json::json!({
                    "dom": page.dom_snapshot.json,
                    "ax_nodes": page.ax_tree.map(|tree| tree.nodes.len()),
                    "screenshot": page.screenshot.map(|image| [image.width, image.height]),
                    "dpr": page.dpr,
                    "lang": page.lang_declared,
                }),
                indice: None,
                artefacts: Vec::new(),
                empreinte_entree: "captured-page".into(),
            }])
        }
    }

    #[tokio::test]
    async fn plugin_receives_the_populated_browser_capture() {
        let dom = rgaa_analysis::DomSnapshot::new(
            r#"{"page":{"contenu_principal":"texte de la page"},"texts":[{"target":"p#real"}]}"#,
        );
        let ax = rgaa_analysis::AxTree {
            nodes: vec![rgaa_analysis::AxNode {
                role: "paragraph".into(),
                name: "texte de la page".into(),
            }],
        };
        let screenshot = rgaa_analysis::RgbaImage {
            width: 2,
            height: 1,
            pixels: vec![1, 2, 3, 255, 4, 5, 6, 255],
        };
        let proofs = run_analysis_on_capture(
            &CaptureProbe,
            "https://example.test/page",
            &serde_json::json!({}),
            &dom,
            &ax,
            &screenshot,
            2.0,
            Some("fr"),
            &rgaa_analysis::NoopResourceFetcher,
            &[],
        )
        .await
        .expect("plugin runs on the supplied capture");

        assert_eq!(proofs[0].mesures["dom"], dom.json);
        assert_eq!(proofs[0].mesures["ax_nodes"], 1);
        assert_eq!(proofs[0].mesures["screenshot"], serde_json::json!([2, 1]));
        assert_eq!(proofs[0].mesures["dpr"], 2.0);
        assert_eq!(proofs[0].mesures["lang"], "fr");
    }

    #[test]
    fn redaction_covers_multiple_occurrences() {
        let input = "token=abc123 and cookie=xyz789 and password=secret";
        let output = redact(input);
        assert!(!output.contains("abc123"));
        assert!(!output.contains("xyz789"));
        assert!(!output.contains("secret"));
        assert_eq!(output.matches("[REDACTED]").count(), 3);
    }

    #[test]
    fn redaction_covers_url_userinfo_and_quoted_values() {
        assert!(!redact("https://user:pass@example.test/").contains("pass"));
        assert!(!redact("Authorization: Bearer tok_123").contains("tok_123"));
        assert!(!redact("api_key=\"sk-live-999\"").contains("sk-live-999"));
    }

    #[test]
    fn redaction_does_not_touch_plain_text() {
        let input = "the selector did not match any element";
        assert_eq!(redact(input), input);
    }

    #[test]
    fn replay_redaction_covers_user_defined_secret_values() {
        let secrets = std::collections::BTreeMap::from([(
            "Authorization".into(),
            "custom-private-value".into(),
        )]);
        assert_eq!(
            redact_values("browser error: custom-private-value", &secrets),
            "browser error: [REDACTED]"
        );
        let mut output =
            serde_json::json!({"finding": {"html": "input value=custom-private-value"}});
        redact_json_values(&mut output, &secrets);
        assert!(!output.to_string().contains("custom-private-value"));
    }

    #[test]
    fn redaction_handles_non_ascii_after_an_incomplete_scheme() {
        assert_eq!(redact("api_key=beareé"), "api_key=[REDACTED]");
    }
}
