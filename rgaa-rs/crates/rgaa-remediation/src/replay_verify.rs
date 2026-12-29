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
    "api-key",
    "bearer",
    "credential",
    "session",
    "passphrase",
    "pwd",
    "jwt",
];

fn is_secret_name(name: &str) -> bool {
    let lowered = name.to_ascii_lowercase();
    SECRET_KEY_MARKERS.iter().any(|m| lowered.contains(m))
}

/// Retire de `config` toute clé secrète (à tout niveau) et retourne leurs noms.
fn strip_secrets(config: &Value, names: &mut Vec<String>) -> Value {
    match config {
        Value::Object(map) => {
            // `{"name": "Authorization", "value": "…"}` ou `{"selector": "#password",
            // "value": "…"}` : le nom désigne le secret, `value` le porte.
            let label = map
                .iter()
                .filter(|(key, _)| key.as_str() != "value")
                .find_map(|(_, v)| v.as_str().filter(|s| is_secret_name(s)));
            if let Some(label) = label {
                names.push(label.to_owned());
            }
            let mut kept = serde_json::Map::new();
            for (key, value) in map {
                if is_secret_name(key) {
                    names.push(key.clone());
                } else if label.is_none() || key != "value" {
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

/// Décode `%XX` et `+` d'un nom de paramètre, pour que `%74oken` soit vu comme `token`.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match bytes[i] {
            b'%' if i + 2 < bytes.len()
                && hex(bytes[i + 1]).is_some()
                && hex(bytes[i + 2]).is_some() =>
            {
                out.push(
                    (hex(bytes[i + 1]).unwrap_or(0) * 16 + hex(bytes[i + 2]).unwrap_or(0)) as u8,
                );
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// URL qui porte un identifiant (`user:pass@`) ou un paramètre secret.
fn url_has_secret(text: &str) -> bool {
    let Some((_, rest)) = text.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let query = rest
        .split('#')
        .next()
        .and_then(|before_fragment| before_fragment.split_once('?'))
        .map_or("", |(_, query)| query);
    authority.contains('@')
        || query
            .split('&')
            .any(|pair| is_secret_name(&percent_decode(pair.split('=').next().unwrap_or_default())))
}

/// Une action persistée ne doit porter ni valeur saisie, ni clé ou URL secrète.
///
/// Une clé `value` est refusée à toute profondeur, sauf sous `expected`
/// (l'assertion d'état), où elle décrit l'attendu et non une saisie.
fn action_has_secret(value: &Value, in_expected: bool) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(key, v)| {
            is_secret_name(key)
                || (key == "value" && !in_expected)
                || action_has_secret(v, in_expected || key == "expected")
        }),
        Value::Array(items) => items.iter().any(|v| action_has_secret(v, in_expected)),
        Value::String(text) => url_has_secret(text),
        _ => false,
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
///
/// Sert aussi de forme de lecture : une référence déjà persistée repasse par
/// [`ReplayReference::try_from`], qui retire ce qui aurait pu s'y glisser.
#[derive(Debug, Clone, Deserialize)]
pub struct ReplayReferenceInput {
    pub finding_id: String,
    pub final_url: String,
    pub viewport: Option<(u32, u32)>,
    /// Configuration d'analyse ; les clés secrètes sont retirées à la construction.
    pub config: Value,
    /// Noms de secrets déjà exigés par une référence antérieure.
    #[serde(default)]
    pub required_secrets: Vec<String>,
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
/// Les champs sont privés et la lecture passe par `try_from` : la seule voie de
/// construction, y compris depuis du JSON, retire les secrets et refuse les URL
/// et actions qui en portent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(try_from = "ReplayReferenceInput")]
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

/// Référence refusée : elle porterait un secret qu'on ne peut pas retirer.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ReplayReferenceError(String);

impl TryFrom<ReplayReferenceInput> for ReplayReference {
    type Error = ReplayReferenceError;

    fn try_from(input: ReplayReferenceInput) -> Result<Self, Self::Error> {
        if url_has_secret(&input.final_url) {
            return Err(ReplayReferenceError(
                "final_url carries credentials; supply them to the replay instead".into(),
            ));
        }
        if input
            .actions
            .iter()
            .any(|action| action_has_secret(action, false))
        {
            return Err(ReplayReferenceError(
                "actions must not carry typed values, secret keys or credential URLs".into(),
            ));
        }
        let mut required_secrets = input.required_secrets;
        let config = strip_secrets(&input.config, &mut required_secrets);
        required_secrets.sort();
        required_secrets.dedup();
        Ok(Self {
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
        })
    }
}

impl ReplayReference {
    /// Construit une référence persistable.
    ///
    /// # Errors
    ///
    /// Refuse une URL ou une action qui porte un identifiant, une valeur saisie
    /// ou une clé secrète : seule la configuration peut être expurgée.
    pub fn new(input: ReplayReferenceInput) -> Result<Self, ReplayReferenceError> {
        Self::try_from(input)
    }

    // Lecture seule, pour que l'exécuteur du rejeu reproduise ces conditions.
    #[must_use]
    pub fn finding_id(&self) -> &str {
        &self.finding_id
    }
    #[must_use]
    pub fn final_url(&self) -> &str {
        &self.final_url
    }
    #[must_use]
    pub fn viewport(&self) -> Option<(u32, u32)> {
        self.viewport
    }
    #[must_use]
    pub fn config(&self) -> &Value {
        &self.config
    }
    #[must_use]
    pub fn actions(&self) -> &[Value] {
        &self.actions
    }
    #[must_use]
    pub fn test_id(&self) -> &str {
        &self.test_id
    }
    #[must_use]
    pub fn target(&self) -> &TargetHints {
        &self.target
    }

    #[must_use]
    pub fn required_secrets(&self) -> &[String] {
        &self.required_secrets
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
    /// Le rejeu a rendu `Error` ou `NotTested` pour la cible : rien n'est prouvé.
    TargetInconclusive,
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

/// Chaque indice fourni doit être présent et concordant dans l'élément observé.
fn concordant(element: &ObservedElement, hints: &TargetHints) -> bool {
    let agrees = |a: &Option<String>, b: &Option<String>| match (a, b) {
        (_, None) => true,
        (_, Some(expected)) if expected.trim().is_empty() => true,
        (Some(a), Some(b)) => a.trim().eq_ignore_ascii_case(b.trim()),
        (None, Some(_)) => false,
    };
    agrees(&element.role, &hints.role) && agrees(&element.name, &hints.name)
}

/// Retrouve la cible par sélecteur ou indices fournis, uniquement si elle est unique.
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
    if known(&hints.role) || known(&hints.name) {
        let by_hints = elements.iter().filter(|e| concordant(e, hints)).collect();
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
    let on_target: Vec<&Finding> = resolved.as_ref().map_or_else(
        |_| Vec::new(),
        |element| {
            outcome
                .findings
                .iter()
                .filter(|f| {
                    f.rule == reference_finding.rule
                        && f.criterion_id == reference_finding.criterion_id
                        && f.url == reference_finding.url
                        && f.target == element.selector
                })
                .collect()
        },
    );
    let target_finding = on_target.iter().copied().find(|f| is_open(&f.status));
    let inconclusive = on_target.iter().any(|f| {
        matches!(
            f.status,
            CriterionStatus::Error | CriterionStatus::NotTested
        )
    });

    // Les constats déjà ouverts de la référence suivent la cible si son
    // sélecteur a changé : ils ne deviennent pas « nouveaux » pour autant.
    let moved_to = resolved
        .as_ref()
        .ok()
        .map(|element| element.selector.as_str());
    let known: HashSet<String> = reference_findings
        .iter()
        .filter(|f| is_open(&f.status))
        .map(|f| {
            let mut f = f.clone();
            if let Some(selector) = moved_to.filter(|_| f.target == reference_finding.target) {
                f.target = selector.to_owned();
            }
            FindingFingerprint::from_finding(&f)
        })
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
        (Ok(_), None) if inconclusive => {
            TargetOutcome::Unverified(UnverifiedReason::TargetInconclusive)
        }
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
            required_secrets: vec![],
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
        .expect("reference")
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
    fn every_supplied_ax_hint_must_match_and_a_partial_hint_must_be_unique() {
        let mut reference = reference();
        reference.target = TargetHints {
            selector: Some("#old".into()),
            role: Some("button".into()),
            name: None,
        };
        let open = finding("f1", "#old", CriterionStatus::Fail);
        let check = |elements: Vec<ObservedElement>| {
            let mut out = outcome(vec![]);
            out.elements = elements;
            verify_replay(&reference, &open, std::slice::from_ref(&open), &out).target
        };
        let named = |selector: &str, role: &str| ObservedElement {
            selector: selector.into(),
            role: Some(role.into()),
            name: None,
        };
        assert_eq!(check(vec![named("#new", "button")]), TargetOutcome::Fixed);
        assert_eq!(
            check(vec![named("#a", "button"), named("#b", "button")]),
            TargetOutcome::Unverified(UnverifiedReason::TargetAmbiguous)
        );
        assert_eq!(
            check(vec![named("#new", "link")]),
            TargetOutcome::Unverified(UnverifiedReason::TargetNotFound)
        );
        assert_eq!(
            check(vec![ObservedElement {
                selector: "#new".into(),
                role: None,
                name: None
            }]),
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

    fn input_with(config: Value, actions: Vec<Value>, final_url: &str) -> ReplayReferenceInput {
        ReplayReferenceInput {
            finding_id: "f1".into(),
            final_url: final_url.into(),
            viewport: None,
            config,
            required_secrets: vec![],
            actions,
            test_id: "rgaa:11.9".into(),
            target: TargetHints::default(),
            provenance: vec![],
            complete: true,
        }
    }

    #[test]
    fn credential_structures_and_extra_key_names_are_stripped() {
        let config = json!({
            "pre_scan_actions": [{"kind": "fill", "selector": "#password", "value": "pw-1"}],
            "headers": [{"name": "Authorization", "value": "tok-2"}],
            "passphrase": "pp-3", "pwd": "pw-4", "jwt": "jw-5",
            "profile": "default",
        });
        let reference =
            ReplayReference::new(input_with(config, vec![], "https://example.test/")).unwrap();
        let json = serde_json::to_string(&reference).unwrap();
        for leaked in ["pw-1", "tok-2", "pp-3", "pw-4", "jw-5"] {
            assert!(!json.contains(leaked), "{leaked} leaked");
        }
        assert!(json.contains("\"profile\":\"default\"") && json.contains("\"kind\":\"fill\""));
        for name in ["#password", "Authorization", "passphrase", "pwd", "jwt"] {
            assert!(
                reference.required_secrets.contains(&name.to_owned()),
                "{name}"
            );
        }
    }

    #[test]
    fn deserializing_re_strips_secrets_and_keeps_existing_requirements() {
        let raw = json!({
            "finding_id": "f1", "final_url": "https://example.test/", "viewport": null,
            "config": {"password": "hunter2", "profile": "default"},
            "required_secrets": ["cookies"], "actions": [], "test_id": "rgaa:11.9",
            "target": {}, "provenance": [], "complete": true,
        });
        let reference: ReplayReference = serde_json::from_value(raw).unwrap();
        let json = serde_json::to_string(&reference).unwrap();
        assert!(!json.contains("hunter2"));
        assert_eq!(reference.required_secrets, ["cookies", "password"]);
    }

    #[test]
    fn credential_urls_and_typed_values_are_refused() {
        let refused = |url: &str, actions: Vec<Value>| {
            ReplayReference::new(input_with(json!({}), actions, url)).is_err()
        };
        assert!(refused("https://example.test/?token=abc", vec![]));
        assert!(refused("https://user:pw@example.test/", vec![]));
        assert!(refused(
            "https://example.test/",
            vec![json!({"kind": "navigate", "url": "https://example.test/?api_key=k"})]
        ));
        assert!(refused(
            "https://example.test/",
            vec![json!({"kind": "fill_ref", "reference": "@e1", "value": "typed"})]
        ));
        assert!(refused("https://example.test/?%74oken=abc", vec![]));
        assert!(refused(
            "https://example.test/",
            vec![json!({"kind": "fill_ref", "args": {"value": "typed"}})]
        ));
        assert!(!refused(
            "https://example.test/",
            vec![json!({"kind": "assert_state", "expected": {"value": "ok"}})]
        ));
        assert!(!refused(
            "https://example.test/?page=2",
            vec![json!({"kind": "fill_ref", "reference": "@e1", "requires_value": true})]
        ));
    }

    #[test]
    fn inconclusive_target_result_is_never_fixed() {
        for status in [CriterionStatus::Error, CriterionStatus::NotTested] {
            let result = run(&outcome(vec![finding("f1", "#menu button", status)]));
            assert_eq!(
                result.target,
                TargetOutcome::Unverified(UnverifiedReason::TargetInconclusive)
            );
        }
        // Un constat `Pass` sur la cible reste une disparition : corrigé.
        let pass = finding("f1", "#menu button", CriterionStatus::Pass);
        assert_eq!(run(&outcome(vec![pass])).target, TargetOutcome::Fixed);
    }

    #[test]
    fn sibling_findings_follow_a_moved_target_instead_of_becoming_new() {
        let mut reference = reference();
        reference.target.selector = Some("#old".into());
        reference.target.name = Some("Menu".into());
        let mut moved = element("#new");
        moved.name = Some("Menu".into());
        let contrast = |target: &str| {
            let mut f = finding("c", target, CriterionStatus::Fail);
            f.rule = "color-contrast".into();
            f
        };
        let open = finding("f1", "#old", CriterionStatus::Fail);
        let reference_findings = [open.clone(), contrast("#old")];
        let mut out = outcome(vec![contrast("#new")]);
        out.elements = vec![moved];
        let result = verify_replay(&reference, &open, &reference_findings, &out);
        assert_eq!(result.target, TargetOutcome::Fixed);
        assert!(result.new_findings.is_empty());
    }
}
