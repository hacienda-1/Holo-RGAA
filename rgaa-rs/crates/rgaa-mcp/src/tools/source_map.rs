//! Relocate browser findings back to the template that produced them.
//!
//! A finding carries a CSS selector and an HTML snippet taken from the
//! *rendered* DOM. The repository contains *templates*. Between the two sit a
//! bundler, a component tree, loops, conditionals and interpolation, so there
//! is no general inverse function from a DOM node to a file and line — a real
//! source map exists for the emitted JS, not for the DOM the JS later builds.
//!
//! This matcher therefore works the only way that stays honest without a
//! per-framework compiler: it lifts *literal* strings out of the finding (an
//! id, an `alt`, an `aria-label`, an asset name, visible text, a class token),
//! looks for them verbatim in the source tree, and keeps a hit only when the
//! element's own tag appears close enough above it to corroborate that the
//! literal really belongs to that element. Anything that stays ambiguous is
//! returned as unmappable with the reason, because a confidently wrong
//! `file:line` sends a developer to edit the wrong element, which is worse
//! than admitting the tool cannot tell.

use crate::server::McpFailure;
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
#[cfg(unix)]
use cap_std::fs::OpenOptionsExt;
use cap_std::fs::{Dir, OpenOptions};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Files above this size are skipped rather than scanned. A minified bundle or
/// a checked-in data blob can be tens of megabytes and would both stall the
/// scan and produce matches that are useless as edit targets.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Upper bound on files visited in one call, so pointing the tool at a tree
/// that still contains `node_modules` degrades into a truncated scan instead
/// of an unbounded one.
const MAX_FILES: usize = 4_000;

/// Cumulative budget across the whole scan.
///
/// The per-file cap alone bounds nothing useful: `MAX_FILES` files of
/// `MAX_FILE_BYTES` each is about 8 GB held at once, and the tool is reachable
/// over an unauthenticated HTTP transport. One request must not be able to
/// exhaust the server's memory, so the scan stops accepting files once it has
/// read this much and reports the rest as skipped.
const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

/// Bound extraction before parsing caller-controlled markup and selectors.
const MAX_QUERY_BYTES: usize = 16 * 1024;
const MAX_LITERALS: usize = 128;

/// Shared across all literal searches in a request. Allows several passes
/// over a large source tree, or many searches over small projects.
const MAX_MATCH_WORK: usize = 256 * 1024 * 1024;

/// Bounds on `source_files`, which arrive in the request body rather than from
/// a directory the server chose to read.
const MAX_INLINE_FILES: usize = 200;
const MAX_INLINE_TOTAL_BYTES: usize = 8 * 1024 * 1024;
const MAX_INLINE_PATH_BYTES: usize = 1024;

/// Directory nesting limit; cheap insurance against a pathological tree.
const MAX_DEPTH: usize = 32;

/// How many lines above a literal may still carry the element's opening tag.
/// Formatters routinely break one JSX/Vue element across several lines, so the
/// tag and its `alt` are often not on the same line.
const TAG_LOOKBACK_LINES: usize = 6;

/// Directory names never worth scanning; they hold build output or
/// dependencies, never the template a developer would edit.
const SKIPPED_DIRS: &[&str] = &[
    "node_modules",
    ".git",
    "dist",
    "build",
    "target",
    ".next",
    ".nuxt",
    "coverage",
    "vendor",
];

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SourceMapRequest {
    /// Root directory of the project sources. The scan never leaves it.
    /// Optional when `source_files` is given.
    #[serde(default)]
    pub source_root: Option<String>,
    /// Sources supplied inline, e.g. an unsaved editor buffer. Used next to
    /// `source_root`, where a file with the same `path` replaces the one on disk.
    #[serde(default)]
    pub source_files: Vec<InlineSourceFile>,
    pub findings: Vec<SourceMapFindingInput>,
}

/// One source file sent with the request instead of read from `source_root`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct InlineSourceFile {
    /// Relative path with `/` separators (no `..`). Never read from disk; it is
    /// only reported back as `source_location.file`.
    pub path: String,
    pub content: String,
    /// Framework of the file. Guessed from the extension of `path` when absent.
    #[serde(default)]
    pub framework: Option<SourceFlavorDto>,
}

impl SourceMapRequest {
    /// Bounded so one call cannot turn into a full-tree scan per finding.
    pub fn validate_finding_count(count: usize) -> Result<(), crate::server::McpFailure> {
        (1..=200).contains(&count).then_some(()).ok_or_else(|| {
            crate::server::McpFailure::invalid("findings must contain between 1 and 200 items")
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SourceMapFindingInput {
    pub id: String,
    /// CSS selector of the offending node, as reported by the browser.
    #[serde(default)]
    pub selector: Option<String>,
    /// `outerHTML` of the offending node. Far more useful than the selector:
    /// the selector is often purely structural (`div > p:nth-child(3)`) and
    /// carries no literal to search for.
    #[serde(default)]
    pub html: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct SourceMapResponse {
    pub mapped: Vec<MappedFinding>,
    pub unmappable: Vec<UnmappableFinding>,
    pub scanned_files: usize,
    /// Files deliberately left out of the scan, with the reason. Reported so a
    /// "not found in source" answer can be told apart from "the file holding
    /// it was never read".
    pub skipped_files: Vec<SkippedFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct MappedFinding {
    pub finding_id: String,
    pub source_location: SourceLocationDto,
    pub confidence: MatchConfidence,
    /// The literal that produced the match, e.g. `alt="Chiffre d'affaires"`.
    /// Shown so a reviewer can judge the match instead of trusting it.
    pub matched_on: String,
    pub framework: SourceFlavorDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct SourceLocationDto {
    /// Path relative to `source_root`.
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub snippet: String,
    /// Fingerprint of the whole source file, the value a `remediate` anchor
    /// carries as `source_hash`. A different value later means the file changed.
    pub source_hash: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MatchConfidence {
    /// A single corroborated hit on an identifying literal (id, label, asset).
    High,
    /// A single corroborated hit on a weaker literal (text, class token),
    /// which a sibling element could plausibly share.
    Medium,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceFlavorDto {
    ReactJsx,
    VueSfc,
    Angular,
    Html,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct UnmappableFinding {
    pub finding_id: String,
    pub reason: UnmappableReason,
    /// Human-readable detail: which literal was tried, how many candidates
    /// came back, which files they were in.
    pub detail: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UnmappableReason {
    /// Nothing in the finding is a literal string: a purely structural
    /// selector and no distinguishing attribute or text.
    NoDistinguishingLiteral,
    /// Literals were extracted but appear nowhere in the scanned sources.
    /// Usually means the value is interpolated at runtime (i18n, props,
    /// template expression) or lives outside `source_root`.
    NotFoundInSource,
    /// The literal was found, but the element's own tag is not within
    /// `TAG_LOOKBACK_LINES` above it, so the hit is probably a different
    /// construct that happens to contain the same string.
    ElementNotCorroborated,
    /// Several corroborated candidates. Refusing rather than picking one.
    AmbiguousMatch,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct SkippedFile {
    pub file: String,
    pub reason: String,
}

// ---------------------------------------------------------------------------
// Source tree
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceFlavor {
    ReactJsx,
    VueSfc,
    Angular,
    Html,
}

impl From<SourceFlavor> for SourceFlavorDto {
    fn from(flavor: SourceFlavor) -> Self {
        match flavor {
            SourceFlavor::ReactJsx => Self::ReactJsx,
            SourceFlavor::VueSfc => Self::VueSfc,
            SourceFlavor::Angular => Self::Angular,
            SourceFlavor::Html => Self::Html,
        }
    }
}

impl From<SourceFlavorDto> for SourceFlavor {
    fn from(flavor: SourceFlavorDto) -> Self {
        match flavor {
            SourceFlavorDto::ReactJsx => Self::ReactJsx,
            SourceFlavorDto::VueSfc => Self::VueSfc,
            SourceFlavorDto::Angular => Self::Angular,
            SourceFlavorDto::Html => Self::Html,
        }
    }
}

/// Classify by filename. The flavor is reported, not used to change the
/// search: the matcher works on attribute *values*, which survive the
/// `class`/`className`/`[class]` spelling differences between the frameworks.
fn flavor_for(name: &str) -> Option<SourceFlavor> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".component.html") || lower.ends_with(".component.ts") {
        return Some(SourceFlavor::Angular);
    }
    if lower.ends_with(".vue") {
        return Some(SourceFlavor::VueSfc);
    }
    if lower.ends_with(".jsx") || lower.ends_with(".tsx") {
        return Some(SourceFlavor::ReactJsx);
    }
    if lower.ends_with(".html") || lower.ends_with(".htm") {
        return Some(SourceFlavor::Html);
    }
    // Plain .js/.ts are included because JSX and inline Angular templates
    // routinely live in them.
    if lower.ends_with(".js") || lower.ends_with(".ts") {
        return Some(SourceFlavor::ReactJsx);
    }
    None
}

struct SourceFile {
    relative: String,
    flavor: SourceFlavor,
    /// `rgaa_remediation::source_hash` of the text as read, before the split.
    source_hash: String,
    /// Split once, at collection time. `find_candidates` runs per literal per
    /// finding, so re-splitting there made the cost
    /// `files x lines x literals x findings` for no benefit.
    lines: Vec<String>,
}

struct SourceTree {
    files: Vec<SourceFile>,
    skipped: Vec<SkippedFile>,
}

fn total_budget_reason() -> String {
    format!("cumulative scan budget of {MAX_TOTAL_BYTES} bytes reached")
}

fn file_budget_reason() -> String {
    format!("larger than {MAX_FILE_BYTES} bytes")
}

fn read_source_text(reader: impl Read, total_bytes: &mut u64) -> Result<String, String> {
    let remaining = MAX_TOTAL_BYTES - *total_bytes;
    // Allow one byte to detect per-file overflow, within the aggregate cap.
    let mut reader = reader.take((MAX_FILE_BYTES + 1).min(remaining));
    let mut bytes = Vec::new();
    let result = reader.read_to_end(&mut bytes);
    let consumed = bytes.len() as u64;
    // Charge bytes even if the read failed or the content is discarded.
    *total_bytes += consumed;
    result.map_err(|error| format!("not readable as UTF-8 text: {error}"))?;
    if consumed > MAX_FILE_BYTES {
        return Err(file_budget_reason());
    }
    if consumed == remaining {
        // Take reports EOF at its limit; there is no budget left to verify
        // that this is a complete file.
        return Err(total_budget_reason());
    }
    String::from_utf8(bytes).map_err(|error| format!("not readable as UTF-8 text: {error}"))
}

// The entry's listed type only guides the walk: the open handle is what the
// type, size and read are checked on, since the entry can change in between.
fn read_source(dir: &Dir, name: &OsStr, total_bytes: &mut u64) -> Result<String, String> {
    let remaining = MAX_TOTAL_BYTES - *total_bytes;
    if remaining == 0 {
        return Err(total_budget_reason());
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    // Opening a FIFO swapped in before the open must not wait for a writer.
    #[cfg(unix)]
    options.custom_flags(libc::O_NONBLOCK);
    let file = dir
        .open_with(name, &options)
        .map_err(|error| format!("unreadable: {error}"))?;
    let meta = file
        .metadata()
        .map_err(|error| format!("unreadable: {error}"))?;
    #[cfg(windows)]
    refuse_reparse_point(&meta).map_err(|error| format!("unreadable: {error}"))?;
    if !meta.is_file() {
        return Err("not a regular file".into());
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(file_budget_reason());
    }
    if meta.len() > remaining {
        return Err(total_budget_reason());
    }
    read_source_text(file, total_bytes)
}

#[cfg(windows)]
fn refuse_reparse_point(meta: &cap_std::fs::Metadata) -> std::io::Result<()> {
    use cap_std::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    // Junctions are reparse points too, which the system does not report as symlinks.
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "reparse point not followed",
        ));
    }
    Ok(())
}

/// Opens the confined `root` relative to the allowed `base` it sits in (#603).
///
/// `root` was canonicalised and checked by path, so a process of the same user
/// could swap one of its components for a symlink before the scan reads it.
/// `cap-std` re-resolves every component beneath `base`'s descriptor and
/// refuses any way out.
fn open_root(base: &Dir, base_path: &Path, root: &Path) -> std::io::Result<Dir> {
    let relative = root.strip_prefix(base_path).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "source root is outside its allowed base",
        )
    })?;
    if relative.as_os_str().is_empty() {
        base.try_clone()
    } else {
        base.open_dir(relative)
    }
}

/// Collect the candidate templates under `root`.
///
/// Symlinks are skipped outright rather than resolved: a link inside the
/// project pointing at `/etc` or at a sibling checkout would otherwise let the
/// scan read, and report line numbers from, files the caller never offered.
/// Every directory and file is opened relative to its parent's descriptor,
/// without following links, so a component swapped during the walk cannot
/// lead it out of the tree either (#603).
fn collect_sources(root: Dir, replaced: &[InlineSourceFile]) -> SourceTree {
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let mut total_bytes = 0u64;
    // A pending directory is its parent's handle and its name, opened only when
    // popped: live handles then stay bounded by the depth, not the tree's width.
    let mut stack = vec![(Rc::new(root), None::<OsString>, PathBuf::new(), 0usize)];

    while let Some((parent, name, prefix, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            skipped.push(SkippedFile {
                file: shown(&prefix),
                reason: format!("directory nesting exceeds {MAX_DEPTH} levels"),
            });
            continue;
        }
        let dir = match name {
            None => parent,
            Some(name) => {
                let opened = parent.open_dir_nofollow(&name);
                #[cfg(windows)]
                let opened = opened.and_then(|sub| {
                    refuse_reparse_point(&sub.dir_metadata()?)?;
                    Ok(sub)
                });
                drop(parent);
                match opened {
                    Ok(sub) => Rc::new(sub),
                    Err(error) => {
                        skipped.push(SkippedFile {
                            file: shown(&prefix),
                            reason: format!("unreadable directory: {error}"),
                        });
                        continue;
                    }
                }
            }
        };
        let entries = match dir.entries() {
            Ok(entries) => entries,
            Err(error) => {
                skipped.push(SkippedFile {
                    file: shown(&prefix),
                    reason: format!("unreadable directory: {error}"),
                });
                continue;
            }
        };
        for entry in entries.flatten() {
            let raw_name = entry.file_name();
            let name = raw_name.to_string_lossy().to_string();
            let path = prefix.join(&raw_name);
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(error) => {
                    skipped.push(SkippedFile {
                        file: shown(&path),
                        reason: format!("unreadable: {error}"),
                    });
                    continue;
                }
            };
            // The inline version wins, whatever the disk entry is: it is neither
            // read, nor charged to the scan budget, nor reported as skipped.
            if !kind.is_dir()
                && replaced
                    .iter()
                    .any(|f| f.path.replace('\\', "/") == shown(&path))
            {
                continue;
            }
            if kind.is_symlink() {
                skipped.push(SkippedFile {
                    file: shown(&path),
                    reason: "symlink not followed".into(),
                });
                continue;
            }
            if kind.is_dir() {
                if !SKIPPED_DIRS.contains(&name.as_str()) && !name.starts_with('.') {
                    stack.push((Rc::clone(&dir), Some(raw_name), path, depth + 1));
                }
                continue;
            }
            let Some(flavor) = flavor_for(&name) else {
                continue;
            };
            if !kind.is_file() {
                skipped.push(SkippedFile {
                    file: shown(&path),
                    reason: "not a regular file".into(),
                });
                continue;
            }
            if files.len() >= MAX_FILES {
                skipped.push(SkippedFile {
                    file: shown(&path),
                    reason: format!("scan limit of {MAX_FILES} files reached"),
                });
                continue;
            }
            match read_source(&dir, &raw_name, &mut total_bytes) {
                Ok(text) => {
                    files.push(SourceFile {
                        relative: shown(&path),
                        flavor,
                        source_hash: rgaa_remediation::source_hash(&text),
                        lines: text.lines().map(str::to_owned).collect(),
                    });
                }
                Err(reason) => skipped.push(SkippedFile {
                    file: shown(&path),
                    reason,
                }),
            }
        }
    }

    files.sort_by(|a, b| a.relative.cmp(&b.relative));
    skipped.sort_by(|a, b| a.file.cmp(&b.file));
    SourceTree { files, skipped }
}

/// Turns the inline files into a tree, or refuses the request when they exceed
/// the bounds or carry a path that is not a plain relative one.
fn inline_tree(inline: &[InlineSourceFile]) -> Result<SourceTree, McpFailure> {
    if inline.len() > MAX_INLINE_FILES {
        return Err(McpFailure::invalid(format!(
            "source_files may contain at most {MAX_INLINE_FILES} files"
        )));
    }
    let total = inline
        .iter()
        .fold(0usize, |n, f| n.saturating_add(f.content.len()));
    if total > MAX_INLINE_TOTAL_BYTES {
        return Err(McpFailure::invalid(format!(
            "source_files content may total at most {MAX_INLINE_TOTAL_BYTES} bytes"
        )));
    }
    let mut tree = SourceTree {
        files: Vec::new(),
        skipped: Vec::new(),
    };
    let mut seen = std::collections::HashSet::new();
    for file in inline {
        let path = file.path.replace('\\', "/");
        let drive = matches!(path.as_bytes(), [d, b':', ..] if d.is_ascii_alphabetic());
        let plain = path.len() <= MAX_INLINE_PATH_BYTES
            && !drive
            && path.split('/').all(|part| !matches!(part, "" | "." | ".."));
        if !plain {
            return Err(McpFailure::invalid(format!(
                "source_files path {:?} must be a relative path without drive prefix nor empty, `.` or `..` parts",
                file.path
            )));
        }
        // Every entry counts, including the ones skipped below.
        if !seen.insert(path.clone()) {
            return Err(McpFailure::invalid(format!(
                "source_files path {path:?} appears twice"
            )));
        }
        let Some(flavor) = file.framework.map(Into::into).or_else(|| flavor_for(&path)) else {
            tree.skipped.push(SkippedFile {
                file: path,
                reason: "unknown extension and no framework hint".into(),
            });
            continue;
        };
        tree.files.push(SourceFile {
            relative: path,
            flavor,
            source_hash: rgaa_remediation::source_hash(&file.content),
            lines: file.content.lines().map(str::to_owned).collect(),
        });
    }
    Ok(tree)
}

fn shown(relative: &Path) -> String {
    relative.to_string_lossy().replace('\\', "/")
}

// ---------------------------------------------------------------------------
// Finding → searchable literals
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LiteralKind {
    /// `id` — unique by definition in a valid document.
    Id,
    /// Accessible name and friends; these are exactly the strings an RGAA
    /// finding is usually about, and they are normally written in the template.
    Label,
    /// Asset reference; the basename survives bundler hashing less often than
    /// the full URL, so only the basename is searched.
    Resource,
    /// Visible text content.
    Text,
    /// A class token; weakest, since utility classes repeat everywhere.
    Class,
}

impl LiteralKind {
    fn confidence(self) -> MatchConfidence {
        match self {
            Self::Id | Self::Label | Self::Resource => MatchConfidence::High,
            Self::Text | Self::Class => MatchConfidence::Medium,
        }
    }

    fn min_len(self) -> usize {
        match self {
            // A two-character id is still a deliberate identifier; a
            // two-character class or text fragment is noise.
            Self::Id | Self::Label | Self::Resource => 2,
            Self::Text | Self::Class => 4,
        }
    }
}

#[derive(Debug, Clone)]
struct Literal {
    kind: LiteralKind,
    /// How the match is described back to the caller.
    label: String,
    value: String,
}

#[derive(Debug, Default)]
struct ElementQuery {
    tag: Option<String>,
    literals: Vec<Literal>,
    too_many_literals: bool,
}

const LABEL_ATTRS: &[&str] = &[
    "alt",
    "aria-label",
    "title",
    "placeholder",
    "aria-labelledby",
    "aria-describedby",
    "for",
    "name",
    "value",
];

/// True for values that are template syntax rather than a rendered literal.
/// They reach us when a caller passes template markup instead of rendered DOM;
/// searching for `{item.alt}` would match the template but tells us nothing
/// about which *instance* of the loop the finding came from.
fn is_template_expression(value: &str) -> bool {
    let trimmed = value.trim();
    (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with("{{") && trimmed.contains("}}"))
}

impl ElementQuery {
    fn from_finding(finding: &SourceMapFindingInput) -> Result<Self, McpFailure> {
        let html_bytes = finding.html.as_ref().map_or(0, String::len);
        let selector_bytes = finding.selector.as_ref().map_or(0, String::len);
        if html_bytes.saturating_add(selector_bytes) > MAX_QUERY_BYTES {
            return Err(McpFailure::invalid(format!(
                "a finding's HTML and selector may total at most {MAX_QUERY_BYTES} bytes"
            )));
        }
        let mut query = Self::default();
        if let Some(html) = finding.html.as_deref() {
            query.absorb_html(html);
        }
        if let Some(selector) = finding.selector.as_deref() {
            query.absorb_selector(selector);
        }
        query.literals.sort_by_key(|l| l.kind);
        if query.too_many_literals {
            return Err(McpFailure::invalid(format!(
                "a finding may contain at most {MAX_LITERALS} distinct search literals"
            )));
        }
        Ok(query)
    }

    fn push(&mut self, kind: LiteralKind, label: String, value: &str) {
        let value = value.trim();
        if value.len() < kind.min_len() || is_template_expression(value) {
            return;
        }
        if self.literals.iter().any(|l| l.value == value) {
            return;
        }
        if self.literals.len() == MAX_LITERALS {
            self.too_many_literals = true;
            return;
        }
        self.literals.push(Literal {
            kind,
            label,
            value: value.to_string(),
        });
    }

    fn absorb_attribute(&mut self, name: &str, value: &str) {
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "id" => self.push(LiteralKind::Id, format!("id=\"{value}\""), value),
            "src" | "href" | "poster" | "data-src" => {
                // The bundler rewrites the directory and may hash the name, but
                // the authored basename is what appears in the template.
                let base = value.rsplit(['/', '\\']).next().unwrap_or(value);
                let base = base.split(['?', '#']).next().unwrap_or(base);
                self.push(LiteralKind::Resource, format!("{lower}=\"…/{base}\""), base);
            }
            "class" | "classname" => {
                for token in value.split_whitespace() {
                    self.push(
                        LiteralKind::Class,
                        format!("class token \"{token}\""),
                        token,
                    );
                }
            }
            _ if LABEL_ATTRS.contains(&lower.as_str()) => {
                self.push(LiteralKind::Label, format!("{lower}=\"{value}\""), value)
            }
            _ => {}
        }
    }

    fn absorb_html(&mut self, html: &str) {
        let Some((tag, attributes, text)) = parse_open_tag(html) else {
            return;
        };
        self.tag.get_or_insert(tag);
        for (name, value) in attributes {
            self.absorb_attribute(&name, &value);
        }
        if let Some(text) = text {
            let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
            self.push(
                LiteralKind::Text,
                format!("text content \"{collapsed}\""),
                &collapsed,
            );
        }
    }

    /// Only the right-most compound of the selector describes the offending
    /// element; the ancestors in `main > ul li#x` belong to other elements and
    /// matching on them would point at the wrong line.
    fn absorb_selector(&mut self, selector: &str) {
        let compound = rightmost_compound(selector);
        let mut rest = compound;
        // Leading element name, if any.
        let tag_len = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .unwrap_or(rest.len());
        if tag_len > 0 {
            self.tag.get_or_insert(rest[..tag_len].to_ascii_lowercase());
        }
        rest = &rest[tag_len..];
        while !rest.is_empty() {
            let byte = rest.as_bytes()[0];
            rest = &rest[1..];
            match byte {
                b'#' | b'.' => {
                    let end = rest.find(['#', '.', '[', ':']).unwrap_or(rest.len());
                    let (token, tail) = rest.split_at(end);
                    if byte == b'#' {
                        self.push(LiteralKind::Id, format!("id=\"{token}\""), token);
                    } else {
                        self.push(
                            LiteralKind::Class,
                            format!("class token \"{token}\""),
                            token,
                        );
                    }
                    rest = tail;
                }
                b'[' => {
                    let end = rest.find(']').unwrap_or(rest.len());
                    let (inner, tail) = rest.split_at(end);
                    if let Some((name, value)) = inner.split_once('=') {
                        let value = value.trim_matches(|c| c == '"' || c == '\'');
                        self.absorb_attribute(name.trim(), value);
                    }
                    rest = tail.strip_prefix(']').unwrap_or(tail);
                }
                // `:nth-child(2)`, `::before` and the like are structural and
                // give the matcher nothing to search for.
                b':' => {
                    let end = rest.find(['#', '.', '[']).unwrap_or(rest.len());
                    rest = &rest[end..];
                }
                _ => {}
            }
        }
    }
}

/// Minimal scanner for the first element in an HTML fragment: tag name,
/// attributes, and the text directly inside it. A real parser is not worth a
/// dependency here — the input is one `outerHTML` snippet, and anything this
/// scanner cannot read simply yields fewer literals, which surfaces as an
/// honest `no_distinguishing_literal` rather than a wrong answer.
type OpenTag = (String, Vec<(String, String)>, Option<String>);

fn parse_open_tag(html: &str) -> Option<OpenTag> {
    let bytes = html.as_bytes();
    let start = (0..bytes.len())
        .find(|&i| bytes[i] == b'<' && bytes.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic()))?;
    let mut cursor = start + 1;
    let tag_start = cursor;
    while cursor < bytes.len() && (bytes[cursor].is_ascii_alphanumeric() || bytes[cursor] == b'-') {
        cursor += 1;
    }
    let tag = html[tag_start..cursor].to_ascii_lowercase();

    let mut attributes = Vec::new();
    while cursor < bytes.len() {
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor >= bytes.len() || bytes[cursor] == b'>' || bytes[cursor] == b'/' {
            break;
        }
        let name_start = cursor;
        while cursor < bytes.len()
            && !bytes[cursor].is_ascii_whitespace()
            && !matches!(bytes[cursor], b'=' | b'>' | b'/')
        {
            cursor += 1;
        }
        let name = html[name_start..cursor].to_string();
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor < bytes.len() && bytes[cursor] == b'=' {
            cursor += 1;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            let value = if cursor < bytes.len() && matches!(bytes[cursor], b'"' | b'\'') {
                let quote = bytes[cursor];
                cursor += 1;
                let value_start = cursor;
                while cursor < bytes.len() && bytes[cursor] != quote {
                    cursor += 1;
                }
                let value = html[value_start..cursor].to_string();
                cursor = (cursor + 1).min(bytes.len());
                value
            } else {
                let value_start = cursor;
                while cursor < bytes.len()
                    && !bytes[cursor].is_ascii_whitespace()
                    && bytes[cursor] != b'>'
                {
                    cursor += 1;
                }
                html[value_start..cursor].to_string()
            };
            attributes.push((name, value));
        } else {
            attributes.push((name, String::new()));
        }
    }

    let text = html[cursor.min(html.len())..]
        .find('>')
        .map(|offset| cursor + offset + 1)
        .and_then(|body_start| {
            let body = html.get(body_start..)?;
            let end = body.find('<').unwrap_or(body.len());
            let text = body[..end].trim();
            (!text.is_empty() && !is_template_expression(text)).then(|| text.to_string())
        });

    Some((tag, attributes, text))
}

// ---------------------------------------------------------------------------
// Matching
// ---------------------------------------------------------------------------

struct Candidate {
    file_index: usize,
    line: usize,
    column_byte: usize,
}

#[derive(Default)]
struct Candidates {
    raw: usize,
    corroborated: usize,
    examples: Vec<Candidate>,
}

fn spend_match_work(remaining: &mut usize, units: usize) -> Result<(), McpFailure> {
    *remaining = remaining.checked_sub(units).ok_or_else(|| {
        McpFailure::incomplete(
            "source_map matching budget exhausted; narrow the source root or reduce the findings",
        )
    })?;
    Ok(())
}

fn find_candidates(
    tree: &SourceTree,
    value: &str,
    tag: Option<&str>,
    remaining: &mut usize,
) -> Result<Candidates, McpFailure> {
    spend_match_work(remaining, 1 + value.len() + tag.map_or(0, str::len))?;
    let needle = tag.map(|tag| format!("<{tag}"));
    let mut matches = Candidates::default();
    for (file_index, file) in tree.files.iter().enumerate() {
        spend_match_work(remaining, 1)?;
        let mut last_tag_line = None;
        for (index, line) in file.lines.iter().enumerate() {
            // This covers both linear searches and their occurrences. Charge
            // even empty lines, and charge before touching the line contents.
            spend_match_work(remaining, 1 + line.len())?;
            let tag_above =
                last_tag_line.is_some_and(|previous| index - previous <= TAG_LOOKBACK_LINES);
            let tag_end = needle
                .as_ref()
                .filter(|needle| needle.len() <= line.len())
                .and_then(|needle| {
                    line.to_ascii_lowercase()
                        .find(needle.as_str())
                        .map(|start| start + needle.len())
                });
            if tag_end.is_some() {
                last_tag_line = Some(index);
            }

            if value.len() > line.len() {
                continue;
            }
            for (column_byte, _) in line.match_indices(value) {
                matches.raw += 1;
                // On this line the entire tag prefix must precede the
                // literal; a later opening tag doesn't corroborate it.
                if needle.is_none() || tag_above || tag_end.is_some_and(|end| end <= column_byte) {
                    matches.corroborated += 1;
                    if matches.examples.len() < 3 {
                        matches.examples.push(Candidate {
                            file_index,
                            line: index,
                            column_byte,
                        });
                    }
                }
            }
        }
    }
    Ok(matches)
}

/// The right-most compound of a selector, splitting only on combinators that
/// are not inside an attribute selector or a quoted value.
///
/// A plain `rsplit([' ', '>', '+', '~'])` also splits inside `[...]`, which
/// matters here more than it might elsewhere: RGAA work is French, so
/// `button[aria-label="Fermer la fenêtre"]` is an ordinary selector. Splitting
/// it on the spaces inside the quoted label leaves `fenêtre"]`, from which the
/// tag is read as `fen` and no label is extracted — the finding then comes
/// back as `NoDistinguishingLiteral` or `ElementNotCorroborated` for a
/// selector that was perfectly mappable.
fn rightmost_compound(selector: &str) -> &str {
    let bytes = selector.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut split_at = 0usize;

    for (i, &b) in bytes.iter().enumerate() {
        match quote {
            Some(q) => {
                // No escape handling: CSS attribute values may contain `\"`,
                // but a selector carrying one is far rarer than one carrying a
                // space, and treating it as a close only ends the quote early
                // rather than corrupting the tag.
                if b == q {
                    quote = None;
                }
            }
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'[' => depth += 1,
                b']' => depth = depth.saturating_sub(1),
                b' ' | b'>' | b'+' | b'~' if depth == 0 => split_at = i + 1,
                _ => {}
            },
        }
    }

    let tail = selector[split_at..].trim();
    if tail.is_empty() {
        selector.trim()
    } else {
        tail
    }
}

fn map_one(
    tree: &SourceTree,
    finding: &SourceMapFindingInput,
    remaining: &mut usize,
) -> Result<Result<MappedFinding, UnmappableFinding>, McpFailure> {
    let query = ElementQuery::from_finding(finding)?;
    if query.literals.is_empty() {
        return Ok(Err(UnmappableFinding {
            finding_id: finding.id.clone(),
            reason: UnmappableReason::NoDistinguishingLiteral,
            detail: "the finding carries no id, label, asset name, text or class to search for; \
                     a purely structural selector cannot be traced to a template"
                .into(),
        }));
    }

    let mut best_failure: Option<UnmappableFinding> = None;
    // Literals are ordered strongest first, so the first one that resolves
    // unambiguously wins and weaker literals are never consulted.
    for literal in &query.literals {
        let candidates = find_candidates(tree, &literal.value, query.tag.as_deref(), remaining)?;
        let raw = candidates.raw;
        let failure = match candidates.corroborated {
            1 => {
                let candidate = &candidates.examples[0];
                let file = &tree.files[candidate.file_index];
                let text = file.lines.get(candidate.line).map_or("", String::as_str);
                return Ok(Ok(MappedFinding {
                    finding_id: finding.id.clone(),
                    source_location: SourceLocationDto {
                        file: file.relative.clone(),
                        line: candidate.line as u32 + 1,
                        column: text[..candidate.column_byte].chars().count() as u32 + 1,
                        snippet: text.trim().to_string(),
                        source_hash: file.source_hash.clone(),
                    },
                    confidence: literal.kind.confidence(),
                    matched_on: literal.label.clone(),
                    framework: file.flavor.into(),
                }));
            }
            0 if raw == 0 => UnmappableFinding {
                finding_id: finding.id.clone(),
                reason: UnmappableReason::NotFoundInSource,
                detail: format!(
                    "{} does not occur in the scanned sources; it is probably produced at \
                     runtime (interpolation, i18n, props) or lives outside source_root",
                    literal.label
                ),
            },
            0 => UnmappableFinding {
                finding_id: finding.id.clone(),
                reason: UnmappableReason::ElementNotCorroborated,
                detail: format!(
                    "{} occurs {raw} time(s) in the sources but never within {TAG_LOOKBACK_LINES} \
                     lines below a <{}> tag, so the occurrences are a different construct",
                    literal.label,
                    query.tag.as_deref().unwrap_or("?")
                ),
            },
            n => {
                let mut where_ = candidates
                    .examples
                    .iter()
                    .map(|c| format!("{}:{}", tree.files[c.file_index].relative, c.line + 1))
                    .collect::<Vec<_>>()
                    .join(", ");
                if n > 3 {
                    where_.push_str(", …");
                }
                UnmappableFinding {
                    finding_id: finding.id.clone(),
                    reason: UnmappableReason::AmbiguousMatch,
                    detail: format!(
                        "{} matches {n} locations ({where_}); refusing to guess which one the \
                         rendered element came from",
                        literal.label
                    ),
                }
            }
        };
        // Keep the most informative failure: an ambiguous or uncorroborated
        // hit tells the caller far more than "not found".
        let keep = best_failure
            .as_ref()
            .is_none_or(|current| current.reason == UnmappableReason::NotFoundInSource);
        if keep {
            best_failure = Some(failure);
        }
    }

    Ok(Err(best_failure.expect(
        "literals is non-empty, so the loop produced a failure",
    )))
}

/// Environment variable naming the directories `source_root` may live under,
/// separated by the platform path separator.
pub const ALLOWED_ROOTS_ENV: &str = "RGAA_SOURCE_MAP_ROOTS";

/// Directories a `source_root` is allowed to resolve inside.
///
/// Defaults to the working directory: the server is normally started from the
/// project being audited, and that is the only tree a caller has any business
/// reading.
fn allowed_roots() -> Vec<PathBuf> {
    match std::env::var_os(ALLOWED_ROOTS_ENV) {
        Some(raw) if !raw.is_empty() => std::env::split_paths(&raw)
            .filter(|p| !p.as_os_str().is_empty())
            .filter_map(|p| p.canonicalize().ok())
            .collect(),
        _ => std::env::current_dir()
            .and_then(|cwd| cwd.canonicalize())
            .map(|cwd| vec![cwd])
            .unwrap_or_default(),
    }
}

/// Confines a caller-supplied `source_root` to [`allowed_roots`].
///
/// `source_root` arrives from the caller, and the HTTP transport has no
/// authentication of any kind (#87). Without this, `source_map` is an
/// arbitrary-file-read primitive: `{"source_root": "/home/user/.ssh"}` returns
/// matching lines and their content. CWE-22.
///
/// Canonicalising first is what makes it hold: `../` and symlinked parents are
/// resolved before the prefix check, so neither can walk out.
///
/// Takes the allowlist rather than reading it, so the confinement can be
/// exercised without mutating the process environment — `set_var` is global,
/// and parallel tests setting it would race each other into flakes. Same
/// reason `cors_from_origins` exists alongside `cors_from_env` in
/// `rgaa-mcp-http`.
fn confine_root_within(
    source_root: &str,
    allowed: &[PathBuf],
) -> Result<PathBuf, crate::server::McpFailure> {
    let root = PathBuf::from(source_root).canonicalize().map_err(|error| {
        crate::server::McpFailure::invalid(format!("source_root {source_root:?}: {error}"))
    })?;
    if !root.is_dir() {
        return Err(crate::server::McpFailure::invalid(format!(
            "source_root {source_root:?} is not a directory"
        )));
    }

    if allowed.is_empty() {
        return Err(crate::server::McpFailure::invalid(format!(
            "no source root is allowed: set {ALLOWED_ROOTS_ENV} to the project directories \
             source_map may read"
        )));
    }
    if !allowed.iter().any(|base| root.starts_with(base)) {
        // The allowed list is named but the resolved path is not, so a caller
        // probing the filesystem learns only that their path is out of bounds.
        return Err(crate::server::McpFailure::invalid(format!(
            "source_root {source_root:?} resolves outside the allowed roots; \
             set {ALLOWED_ROOTS_ENV} to permit it"
        )));
    }
    Ok(root)
}

/// Entry point used by the `source_map` tool.
pub fn map_request(request: &SourceMapRequest) -> Result<SourceMapResponse, McpFailure> {
    map_sources_racing(
        request.source_root.as_deref(),
        &request.source_files,
        &request.findings,
        &allowed_roots(),
        || {},
    )
}

/// Maps findings against the tree under `source_root` only.
pub fn map_findings(
    source_root: &str,
    findings: &[SourceMapFindingInput],
) -> Result<SourceMapResponse, crate::server::McpFailure> {
    map_findings_within(source_root, findings, &allowed_roots())
}

/// [`map_findings`] with an explicit allowlist, for tests that scan a
/// temporary directory rather than the project tree.
pub fn map_findings_within(
    source_root: &str,
    findings: &[SourceMapFindingInput],
    allowed: &[PathBuf],
) -> Result<SourceMapResponse, crate::server::McpFailure> {
    map_findings_racing(source_root, findings, allowed, || {})
}

/// `between` runs between the path check and the confined open: tests swap a
/// component in that window.
fn map_findings_racing(
    source_root: &str,
    findings: &[SourceMapFindingInput],
    allowed: &[PathBuf],
    between: impl FnOnce(),
) -> Result<SourceMapResponse, crate::server::McpFailure> {
    map_sources_racing(Some(source_root), &[], findings, allowed, between)
}

fn map_sources_racing(
    source_root: Option<&str>,
    inline_files: &[InlineSourceFile],
    findings: &[SourceMapFindingInput],
    allowed: &[PathBuf],
    between: impl FnOnce(),
) -> Result<SourceMapResponse, crate::server::McpFailure> {
    SourceMapRequest::validate_finding_count(findings.len())?;
    let mut inline = inline_tree(inline_files)?;
    let mut tree = match source_root {
        Some(source_root) => scan_root(source_root, inline_files, allowed, between)?,
        None if inline.files.is_empty() && inline.skipped.is_empty() => {
            return Err(McpFailure::invalid(
                "provide source_root, source_files, or both",
            ));
        }
        None => SourceTree {
            files: Vec::new(),
            skipped: Vec::new(),
        },
    };
    tree.files.append(&mut inline.files);
    tree.files.sort_by(|a, b| a.relative.cmp(&b.relative));
    tree.skipped.append(&mut inline.skipped);
    tree.skipped.sort_by(|a, b| a.file.cmp(&b.file));

    let mut mapped = Vec::new();
    let mut unmappable = Vec::new();
    let mut remaining = MAX_MATCH_WORK;
    for finding in findings {
        match map_one(&tree, finding, &mut remaining)? {
            Ok(hit) => mapped.push(hit),
            Err(miss) => unmappable.push(miss),
        }
    }
    Ok(SourceMapResponse {
        mapped,
        unmappable,
        scanned_files: tree.files.len(),
        skipped_files: tree.skipped,
    })
}

fn scan_root(
    source_root: &str,
    replaced: &[InlineSourceFile],
    allowed: &[PathBuf],
    between: impl FnOnce(),
) -> Result<SourceTree, McpFailure> {
    let root = confine_root_within(source_root, allowed)?;
    let scan_error = |error: std::io::Error| {
        crate::server::McpFailure::execution(format!("scanning {source_root:?}: {error}"))
    };
    // Only the base that holds the root is opened, as in path_guard::read_within.
    let base_path = allowed
        .iter()
        .find(|base| root.starts_with(base))
        .ok_or_else(|| {
            crate::server::McpFailure::invalid(format!(
                "source_root {source_root:?} resolves outside the allowed roots"
            ))
        })?;
    let base =
        Dir::open_ambient_dir(base_path, cap_std::ambient_authority()).map_err(scan_error)?;
    between();
    Ok(collect_sources(
        open_root(&base, base_path, &root).map_err(scan_error)?,
        replaced,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_source_root_swapped_after_the_check_cannot_escape() {
        let temp = tempfile::tempdir().expect("temp dir");
        let base = temp.path().canonicalize().expect("canonical base");
        let allowed = base.join("allowed");
        let project = allowed.join("project");
        let outside = base.join("outside");
        std::fs::create_dir_all(&project).expect("project dir");
        std::fs::create_dir_all(&outside).expect("outside dir");
        std::fs::write(outside.join("secret.html"), "<img alt=\"Hors racine\">\n")
            .expect("outside file");

        let result = map_findings_racing(
            project.to_str().expect("utf-8 path"),
            &[SourceMapFindingInput {
                id: "s1".into(),
                selector: None,
                html: Some(r#"<img alt="Hors racine">"#.into()),
            }],
            std::slice::from_ref(&allowed),
            || {
                std::fs::rename(&project, allowed.join("moved")).expect("move project");
                std::os::unix::fs::symlink(&outside, &project).expect("swap in a symlink");
            },
        );

        assert!(
            result.is_err() || result.as_ref().is_ok_and(|r| r.mapped.is_empty()),
            "the scan followed the swapped symlink out of the allowed root: {result:?}"
        );
    }

    #[test]
    fn a_source_at_the_per_file_limit_is_accepted_but_extra_bytes_are_rejected() {
        let mut total = 0;
        let at_limit = std::io::repeat(b'a').take(MAX_FILE_BYTES);
        assert_eq!(
            read_source_text(at_limit, &mut total).unwrap().len() as u64,
            MAX_FILE_BYTES
        );
        assert_eq!(total, MAX_FILE_BYTES);

        let oversized = std::io::repeat(b'a');
        assert_eq!(
            read_source_text(oversized, &mut total).unwrap_err(),
            file_budget_reason()
        );
        assert_eq!(total, 2 * MAX_FILE_BYTES + 1);
    }

    #[test]
    fn rejected_text_still_consumes_the_remaining_scan_budget() {
        let mut total = MAX_TOTAL_BYTES - 5;
        let invalid_utf8 = [0xffu8];
        assert!(read_source_text(&invalid_utf8[..], &mut total).is_err());
        assert_eq!(total, MAX_TOTAL_BYTES - 4);

        let mut source = &b"abcdef"[..];
        assert_eq!(
            read_source_text(&mut source, &mut total).unwrap_err(),
            total_budget_reason()
        );
        assert_eq!(source, b"ef");
        assert_eq!(total, MAX_TOTAL_BYTES);
    }

    fn finding(id: &str, html: Option<&str>, selector: Option<&str>) -> SourceMapFindingInput {
        SourceMapFindingInput {
            id: id.into(),
            selector: selector.map(Into::into),
            html: html.map(Into::into),
        }
    }

    #[test]
    fn finding_limits_apply_to_combined_input_and_distinct_literals() {
        let html = " ".repeat(MAX_QUERY_BYTES);
        assert!(ElementQuery::from_finding(&finding("oversize", Some(&html), Some("a"))).is_err());

        let classes = (0..=MAX_LITERALS)
            .map(|i| format!("class-{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        let html = format!(r#"<div class="{classes}">"#);
        assert!(ElementQuery::from_finding(&finding("many-classes", Some(&html), None)).is_err());
    }

    #[test]
    fn corroboration_counts_all_matches_but_keeps_only_three_examples() {
        let mut lines = vec!["label <BUTTON> label label label".to_owned()];
        lines.resize(TAG_LOOKBACK_LINES, String::new());
        lines.extend(["label".to_owned(), "label".to_owned()]);
        let tree = source_tree(lines);
        let mut remaining = MAX_MATCH_WORK;
        let matches = find_candidates(&tree, "label", Some("button"), &mut remaining).unwrap();

        assert_eq!(matches.raw, 6);
        assert_eq!(matches.corroborated, 4);
        assert_eq!(matches.examples.len(), 3);
        assert_eq!(matches.examples[0].column_byte, "label <BUTTON> ".len());
    }

    #[test]
    fn matching_budget_is_shared_across_findings_and_incomplete_search_is_an_error() {
        let tree = source_tree(vec![
            "<button>first</button>".into(),
            "<button>other</button>".into(),
        ]);
        // Enough to finish one search and see its match in the next search,
        // but not enough to check the next search for a second occurrence.
        let mut remaining = 100;
        let input = finding("button", None, Some("button#first"));
        assert!(map_one(&tree, &input, &mut remaining).unwrap().is_ok());
        let error = map_one(&tree, &input, &mut remaining).unwrap_err();
        assert_eq!(error.code(), "INCOMPLETE_RESULT");
    }

    fn source_tree(lines: Vec<String>) -> SourceTree {
        SourceTree {
            files: vec![SourceFile {
                relative: "index.html".into(),
                flavor: SourceFlavor::Html,
                source_hash: String::new(),
                lines,
            }],
            skipped: Vec::new(),
        }
    }

    #[test]
    fn the_strongest_literal_is_tried_first() {
        let query = ElementQuery::from_finding(&finding(
            "f1",
            Some(r#"<img class="thumb rounded" src="/assets/logo.png" id="hero">"#),
            None,
        ))
        .unwrap();
        assert_eq!(query.tag.as_deref(), Some("img"));
        let kinds: Vec<_> = query.literals.iter().map(|l| l.kind).collect();
        assert_eq!(
            kinds,
            vec![
                LiteralKind::Id,
                LiteralKind::Resource,
                LiteralKind::Class,
                LiteralKind::Class
            ]
        );
    }

    #[test]
    fn only_the_rightmost_selector_compound_describes_the_element() {
        let query =
            ElementQuery::from_finding(&finding("f2", None, Some("main#page > ul li#target")))
                .unwrap();
        assert_eq!(query.tag.as_deref(), Some("li"));
        let values: Vec<_> = query.literals.iter().map(|l| l.value.as_str()).collect();
        assert_eq!(values, vec!["target"]);
    }

    #[test]
    fn a_structural_selector_yields_no_literal_to_search_for() {
        let query =
            ElementQuery::from_finding(&finding("f3", None, Some("div > p:nth-child(3) > a")))
                .unwrap();
        assert!(query.literals.is_empty());
        assert_eq!(query.tag.as_deref(), Some("a"));
    }

    #[test]
    fn a_template_expression_is_not_treated_as_a_literal() {
        let query = ElementQuery::from_finding(&finding(
            "f4",
            Some(r#"<img alt={product.name} src="{{ item.url }}">"#),
            None,
        ))
        .unwrap();
        assert!(
            query.literals.is_empty(),
            "unexpected literals: {:?}",
            query.literals
        );
    }

    #[test]
    fn an_asset_reference_is_reduced_to_its_basename() {
        let query = ElementQuery::from_finding(&finding(
            "f5",
            Some(r#"<img src="https://cdn.example/static/a1b2/banner.png?v=3">"#),
            None,
        ))
        .unwrap();
        assert_eq!(query.literals[0].value, "banner.png");
    }

    fn inline(path: &str, content: &str, framework: Option<SourceFlavorDto>) -> InlineSourceFile {
        InlineSourceFile {
            path: path.into(),
            content: content.into(),
            framework,
        }
    }

    fn map_inline(
        files: &[InlineSourceFile],
    ) -> Result<SourceMapResponse, crate::server::McpFailure> {
        let findings = [finding("f", Some(r#"<img alt="Logo du site">"#), None)];
        map_sources_racing(None, files, &findings, &[], || {})
    }

    #[test]
    fn an_inline_file_is_mapped_with_its_path_and_framework_hint() {
        let source = "<template>\n  <img alt=\"Logo du site\">\n</template>\n";
        let response = map_inline(&[inline(
            "src/Logo.txt",
            source,
            Some(SourceFlavorDto::VueSfc),
        )])
        .expect("inline only");
        let hit = &response.mapped[0];
        assert_eq!(hit.source_location.file, "src/Logo.txt");
        assert_eq!(hit.source_location.line, 2);
        assert_eq!(hit.framework, SourceFlavorDto::VueSfc);
        assert_eq!(
            hit.source_location.source_hash,
            rgaa_remediation::source_hash(source)
        );
        assert_eq!(response.scanned_files, 1);

        let guessed = map_inline(&[inline("a/Logo.tsx", source, None)]).expect("guessed");
        assert_eq!(guessed.mapped[0].framework, SourceFlavorDto::ReactJsx);
    }

    #[test]
    fn an_inline_file_of_unknown_type_is_reported_as_skipped() {
        let response = map_inline(&[inline("notes.md", "x", None)]).expect("one skipped file");
        assert!(response.mapped.is_empty());
        assert_eq!(response.skipped_files[0].file, "notes.md");
    }

    #[test]
    fn inline_files_are_bounded_and_paths_must_be_plain() {
        let big = "x".repeat(MAX_INLINE_TOTAL_BYTES + 1);
        assert!(map_inline(&[inline("a.html", &big, None)]).is_err());
        let many: Vec<_> = (0..=MAX_INLINE_FILES)
            .map(|i| inline(&format!("f{i}.html"), "", None))
            .collect();
        assert!(map_inline(&many).is_err());
        for bad in [
            "../a.html",
            "/etc/a.html",
            "a//b.html",
            "a/./b.html",
            "",
            "C:/src/a.html",
            "c:\\src\\a.html",
        ] {
            assert!(map_inline(&[inline(bad, "", None)]).is_err(), "{bad:?}");
        }
        assert!(map_inline(&[inline("a.html", "", None), inline("a.html", "", None)]).is_err());
        // Skipped entries count too, whatever the order.
        let hinted = inline("n.md", "", Some(SourceFlavorDto::Html));
        assert!(map_inline(&[inline("n.md", "", None), inline("n.md", "", None)]).is_err());
        assert!(map_inline(&[inline("n.md", "", None), hinted.clone()]).is_err());
        assert!(map_inline(&[hinted, inline("n.md", "", None)]).is_err());
    }

    #[test]
    fn a_request_without_any_source_is_invalid() {
        assert_eq!(
            map_inline(&[]).expect_err("no source").code(),
            "INVALID_INPUT"
        );
    }

    #[test]
    fn an_inline_file_replaces_the_one_read_from_the_root() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().canonicalize().expect("canonical root");
        std::fs::write(root.join("index.html"), r#"<img alt="Ancien logo">"#).expect("write");
        let findings = [finding("f", Some(r#"<img alt="Logo du site">"#), None)];
        let response = map_sources_racing(
            root.to_str(),
            &[inline("index.html", r#"<img alt="Logo du site">"#, None)],
            &findings,
            std::slice::from_ref(&root),
            || {},
        )
        .expect("root and inline");
        assert_eq!(response.mapped.len(), 1);
        assert_eq!(response.scanned_files, 1);
    }

    #[cfg(unix)]
    #[test]
    fn an_inline_file_replacing_a_disk_symlink_leaves_no_skip_record() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().canonicalize().expect("canonical root");
        std::fs::write(root.join("real.html"), "<p>x</p>").expect("write");
        std::os::unix::fs::symlink(root.join("real.html"), root.join("index.html")).expect("link");
        std::os::unix::fs::symlink(root.join("real.html"), root.join("other.html")).expect("link");
        let response = map_sources_racing(
            root.to_str(),
            &[inline("index.html", r#"<img alt="Logo du site">"#, None)],
            &[finding("f", Some(r#"<img alt="Logo du site">"#), None)],
            std::slice::from_ref(&root),
            || {},
        )
        .expect("root and inline");
        let skipped: Vec<_> = response
            .skipped_files
            .iter()
            .map(|s| s.file.as_str())
            .collect();
        // The link without a replacement is still skipped, not followed.
        assert_eq!(skipped, ["other.html"]);
        assert_eq!(response.mapped.len(), 1);
    }
}
