use crate::{
    source_hash, PatchProposal, RemediationError, RemediationIssue, SourceAnchor, SourceLocation,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Framework {
    Html,
    React,
    Next,
    Vue,
    Angular,
}

pub trait FrameworkAdapter: Send + Sync {
    fn framework(&self) -> Framework;
    fn detect(&self, source: &str) -> Option<Framework>;
    fn locate(&self, source: &str, issue: &RemediationIssue) -> Vec<SourceLocation>;
    fn propose(
        &self,
        issue: &RemediationIssue,
        source: &str,
    ) -> Result<PatchProposal, RemediationError>;
}

pub struct ReactAdapter;
pub struct NextAdapter;
pub struct VueAdapter;
pub struct AngularAdapter;
pub struct HtmlAdapter;

pub fn adapter_for(framework: Framework) -> &'static dyn FrameworkAdapter {
    match framework {
        Framework::Html => &HtmlAdapter,
        Framework::React => &ReactAdapter,
        Framework::Next => &NextAdapter,
        Framework::Vue => &VueAdapter,
        Framework::Angular => &AngularAdapter,
    }
}

fn propose_for(
    framework: Framework,
    issue: &RemediationIssue,
    source: &str,
) -> Result<PatchProposal, RemediationError> {
    let detected = detect_framework(source);
    if issue.framework != Some(framework) && issue.framework.is_some() {
        return Err(RemediationError::UnsupportedFramework {
            issue_id: issue.id.clone(),
        });
    }
    if framework != Framework::Html && detected != Some(framework) {
        return Err(RemediationError::NeedsReview {
            issue_id: issue.id.clone(),
            reason: "source does not safely identify the requested framework".into(),
        });
    }
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err(RemediationError::NeedsReview {
            issue_id: issue.id.clone(),
            reason: "source is empty".into(),
        });
    }
    if source.len() > 64 * 1024 {
        return Err(RemediationError::NeedsReview {
            issue_id: issue.id.clone(),
            reason: "source excerpt exceeds the 64 KiB safety bound".into(),
        });
    }
    if issue.source_locations.len() != 1 {
        return Err(RemediationError::NeedsReview {
            issue_id: issue.id.clone(),
            reason: "source location is not unique".into(),
        });
    }

    let diff = if issue.rule == "tabindex" {
        replace_positive_tabindex(source, &issue.id)?
    } else if issue.rule == "meta-viewport" {
        relax_viewport(source, &issue.id)?
    } else if issue.rule.contains("image") {
        // Decorative vs informative intent is a human decision: a generic `alt=""`
        // must never be guessed when the finding says the role is ambiguous.
        let summary = issue.summary.to_ascii_lowercase();
        if summary.contains("ambiguous") || summary.contains("informative or decorative") {
            return Err(RemediationError::NeedsReview {
                issue_id: issue.id.clone(),
                reason: "image meaning is semantic and requires human review".into(),
            });
        }
        let tag = opening_tag(trimmed, "img").ok_or_else(|| RemediationError::NeedsReview {
            issue_id: issue.id.clone(),
            reason: "image source is incomplete".into(),
        })?;
        let compact_tag = compact(tag);
        if compact_tag.contains("[src")
            || compact_tag.contains(":src")
            || compact_tag.contains("v-bind:src")
            || compact_tag.contains("src={")
            || compact_tag.contains("{{")
            || compact_tag.contains("bind:src")
            || compact_tag.contains("bind-src")
        {
            return Err(RemediationError::NeedsReview {
                issue_id: issue.id.clone(),
                reason: "image source uses a dynamic binding".into(),
            });
        }
        if tag.contains(" alt=")
            || tag.contains(" aria-label=")
            || tag.contains(" aria-labelledby=")
        {
            return Err(RemediationError::NeedsReview {
                issue_id: issue.id.clone(),
                reason: "image already has an accessible name".into(),
            });
        }
        insert_attribute(source, "img", " alt=\"\"", &issue.id)?
    } else if issue.rule.contains("label")
        || issue.rule.contains("input")
        || issue.rule.contains("control")
    {
        let tag_name = ["input", "select", "textarea"]
            .iter()
            .find(|name| trimmed.contains(&format!("<{name}")))
            .copied()
            .ok_or_else(|| RemediationError::NeedsReview {
                issue_id: issue.id.clone(),
                reason: "control element is ambiguous".into(),
            })?;
        if has_multiple_opening_tags(trimmed, tag_name) {
            return Err(RemediationError::NeedsReview {
                issue_id: issue.id.clone(),
                reason: "control correspondence is ambiguous".into(),
            });
        }
        let tag = opening_tag(trimmed, tag_name).ok_or_else(|| RemediationError::NeedsReview {
            issue_id: issue.id.clone(),
            reason: "control source is incomplete".into(),
        })?;
        let compact_tag = compact(tag);
        if compact_tag.contains('[')
            || compact_tag.contains(':')
            || compact_tag.contains("v-")
            || compact_tag.contains("bind-")
            || compact_tag.contains("{{")
            || (compact_tag.contains('=') && compact_tag.contains('{'))
        {
            return Err(RemediationError::NeedsReview {
                issue_id: issue.id.clone(),
                reason: "control uses a dynamic binding and its label is ambiguous".into(),
            });
        }
        if compact_tag.contains("aria-label=")
            || tag.contains("aria-labelledby=")
            || (trimmed.contains("<label") && tag.contains("id="))
        {
            return Err(RemediationError::NeedsReview {
                issue_id: issue.id.clone(),
                reason: "control label association is ambiguous".into(),
            });
        }
        let name = attribute_value(tag, "id")
            .or_else(|| attribute_value(tag, "name"))
            .ok_or_else(|| RemediationError::NeedsReview {
                issue_id: issue.id.clone(),
                reason: "control has no stable name for an accessible label".into(),
            })?;
        insert_attribute(
            source,
            tag_name,
            &format!(" aria-label=\"{name}\""),
            &issue.id,
        )?
    } else if issue.rule.contains("button") && trimmed.contains("<button") {
        if has_multiple_opening_tags(trimmed, "button") {
            return Err(RemediationError::NeedsReview {
                issue_id: issue.id.clone(),
                reason: "button correspondence is ambiguous".into(),
            });
        }
        let tag = opening_tag(trimmed, "button").ok_or_else(|| RemediationError::NeedsReview {
            issue_id: issue.id.clone(),
            reason: "button source is incomplete".into(),
        })?;
        let body = button_body(trimmed).ok_or_else(|| RemediationError::NeedsReview {
            issue_id: issue.id.clone(),
            reason: "button closing tag is missing".into(),
        })?;
        let compact_tag = compact(tag);
        let compact_body = compact(body);
        if compact_tag.contains("aria-label=")
            || tag.contains("aria-labelledby=")
            || tag.contains("title=")
            || compact_body.contains('{')
            || compact_body.contains("{{")
            || compact_body.contains("v-")
            || compact_tag.contains('[')
            || compact_tag.contains(':')
            || compact_tag.contains("bind-")
            || compact_tag.contains("*ng")
        {
            return Err(RemediationError::NeedsReview {
                issue_id: issue.id.clone(),
                reason: "button name depends on dynamic or existing content".into(),
            });
        }
        if !body.trim().is_empty() {
            return Err(RemediationError::NeedsReview {
                issue_id: issue.id.clone(),
                reason: "button already has rendered content".into(),
            });
        }
        insert_attribute(source, "button", " aria-label=\"Submit\"", &issue.id)?
    } else {
        return Err(RemediationError::NeedsReview {
            issue_id: issue.id.clone(),
            reason: "pattern is not high confidence".into(),
        });
    };

    if diff == source || diff.trim().is_empty() {
        return Err(RemediationError::NeedsReview {
            issue_id: issue.id.clone(),
            reason: "remediation would not change the source".into(),
        });
    }
    let [location] = issue.source_locations.as_slice() else {
        return Err(RemediationError::NeedsReview {
            issue_id: issue.id.clone(),
            reason: "source location is not unique".into(),
        });
    };
    let file = location.file.clone();
    let line_count = source.lines().count().max(1) as u32;
    Ok(PatchProposal::new(
        format!("{}-proposal", issue.id),
        vec![issue.id.clone()],
        diff.clone(),
        vec![file.clone()],
        format!(
            "apply the high-confidence {} remediation for {:?}",
            issue.rule, framework
        ),
        vec!["verify rendered accessibility semantics".into()],
        vec!["run the focused accessibility test".into()],
        "removes the reported accessibility violation",
    )
    .with_source_anchor(SourceAnchor {
        file,
        // `expected`, `replacement` and `source_hash` cover the whole source,
        // so the declared span must cover the whole file too.
        start_line: 1,
        end_line: line_count,
        expected: source.to_owned(),
        replacement: diff,
        source_hash: source_hash(source),
        confidence: "high".into(),
    }))
}

/// Byte spans of the opening tags of `source`, outside comments and `<script>`/`<style>` bodies.
fn opening_tags(source: &str) -> Vec<(usize, usize)> {
    let lower = source.to_ascii_lowercase();
    let mut tags = Vec::new();
    let mut at = 0;
    while let Some(start) = lower[at..].find('<').map(|offset| at + offset) {
        let rest = &lower[start + 1..];
        at = start + 1;
        if rest.starts_with("!--") {
            let Some(end) = lower[start + 4..].find("-->") else {
                break;
            };
            at = start + 4 + end + 3;
        } else if rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
            let Some(end) = opening_tag_end(source, start) else {
                break;
            };
            tags.push((start, end));
            at = end + 1;
            let name = rest.split(|c: char| !c.is_ascii_alphanumeric()).next();
            if let Some(raw @ ("script" | "style")) = name {
                let Some(close) = lower[at..].find(&format!("</{raw}")) else {
                    break;
                };
                at += close;
            }
        }
    }
    tags
}

/// Attributes of one opening tag: lowercased name and byte span of the value, quotes excluded.
fn attributes(tag: &str) -> Vec<(String, std::ops::Range<usize>)> {
    let bytes = tag.as_bytes();
    let skip = |mut at: usize, keep: &dyn Fn(u8) -> bool| {
        while bytes.get(at).is_some_and(|byte| keep(*byte)) {
            at += 1;
        }
        at
    };
    let blank = |byte: u8| byte.is_ascii_whitespace() || byte == b'/';
    let in_name = |byte: u8| !blank(byte) && byte != b'=' && byte != b'>';
    let mut found = Vec::new();
    // Skip `<` and the element name.
    let mut at = skip(1, &in_name);
    loop {
        at = skip(at, &blank);
        let name_end = skip(at + 1, &in_name);
        if bytes.get(at).is_none_or(|byte| *byte == b'>') {
            return found;
        }
        let name = tag[at..name_end].to_ascii_lowercase();
        at = skip(name_end, &|byte| byte.is_ascii_whitespace());
        let value = if bytes.get(at) == Some(&b'=') {
            at = skip(at + 1, &|byte| byte.is_ascii_whitespace());
            match bytes.get(at).copied() {
                Some(quote @ (b'\'' | b'"')) => {
                    let end = skip(at + 1, &|byte| byte != quote);
                    let value = at + 1..end;
                    at = end + 1;
                    value
                }
                _ => {
                    let end = skip(at, &|byte| !byte.is_ascii_whitespace() && byte != b'>');
                    let value = at..end;
                    at = end;
                    value
                }
            }
        } else {
            name_end..name_end
        };
        found.push((name, value));
    }
}

/// Source span of the value of attribute `name`, only if the tag declares it once.
fn attribute_span(source: &str, tag: (usize, usize), name: &str) -> Option<std::ops::Range<usize>> {
    let mut matches = attributes(&source[tag.0..=tag.1])
        .into_iter()
        .filter(|(found, _)| found == name);
    let (_, value) = matches.next()?;
    matches
        .next()
        .is_none()
        .then(|| tag.0 + value.start..tag.0 + value.end)
}

fn replace_positive_tabindex(source: &str, issue_id: &str) -> Result<String, RemediationError> {
    let positive: Vec<_> = opening_tags(source)
        .into_iter()
        .filter_map(|tag| attribute_span(source, tag, "tabindex"))
        .filter(|span| {
            let value = &source[span.clone()];
            value.bytes().all(|byte| byte.is_ascii_digit())
                && value.bytes().any(|byte| byte != b'0')
        })
        .collect();
    let [span] = positive.as_slice() else {
        return Err(RemediationError::NeedsReview {
            issue_id: issue_id.into(),
            reason: "positive tabindex is missing, dynamic or ambiguous".into(),
        });
    };
    let mut patched = source.to_owned();
    patched.replace_range(span.clone(), "0");
    Ok(patched)
}

fn relax_viewport(source: &str, issue_id: &str) -> Result<String, RemediationError> {
    let viewports: Vec<_> = opening_tags(source)
        .into_iter()
        .filter(|&(start, end)| {
            source[start..end]
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case("<meta"))
                && attribute_span(source, (start, end), "name")
                    .is_some_and(|span| source[span].eq_ignore_ascii_case("viewport"))
        })
        .collect();
    let [tag] = viewports.as_slice() else {
        return Err(RemediationError::NeedsReview {
            issue_id: issue_id.into(),
            reason: "viewport meta element is missing or ambiguous".into(),
        });
    };
    let Some(span) = attribute_span(source, *tag, "content") else {
        return Err(RemediationError::NeedsReview {
            issue_id: issue_id.into(),
            reason: "viewport content is missing or dynamic".into(),
        });
    };
    let mut kept = Vec::new();
    let mut removed = false;
    for directive in source[span.clone()].split(',') {
        let Some((name, value)) = directive.trim().split_once('=') else {
            kept.push(directive.trim());
            continue;
        };
        let restrictive = match name.trim().to_ascii_lowercase().as_str() {
            "user-scalable" => matches!(value.trim().to_ascii_lowercase().as_str(), "no" | "0"),
            "maximum-scale" => value
                .trim()
                .parse::<f32>()
                .is_ok_and(|scale| scale.is_finite() && scale < 2.0),
            _ => false,
        };
        if restrictive {
            removed = true;
        } else {
            kept.push(directive.trim());
        }
    }
    if !removed {
        return Err(RemediationError::NeedsReview {
            issue_id: issue_id.into(),
            reason: "viewport does not contain a recognized zoom restriction".into(),
        });
    }
    let mut patched = source.to_owned();
    patched.replace_range(span, &kept.join(", "));
    Ok(patched)
}

fn opening_tag<'a>(source: &'a str, name: &str) -> Option<&'a str> {
    source.split(&format!("<{name}")).nth(1)?.split('>').next()
}

fn has_multiple_opening_tags(source: &str, name: &str) -> bool {
    source.match_indices(&format!("<{name}")).nth(1).is_some()
}

fn insert_attribute(
    source: &str,
    name: &str,
    attribute: &str,
    issue_id: &str,
) -> Result<String, RemediationError> {
    let marker = format!("<{name}");
    let start = source
        .find(&marker)
        .ok_or_else(|| RemediationError::NeedsReview {
            issue_id: issue_id.into(),
            reason: "opening tag is missing".into(),
        })?;
    let end = opening_tag_end(source, start).ok_or_else(|| RemediationError::NeedsReview {
        issue_id: issue_id.into(),
        reason: "opening tag is incomplete".into(),
    })?;
    let at = attribute_insertion_point(source, start, end, issue_id)?;
    Ok(format!("{}{}{}", &source[..at], attribute, &source[at..]))
}

/// Byte index of the `>` that closes the opening tag starting at `start`.
///
/// Scans for it rather than taking the first `>`, because a `>` inside a quoted
/// attribute value does not end the tag: `<img alt="a > b" src="x" />` would
/// otherwise be cut after `a `, and the attribute inserted into the middle of a
/// value.
///
/// Brace depth is tracked for the same reason, and it matters more in practice:
/// `onClick={() => submit()}` is ubiquitous in JSX, and the `>` of the arrow is
/// not the end of the tag. Quotes are still tracked inside a brace expression,
/// so a `}` in a string does not close it.
///
/// Backslash escapes are deliberately not handled: neither HTML nor JSX
/// processes `\"` inside an attribute value, so treating it as an escape would
/// end the quoted run in the wrong place.
///
/// Scanning bytes is safe here and lands on a character boundary: the markers
/// are ASCII, and a UTF-8 continuation byte is never an ASCII byte.
fn opening_tag_end(source: &str, start: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    let mut braces: u32 = 0;
    for (offset, byte) in source.as_bytes().iter().enumerate().skip(start) {
        match quote {
            Some(open) if *byte == open => quote = None,
            Some(_) => {}
            None => match *byte {
                b'"' | b'\'' => quote = Some(*byte),
                b'{' => braces += 1,
                b'}' => braces = braces.saturating_sub(1),
                b'>' if braces == 0 => return Some(offset),
                _ => {}
            },
        }
    }
    None
}

/// Where to insert a new attribute in the opening tag spanning `start..=end`.
///
/// Before a self-closing `/` and the whitespace that precedes it, so
/// `<img … />` becomes `<img … alt="" />`. Inserting before the `>` instead —
/// which is what this did originally — yields `<img … / alt="">`: the slash is
/// orphaned, the tag is no longer self-closing, and the result does not
/// compile. JSX and Vue self-close by default, so that hit the two most common
/// RGAA defects in exactly the sources this crate exists to patch.
///
/// A `/` inside a quoted value is not a self-closing marker: the only candidate
/// is the last non-whitespace byte before `>`, and in `src="/x.png">` that is
/// the closing quote.
///
/// An *unquoted* value ending in a slash — `<img src=/logo.png/>` — is genuinely
/// ambiguous, and HTML parsers keep that slash in the value. Guessing either way
/// corrupts something: treat it as self-closing and the URL loses its trailing
/// slash, treat it as a value and the emitted tag does not compile. So decline,
/// the way `source_map` returns `unmappable` rather than a guessed location.
fn attribute_insertion_point(
    source: &str,
    start: usize,
    end: usize,
    issue_id: &str,
) -> Result<usize, RemediationError> {
    let inner = &source[start..end];
    let Some(offset) = inner.rfind(|c: char| !c.is_whitespace()) else {
        return Ok(end);
    };
    if inner.as_bytes()[offset] != b'/' {
        return Ok(end);
    }
    let before = &inner[..offset];
    match before.chars().last() {
        // A self-closing slash follows whitespace, the end of a quoted value,
        // or the end of a brace expression.
        Some(c) if c.is_whitespace() || c == '"' || c == '\'' || c == '}' => {
            Ok(start + before.trim_end().len())
        }
        // `<img/>` — no attributes at all, so the slash cannot belong to a value.
        Some(_) if !before.contains(char::is_whitespace) => Ok(start + before.len()),
        _ => Err(RemediationError::NeedsReview {
            issue_id: issue_id.into(),
            reason: "ambiguous trailing slash in an unquoted attribute value".into(),
        }),
    }
}

fn attribute_value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    tag.split_whitespace().find_map(|part| {
        part.strip_prefix(&format!("{name}=\""))
            .and_then(|value| value.strip_suffix('"'))
    })
}

fn compact(value: &str) -> String {
    value
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect()
}

fn button_body(source: &str) -> Option<&str> {
    let start = source.find("<button")?;
    let opening_end = source[start..].find('>')? + start + 1;
    let close = source[opening_end..].find("</button>")? + opening_end;
    Some(&source[opening_end..close])
}

pub fn detect_framework(source: &str) -> Option<Framework> {
    if source.contains("\"use client\"")
        || source.contains("'use client'")
        || source.contains("from \"next/")
        || source.contains("from 'next/")
    {
        return Some(Framework::Next);
    }
    if source.contains("from \"react\"")
        || source.contains("from 'react'")
        || source.contains("className=")
        || source.contains("import React")
    {
        return Some(Framework::React);
    }
    if source.contains("<template")
        || source.contains("v-model")
        || source.contains("<script setup")
    {
        return Some(Framework::Vue);
    }
    if source.contains("@Component")
        || source.contains("[ngModel]")
        || source.contains("[(ngModel)]")
        || source.contains("*ngIf")
    {
        return Some(Framework::Angular);
    }
    if ["<html", "<body", "<button", "<input", "<img", "<form"]
        .iter()
        .any(|tag| source.contains(tag))
    {
        return Some(Framework::Html);
    }
    None
}

macro_rules! adapter_impl {
    ($type:ty, $framework:expr) => {
        impl FrameworkAdapter for $type {
            fn framework(&self) -> Framework {
                $framework
            }
            fn detect(&self, source: &str) -> Option<Framework> {
                (detect_framework(source) == Some($framework)).then_some($framework)
            }
            fn locate(&self, _source: &str, issue: &RemediationIssue) -> Vec<SourceLocation> {
                issue.source_locations.clone()
            }
            fn propose(
                &self,
                issue: &RemediationIssue,
                source: &str,
            ) -> Result<PatchProposal, RemediationError> {
                propose_for($framework, issue, source)
            }
        }
    };
}

adapter_impl!(ReactAdapter, Framework::React);
adapter_impl!(NextAdapter, Framework::Next);
adapter_impl!(VueAdapter, Framework::Vue);
adapter_impl!(AngularAdapter, Framework::Angular);

impl FrameworkAdapter for HtmlAdapter {
    fn framework(&self) -> Framework {
        Framework::Html
    }

    fn detect(&self, source: &str) -> Option<Framework> {
        (detect_framework(source) == Some(Framework::Html)).then_some(Framework::Html)
    }

    fn locate(&self, _source: &str, issue: &RemediationIssue) -> Vec<SourceLocation> {
        issue.source_locations.clone()
    }

    fn propose(
        &self,
        issue: &RemediationIssue,
        source: &str,
    ) -> Result<PatchProposal, RemediationError> {
        propose_for(Framework::Html, issue, source)
    }
}

#[cfg(test)]
mod insert_attribute_tests {
    use super::insert_attribute;

    fn insert(source: &str, name: &str, attribute: &str) -> String {
        insert_attribute(source, name, attribute, "issue-1").expect("insertion succeeds")
    }

    /// The case that shipped broken: inserting before the opening tag's first
    /// `>` puts the attribute after a self-closing `/`, so the tag stops
    /// compiling. JSX and Vue self-close by default, and the two call sites
    /// this affects are the most common RGAA defects there.
    #[test]
    fn keeps_a_self_closing_jsx_tag_self_closing() {
        assert_eq!(
            insert(
                r#"<img className="logo" src="/logo.png" />"#,
                "img",
                r#" alt="""#
            ),
            r#"<img className="logo" src="/logo.png" alt="" />"#
        );
    }

    #[test]
    fn keeps_a_self_closing_input_self_closing() {
        assert_eq!(
            insert(
                r#"<input className="email-field" id="email" type="email" name="email" />"#,
                "input",
                r#" aria-label="email""#
            ),
            r#"<input className="email-field" id="email" type="email" name="email" aria-label="email" />"#
        );
    }

    #[test]
    fn handles_a_self_closing_tag_with_no_space_before_the_slash() {
        assert_eq!(insert("<img/>", "img", r#" alt="""#), r#"<img alt=""/>"#);
    }

    #[test]
    fn handles_whitespace_between_the_slash_and_the_bracket() {
        assert_eq!(
            insert(r#"<img src="a.png" / >"#, "img", r#" alt="""#),
            r#"<img src="a.png" alt="" / >"#
        );
    }

    /// Plain HTML does not self-close, and must keep behaving as before.
    #[test]
    fn appends_before_the_bracket_when_the_tag_does_not_self_close() {
        assert_eq!(
            insert(r#"<img class="logo" src="/logo.png">"#, "img", r#" alt="""#),
            r#"<img class="logo" src="/logo.png" alt="">"#
        );
    }

    #[test]
    fn leaves_a_non_void_element_untouched_apart_from_the_attribute() {
        assert_eq!(
            insert(
                r#"<button className="submit-btn" type="submit"></button>"#,
                "button",
                r#" aria-label="Submit""#
            ),
            r#"<button className="submit-btn" type="submit" aria-label="Submit"></button>"#
        );
    }

    /// A `/` inside a quoted value is not a self-closing marker. `src="/x.png"`
    /// is the overwhelmingly common shape, so getting this wrong would corrupt
    /// the attribute value rather than the tag.
    #[test]
    fn does_not_mistake_a_slash_inside_a_quoted_value_for_self_closing() {
        assert_eq!(
            insert(r#"<img src="/assets/logo.png">"#, "img", r#" alt="""#),
            r#"<img src="/assets/logo.png" alt="">"#
        );
    }

    /// A `>` inside a quoted value does not end the opening tag.
    #[test]
    fn does_not_end_the_tag_at_a_bracket_inside_a_quoted_value() {
        assert_eq!(
            insert(
                r#"<img alt="a > b" src="x.png" />"#,
                "img",
                r#" role="img""#
            ),
            r#"<img alt="a > b" src="x.png" role="img" />"#
        );
    }

    #[test]
    fn needs_review_when_the_opening_tag_is_absent() {
        let err = insert_attribute("<span></span>", "img", r#" alt="""#, "issue-1")
            .expect_err("no img tag");
        assert!(
            format!("{err:?}").contains("opening tag is missing"),
            "{err:?}"
        );
    }

    #[test]
    fn needs_review_when_the_opening_tag_never_closes() {
        let err = insert_attribute(r#"<img class="logo""#, "img", r#" alt="""#, "issue-1")
            .expect_err("unterminated tag");
        assert!(
            format!("{err:?}").contains("opening tag is incomplete"),
            "{err:?}"
        );
    }
}

#[cfg(test)]
mod jsx_expression_tests {
    use super::insert_attribute;

    /// `onClick={() => …}` is ubiquitous in JSX, and the `>` of the arrow is
    /// not the end of the opening tag. Scanning for the first unquoted `>`
    /// stops there, so the attribute is inserted into the middle of an
    /// expression. The original implementation had the same flaw; quoting
    /// awareness alone does not cover it.
    #[test]
    fn an_arrow_function_does_not_end_the_opening_tag() {
        let out = insert_attribute(
            r#"<button className="x" onClick={() => submit()}></button>"#,
            "button",
            r#" aria-label="Submit""#,
            "issue-1",
        )
        .expect("insertion succeeds");
        assert_eq!(
            out,
            r#"<button className="x" onClick={() => submit()} aria-label="Submit"></button>"#
        );
    }

    #[test]
    fn a_bracket_inside_a_brace_expression_does_not_end_the_tag() {
        let out = insert_attribute(
            r#"<img src={a > b ? "x.png" : "y.png"} />"#,
            "img",
            r#" alt="""#,
            "issue-1",
        )
        .expect("insertion succeeds");
        assert_eq!(out, r#"<img src={a > b ? "x.png" : "y.png"} alt="" />"#);
    }

    /// An unquoted value ending in a slash is genuinely ambiguous — HTML
    /// parsers treat it as part of the value — so guessing either way can
    /// corrupt the URL or the tag. Decline instead.
    #[test]
    fn declines_an_ambiguous_unquoted_trailing_slash() {
        let err = insert_attribute(r#"<img src=/logo.png/>"#, "img", r#" alt="""#, "issue-1")
            .expect_err("ambiguous");
        assert!(
            format!("{err:?}").contains("ambiguous"),
            "should decline rather than guess: {err:?}"
        );
    }
}

#[cfg(test)]
mod image_and_anchor_tests {
    use super::*;

    fn issue(id: &str, rule: &str) -> RemediationIssue {
        RemediationIssue {
            id: id.into(),
            rule: rule.into(),
            element_html: String::new(),
            page_url: "https://example.test".into(),
            source_locations: vec![SourceLocation {
                file: "src/App.tsx".into(),
                line: 7,
                column: None,
            }],
            summary: "missing alternative text".into(),
            remediation: "add alt".into(),
            criteria: vec!["RGAA-1.1".into()],
            framework: Some(Framework::React),
        }
    }

    #[test]
    fn static_image_alt_fixture_produces_an_alt_proposal() {
        let mut image = issue("static-image", "image-alt");
        image.element_html = "import React from \"react\";\n<img src=\"hero.png\" />".into();
        let proposal = ReactAdapter
            .propose(&image, &image.element_html)
            .expect("static image-alt fixture should produce a proposal");
        assert_eq!(
            proposal.diff,
            "import React from \"react\";\n<img src=\"hero.png\" alt=\"\" />"
        );
    }

    #[test]
    fn ambiguous_image_meaning_still_needs_review() {
        let mut image = issue("ambiguous-image", "image-alt");
        image.summary = "image informative or decorative role is ambiguous".into();
        image.element_html = "import React from \"react\"; <img src=\"hero.png\">".into();
        assert!(matches!(
            ReactAdapter.propose(&image, &image.element_html),
            Err(RemediationError::NeedsReview { reason, .. }) if reason.contains("semantic")
        ));
    }

    #[test]
    fn dynamic_image_binding_still_needs_review() {
        let mut image = issue("dynamic-image", "image-alt");
        image.element_html = "import React from \"react\"; <img src={hero} />".into();
        assert!(matches!(
            ReactAdapter.propose(&image, &image.element_html),
            Err(RemediationError::NeedsReview { reason, .. }) if reason.contains("dynamic")
        ));
    }

    #[test]
    fn source_anchor_span_covers_the_whole_source_it_replaces() {
        let mut button = issue("button", "button-name");
        button.element_html =
            "import React from \"react\";\n\nexport function App() {\n  return <button></button>;\n}"
                .into();
        let proposal = ReactAdapter
            .propose(&button, &button.element_html)
            .expect("button proposal");
        let anchor = proposal.source_anchor.as_ref().expect("source anchor");
        assert_eq!(anchor.start_line, 1);
        assert_eq!(anchor.end_line, button.element_html.lines().count() as u32);
        assert_eq!(anchor.expected, button.element_html);
        assert_eq!(anchor.replacement, proposal.diff);
        assert!(proposal.validate_source(&button.element_html).is_ok());
    }
}

#[cfg(test)]
mod allowlist_tests {
    use super::*;

    fn issue(rule: &str) -> RemediationIssue {
        RemediationIssue {
            id: format!("finding-{rule}"),
            rule: rule.into(),
            element_html: String::new(),
            page_url: "https://example.test".into(),
            source_locations: vec![SourceLocation {
                file: "src/index.html".into(),
                line: 1,
                column: None,
            }],
            summary: "deterministic finding".into(),
            remediation: "remove the restriction".into(),
            criteria: Vec::new(),
            framework: Some(Framework::Html),
        }
    }

    #[test]
    fn viewport_proposal_removes_only_restrictive_zoom_directives() {
        let source = r#"<meta name="viewport" content="width=device-width, user-scalable=no, maximum-scale=1.5, initial-scale=1">"#;
        let proposal = HtmlAdapter
            .propose(&issue("meta-viewport"), source)
            .expect("recognized zoom restriction should be removable");
        assert_eq!(
            proposal.diff,
            r#"<meta name="viewport" content="width=device-width, initial-scale=1">"#
        );
        assert!(proposal.validate_source(source).is_ok());
    }

    #[test]
    fn positive_tabindex_proposal_sets_zero_and_keeps_attribute_quotes() {
        let source = "<button tabindex='4'>Action</button>";
        let proposal = HtmlAdapter
            .propose(&issue("tabindex"), source)
            .expect("positive tabindex should be replaceable");
        assert_eq!(proposal.diff, "<button tabindex='0'>Action</button>");
        assert!(proposal.validate_source(source).is_ok());
    }

    #[test]
    fn allowlist_ignores_comments_scripts_text_and_attribute_values() {
        let decoys = concat!(
            r#"<!-- <a tabindex="2"><meta name="viewport" content="user-scalable=no"> -->"#,
            r#"<script>const a = '<a tabindex="3"><meta name="viewport" content="user-scalable=no">';</script>"#,
            r#"<p data-help="use tabindex=4">tabindex=5</p>"#,
        );
        for rule in ["tabindex", "meta-viewport"] {
            assert!(HtmlAdapter.propose(&issue(rule), decoys).is_err(), "{rule}");
        }
        let source = format!(r#"{decoys}<a tabindex="-1"></a><A TabIndex = 7></A>"#);
        let proposal = HtmlAdapter
            .propose(&issue("tabindex"), &source)
            .expect("the only real positive tabindex is replaceable");
        assert_eq!(
            proposal.diff,
            source.replace("TabIndex = 7", "TabIndex = 0")
        );
    }

    #[test]
    fn allowlist_declines_several_positive_tabindex() {
        let source = "<a tabindex=1></a><a tabindex=2></a>";
        assert!(HtmlAdapter.propose(&issue("tabindex"), source).is_err());
    }

    #[test]
    fn allowlist_proposal_is_refused_once_the_source_changes() {
        let source = r#"<button tabindex="4">Action</button>"#;
        let proposal = HtmlAdapter
            .propose(&issue("tabindex"), source)
            .expect("positive tabindex should be replaceable");
        assert!(matches!(
            proposal.validate_source(r#"<button tabindex="5">Action</button>"#),
            Err(RemediationError::SourceChanged { .. })
        ));
    }

    #[test]
    fn allowlist_declines_dynamic_viewport_content() {
        let source = r#"<meta name="viewport" content={viewport}>"#;
        assert!(matches!(
            HtmlAdapter.propose(&issue("meta-viewport"), source),
            Err(RemediationError::NeedsReview { .. })
        ));
    }
}
