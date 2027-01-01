//! The four rule families #166 asks for: `alt`, form `label`, button name and
//! link name.
//!
//! Each rule is written to the same contract: it fires only when the defect is
//! provable from the text of one file. Anything the scanner cannot decide — a
//! JSX spread, a bound attribute, a component child, an `id` computed at
//! runtime — makes the rule stand down. That asymmetry is deliberate. A static
//! linter that reports a false `missing alt` on `<img alt={caption} />` trains
//! its users to skip its output, and the real missing `alt` two files over goes
//! with it.

use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::LintConfig;
use crate::profile::{Profile, Reference};
use crate::scan::{Document, Element};
use crate::{LintError, WorkBudget};

/// A rule family.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum RuleId {
    /// `<img>` with no `alt` attribute at all.
    ImgAlt,
    /// A form control with no label and no accessible-name attribute.
    FormLabel,
    /// A `<button>` with no accessible name.
    ButtonName,
    /// An `<a href>` with no accessible name.
    LinkName,
}

impl RuleId {
    /// Every rule, in report order.
    pub const ALL: [RuleId; 4] = [
        RuleId::ImgAlt,
        RuleId::FormLabel,
        RuleId::ButtonName,
        RuleId::LinkName,
    ];

    /// The identifier used in `lint-rules.toml` and in findings.
    ///
    /// It matches the axe-core rule id for the same defect wherever one exists,
    /// so a finding from this linter and a finding from the browser-based audit
    /// can be deduplicated by name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ImgAlt => "img-alt",
            Self::FormLabel => "form-label",
            Self::ButtonName => "button-name",
            Self::LinkName => "link-name",
        }
    }

    /// The RGAA 4.1.2 criterion this rule decides against.
    ///
    /// These are catalog ids, not invented ones: a test resolves each against
    /// `RgaaCriteria::all()` so a renumbering cannot leave a rule citing a
    /// criterion that no longer exists. The pairing follows the repository's own
    /// axe → RGAA mapping (`crates/rgaa-core/data/rgaa-4.1.2/mechanisms.toml`),
    /// and the `RGAAv4` tags axe-core puts on the equivalent rules (recorded in
    /// `engine_plan.json`): `image-alt` → 1.1, `label` → 11.1, `button-name` →
    /// 11.9 (RGAA-11.9.1) and `link-name` → 6.2 — a link with no name fails
    /// "chaque lien a-t-il un intitulé ?", not the pertinence question of 6.1.
    pub const fn rgaa_criterion(self) -> &'static str {
        match self {
            Self::ImgAlt => "1.1",
            Self::FormLabel => "11.1",
            Self::ButtonName => "11.9",
            Self::LinkName => "6.2",
        }
    }

    /// Severity when no configuration says otherwise.
    ///
    /// All four are errors: each one leaves a control or an image with no name
    /// at all for assistive technology, which is a failure under every profile
    /// the crate supports, not a matter of taste.
    pub const fn default_severity(self) -> Severity {
        Severity::Error
    }

    /// Human-readable title, for `Finding::rule_name`.
    pub const fn title(self) -> &'static str {
        match self {
            Self::ImgAlt => "Images must have alternate text",
            Self::FormLabel => "Form controls must have a label",
            Self::ButtonName => "Buttons must have an accessible name",
            Self::LinkName => "Links must have an accessible name",
        }
    }

    /// The attribute a fix can add. `alt` for images, `aria-label` elsewhere:
    /// the one attribute that names the element without restructuring markup.
    const fn fix_attribute(self) -> &'static str {
        match self {
            Self::ImgAlt => "alt",
            Self::FormLabel | Self::ButtonName | Self::LinkName => "aria-label",
        }
    }

    /// One sentence on what the rule checks, for tool discovery.
    pub const fn description(self) -> &'static str {
        match self {
            Self::ImgAlt => {
                "<img> must carry an alt attribute; alt=\"\" is the correct value for a \
                 decorative image"
            }
            Self::FormLabel => {
                "every input, select and textarea must have a <label for>, an enclosing \
                 <label>, aria-label, aria-labelledby or title"
            }
            Self::ButtonName => {
                "<button> must have text content or an aria-label, aria-labelledby or title"
            }
            Self::LinkName => {
                "<a href> must have text content, an image with alt text, or an aria-label, \
                 aria-labelledby or title"
            }
        }
    }
}

/// How loudly a rule reports.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Reported and counted against the run.
    Error,
    /// Reported, not counted as a failure.
    Warning,
    /// Reported as advice only; counted in `LintReport::info_count`.
    Info,
    /// Not evaluated at all.
    Off,
}

impl Severity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
            Self::Off => "off",
        }
    }
}

/// What to do about a finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FixHint {
    /// The action, in the imperative.
    pub action: String,
    /// A concrete attribute or element to add, ready to paste and fill in.
    pub suggestion: String,
}

/// How sure the linter is that a finding is a real defect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Confidence {
    /// The defect is provable from the text of the file (every rule today:
    /// they stand down whenever the scanner cannot decide).
    High,
}

/// The kind of edit a [`SuggestedFix`] describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SuggestedFixKind {
    /// Add an attribute to the opening tag.
    InsertAttribute,
}

/// A machine-readable edit, next to the prose in [`FixHint`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SuggestedFix {
    #[serde(rename = "type")]
    pub kind: SuggestedFixKind,
    pub attribute: String,
    /// Absent when only the author can supply it: a value chosen for them
    /// (`alt=""`) would silently declare an informative image decorative.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// One defect, at one place in one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Finding {
    pub rule: RuleId,
    pub severity: Severity,
    /// Path as the caller gave it, or the real path when the file was read from
    /// disk. Never a temporary name.
    pub file: String,
    /// 1-based line of the offending opening tag.
    pub line: usize,
    /// 1-based column, counted in characters.
    pub column: usize,
    /// Byte offset of the opening tag, for editors that prefer offsets.
    pub offset: usize,
    /// What is wrong, phrased so it can be read without the rule id.
    pub message: String,
    /// The opening tag as written, whitespace-collapsed and clipped.
    pub snippet: String,
    pub fix_hint: FixHint,
    /// Framework citations, chosen by the active [`Profile`].
    pub references: Vec<Reference>,
    /// Human-readable title of `rule`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_name: Option<String>,
    /// 1-based line on which the opening tag ends (`line` when it is on one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Confidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_fix: Option<SuggestedFix>,
}

/// Runs every enabled rule over one scanned document.
///
/// # Errors
///
/// Returns an error without partial findings if evaluation exceeds the work budget.
pub fn lint_document(
    document: &Document<'_>,
    file: &str,
    config: &LintConfig,
    profile: Profile,
) -> Result<Vec<Finding>, LintError> {
    let mut budget = WorkBudget::new();
    budget.charge(document.source.len().saturating_add(file.len()))?;
    lint_with_budget(document, file, config, profile, &mut budget)
}

pub(crate) fn lint_with_budget(
    document: &Document<'_>,
    file: &str,
    config: &LintConfig,
    profile: Profile,
    budget: &mut WorkBudget,
) -> Result<Vec<Finding>, LintError> {
    let mut findings = Vec::new();
    try_for_each_finding(document, file, config, profile, budget, |mut finding| {
        finding.file = file.to_owned();
        findings.push(finding);
        Ok(())
    })?;
    Ok(findings)
}

/// Evaluates findings one by one, leaving the file label for the caller to fill in.
pub(crate) fn try_for_each_finding(
    document: &Document<'_>,
    file: &str,
    config: &LintConfig,
    profile: Profile,
    budget: &mut WorkBudget,
    mut emit: impl FnMut(Finding) -> Result<(), LintError>,
) -> Result<(), LintError> {
    let label_targets = collect_label_targets(document);
    let mut inside_label = Vec::with_capacity(document.elements.len());

    for (index, element) in document.elements.iter().enumerate() {
        // Scanner parents precede their children, including when an enclosing
        // element would itself be skipped by the rules.
        let has_label = element.parent.is_some_and(|parent| {
            document.elements[parent].name == "label" || inside_label[parent]
        });
        inside_label.push(has_label);
        // A JSX component is opaque: `<Button />` may render anything. Only
        // intrinsic (lowercase) tags are ours to judge.
        if !is_intrinsic(element) || is_hidden(element) || element.has_spread {
            continue;
        }
        let finding = match element.name.as_str() {
            "img" => check_img_alt(document, element, config, profile),
            "input" | "select" | "textarea" => check_form_label(
                document,
                element,
                has_label,
                &label_targets,
                config,
                profile,
            ),
            "button" | "a" => check_content_name(document, index, config, profile, budget)?,
            _ => None,
        };
        if let Some(finding) = finding {
            // Count repeated line-prefix scans (and file names copied into the
            // report). Each element can emit at most one finding.
            budget.charge(finding.column.saturating_add(file.len()))?;
            emit(finding)?;
        }
    }
    Ok(())
}

fn is_intrinsic(element: &Element) -> bool {
    element
        .raw_name
        .chars()
        .next()
        .is_some_and(|c| c.is_lowercase() || !c.is_alphabetic())
}

/// Elements removed from the accessibility tree are out of scope: naming
/// something no assistive technology will reach is not a fix, it is noise.
fn is_hidden(element: &Element) -> bool {
    element.literal("aria-hidden") == Some("true")
        || element.attr("hidden").is_some()
        || matches!(element.literal("role"), Some("presentation" | "none"))
}

fn check_img_alt(
    document: &Document<'_>,
    element: &Element,
    config: &LintConfig,
    profile: Profile,
) -> Option<Finding> {
    let severity = enabled(config, RuleId::ImgAlt)?;
    // Present-but-empty is correct for a decorative image, so only a wholly
    // absent attribute is a defect. An element named some other way (aria-label)
    // still needs alt in HTML, but flagging it would duplicate what the
    // browser-based audit already reports, so it is left alone.
    if element.attr("alt").is_some() || element.attr_supplies_text("aria-labelledby") {
        return None;
    }
    Some(finding(
        document,
        element,
        RuleId::ImgAlt,
        severity,
        profile,
        "this <img> has no alt attribute, so assistive technology announces its file name \
         or nothing at all"
            .to_string(),
        FixHint {
            action: "add an alt attribute: a description if the image carries information, \
                     or an empty one if it is decorative"
                .into(),
            suggestion: "alt=\"…\"   (decorative: alt=\"\")".into(),
        },
    ))
}

/// Control types that are not labelled by a `<label>`: hidden ones are not in
/// the accessibility tree, and the button-like ones take their name from
/// `value` or their content instead.
const UNLABELLED_INPUT_TYPES: &[&str] = &["hidden", "submit", "reset", "button"];

fn check_form_label(
    document: &Document<'_>,
    element: &Element,
    has_label: bool,
    label_targets: &HashSet<&str>,
    config: &LintConfig,
    profile: Profile,
) -> Option<Finding> {
    let severity = enabled(config, RuleId::FormLabel)?;
    if element.name == "input" {
        match element.attr("type") {
            // An unresolvable type may be `hidden`; claiming a missing label
            // would be a guess.
            Some(value) if value.is_dynamic() => return None,
            Some(crate::scan::AttrValue::Literal(kind))
                if UNLABELLED_INPUT_TYPES.contains(&kind.to_ascii_lowercase().as_str()) =>
            {
                return None
            }
            _ => {}
        }
    }
    if has_name_attribute(element) {
        return None;
    }
    match element.attr("id") {
        Some(value) if value.is_dynamic() => return None,
        Some(crate::scan::AttrValue::Literal(id)) if label_targets.contains(id.as_str()) => {
            return None
        }
        _ => {}
    }
    if has_label {
        return None;
    }
    let suggestion = match element.literal("id") {
        Some(id) if !id.trim().is_empty() => format!("<label for=\"{id}\">…</label>"),
        _ => "<label for=\"field-id\">…</label>  (and id=\"field-id\" on the control)".to_string(),
    };
    Some(finding(
        document,
        element,
        RuleId::FormLabel,
        severity,
        profile,
        format!(
            "this <{}> has no label: no <label for>, no enclosing <label>, and no aria-label, \
             aria-labelledby or title",
            element.name
        ),
        FixHint {
            action: "give the control a visible label, or an aria-label when no visible one \
                     is possible"
                .into(),
            suggestion,
        },
    ))
}

fn check_content_name(
    document: &Document<'_>,
    index: usize,
    config: &LintConfig,
    profile: Profile,
    budget: &mut WorkBudget,
) -> Result<Option<Finding>, LintError> {
    let element = &document.elements[index];
    let rule = if element.name == "button" {
        RuleId::ButtonName
    } else if element.attr("href").is_some() {
        RuleId::LinkName
    } else {
        // An <a> without href is not a link.
        return Ok(None);
    };
    let Some(severity) = enabled(config, rule) else {
        return Ok(None);
    };
    if has_name_attribute(element) || content_naming(document, index, budget)? != Naming::Empty {
        return Ok(None);
    }
    let (message, action, suggestion) = if rule == RuleId::ButtonName {
        (
            "this <button> has no accessible name: no text content and no aria-label, \
             aria-labelledby or title",
            "add visible text, or an aria-label when the button shows only an icon",
            "aria-label=\"…\"   (icon buttons), or visible text between the tags",
        )
    } else {
        (
            "this link has no accessible name: no text content, no image with alt text, and no \
             aria-label, aria-labelledby or title",
            "add link text that says where the link goes, or an aria-label for an icon-only link",
            "aria-label=\"…\"   (icon links), or visible text between the tags",
        )
    };
    Ok(Some(finding(
        document,
        element,
        rule,
        severity,
        profile,
        message.into(),
        FixHint {
            action: action.into(),
            suggestion: suggestion.into(),
        },
    )))
}

/// True when the element itself carries an accessible-name attribute.
fn has_name_attribute(element: &Element) -> bool {
    element.attr_supplies_text("aria-label")
        || element.attr_supplies_text("aria-labelledby")
        || element.attr_supplies_text("title")
}

/// Every `for` target declared by a `<label>` in this file.
///
/// Cross-file labels exist and are not detectable here; that is one of the
/// documented limits of static linting, and the reason an unresolvable `id`
/// makes the rule stand down rather than fire.
fn collect_label_targets<'a>(document: &'a Document<'_>) -> HashSet<&'a str> {
    document
        .elements
        .iter()
        .filter(|element| element.name == "label")
        .filter_map(|element| element.literal("for"))
        .collect()
}

/// What the children of an element contribute to its accessible name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Naming {
    /// Text the scanner can read.
    Static,
    /// Something only the runtime knows: an interpolation or a component.
    Dynamic,
    /// Provably nothing.
    Empty,
}

/// Decides what an element's content names it.
///
/// Both [`Naming::Static`] and [`Naming::Dynamic`] suppress a finding; they are
/// kept apart because the distinction is the one that would matter if this ever
/// grew a strict mode.
fn content_naming(
    document: &Document<'_>,
    index: usize,
    budget: &mut WorkBudget,
) -> Result<Naming, LintError> {
    let element = &document.elements[index];
    let Some((start, end)) = element.children else {
        return Ok(Naming::Empty);
    };
    budget.charge(end - start)?;
    let text = strip_tags(&document.source[start..end]);
    // `{label}` in JSX and `{{ label }}` in Vue are both names decided at
    // runtime.
    if text.contains('{') {
        return Ok(Naming::Dynamic);
    }
    if !text
        .replace("&nbsp;", " ")
        .replace('\u{a0}', " ")
        .trim()
        .is_empty()
    {
        return Ok(Naming::Static);
    }
    // No text of its own: a nested image or icon may still name it.
    for descendant in document.elements[index + 1..]
        .iter()
        .take_while(|child| child.start < end)
    {
        // Attribute lookups can traverse the entire opening tag.
        budget.charge(descendant.open_end - descendant.start)?;
        if !is_intrinsic(descendant) {
            // An opaque component may render text.
            return Ok(Naming::Dynamic);
        }
        if is_hidden(descendant) {
            continue;
        }
        if has_name_attribute(descendant) {
            return Ok(Naming::Static);
        }
        if descendant.name == "img" && descendant.attr_supplies_text("alt") {
            return Ok(Naming::Static);
        }
        if descendant.name == "title" {
            // `<svg><title>Close</title></svg>` names its parent.
            return Ok(Naming::Static);
        }
    }
    Ok(Naming::Empty)
}

/// Removes tag markup so only character data remains.
///
/// Quotes are tracked because an attribute value may contain `>`, and losing
/// that would spill markup into what the caller thinks is text.
fn strip_tags(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut in_tag = false;
    let mut quote: Option<char> = None;
    for ch in source.chars() {
        match (in_tag, quote) {
            (false, _) => {
                if ch == '<' {
                    in_tag = true;
                } else {
                    out.push(ch);
                }
            }
            (true, Some(open)) => {
                if ch == open {
                    quote = None;
                }
            }
            (true, None) => match ch {
                '"' | '\'' => quote = Some(ch),
                '>' => in_tag = false,
                _ => {}
            },
        }
    }
    out
}

/// The configured severity, or `None` when the rule is switched off.
fn enabled(config: &LintConfig, rule: RuleId) -> Option<Severity> {
    match config.severity(rule) {
        Severity::Off => None,
        severity => Some(severity),
    }
}

#[allow(clippy::too_many_arguments)]
fn finding(
    document: &Document<'_>,
    element: &Element,
    rule: RuleId,
    severity: Severity,
    profile: Profile,
    message: String,
    fix_hint: FixHint,
) -> Finding {
    let (line, column) = document.position(element.start);
    // Start of the tag's last character: `open_end - 1` can fall inside a multibyte
    // character when the tag is unterminated at the end of the file.
    let tag = &document.source[element.start..element.open_end.min(document.source.len())];
    let last = element.start + tag.char_indices().next_back().map_or(0, |(i, _)| i);
    let (end_line, _) = document.position(last);
    Finding {
        rule,
        severity,
        file: String::new(),
        line,
        column,
        offset: element.start,
        message,
        snippet: document.opening_tag(element),
        fix_hint,
        references: profile.references(rule),
        rule_name: Some(rule.title().to_string()),
        end_line: Some(end_line),
        confidence: Some(Confidence::High),
        // An attribute already present (`aria-label=""`) needs replacing, not a second insertion.
        suggested_fix: element
            .attr(rule.fix_attribute())
            .is_none()
            .then(|| SuggestedFix {
                kind: SuggestedFixKind::InsertAttribute,
                attribute: rule.fix_attribute().to_string(),
                value: None,
            }),
    }
}
