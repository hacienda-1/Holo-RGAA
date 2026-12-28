//! Wire types and glue for the `a11y.verify_replay` tool (#514).
//!
//! The decision stays in `rgaa_remediation::verify_replay`. This module only
//! turns a [`ReplayReference`] into Obscura steps and the browser's
//! [`StateReplay`] into a [`ReplayOutcome`], claiming nothing the replay did
//! not actually reproduce: a condition it cannot honour surfaces as
//! `unverified`, never as `fixed`.

use std::collections::BTreeMap;

use rgaa_core::Finding;
use rgaa_obscura::{GuidedStep, StateReplay, StateReplayRequest, TerminationReason};
use rgaa_remediation::{ObservedElement, ReplayOutcome, ReplayReference, ReplayTermination};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

/// Default and ceiling of the whole replay budget (all steps plus axe-core).
pub const DEFAULT_REPLAY_TIMEOUT_MS: u64 = 60_000;
pub const MAX_REPLAY_TIMEOUT_MS: u64 = 120_000;

/// No `Debug` or `Serialize`: `fill_values` may carry what a user typed.
#[derive(Clone, Deserialize, JsonSchema)]
pub struct VerifyReplayRequest {
    /// Replayable reference without secrets (`ReplayReference`: `finding_id`,
    /// `final_url`, `viewport`, `config`, `actions`, `test_id`, `target`,
    /// `provenance`, `complete`). Actions use the `rgaa_explore` trace form.
    pub reference: Value,
    /// The reference finding to verify (`rgaa_core::Finding`).
    pub reference_finding: Value,
    /// Every finding of the same page in the reference audit, to report new defects.
    #[serde(default)]
    pub reference_findings: Vec<Value>,
    /// Values for `fill_ref` actions that require one, keyed by action reference.
    /// Used for this replay only: never stored nor returned.
    #[serde(default)]
    pub fill_values: BTreeMap<String, String>,
    /// Secret values keyed by the slot names in `reference.required_secrets`.
    /// Used only for this call; never logged or returned.
    #[serde(default)]
    pub secrets: BTreeMap<String, String>,
    /// The reviewer decided that a former `NeedsReview` is resolved.
    #[serde(default)]
    pub reviewer_resolved: bool,
    /// Whole-replay budget, clamped to [`MAX_REPLAY_TIMEOUT_MS`].
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

/// The reference and its finding must describe the same target on the same
/// page: otherwise no replayed finding could match and a defect still present
/// would read as `fixed`.
///
/// # Errors
///
/// The finding's id, URL or target differs from the reference.
pub fn check_reference_finding(
    reference: &ReplayReference,
    finding: &Finding,
) -> Result<(), String> {
    if finding.id != reference.finding_id() {
        return Err("reference_finding.id differs from reference.finding_id".into());
    }
    if finding.url != reference.final_url() {
        return Err("reference_finding.url differs from reference.final_url".into());
    }
    if reference.target().selector.as_deref() != Some(finding.target.as_str()) {
        return Err("reference_finding.target differs from reference.target.selector".into());
    }
    Ok(())
}

pub fn missing_secrets(
    reference: &ReplayReference,
    secrets: &BTreeMap<String, String>,
) -> Vec<String> {
    reference
        .required_secrets()
        .iter()
        .filter(|name| secrets.get(*name).is_none_or(String::is_empty))
        .cloned()
        .collect()
}

/// Element references valid in a fresh tab: `ax-role=…;name=…` only. Explore's
/// `@eN` and `ax:<backend id>` belong to the recording session, and replayed
/// elsewhere they fail or hit another node.
fn stable_reference(action: &Value) -> Result<String, String> {
    let reference = text(action, "reference")?;
    if reference.starts_with("ax-role=") && reference.contains(";name=") {
        Ok(reference)
    } else {
        Err(format!(
            "reference '{reference}' is bound to the recording session; replay needs ax-role=…;name=…"
        ))
    }
}

/// Every URL the replay will open: egress must allow each before the browser
/// starts. Links followed and redirects during the replay are held by the
/// pinned Obscura's own guard, which checks every address it connects to (#659).
pub fn navigation_urls(reference: &ReplayReference) -> Vec<&str> {
    std::iter::once(reference.final_url())
        .chain(
            reference
                .actions()
                .iter()
                .filter(|a| a["kind"] == "navigate")
                .filter_map(|a| a["url"].as_str()),
        )
        .collect()
}

/// Rejeu reproduces the viewport, actions, and named authentication headers.
fn config_reproduced(config: &Value) -> bool {
    config.is_null()
        || config.as_object().is_some_and(|object| {
            object.is_empty()
                || (object.len() == 1
                    && object
                        .get("headers")
                        .and_then(Value::as_array)
                        .is_some_and(|headers| {
                            headers.iter().all(|header| {
                                header.as_object().is_some_and(|fields| {
                                    fields.len() == 1
                                        && fields.get("name").and_then(Value::as_str).is_some_and(
                                            |name| {
                                                !name.is_empty()
                                                    && name.bytes().all(|b| {
                                                        b.is_ascii_alphanumeric() || b == b'-'
                                                    })
                                            },
                                        )
                                })
                            })
                        }))
        })
}

fn is_mutating(step: &GuidedStep) -> bool {
    matches!(
        step,
        GuidedStep::Navigate { .. }
            | GuidedStep::ClickRef { .. }
            | GuidedStep::FillRef { .. }
            | GuidedStep::PressKey { .. }
    )
}

fn text(action: &Value, field: &str) -> Result<String, String> {
    action[field]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("action is missing its '{field}'"))
}

/// Obscura steps reproducing the reference state.
///
/// # Errors
///
/// An unknown action, a malformed one, a configuration the replay cannot apply
/// or a required `fill_ref` value that was not supplied: the state cannot be
/// reproduced.
pub fn replay_request(
    reference: &ReplayReference,
    fill_values: &BTreeMap<String, String>,
    secrets: &BTreeMap<String, String>,
    timeout: std::time::Duration,
) -> Result<StateReplayRequest, String> {
    let missing = missing_secrets(reference, secrets);
    if !missing.is_empty() {
        return Err(format!(
            "missing authentication secrets: {}",
            missing.join(", ")
        ));
    }
    if !config_reproduced(reference.config()) {
        return Err("the reference configuration cannot be reproduced by the replay".into());
    }
    if let Some(slot) = reference
        .required_secrets()
        .iter()
        .find(|slot| !reference_secret_slot_supported(reference, slot))
    {
        return Err(format!("secret slot '{slot}' cannot be replayed safely"));
    }
    if reference
        .required_secrets()
        .iter()
        .filter_map(|slot| secrets.get(slot))
        .any(|value| value.bytes().any(|byte| matches!(byte, b'\r' | b'\n')))
    {
        return Err("authentication secret contains an invalid header newline".into());
    }
    let mut fill_values = fill_values.clone();
    let mut actions = Vec::new();
    if reference.actions().first().map(|a| &a["kind"]) != Some(&Value::from("navigate")) {
        actions.push(GuidedStep::Navigate {
            url: reference.final_url().to_owned(),
        });
    }
    for action in reference.actions() {
        actions.push(match action["kind"].as_str().unwrap_or_default() {
            "navigate" => GuidedStep::Navigate {
                url: text(action, "url")?,
            },
            "click_ref" => GuidedStep::ClickRef {
                reference: stable_reference(action)?,
            },
            "fill_ref" => {
                let reference = stable_reference(action)?;
                if let Some(value) = secrets.get(&reference) {
                    fill_values.insert(reference.clone(), value.clone());
                }
                let value = match fill_values.get(&reference) {
                    Some(value) => value.clone(),
                    None if action["requires_value"] == true => {
                        return Err(format!("no fill value supplied for '{reference}'"));
                    }
                    None => String::new(),
                };
                GuidedStep::FillRef { reference, value }
            }
            "press_key" => GuidedStep::PressKey {
                key: text(action, "key")?,
            },
            "snapshot" => GuidedStep::AccessibilityTree,
            "assert_state" => GuidedStep::AssertState {
                expected: action["expected"].clone(),
            },
            other => return Err(format!("unsupported replay action '{other}'")),
        });
    }
    // Obscura requires an observation after each state change, and refs only
    // resolve after an accessibility tree: insert one where the trace has none.
    let mut steps = Vec::with_capacity(actions.len() * 2);
    let mut actions = actions.into_iter().peekable();
    while let Some(step) = actions.next() {
        let observe = is_mutating(&step) && actions.peek().is_none_or(is_mutating);
        steps.push(step);
        if observe {
            steps.push(GuidedStep::AccessibilityTree);
        }
    }
    Ok(StateReplayRequest {
        steps,
        viewport: reference.viewport(),
        target_selector: reference.target().selector.clone(),
        target_role: reference.target().role.clone(),
        target_name: reference.target().name.clone(),
        auth_origins: navigation_urls(reference)
            .into_iter()
            .map(str::to_owned)
            .collect(),
        auth_headers: replay_auth_headers(reference, secrets)
            .into_iter()
            .collect(),
        timeout: Some(timeout),
    })
}

fn replay_auth_headers(
    reference: &ReplayReference,
    secrets: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let header_names = reference
        .config()
        .get("headers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|header| header.get("name").and_then(Value::as_str))
        .collect::<Vec<_>>();
    reference
        .required_secrets()
        .iter()
        .filter_map(|slot| {
            let name = if slot.to_ascii_lowercase().contains("cookie") {
                "Cookie"
            } else {
                header_names
                    .iter()
                    .find(|name| name.eq_ignore_ascii_case(slot))?
            };
            secrets
                .get(slot)
                .map(|value| (name.to_owned(), value.clone()))
        })
        .collect()
}

fn reference_secret_slot_supported(reference: &ReplayReference, slot: &str) -> bool {
    slot.to_ascii_lowercase().contains("cookie")
        || reference
            .config()
            .get("headers")
            .and_then(Value::as_array)
            .is_some_and(|headers| {
                headers.iter().any(|header| {
                    header
                        .get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|name| name.eq_ignore_ascii_case(slot))
                })
            })
        || reference.actions().iter().any(|action| {
            action["kind"] == "fill_ref" && action["reference"].as_str() == Some(slot)
        })
}

fn termination(reason: &TerminationReason) -> ReplayTermination {
    match reason {
        TerminationReason::Completed => ReplayTermination::Completed,
        TerminationReason::Timeout => ReplayTermination::Timeout,
        TerminationReason::AssertionFailed => ReplayTermination::AssertionFailed,
        _ => ReplayTermination::Failed,
    }
}

/// What the replay really produced, in the decision module's terms.
///
/// A replay that did not complete repeats the reference conditions so the
/// decision reports the termination itself (timeout, assertion, failure)
/// rather than a derived mismatch; it is `unverified` either way.
pub fn replay_outcome(
    reference: &ReplayReference,
    reference_finding: &Finding,
    replay: Result<StateReplay, String>,
    supplied_secret_names: Vec<String>,
    reviewer_resolved: bool,
) -> ReplayOutcome {
    let replay = replay.unwrap_or_else(|_| StateReplay {
        run: rgaa_obscura::GuidedRunResult {
            terminated_reason: TerminationReason::ExecutionError,
            ..Default::default()
        },
        ..Default::default()
    });
    let termination = termination(&replay.run.terminated_reason);
    let completed = termination == ReplayTermination::Completed;
    let config = if config_reproduced(reference.config()) || !completed {
        reference.config().clone()
    } else {
        Value::Null
    };
    // Only axe-core is re-run on the replayed state.
    let tests_rerun = if completed && reference_finding.source == "axe-core" {
        vec![reference.test_id().to_owned()]
    } else {
        Vec::new()
    };
    let mut elements = if reference.target().role.is_none() && reference.target().name.is_none() {
        reference
            .target()
            .selector
            .iter()
            .flat_map(|selector| {
                std::iter::repeat_n(
                    ObservedElement {
                        selector: selector.clone(),
                        role: None,
                        name: None,
                    },
                    replay.target_matches,
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    elements.extend(
        replay
            .target_elements
            .into_iter()
            .map(|target| ObservedElement {
                selector: target.selector,
                role: target.role,
                name: target.name,
            }),
    );
    ReplayOutcome {
        final_url: replay
            .final_url
            .filter(|_| completed)
            .unwrap_or_else(|| reference.final_url().to_owned()),
        viewport: reference.viewport(),
        config,
        // Secrets are not injected yet: a reference that needs one stays `auth_missing`.
        supplied_secrets: supplied_secret_names,
        actions: if completed {
            reference.actions().to_vec()
        } else {
            Vec::new()
        },
        termination,
        tests_rerun,
        missing_evidence: Vec::new(),
        elements,
        findings: replay.findings,
        reviewer_resolved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::CriterionStatus;
    use rgaa_remediation::{TargetOutcome, UnverifiedReason, verify_replay};
    use serde_json::json;

    const URL: &str = "https://example.test/page";
    const BUDGET: std::time::Duration = std::time::Duration::from_secs(5);

    fn reference(actions: Value, config: Value) -> ReplayReference {
        serde_json::from_value(json!({
            "finding_id": "f1", "final_url": URL, "viewport": [1280, 800],
            "config": config, "actions": actions, "test_id": "rgaa:1.1",
            "target": {"selector": "#logo", "role": "img", "name": "Logo"},
            "provenance": ["test"], "complete": true
        }))
        .expect("reference")
    }

    fn finding(status: CriterionStatus) -> Finding {
        let mut finding = Finding::new("f1");
        finding.rule = "image-alt".into();
        finding.criterion_id = Some("1.1".parse().expect("criterion"));
        finding.url = URL.into();
        finding.target = "#logo".into();
        finding.status = status;
        finding.source = "axe-core".into();
        finding
    }

    fn completed(matches: usize, findings: Vec<Finding>) -> StateReplay {
        StateReplay {
            run: rgaa_obscura::GuidedRunResult {
                terminated_reason: TerminationReason::Completed,
                ..Default::default()
            },
            final_url: Some(URL.into()),
            findings,
            target_matches: matches,
            target_elements: (matches == 1)
                .then(|| rgaa_obscura::StateReplayTarget {
                    selector: "#logo".into(),
                    role: Some("img".into()),
                    name: Some("Logo".into()),
                })
                .into_iter()
                .collect(),
        }
    }

    fn decide(reference: &ReplayReference, replay: Result<StateReplay, String>) -> TargetOutcome {
        let original = finding(CriterionStatus::Fail);
        let outcome = replay_outcome(reference, &original, replay, Vec::new(), false);
        verify_replay(
            reference,
            &original,
            std::slice::from_ref(&original),
            &outcome,
        )
        .target
    }

    #[test]
    fn steps_open_the_page_and_observe_after_each_state_change() {
        let reference = reference(
            json!([{"kind": "click_ref", "reference": "ax-role=button;name=Ouvrir"}, {"kind": "snapshot"},
                   {"kind": "fill_ref", "reference": "ax-role=textbox;name=Nom", "requires_value": true},
                   {"kind": "press_key", "key": "Enter"}]),
            json!({}),
        );
        let values = BTreeMap::from([("ax-role=textbox;name=Nom".to_owned(), "Ada".to_owned())]);
        let request =
            replay_request(&reference, &values, &BTreeMap::new(), BUDGET).expect("request");
        assert_eq!(
            request.steps,
            vec![
                GuidedStep::Navigate { url: URL.into() },
                GuidedStep::AccessibilityTree,
                GuidedStep::ClickRef {
                    reference: "ax-role=button;name=Ouvrir".into()
                },
                GuidedStep::AccessibilityTree,
                GuidedStep::FillRef {
                    reference: "ax-role=textbox;name=Nom".into(),
                    value: "Ada".into()
                },
                GuidedStep::AccessibilityTree,
                GuidedStep::PressKey {
                    key: "Enter".into()
                },
                GuidedStep::AccessibilityTree,
            ]
        );
        assert_eq!(request.viewport, Some((1280, 800)));
        assert_eq!(request.target_selector.as_deref(), Some("#logo"));
        assert_eq!(request.target_role.as_deref(), Some("img"));
        assert_eq!(request.target_name.as_deref(), Some("Logo"));
    }

    #[test]
    fn a_state_the_replay_cannot_reproduce_is_refused_before_the_browser() {
        let fill = json!([{"kind": "fill_ref", "reference": "ax-role=textbox;name=Nom", "requires_value": true}, {"kind": "snapshot"}]);
        assert!(
            replay_request(
                &reference(fill, json!({})),
                &BTreeMap::new(),
                &BTreeMap::new(),
                BUDGET
            )
            .is_err()
        );
        let unknown = json!([{"kind": "drag"}]);
        assert!(
            replay_request(
                &reference(unknown, json!({})),
                &BTreeMap::new(),
                &BTreeMap::new(),
                BUDGET
            )
            .is_err()
        );
        let config = json!({"selector": "main"});
        assert!(
            replay_request(
                &reference(json!([]), config),
                &BTreeMap::new(),
                &BTreeMap::new(),
                BUDGET
            )
            .is_err()
        );
    }

    #[test]
    fn session_bound_references_are_refused() {
        for reference in ["@e3", "ax:42"] {
            let trace =
                json!([{"kind": "click_ref", "reference": reference}, {"kind": "snapshot"}]);
            let error = replay_request(
                &reference_with(trace),
                &BTreeMap::new(),
                &BTreeMap::new(),
                BUDGET,
            )
            .expect_err("session-bound reference");
            assert!(error.contains(reference), "{error}");
        }
    }

    fn reference_with(actions: Value) -> ReplayReference {
        reference(actions, json!({}))
    }

    #[test]
    fn a_finding_that_does_not_match_its_reference_is_refused() {
        let reference = reference_with(json!([]));
        assert!(check_reference_finding(&reference, &finding(CriterionStatus::Fail)).is_ok());
        let mut other_page = finding(CriterionStatus::Fail);
        other_page.url = "https://example.test/page#menu".into();
        let mut other_target = finding(CriterionStatus::Fail);
        other_target.target = "#other".into();
        let mut other_id = finding(CriterionStatus::Fail);
        other_id.id = "f2".into();
        for wrong in [other_page, other_target, other_id] {
            assert!(check_reference_finding(&reference, &wrong).is_err());
        }
    }

    #[test]
    fn navigation_urls_cover_the_final_url_and_every_navigate_action() {
        let reference = reference(
            json!([{"kind": "navigate", "url": "https://other.test/"}]),
            json!({}),
        );
        assert_eq!(
            navigation_urls(&reference),
            vec![URL, "https://other.test/"]
        );
    }

    #[test]
    fn a_complete_replay_on_a_unique_target_decides_fixed_or_persisting() {
        let reference = reference(json!([]), json!({}));
        assert_eq!(
            decide(&reference, Ok(completed(1, vec![]))),
            TargetOutcome::Fixed
        );
        assert_eq!(
            decide(
                &reference,
                Ok(completed(1, vec![finding(CriterionStatus::Fail)]))
            ),
            TargetOutcome::Persisting
        );
    }

    #[test]
    fn an_irreproducible_replay_is_unverified_never_fixed() {
        let reference = reference(json!([]), json!({}));
        let unverified = |reason| TargetOutcome::Unverified(reason);
        assert_eq!(
            decide(&reference, Ok(completed(0, vec![]))),
            unverified(UnverifiedReason::TargetNotFound)
        );
        assert_eq!(
            decide(&reference, Ok(completed(2, vec![]))),
            unverified(UnverifiedReason::TargetAmbiguous)
        );
        assert_eq!(
            decide(&reference, Err("bridge down".into())),
            unverified(UnverifiedReason::ReplayFailed)
        );
        let mut timed_out = completed(1, vec![]);
        timed_out.run.terminated_reason = TerminationReason::Timeout;
        assert_eq!(
            decide(&reference, Ok(timed_out)),
            unverified(UnverifiedReason::Timeout)
        );
        let mut elsewhere = completed(1, vec![]);
        elsewhere.final_url = Some("https://example.test/other".into());
        assert_eq!(
            decide(&reference, Ok(elsewhere)),
            unverified(UnverifiedReason::ConfigMismatch)
        );
        let config = reference_with_config();
        assert_eq!(
            decide(&config, Err("not reproduced".into())),
            unverified(UnverifiedReason::ReplayFailed)
        );
    }

    fn reference_with_config() -> ReplayReference {
        reference(json!([]), json!({"selector": "main"}))
    }

    #[test]
    fn a_non_axe_finding_is_not_proven_by_the_axe_rerun() {
        let reference = reference(json!([]), json!({}));
        let mut original = finding(CriterionStatus::Fail);
        original.source = "gapfix".into();
        let outcome = replay_outcome(
            &reference,
            &original,
            Ok(completed(1, vec![])),
            Vec::new(),
            false,
        );
        assert_eq!(
            verify_replay(&reference, &original, &[], &outcome).target,
            TargetOutcome::Unverified(UnverifiedReason::TestNotRerun)
        );
    }

    #[test]
    fn a_reference_needing_a_secret_stays_auth_missing() {
        let reference: ReplayReference = serde_json::from_value(json!({
            "finding_id": "f1", "final_url": URL, "viewport": [1280, 800],
            "config": {}, "required_secrets": ["cookies"], "actions": [], "test_id": "rgaa:1.1",
            "target": {"selector": "#logo"}, "provenance": [], "complete": true
        }))
        .expect("reference");
        assert_eq!(
            decide(&reference, Ok(completed(1, vec![]))),
            TargetOutcome::Unverified(UnverifiedReason::AuthMissing)
        );
        assert_eq!(missing_secrets(&reference, &BTreeMap::new()), ["cookies"]);
        assert!(replay_request(&reference, &BTreeMap::new(), &BTreeMap::new(), BUDGET).is_err());
    }

    #[test]
    fn supplied_secrets_are_used_for_replay_but_not_outcomes() {
        let reference: ReplayReference = serde_json::from_value(json!({
            "finding_id": "f1", "final_url": URL, "viewport": [1280, 800],
            "config": {"headers": [{"name": "Authorization"}]},
            "required_secrets": ["Authorization"], "actions": [], "test_id": "rgaa:1.1",
            "target": {"selector": "#logo", "role": "img", "name": "Logo"},
            "provenance": [], "complete": true
        }))
        .expect("reference");
        let secrets = BTreeMap::from([("Authorization".into(), "bearer-sensitive".into())]);
        let request =
            replay_request(&reference, &BTreeMap::new(), &secrets, BUDGET).expect("request");
        assert_eq!(
            request
                .auth_headers
                .get("Authorization")
                .map(String::as_str),
            Some("bearer-sensitive")
        );
        let outcome = replay_outcome(
            &reference,
            &finding(CriterionStatus::Fail),
            Ok(completed(1, vec![])),
            vec!["Authorization".into()],
            false,
        );
        let serialized = serde_json::to_string(&outcome).expect("serialize outcome");
        assert!(!serialized.contains("bearer-sensitive"));
        assert!(serialized.contains("Authorization"));

        let cookie_reference: ReplayReference = serde_json::from_value(json!({
            "finding_id": "f1", "final_url": URL, "viewport": [1280, 800],
            "config": {}, "required_secrets": ["cookie_references"], "actions": [],
            "test_id": "rgaa:1.1", "target": {"selector": "#logo"},
            "provenance": [], "complete": true
        }))
        .expect("cookie reference");
        let cookies = BTreeMap::from([("cookie_references".into(), "sid=cookie-value".into())]);
        let request = replay_request(&cookie_reference, &BTreeMap::new(), &cookies, BUDGET)
            .expect("cookie request");
        assert_eq!(
            request.auth_headers.get("Cookie").map(String::as_str),
            Some("sid=cookie-value")
        );
        let invalid_header =
            BTreeMap::from([("cookie_references".into(), "sid=one\r\nX: two".into())]);
        assert!(
            replay_request(&cookie_reference, &BTreeMap::new(), &invalid_header, BUDGET).is_err()
        );
    }
}
