//! Static accessibility linting of source files, without a browser.
//!
//! The rest of this workspace audits *rendered pages*: it drives a browser,
//! runs axe-core and reasons about a DOM. That is the only way to be right, and
//! it is far too slow to sit in an editor loop. This crate covers the other
//! half of the problem — the defects that are already visible in the source a
//! developer is typing — and it is built to a different budget: no browser, no
//! network, no JavaScript runtime, bounded work over the text, well under a
//! millisecond for a file of ordinary size.
//!
//! # Scope, stated plainly
//!
//! Four rule families are implemented: missing `alt`, unlabelled form controls,
//! nameless `<button>`, nameless `<a href>`. They run over HTML, JSX/TSX and
//! Vue single-file components. There is no JavaScript parser behind this (see
//! [`scan`] for why), so the linter cannot follow a component boundary, cannot
//! evaluate an expression and cannot see a label that lives in another file.
//! Everywhere it cannot decide, it reports nothing. It is a fast first pass,
//! not a replacement for the browser-based audit, and it must not be quoted as
//! a conformance verdict.
//!
//! # Entry points
//!
//! - [`lint_sources`] lints content the caller already holds.
//! - [`lint_paths`] reads files from disk and maps findings onto their real
//!   paths — the "source mapping" half of the API.
//!
//! Both take a [`LintOptions`] carrying the [`Profile`] and the resolved
//! [`LintConfig`].

pub mod config;
pub mod profile;
pub mod rules;
pub mod scan;

use std::path::{Path, PathBuf};
use std::time::Instant;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use config::{ConfigError, LintConfig, CONFIG_ENV_VAR, CONFIG_FILE_NAME};
pub use profile::{Profile, Reference};
pub use rules::{Confidence, Finding, FixHint, RuleId, Severity, SuggestedFix, SuggestedFixKind};
pub use scan::Language;

/// Largest file the linter will read from disk, in bytes.
///
/// A generated bundle is not a source file, and linting one would blow the
/// per-file time budget this crate exists to keep. Refusing loudly is better
/// than a run that mysteriously takes a second per "file".
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Largest inline source label, in UTF-8 bytes.
pub const MAX_INLINE_LABEL_BYTES: usize = 4 * 1024;

/// Budget shared by all findings in one inline lint run.
const INLINE_DIAGNOSTIC_BUDGET: usize = 8 * 1024 * 1024;

/// Maximum cumulative work units for one lint run. Source bytes and repeated
/// passes are charged to the same budget. Use the 64 MiB scan allowance of the
/// MCP source map tool as the ceiling for this budget.
const MAX_LINT_WORK: usize = 64 * 1024 * 1024;

pub(crate) struct WorkBudget(usize);

impl WorkBudget {
    fn new() -> Self {
        Self(MAX_LINT_WORK)
    }

    pub(crate) fn charge(&mut self, units: usize) -> Result<(), LintError> {
        self.0 = self
            .0
            .checked_sub(units)
            .ok_or(LintError::WorkLimitExceeded)?;
        Ok(())
    }
}

/// Why a lint run could not be performed.
///
/// Note what is *not* here: there is no error for "the file had defects".
/// Findings are the output, not a failure.
#[derive(Debug, thiserror::Error)]
pub enum LintError {
    /// The configuration could not be honoured.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A path in `source_files` does not exist.
    #[error("source file not found: {0}")]
    SourceNotFound(PathBuf),
    /// A path could not be read.
    #[error("source file {path} could not be read: {source}")]
    SourceUnreadable {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// A path is larger than [`MAX_FILE_BYTES`].
    #[error("source file {path} is {size} bytes, above the {MAX_FILE_BYTES} byte limit")]
    SourceTooLarge { path: PathBuf, size: u64 },
    /// The extension names no dialect the scanner implements.
    #[error(
        "cannot lint {path}: unsupported extension (supported: {})",
        Language::SUPPORTED_EXTENSIONS
    )]
    UnsupportedLanguage { path: PathBuf },
    /// The caller asked for a run with nothing in it.
    #[error("no sources to lint: provide sources or source_files")]
    NothingToLint,
    /// An inline label is too large to use in diagnostics.
    #[error("inline source label exceeds the {MAX_INLINE_LABEL_BYTES} byte limit")]
    InlineLabelTooLong,
    /// The inline report would exceed the diagnostic budget.
    #[error("inline lint diagnostic budget exceeded; lint fewer sources or smaller sections")]
    DiagnosticBudgetExceeded,
    /// The cumulative budget was exhausted; no partial report is returned.
    #[error("lint work limit exceeded; lint fewer or less complex sources per run")]
    WorkLimitExceeded,
}

/// One unit of input the caller already holds in memory.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Source {
    /// Path used to pick the dialect and to label findings. It need not exist
    /// on disk, but it must carry a meaningful extension.
    pub path: String,
    /// The file's text.
    pub content: String,
}

/// Settings shared by every file in a run.
#[derive(Debug, Clone)]
pub struct LintOptions {
    pub profile: Profile,
    pub config: LintConfig,
    /// Where `config` came from, carried into the report.
    pub config_source: String,
}

impl LintOptions {
    /// Resolves configuration from the user profile and applies an optional
    /// caller-supplied profile override.
    ///
    /// The caller's profile wins over the config file's: an agent asking for a
    /// Section 508 report must get one regardless of what the developer's own
    /// default is.
    pub fn resolve(
        profile: Option<Profile>,
        config_path: Option<&Path>,
    ) -> Result<Self, LintError> {
        let (config, config_source) = LintConfig::resolve(config_path)?;
        let profile = profile.unwrap_or(config.profile);
        Ok(Self {
            profile,
            config,
            config_source,
        })
    }
}

/// What one file cost and produced.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FileReport {
    pub path: String,
    pub language: Language,
    /// Bytes scanned.
    pub bytes: usize,
    /// Wall-clock microseconds for scanning plus rule evaluation.
    ///
    /// Reported per file rather than asserted, because the <100ms budget in
    /// #166 is a property of a machine as much as of this code. Measuring it
    /// here lets any caller — CI, an agent, a developer — see the real number
    /// instead of trusting a claim.
    pub duration_us: u128,
    pub finding_count: usize,
}

/// The result of a lint run.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LintReport {
    pub profile: Profile,
    /// Path of the config used, or `"built-in defaults"`.
    pub config_source: String,
    /// True when findings were mapped onto files read from disk rather than
    /// onto caller-supplied labels.
    pub source_mapped: bool,
    pub files: Vec<FileReport>,
    pub findings: Vec<Finding>,
    /// Findings whose severity is `error`.
    pub error_count: usize,
    /// Findings whose severity is `warning`.
    pub warning_count: usize,
    /// Findings whose severity is `info`.
    #[serde(default)]
    pub info_count: usize,
    /// Wall-clock microseconds for the whole run.
    pub duration_us: u128,
}

impl LintReport {
    fn assemble(
        profile: Profile,
        config_source: String,
        source_mapped: bool,
        files: Vec<FileReport>,
        findings: Vec<Finding>,
        duration_us: u128,
    ) -> Self {
        let error_count = findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .count();
        let warning_count = findings
            .iter()
            .filter(|f| f.severity == Severity::Warning)
            .count();
        let info_count = findings
            .iter()
            .filter(|f| f.severity == Severity::Info)
            .count();
        Self {
            profile,
            config_source,
            source_mapped,
            files,
            findings,
            error_count,
            warning_count,
            info_count,
            duration_us,
        }
    }
}

/// Lints sources the caller already holds.
///
/// Returns an error without a partial report if a label or the combined
/// diagnostics exceed the inline limits or the run exceeds its work budget.
pub fn lint_sources(sources: &[Source], options: &LintOptions) -> Result<LintReport, LintError> {
    if sources.is_empty() {
        return Err(LintError::NothingToLint);
    }
    if sources
        .iter()
        .any(|source| source.path.len() > MAX_INLINE_LABEL_BYTES)
    {
        return Err(LintError::InlineLabelTooLong);
    }
    let started = Instant::now();
    let mut files = Vec::with_capacity(sources.len());
    let mut findings = Vec::new();
    let mut remaining = INLINE_DIAGNOSTIC_BUDGET;
    let mut budget = WorkBudget::new();
    for source in sources {
        let language =
            Language::from_path(&source.path).ok_or_else(|| LintError::UnsupportedLanguage {
                path: PathBuf::from(&source.path),
            })?;
        let file_started = Instant::now();
        budget.charge(
            source
                .content
                .len()
                .saturating_add(source.path.len())
                .saturating_add(1),
        )?;
        let document =
            scan::scan_with_budget(&source.content, language, |units| budget.charge(units))?;
        let first_finding = findings.len();
        rules::try_for_each_finding(
            &document,
            &source.path,
            &options.config,
            options.profile,
            &mut budget,
            |mut finding| {
                remaining = remaining
                    .checked_sub(diagnostic_cost(&finding, source.path.len()))
                    .ok_or(LintError::DiagnosticBudgetExceeded)?;
                finding.file = source.path.clone();
                findings.push(finding);
                Ok::<_, LintError>(())
            },
        )?;
        files.push(FileReport {
            path: source.path.clone(),
            language,
            bytes: source.content.len(),
            duration_us: file_started.elapsed().as_micros(),
            finding_count: findings.len() - first_finding,
        });
    }
    Ok(LintReport::assemble(
        options.profile,
        options.config_source.clone(),
        false,
        files,
        findings,
        started.elapsed().as_micros(),
    ))
}

fn diagnostic_cost(finding: &Finding, label_bytes: usize) -> usize {
    // Charge owned storage and allow for JSON escaping (at most six output
    // bytes per input byte). This is a diagnostic budget, not a wire size limit.
    let mut bytes = label_bytes;
    for text in [
        &finding.message,
        &finding.snippet,
        &finding.fix_hint.action,
        &finding.fix_hint.suggestion,
    ] {
        bytes = bytes.saturating_add(text.capacity());
    }
    for reference in &finding.references {
        bytes = bytes
            .saturating_add(reference.framework.capacity())
            .saturating_add(reference.id.capacity())
            .saturating_add(reference.detail.as_ref().map_or(0, String::capacity));
    }
    bytes
        .saturating_mul(6)
        .saturating_add(std::mem::size_of::<Finding>())
        .saturating_add(
            finding
                .references
                .capacity()
                .saturating_mul(std::mem::size_of::<Reference>()),
        )
}

/// Reads files from disk and lints them, mapping findings onto their real paths.
///
/// This is what `source_files` means in the MCP tool: the caller names files, we
/// read exactly those files, and every finding's `file`, `line` and `column`
/// refer to what is on disk — so an agent can apply a fix without a second
/// round-trip to ask where the code actually lives.
///
/// Every failure is loud. A path that does not exist, cannot be read, is too
/// large, or has no dialect aborts the run. Exceeding the work budget also
/// aborts it. A partial report would read as "clean" for any omitted file.
pub fn lint_paths<P: AsRef<Path>>(
    paths: &[P],
    options: &LintOptions,
) -> Result<LintReport, LintError> {
    if paths.is_empty() {
        return Err(LintError::NothingToLint);
    }
    let started = Instant::now();
    let mut reports = Vec::with_capacity(paths.len());
    let mut findings = Vec::new();
    let mut budget = WorkBudget::new();
    for path in paths {
        let path = path.as_ref();
        let display = path.display().to_string();
        let language =
            Language::from_path(&display).ok_or_else(|| LintError::UnsupportedLanguage {
                path: path.to_path_buf(),
            })?;
        let metadata = std::fs::metadata(path).map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                LintError::SourceNotFound(path.to_path_buf())
            } else {
                LintError::SourceUnreadable {
                    path: path.to_path_buf(),
                    source,
                }
            }
        })?;
        if metadata.len() > MAX_FILE_BYTES {
            return Err(LintError::SourceTooLarge {
                path: path.to_path_buf(),
                size: metadata.len(),
            });
        }
        let content =
            std::fs::read_to_string(path).map_err(|source| LintError::SourceUnreadable {
                path: path.to_path_buf(),
                source,
            })?;
        let (report, mut file_findings) =
            lint_one(&display, &content, language, options, &mut budget)?;
        reports.push(report);
        findings.append(&mut file_findings);
    }
    Ok(LintReport::assemble(
        options.profile,
        options.config_source.clone(),
        true,
        reports,
        findings,
        started.elapsed().as_micros(),
    ))
}

/// Lints source-mapped files one at a time so callers can use confined reads.
///
/// # Errors
/// Stops at the first read or lint error without requesting another file.
/// An empty iterator returns [`LintError::NothingToLint`].
pub fn lint_files<E: From<LintError>>(
    files: impl Iterator<Item = Result<Source, E>>,
    options: &LintOptions,
) -> Result<LintReport, E> {
    let started = Instant::now();
    let mut reports = Vec::new();
    let mut findings = Vec::new();
    let mut budget = WorkBudget::new();
    for file in files {
        let file = file?;
        let language =
            Language::from_path(&file.path).ok_or_else(|| LintError::UnsupportedLanguage {
                path: PathBuf::from(&file.path),
            })?;
        let (report, mut file_findings) =
            lint_one(&file.path, &file.content, language, options, &mut budget)?;
        reports.push(report);
        findings.append(&mut file_findings);
    }
    if reports.is_empty() {
        return Err(LintError::NothingToLint.into());
    }
    Ok(LintReport::assemble(
        options.profile,
        options.config_source.clone(),
        true,
        reports,
        findings,
        started.elapsed().as_micros(),
    ))
}

/// Scans and evaluates one file, timing only the work itself.
fn lint_one(
    path: &str,
    content: &str,
    language: Language,
    options: &LintOptions,
    budget: &mut WorkBudget,
) -> Result<(FileReport, Vec<Finding>), LintError> {
    let started = Instant::now();
    budget.charge(content.len().saturating_add(path.len()).saturating_add(1))?;
    let document = scan::scan_with_budget(content, language, |units| budget.charge(units))?;
    let findings =
        rules::lint_with_budget(&document, path, &options.config, options.profile, budget)?;
    let duration_us = started.elapsed().as_micros();
    Ok((
        FileReport {
            path: path.to_string(),
            language,
            bytes: content.len(),
            duration_us,
            finding_count: findings.len(),
        },
        findings,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lint_files_stops_reading_on_the_first_lint_error() {
        let options = LintOptions {
            config: LintConfig::default(),
            profile: Profile::Rgaa41,
            config_source: String::new(),
        };
        let files = (0..2).map(|index| {
            assert_eq!(index, 0, "read past the unsupported file");
            Ok::<_, LintError>(Source {
                path: "unknown.pdf".into(),
                content: String::new(),
            })
        });
        assert!(matches!(
            lint_files(files, &options),
            Err(LintError::UnsupportedLanguage { .. })
        ));
    }

    #[test]
    fn named_content_is_checked_only_within_the_available_budget() {
        let document = scan::scan("<button>Save draft</button>", Language::Html);
        let config = LintConfig::default();
        let mut budget = WorkBudget(2);

        let result = rules::lint_with_budget(
            &document,
            "draft.html",
            &config,
            Profile::Rgaa41,
            &mut budget,
        );
        assert!(matches!(result, Err(LintError::WorkLimitExceeded)));

        let findings = rules::lint_document(&document, "draft.html", &config, Profile::Rgaa41)
            .expect("ordinary lint fits within the default budget");
        assert!(findings.is_empty());
    }

    #[test]
    fn closing_tag_probes_also_use_the_work_budget() {
        let mut budget = WorkBudget(2);
        let result = scan::scan_with_budget("<main>Draft</main>", Language::Html, |units| {
            budget.charge(units)
        });
        assert!(matches!(result, Err(LintError::WorkLimitExceeded)));
    }

    #[test]
    fn files_share_the_remaining_work_budget() {
        let options = LintOptions {
            profile: Profile::Rgaa41,
            config: LintConfig::default(),
            config_source: "test".into(),
        };
        let mut budget = WorkBudget(24);
        let first = lint_one(
            "one.html",
            "<p>One</p>",
            Language::Html,
            &options,
            &mut budget,
        );
        assert!(first.is_ok());

        let second = lint_one(
            "two.html",
            "<p>Two</p>",
            Language::Html,
            &options,
            &mut budget,
        );
        assert!(matches!(second, Err(LintError::WorkLimitExceeded)));
    }
}
