//! Verification d'une correction par rejeu du même état (#514).
//!
//! `verify_fix` réanalyse une URL ; ici on compare une **référence rejouable**
//! (URL finale, viewport, configuration non secrète, actions typées, test RGAA,
//! provenance) au **résultat d'un rejeu** exécuté par Obscura dans les mêmes
//! conditions. Ce module ne lance aucun navigateur : il décide seulement ce que
//! le rejeu autorise à conclure.
//!
//! Règle directrice : `Fixed` est la seule conclusion qui coûte une preuve
//! complète. Tout ce qui est douteux (rejeu partiel, cible ambiguë, secret
//! absent, test non rejoué) donne `Unverified` avec sa raison, jamais `Fixed`.

use rgaa_core::{CriterionStatus, Finding, FindingFingerprint};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// Sous-chaînes (minuscules) qui désignent une clé de configuration secrète.
const SECRET_KEY_MARKERS: &[&str] = &[
    "cookie",
    "authorization",
    "password",
    "passwd",
    "token",
    "secret",
    "api_key",
    "apikey",
    "bearer",
    "credential",
    "session",
];

/// Retire de `config` toute clé secrète (à tout niveau) et retourne leurs noms.
fn strip_secrets(config: &Value, names: &mut Vec<String>) -> Value {
    match config {
        Value::Object(map) => {
            let mut kept = serde_json::Map::new();
            for (key, value) in map {
                let lowered = key.to_ascii_lowercase();
                if SECRET_KEY_MARKERS.iter().any(|m| lowered.contains(m)) {
                    names.push(key.clone());
                } else {
                    kept.insert(key.clone(), strip_secrets(value, names));
                }
            }
            Value::Object(kept)
        }
        Value::Array(items) => {
            Value::Array(items.iter().map(|v| strip_secrets(v, names)).collect())
        }
        other => other.clone(),
    }
}

/// Indices de rapprochement de la cible, issus du constat de référence.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TargetHints {
    pub selector: Option<String>,
    pub role: Option<String>,
    pub name: Option<String>,
}

/// Données d'entrée d'une référence, avant retrait des secrets.
#[derive(Debug, Clone, Deserialize)]
pub struct ReplayReferenceInput {
    pub finding_id: String,
    pub final_url: String,
    pub viewport: Option<(u32, u32)>,
    /// Configuration d'analyse ; les clés secrètes sont retirées à la construction.
    pub config: Value,
    /// Actions typées telles que `rgaa_explore` les émet (sans valeurs saisies).
    pub actions: Vec<Value>,
    /// Test RGAA que le rejeu doit couvrir (par ex. `rgaa:1.1`).
    pub test_id: String,
    pub target: TargetHints,
    pub provenance: Vec<String>,
    /// `false` si l'exploration d'origine a été tronquée.
    pub complete: bool,
}

/// Référence persistable : ne contient jamais de secret d'authentification.
///
/// Les champs sont privés pour que la seule voie de construction soit
/// [`ReplayReference::new`], qui retire les secrets.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReplayReference {
    finding_id: String,
    final_url: String,
    viewport: Option<(u32, u32)>,
    config: Value,
    /// Noms (jamais les valeurs) des secrets à fournir de nouveau au rejeu.
    required_secrets: Vec<String>,
    actions: Vec<Value>,
    test_id: String,
    target: TargetHints,
    provenance: Vec<String>,
    complete: bool,
}

impl ReplayReference {
    #[must_use]
    pub fn new(input: ReplayReferenceInput) -> Self {
        let mut required_secrets = Vec::new();
        let config = strip_secrets(&input.config, &mut required_secrets);
        required_secrets.sort();
        required_secrets.dedup();
        Self {
            finding_id: input.finding_id,
            final_url: input.final_url,
            viewport: input.viewport,
            config,
            required_secrets,
            actions: input.actions,
            test_id: input.test_id,
            target: input.target,
            provenance: input.provenance,
            complete: input.complete,
        }
    }
}

/// Fin du rejeu côté Obscura.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReplayTermination {
    Completed,
    Timeout,
    AssertionFailed,
    Failed,
}

/// Élément observé dans l'état rejoué (arbre d'accessibilité).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ObservedElement {
    pub selector: String,
    pub role: Option<String>,
    pub name: Option<String>,
}

/// Ce que le rejeu a réellement produit.
#[derive(Debug, Clone, Deserialize)]
pub struct ReplayOutcome {
    pub final_url: String,
    pub viewport: Option<(u32, u32)>,
    /// Configuration utilisée ; ses clés secrètes sont ignorées à la comparaison.
    pub config: Value,
    /// Noms des secrets effectivement fournis au rejeu.
    pub supplied_secrets: Vec<String>,
    /// Actions réellement exécutées, dans l'ordre.
    pub actions: Vec<Value>,
    pub termination: ReplayTermination,
    /// Tests RGAA réexécutés dans l'état rejoué.
    pub tests_rerun: Vec<String>,
    /// Preuves exigées par le test et absentes du rejeu.
    pub missing_evidence: Vec<String>,
    pub elements: Vec<ObservedElement>,
    /// Constats de la même page, dans le même état rejoué.
    pub findings: Vec<Finding>,
    /// Le relecteur a tranché que l'ancien `NeedsReview` est résolu.
    pub reviewer_resolved: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UnverifiedReason {
    ReferenceIncomplete,
    ReferenceNotOpen,
    ConfigMismatch,
    ActionsMismatch,
    AuthMissing,
    Timeout,
    AssertionFailed,
    ReplayFailed,
    TestNotRerun,
    EvidenceMissing,
    TargetNotFound,
    TargetAmbiguous,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "status", content = "reason", rename_all = "snake_case")]
pub enum TargetOutcome {
    /// Rejeu complet, cible retrouvée sans ambiguïté, constat disparu.
    Fixed,
    /// La cible retrouvée porte encore le constat.
    Persisting,
    /// Un ancien `NeedsReview` disparu reste à revoir sans décision du relecteur.
    NeedsReview,
    Unverified(UnverifiedReason),
}

#[derive(Debug, Clone, Serialize)]
pub struct ReplayVerification {
    pub target: TargetOutcome,
    /// Défauts absents de la référence (ou régressés de `Pass`), sur la même
    /// page et dans le même état rejoué. Vide si l'état n'a pas été rejoué.
    pub new_findings: Vec<Finding>,
}

fn state_error(reference: &ReplayReference, outcome: &ReplayOutcome) -> Option<UnverifiedReason> {
    let mut ignored = Vec::new();
    let same_config = strip_secrets(&reference.config, &mut ignored)
        == strip_secrets(&outcome.config, &mut ignored);
    Some(if !reference.complete {
        UnverifiedReason::ReferenceIncomplete
    } else if outcome.final_url != reference.final_url
        || outcome.viewport != reference.viewport
        || !same_config
    {
        UnverifiedReason::ConfigMismatch
    } else if reference
        .required_secrets
        .iter()
        .any(|name| !outcome.supplied_secrets.contains(name))
    {
        UnverifiedReason::AuthMissing
    } else if outcome.termination == ReplayTermination::Timeout {
        UnverifiedReason::Timeout
    } else if outcome.termination == ReplayTermination::AssertionFailed {
        UnverifiedReason::AssertionFailed
    } else if outcome.termination == ReplayTermination::Failed {
        UnverifiedReason::ReplayFailed
    } else if outcome.actions != reference.actions {
        UnverifiedReason::ActionsMismatch
    } else if !outcome.tests_rerun.contains(&reference.test_id) {
        UnverifiedReason::TestNotRerun
    } else if !outcome.missing_evidence.is_empty() {
        UnverifiedReason::EvidenceMissing
    } else {
        return None;
    })
}

/// Rôle et nom connus des deux côtés ne doivent pas se contredire.
fn concordant(element: &ObservedElement, hints: &TargetHints) -> bool {
    let agrees = |a: &Option<String>, b: &Option<String>| match (a, b) {
        (Some(a), Some(b)) => a.trim().eq_ignore_ascii_case(b.trim()),
        _ => true,
    };
    agrees(&element.role, &hints.role) && agrees(&element.name, &hints.name)
}

/// Retrouve la cible : sélecteur d'origine d'abord, puis indices concordants
/// (rôle **et** nom) à condition qu'ils désignent un élément unique.
fn resolve_target<'a>(
    hints: &TargetHints,
    elements: &'a [ObservedElement],
) -> Result<&'a ObservedElement, UnverifiedReason> {
    let pick = |matches: Vec<&'a ObservedElement>| match matches.as_slice() {
        [one] => Some(Ok(*one)),
        [] => None,
        _ => Some(Err(UnverifiedReason::TargetAmbiguous)),
    };
    if let Some(selector) = hints.selector.as_deref().filter(|s| !s.trim().is_empty()) {
        let by_selector = elements
            .iter()
            .filter(|e| e.selector == selector && concordant(e, hints))
            .collect();
        if let Some(found) = pick(by_selector) {
            return found;
        }
    }
    let known = |value: &Option<String>| value.as_deref().is_some_and(|v| !v.trim().is_empty());
    if known(&hints.role) && known(&hints.name) {
        let by_hints = elements
            .iter()
            .filter(|e| {
                known(&e.role)
                    && known(&e.name)
                    && e.role
                        .as_deref()
                        .map(str::trim)
                        .map(str::to_ascii_lowercase)
                        == hints
                            .role
                            .as_deref()
                            .map(str::trim)
                            .map(str::to_ascii_lowercase)
                    && e.name
                        .as_deref()
                        .map(str::trim)
                        .map(str::to_ascii_lowercase)
                        == hints
                            .name
                            .as_deref()
                            .map(str::trim)
                            .map(str::to_ascii_lowercase)
            })
            .collect();
        if let Some(found) = pick(by_hints) {
            return found;
        }
    }
    Err(UnverifiedReason::TargetNotFound)
}

fn is_open(status: &CriterionStatus) -> bool {
    matches!(status, CriterionStatus::Fail | CriterionStatus::NeedsReview)
}

/// Compare la référence au rejeu.
///
/// `reference_finding` est le constat à vérifier ; `reference_findings` tous
/// ceux de la même page dans l'audit de référence (pour détecter les nouveaux).
#[must_use]
pub fn verify_replay(
    reference: &ReplayReference,
    reference_finding: &Finding,
    reference_findings: &[Finding],
    outcome: &ReplayOutcome,
) -> ReplayVerification {
    let unverified = |reason| ReplayVerification {
        target: TargetOutcome::Unverified(reason),
        new_findings: Vec::new(),
    };
    if !is_open(&reference_finding.status) {
        return unverified(UnverifiedReason::ReferenceNotOpen);
    }
    if let Some(reason) = state_error(reference, outcome) {
        return unverified(reason);
    }

    let resolved = resolve_target(&reference.target, &outcome.elements);
    let target_finding = resolved.as_ref().ok().and_then(|element| {
        outcome.findings.iter().find(|f| {
            is_open(&f.status)
                && f.rule == reference_finding.rule
                && f.criterion_id == reference_finding.criterion_id
                && f.url == reference_finding.url
                && f.target == element.selector
        })
    });

    // Un constat ne devient « nouveau » ni parce que son sélecteur a changé
    // (c'est la cible), ni parce qu'il existait déjà ouvert dans la référence.
    let known: HashSet<String> = reference_findings
        .iter()
        .filter(|f| is_open(&f.status))
        .map(FindingFingerprint::from_finding)
        .collect();
    let new_findings = outcome
        .findings
        .iter()
        .filter(|f| is_open(&f.status))
        .filter(|f| !target_finding.is_some_and(|t| std::ptr::eq(t, *f)))
        .filter(|f| !known.contains(&FindingFingerprint::from_finding(f)))
        .cloned()
        .collect();

    let target = match (resolved, target_finding) {
        (Err(reason), _) => TargetOutcome::Unverified(reason),
        (Ok(_), Some(_)) => TargetOutcome::Persisting,
        (Ok(_), None)
            if reference_finding.status == CriterionStatus::NeedsReview
                && !outcome.reviewer_resolved =>
        {
            TargetOutcome::NeedsReview
        }
        (Ok(_), None) => TargetOutcome::Fixed,
    };
    ReplayVerification {
        target,
        new_findings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn finding(id: &str, target: &str, status: CriterionStatus) -> Finding {
        let mut f = Finding::new(id);
        f.rule = "button-name".into();
        f.url = "https://example.test/".into();
        f.target = target.into();
        f.status = status;
        f
    }

    fn actions() -> Vec<Value> {
        vec![
            json!({"kind": "click_ref", "reference": "@e1"}),
            json!({"kind": "snapshot"}),
        ]
    }

    fn reference() -> ReplayReference {
        ReplayReference::new(ReplayReferenceInput {
            finding_id: "f1".into(),
            final_url: "https://example.test/".into(),
            viewport: Some((1280, 720)),
            config: json!({"profile": "default", "cookies": [{"name": "sid", "value": "hunter2"}]}),
            actions: actions(),
            test_id: "rgaa:11.9".into(),
            target: TargetHints {
                selector: Some("#menu button".into()),
                role: Some("button".into()),
                name: None,
            },
            provenance: vec!["agent-browser exploration".into()],
            complete: true,
        })
    }

    fn element(selector: &str) -> ObservedElement {
        ObservedElement {
            selector: selector.into(),
            role: Some("button".into()),
            name: None,
        }
    }

    fn outcome(findings: Vec<Finding>) -> ReplayOutcome {
        ReplayOutcome {
            final_url: "https://example.test/".into(),
            viewport: Some((1280, 720)),
            config: json!({"profile": "default"}),
            supplied_secrets: vec!["cookies".into()],
            actions: actions(),
            termination: ReplayTermination::Completed,
            tests_rerun: vec!["rgaa:11.9".into()],
            missing_evidence: vec![],
            elements: vec![element("#menu button")],
            findings,
            reviewer_resolved: false,
        }
    }

    fn run(outcome: &ReplayOutcome) -> ReplayVerification {
        let open = finding("f1", "#menu button", CriterionStatus::Fail);
        verify_replay(&reference(), &open, std::slice::from_ref(&open), outcome)
    }

    #[test]
    fn reference_keeps_replay_conditions_but_never_the_secret() {
        let json = serde_json::to_string(&reference()).unwrap();
        assert!(json.contains("1280") && json.contains("https://example.test/"));
        assert!(json.contains("rgaa:11.9") && json.contains("click_ref"));
        assert!(!json.contains("hunter2"));
        assert!(json.contains("\"required_secrets\":[\"cookies\"]"));
    }

    #[test]
    fn complete_replay_with_unique_target_and_no_finding_is_fixed() {
        assert_eq!(run(&outcome(vec![])).target, TargetOutcome::Fixed);
    }

    #[test]
    fn finding_still_on_target_persists() {
        let still = finding("f1", "#menu button", CriterionStatus::Fail);
        assert_eq!(run(&outcome(vec![still])).target, TargetOutcome::Persisting);
    }

    #[test]
    fn changed_selector_is_matched_only_by_agreeing_unique_hints() {
        let mut reference = reference();
        reference.target = TargetHints {
            selector: Some("#old".into()),
            role: Some("button".into()),
            name: Some("Menu".into()),
        };
        let named = |selector: &str| ObservedElement {
            name: Some("menu".into()),
            ..element(selector)
        };
        let open = finding("f1", "#old", CriterionStatus::Fail);
        let check = |elements: Vec<ObservedElement>, findings: Vec<Finding>| {
            let mut out = outcome(findings);
            out.elements = elements;
            verify_replay(&reference, &open, std::slice::from_ref(&open), &out)
        };

        assert_eq!(
            check(vec![named("#new")], vec![]).target,
            TargetOutcome::Fixed
        );
        // Le constat suit la cible rapprochée : il persiste, il n'est pas « nouveau ».
        let moved = check(
            vec![named("#new")],
            vec![finding("f2", "#new", CriterionStatus::Fail)],
        );
        assert_eq!(moved.target, TargetOutcome::Persisting);
        assert!(moved.new_findings.is_empty());
        assert_eq!(
            check(vec![named("#a"), named("#b")], vec![]).target,
            TargetOutcome::Unverified(UnverifiedReason::TargetAmbiguous)
        );
        assert_eq!(
            check(vec![element("#other")], vec![]).target,
            TargetOutcome::Unverified(UnverifiedReason::TargetNotFound)
        );
    }

    #[test]
    fn disappeared_needs_review_is_never_fixed_without_the_reviewer() {
        let mut reference = reference();
        reference.complete = true;
        let review = finding("f1", "#menu button", CriterionStatus::NeedsReview);
        let mut out = outcome(vec![]);
        let verdict = |out: &ReplayOutcome| {
            verify_replay(&reference, &review, std::slice::from_ref(&review), out).target
        };
        assert_eq!(verdict(&out), TargetOutcome::NeedsReview);
        out.reviewer_resolved = true;
        assert_eq!(verdict(&out), TargetOutcome::Fixed);
    }

    #[test]
    fn every_unreliable_replay_is_unverified_with_its_reason() {
        type Mutation = Box<dyn Fn(&mut ReplayOutcome)>;
        let cases: Vec<(&str, Mutation, UnverifiedReason)> = vec![
            (
                "timeout",
                Box::new(|o| o.termination = ReplayTermination::Timeout),
                UnverifiedReason::Timeout,
            ),
            (
                "assertion",
                Box::new(|o| o.termination = ReplayTermination::AssertionFailed),
                UnverifiedReason::AssertionFailed,
            ),
            (
                "failed",
                Box::new(|o| o.termination = ReplayTermination::Failed),
                UnverifiedReason::ReplayFailed,
            ),
            (
                "auth",
                Box::new(|o| o.supplied_secrets.clear()),
                UnverifiedReason::AuthMissing,
            ),
            (
                "viewport",
                Box::new(|o| o.viewport = Some((800, 600))),
                UnverifiedReason::ConfigMismatch,
            ),
            (
                "url",
                Box::new(|o| o.final_url = "https://example.test/other".into()),
                UnverifiedReason::ConfigMismatch,
            ),
            (
                "config",
                Box::new(|o| o.config = json!({"profile": "strict"})),
                UnverifiedReason::ConfigMismatch,
            ),
            (
                "actions",
                Box::new(|o| o.actions.truncate(1)),
                UnverifiedReason::ActionsMismatch,
            ),
            (
                "test",
                Box::new(|o| o.tests_rerun.clear()),
                UnverifiedReason::TestNotRerun,
            ),
            (
                "evidence",
                Box::new(|o| o.missing_evidence.push("dom".into())),
                UnverifiedReason::EvidenceMissing,
            ),
        ];
        for (label, mutate, reason) in cases {
            let mut out = outcome(vec![]);
            mutate(&mut out);
            let result = run(&out);
            assert_eq!(result.target, TargetOutcome::Unverified(reason), "{label}");
            assert!(result.new_findings.is_empty(), "{label}");
        }
    }

    #[test]
    fn truncated_reference_and_closed_reference_finding_are_unverified() {
        let mut truncated = reference();
        truncated.complete = false;
        let open = finding("f1", "#menu button", CriterionStatus::Fail);
        assert_eq!(
            verify_replay(&truncated, &open, &[], &outcome(vec![])).target,
            TargetOutcome::Unverified(UnverifiedReason::ReferenceIncomplete)
        );
        let pass = finding("f1", "#menu button", CriterionStatus::Pass);
        assert_eq!(
            verify_replay(&reference(), &pass, &[], &outcome(vec![])).target,
            TargetOutcome::Unverified(UnverifiedReason::ReferenceNotOpen)
        );
    }

    #[test]
    fn new_defects_are_reported_from_the_replayed_state_only() {
        let known = finding("k", "#footer a", CriterionStatus::Fail);
        let fresh = finding("n", "#menu img", CriterionStatus::Fail);
        let open = finding("f1", "#menu button", CriterionStatus::Fail);
        let reference_findings = [open.clone(), known.clone()];
        let out = outcome(vec![known, fresh.clone()]);
        let result = verify_replay(&reference(), &open, &reference_findings, &out);
        assert_eq!(result.target, TargetOutcome::Fixed);
        assert_eq!(result.new_findings.len(), 1);
        assert_eq!(result.new_findings[0].id, fresh.id);
    }
}
