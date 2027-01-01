//! Campagne multi-audit (#1042): contrat versionné, échantillonnage déclaré,
//! et agrégation des audits d'un batch sans perdre les URLs sources.
//!
//! Le batch ne garde pas les `AuditResult` complets (1000 audits par lot) : il
//! garde un [`UrlDigest`] par URL, juste assez pour regrouper les findings,
//! dédupliquer les critères transverses et conserver les observations
//! inter-domaines. L'agrégation ([`aggregate`]) est pure, donc testable sans
//! store ni serveur.
//!
//! Le score RGAA n'est jamais calculé ici : les observations SEO/AEO/RGESN/EAA
//! restent dans leur propre liste et ne touchent ni `taux_global` ni le gate.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

use rgaa_core::{
    AuditDomain, AuditResult, CriterionStatus, DomainObservationState, TRANSVERSE_PAGE_URL,
    TRANSVERSE_REFERENCE_SOURCE,
};
use rgaa_remediation::reaudit::normaliser_cible;

/// Version du contrat de campagne (forme de [`CampaignConfig`] et de la réponse
/// d'agrégation). À incrémenter à tout changement non rétrocompatible.
///
/// - 1 : contrat initial (#1042) ; `grouped_findings` par critère + règle.
/// - 2 : `grouped_findings` par critère + règle + sélecteur normalisé, avec le
///   champ `selector` (#1057, décision 29). Une campagne stockée garde sa version.
pub const CAMPAIGN_CONTRACT_VERSION: u32 = 2;

/// Versioned reference weights for an executive campaign indicator.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct CampaignWeights {
    pub version: u32,
    pub domains: BTreeMap<String, f64>,
}

/// Executive score and its evaluated weight share. Missing domain scores stay unscored.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ExecutiveScore {
    pub status: &'static str,
    pub score: Option<f64>,
    pub domain_scores: BTreeMap<String, Option<f64>>,
    pub domain_weights_percent: BTreeMap<String, f64>,
    /// Positive weights normalized across evaluated domains, empty without evidence.
    pub effective_weights_percent: BTreeMap<String, f64>,
    pub evaluated_weight_percent: f64,
    pub weights_version: u32,
    pub notice: &'static str,
}

const CAMPAIGN_WEIGHTS: &str = include_str!("campaign-weights.json");
/// Minimum share of the total weight (percent) required to publish an executive score.
const MIN_PUBLISHABLE_WEIGHT_PERCENT: u64 = 60;
const BP_PER_PERCENT: f64 = 100.0;

/// Returns the versioned reference weights bundled with this build.
#[must_use]
pub fn default_campaign_weights() -> CampaignWeights {
    serde_json::from_str(CAMPAIGN_WEIGHTS).expect("embedded campaign weights must be valid")
}

/// Calculates the weighted score using injectable versioned weights, only when
/// RGAA and at least 60 % of the total weight are scored.
///
/// Weights are accumulated in integer basis points so the published evaluated
/// share does not drift from floating-point addition (e.g. 40 % + 15 % = 55 %).
#[must_use]
pub fn executive_score_with_weights(
    scores: &BTreeMap<String, f64>,
    weights: &CampaignWeights,
) -> ExecutiveScore {
    let mut weighted_bp = 0.0;
    let mut evaluated_bp: u64 = 0;
    let mut total_bp: u64 = 0;
    let mut rgaa_evaluated = false;
    let mut domain_scores = BTreeMap::new();
    let mut domain_weights_percent = BTreeMap::new();
    let mut effective_weights_percent = BTreeMap::new();
    for (domain, percent) in &weights.domains {
        let weight_bp = (percent * BP_PER_PERCENT).round().max(0.0) as u64;
        total_bp += weight_bp;
        domain_weights_percent.insert(domain.clone(), weight_bp as f64 / BP_PER_PERCENT);
        let score = scores
            .get(domain)
            .copied()
            .filter(|score| score.is_finite() && (0.0..=100.0).contains(score));
        domain_scores.insert(domain.clone(), score);
        if let Some(score) = score {
            weighted_bp += score * weight_bp as f64;
            evaluated_bp += weight_bp;
            if weight_bp > 0 {
                effective_weights_percent.insert(domain.clone(), weight_bp as f64);
            }
            rgaa_evaluated |= domain == "rgaa";
        }
    }
    for weight in effective_weights_percent.values_mut() {
        *weight = *weight * 100.0 / evaluated_bp as f64;
    }
    let evaluated_weight_percent = if total_bp == 0 {
        0.0
    } else {
        evaluated_bp as f64 * 100.0 / total_bp as f64
    };
    let available = total_bp > 0
        && rgaa_evaluated
        && evaluated_bp * 100 >= total_bp * MIN_PUBLISHABLE_WEIGHT_PERCENT;
    ExecutiveScore {
        status: if available { "available" } else { "partial" },
        score: available.then(|| weighted_bp / evaluated_bp as f64),
        domain_scores,
        domain_weights_percent,
        effective_weights_percent,
        evaluated_weight_percent,
        weights_version: weights.version,
        notice: "indicateur interne, pas une déclaration de conformité ; score domaine = 100 × observed / (observed + issue), needs_review, unknown et non applicable exclus",
    }
}

/// Calculates the executive indicator with the bundled versioned weights.
#[must_use]
pub fn executive_score(scores: &BTreeMap<String, f64>) -> ExecutiveScore {
    executive_score_with_weights(scores, &default_campaign_weights())
}

/// Score domaine = 100 × observed / (observed + issue), sans les états non évalués
/// (`needs_review`, `unknown`) ni les contrôles non applicables : un contrôle non
/// applicable n'est ni conforme ni non conforme, il sort du numérateur et du
/// dénominateur. Sans observation évaluable, le domaine n'a pas de score.
pub fn observation_domain_scores(digests: &[UrlDigest]) -> BTreeMap<String, f64> {
    let mut scores = BTreeMap::new();
    for (domain, key) in [
        (AuditDomain::Securite, "securite"),
        (AuditDomain::Performance, "performance"),
        (AuditDomain::Rgesn, "rgesn"),
        (AuditDomain::Seo, "seo_aeo"),
    ] {
        let mut seen = HashSet::new();
        let (observed, issues) = digests
            .iter()
            .flat_map(|digest| &digest.observations)
            .filter(|observation| {
                observation.domain == domain && !observation.not_applicable && observation.complete
            })
            .filter(|observation| {
                seen.insert((
                    observation.asset.as_str(),
                    observation.source.as_str(),
                    observation.state.as_str(),
                ))
            })
            .fold(
                (0_u64, 0_u64),
                |(observed, issues), observation| match observation.state {
                    DomainObservationState::Observed => (observed + 1, issues),
                    DomainObservationState::Issue => (observed, issues + 1),
                    DomainObservationState::NeedsReview | DomainObservationState::Unknown => {
                        (observed, issues)
                    }
                },
            );
        let evaluated = observed + issues;
        if evaluated > 0 {
            scores.insert(key.to_owned(), observed as f64 * 100.0 / evaluated as f64);
        }
    }
    scores
}

#[cfg(test)]
mod executive_score_tests {
    use super::*;

    #[test]
    fn executive_score_reports_all_scored_domains_and_partial_coverage() {
        let scores = [
            ("rgaa".to_owned(), 80.0),
            ("securite".to_owned(), 60.0),
            ("performance".to_owned(), 70.0),
            ("seo_aeo".to_owned(), 90.0),
            ("rgesn".to_owned(), 50.0),
            ("eaa".to_owned(), 100.0),
        ]
        .into();
        let result = executive_score(&scores);
        assert_eq!(result.status, "available");
        assert_eq!(result.evaluated_weight_percent, 100.0);
        assert_eq!(result.score, Some(75.0));
    }

    #[test]
    fn effective_weights_explain_the_score_at_the_publication_threshold() {
        let result = executive_score(
            &[
                ("rgaa".to_owned(), 90.0),
                ("securite".to_owned(), 40.0),
                ("eaa".to_owned(), 0.0),
            ]
            .into(),
        );
        assert_eq!(result.evaluated_weight_percent, 60.0);
        assert_eq!(result.score, Some(70.0));
        let weights = &result.effective_weights_percent;
        assert_eq!(weights.len(), 3);
        assert_eq!(weights["securite"], 25.0);
        assert!((weights["rgaa"] - 200.0 / 3.0).abs() < 1e-9);
        assert!((weights["eaa"] - 25.0 / 3.0).abs() < 1e-9);
        assert_eq!(result.domain_weights_percent["performance"], 15.0);
    }

    #[test]
    fn evaluating_every_other_domain_cannot_replace_rgaa() {
        let scores = default_campaign_weights()
            .domains
            .into_keys()
            .filter(|domain| domain != "rgaa")
            .map(|domain| (domain, 100.0))
            .collect();
        let result = executive_score(&scores);
        assert_eq!(result.evaluated_weight_percent, 60.0);
        assert_eq!(result.status, "partial");
        assert_eq!(result.score, None);
    }

    #[test]
    fn an_unscored_domain_is_excluded_and_its_weight_is_visible() {
        let scores = [("rgaa".to_owned(), 80.0), ("securite".to_owned(), 60.0)].into();
        let result = executive_score(&scores);
        assert_eq!(result.status, "partial");
        assert_eq!(result.evaluated_weight_percent, 55.0);
        assert_eq!(result.score, None, "under the 60% publication gate");
        assert_eq!(result.domain_scores["performance"], None);
    }

    #[test]
    fn no_scored_domains_produces_only_a_partial_indicator() {
        let result = executive_score(&BTreeMap::new());
        assert_eq!(result.status, "partial");
        assert_eq!(result.evaluated_weight_percent, 0.0);
        assert!(result.effective_weights_percent.is_empty());
        assert_eq!(result.score, None);
        assert_eq!(
            result.notice,
            "indicateur interne, pas une déclaration de conformité ; score domaine = 100 × observed / (observed + issue), needs_review, unknown et non applicable exclus"
        );
    }

    #[test]
    fn observation_domain_scores_exclude_unevaluated_and_keep_rgaa_score() {
        let observation =
            |domain: AuditDomain, state: DomainObservationState, source: &str| ObservationDigest {
                domain,
                asset: "https://example.test/".into(),
                source: source.into(),
                state,
                not_applicable: false,
                complete: true,
                provenance: None,
            };
        let digests = [UrlDigest {
            observations: vec![
                observation(
                    AuditDomain::Securite,
                    DomainObservationState::Observed,
                    "security-1",
                ),
                observation(
                    AuditDomain::Securite,
                    DomainObservationState::Observed,
                    "security-2",
                ),
                observation(
                    AuditDomain::Securite,
                    DomainObservationState::Issue,
                    "security-3",
                ),
                observation(
                    AuditDomain::Performance,
                    DomainObservationState::Observed,
                    "perf-1",
                ),
                observation(
                    AuditDomain::Performance,
                    DomainObservationState::Issue,
                    "perf-2",
                ),
                observation(AuditDomain::Rgesn, DomainObservationState::Issue, "rgesn-1"),
                observation(AuditDomain::Rgesn, DomainObservationState::Issue, "rgesn-2"),
                observation(AuditDomain::Rgesn, DomainObservationState::Issue, "rgesn-3"),
                observation(
                    AuditDomain::Securite,
                    DomainObservationState::NeedsReview,
                    "review",
                ),
            ],
            ..UrlDigest::default()
        }];
        let scores = observation_domain_scores(&digests);
        assert_eq!(scores["securite"], 200.0 / 3.0);
        assert_eq!(scores["performance"], 50.0);
        assert_eq!(scores["rgesn"], 0.0);
        assert!(!scores.contains_key("seo_aeo"));
        assert!(!scores.contains_key("eaa"));

        // SEO/AEO suit la même formule sous la clé `seo_aeo` ; l'EAA reste non évalué.
        let seo = [UrlDigest {
            observations: vec![
                observation(AuditDomain::Seo, DomainObservationState::Observed, "seo-1"),
                observation(AuditDomain::Seo, DomainObservationState::Issue, "seo-2"),
                observation(AuditDomain::Seo, DomainObservationState::Unknown, "seo-3"),
            ],
            ..UrlDigest::default()
        }];
        let seo_scores = observation_domain_scores(&seo);
        assert_eq!(seo_scores["seo_aeo"], 50.0);
        // Une preuve incomplète (capture tronquée) ne compte pas, même `observed`.
        let truncated = [UrlDigest {
            observations: vec![ObservationDigest {
                complete: false,
                ..observation(AuditDomain::Seo, DomainObservationState::Issue, "seo-cut")
            }],
            ..UrlDigest::default()
        }];
        assert!(!observation_domain_scores(&truncated).contains_key("seo_aeo"));
        assert!(!seo_scores.contains_key("rgaa") && !seo_scores.contains_key("eaa"));

        let review_only = [UrlDigest {
            observations: vec![observation(
                AuditDomain::Securite,
                DomainObservationState::NeedsReview,
                "review",
            )],
            ..UrlDigest::default()
        }];
        assert!(!observation_domain_scores(&review_only).contains_key("securite"));

        let replicated = observation(
            AuditDomain::Securite,
            DomainObservationState::Observed,
            "same",
        );
        let issue = observation(
            AuditDomain::Securite,
            DomainObservationState::Issue,
            "distinct",
        );
        let replicated_digests = [
            UrlDigest {
                observations: vec![replicated.clone(), issue],
                ..UrlDigest::default()
            },
            UrlDigest {
                observations: vec![replicated],
                ..UrlDigest::default()
            },
        ];
        // Sans dédoublonnage : 2 observed / 3 évaluées ≈ 66,67.
        assert_eq!(
            observation_domain_scores(&replicated_digests)["securite"],
            50.0
        );

        let not_applicable = |source: &str| ObservationDigest {
            not_applicable: true,
            ..observation(
                AuditDomain::Securite,
                DomainObservationState::Observed,
                source,
            )
        };
        let only_na = [UrlDigest {
            observations: vec![not_applicable("na-1"), not_applicable("na-2")],
            ..UrlDigest::default()
        }];
        assert!(!observation_domain_scores(&only_na).contains_key("securite"));
        let mixed = [UrlDigest {
            observations: vec![
                not_applicable("na-1"),
                not_applicable("na-2"),
                observation(
                    AuditDomain::Securite,
                    DomainObservationState::Observed,
                    "ok",
                ),
                observation(AuditDomain::Securite, DomainObservationState::Issue, "ko"),
            ],
            ..UrlDigest::default()
        }];
        assert_eq!(observation_domain_scores(&mixed)["securite"], 50.0);

        let mut executive_scores = scores;
        executive_scores.insert("rgaa".into(), 73.5);
        assert_eq!(
            executive_score(&executive_scores).domain_scores["rgaa"],
            Some(73.5)
        );
    }

    #[test]
    fn configurable_weights_are_versioned_and_change_the_indicator() {
        let weights = CampaignWeights {
            version: 7,
            domains: [
                ("rgaa".to_owned(), 40.0),
                ("securite".to_owned(), 30.0),
                ("performance".to_owned(), 30.0),
            ]
            .into(),
        };
        let scores = [("rgaa".to_owned(), 80.0), ("securite".to_owned(), 50.0)].into();
        let result = executive_score_with_weights(&scores, &weights);
        assert_eq!(result.weights_version, 7);
        assert_eq!(result.status, "available");
        assert_eq!(result.evaluated_weight_percent, 70.0);
        assert!((result.score.expect("score") - (80.0 * 40.0 + 50.0 * 30.0) / 70.0).abs() < 1e-9);
        assert_eq!(result.domain_weights_percent["securite"], 30.0);
    }

    #[test]
    fn evaluated_share_is_relative_to_the_configured_total() {
        let weights = CampaignWeights {
            version: 8,
            domains: [("rgaa".into(), 3.0), ("performance".into(), 2.0)].into(),
        };
        let result = executive_score_with_weights(&[("rgaa".into(), 80.0)].into(), &weights);
        assert_eq!(result.evaluated_weight_percent, 60.0);
        assert_eq!(result.effective_weights_percent["rgaa"], 100.0);
        assert_eq!(result.score, Some(80.0));
    }

    #[test]
    fn out_of_range_or_non_finite_scores_are_never_published() {
        let scores = [
            ("rgaa".to_owned(), 80.0),
            ("securite".to_owned(), 150.0),
            ("performance".to_owned(), f64::NAN),
            ("seo_aeo".to_owned(), -1.0),
            ("rgesn".to_owned(), 60.0),
            ("eaa".to_owned(), f64::INFINITY),
        ]
        .into();
        let result = executive_score(&scores);
        assert_eq!(result.status, "partial");
        assert_eq!(result.evaluated_weight_percent, 50.0);
        assert_eq!(result.score, None);
        assert_eq!(result.domain_scores["securite"], None);
    }
}

fn current_contract_version() -> u32 {
    CAMPAIGN_CONTRACT_VERSION
}

/// Configuration versionnée d'une campagne. L'identifiant de campagne est le
/// `batch_id`. Les enregistrements antérieurs à ce champ reçoivent la version
/// courante et aucun échantillonnage déclaré.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CampaignConfig {
    #[serde(default = "current_contract_version")]
    pub contract_version: u32,
    #[serde(default)]
    pub sampling: Option<SamplingDeclaration>,
}

impl Default for CampaignConfig {
    fn default() -> Self {
        Self {
            contract_version: CAMPAIGN_CONTRACT_VERSION,
            sampling: None,
        }
    }
}

/// Échantillonnage déclaré par l'appelant : comment les pages ont été choisies
/// et, si connue, la taille de la population dont elles sont tirées.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct SamplingDeclaration {
    pub method: String,
    #[serde(default)]
    pub population_size: Option<usize>,
    #[serde(default)]
    pub note: Option<String>,
}

/// Page volontairement hors périmètre, avec la raison déclarée.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct ExcludedPage {
    pub url: String,
    pub reason: String,
}

/// Un finding (violation) d'un audit, sans les nœuds : le détail reste dans
/// l'audit individuel, joignable par `audit_id`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FindingDigest {
    pub criterion_id: String,
    pub rule_id: String,
    pub impact: String,
    pub description: String,
    pub nodes_affected: usize,
    /// Sélecteur normalisé de chaque nœud qui en expose un (décision 29, #1057) :
    /// il distingue deux occurrences d'une même règle sur une URL. Vide pour un
    /// audit sans cibles DOM ou un digest antérieur.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selectors: Vec<String>,
    /// Vrai si le finding vient de la page virtuelle des blocs transverses (#429).
    #[serde(default)]
    pub transverse: bool,
}

/// Critère décidé une fois pour tout le site (RGAA 12.x, #269).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SiteCriterionDigest {
    pub criterion_id: String,
    pub title: String,
    pub status: CriterionStatus,
}

/// Observation inter-domaines d'un audit. `provenance` reprend `detail.provenance`
/// tel quel : le contrat de provenance (#1043) n'est pas typé ici.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ObservationDigest {
    pub domain: AuditDomain,
    pub asset: String,
    pub source: String,
    pub state: DomainObservationState,
    /// Contrôle non applicable (`detail.statut == "not_applicable"`) : l'état reste
    /// `observed` pour les rapports, mais le score de domaine l'exclut.
    #[serde(default)]
    pub not_applicable: bool,
    /// Preuve complète (`DomainObservation::complete`) ; une preuve tronquée n'entre
    /// pas dans le score de domaine. Un digest stocké avant ce champ est tenu pour complet.
    #[serde(default = "complete_by_default")]
    pub complete: bool,
    #[serde(default)]
    pub provenance: Option<serde_json::Value>,
}

fn complete_by_default() -> bool {
    true
}

/// Ce que le batch retient d'un audit réussi, indexé par `item_id`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct UrlDigest {
    #[serde(default)]
    pub item_id: usize,
    #[serde(default)]
    pub findings: Vec<FindingDigest>,
    #[serde(default)]
    pub site_criteria: Vec<SiteCriterionDigest>,
    #[serde(default)]
    pub observations: Vec<ObservationDigest>,
}

impl UrlDigest {
    /// `item_id` est posé par le batch quand il enregistre le digest.
    #[must_use]
    pub fn of(audit: &AuditResult) -> Self {
        let findings = audit
            .pages
            .iter()
            .flat_map(|page| {
                let transverse = page.url == TRANSVERSE_PAGE_URL;
                page.criteria
                    .iter()
                    // Un renvoi vers la page transverses n'est pas un second finding.
                    .filter(|c| c.source != TRANSVERSE_REFERENCE_SOURCE)
                    .flat_map(move |c| {
                        c.violations.iter().map(move |v| FindingDigest {
                            criterion_id: c.criterion_id.clone(),
                            rule_id: v.rule_id.clone(),
                            impact: v.impact.clone(),
                            description: v.description.clone(),
                            nodes_affected: v.nodes_affected,
                            selectors: v
                                .targets
                                .iter()
                                .flatten()
                                .map(|t| normaliser_cible(&t.selector))
                                .collect(),
                            transverse,
                        })
                    })
            })
            .collect();
        Self {
            item_id: 0,
            findings,
            site_criteria: audit
                .site_criteria
                .iter()
                .map(|c| SiteCriterionDigest {
                    criterion_id: c.criterion_id.clone(),
                    title: c.title.clone(),
                    status: c.status.clone(),
                })
                .collect(),
            observations: audit
                .domain_observations
                .iter()
                .map(|o| ObservationDigest {
                    domain: o.domain,
                    asset: o.subject_url.clone(),
                    source: o.source.clone(),
                    state: o.state,
                    not_applicable: o.detail.get("statut").and_then(|s| s.as_str())
                        == Some("not_applicable"),
                    complete: o.complete,
                    provenance: o.detail.get("provenance").cloned(),
                })
                .collect(),
        }
    }
}

/// Findings identiques regroupés, avec toutes les URLs sources.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FindingGroup {
    pub criterion_id: String,
    pub rule_id: String,
    pub impact: String,
    pub description: String,
    /// Site (hôte) d'un finding transverse ; `None` pour un finding de page.
    pub site: Option<String>,
    /// Sélecteur normalisé de l'occurrence (contrat v2) ; absent du JSON quand
    /// aucun nœud n'expose de cible, donc toujours absent en contrat v1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    /// Nœuds affectés : somme sur les URLs pour un finding de page ; pour un
    /// finding transverse, le maximum, car le même bloc vu depuis plusieurs URLs
    /// du site n'est qu'un seul défaut.
    pub occurrences: usize,
    pub urls: Vec<String>,
}

/// Critère transverse décidé une seule fois par site.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TransverseCriterion {
    pub site: String,
    pub criterion_id: String,
    pub title: String,
    /// Statut le plus sévère rendu par les audits du site.
    pub status: CriterionStatus,
    pub source_urls: Vec<String>,
}

/// Observation inter-domaines avec compte, actif et provenance. Jamais
/// comptée dans le score RGAA.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CampaignObservation {
    pub domain: AuditDomain,
    pub compte_id: Option<Uuid>,
    /// Actif observé (URL du sujet de l'observation).
    pub asset: String,
    pub source: String,
    pub state: DomainObservationState,
    /// Contrat de provenance opaque (#1043) ; absent si l'observation n'en porte pas.
    pub provenance: Option<serde_json::Value>,
    pub source_url: String,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct CampaignAggregate {
    pub grouped_findings: Vec<FindingGroup>,
    pub transverse_criteria: Vec<TransverseCriterion>,
    pub domain_observations: Vec<CampaignObservation>,
}

fn host(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_else(|| url.to_owned())
}

fn severity(status: &CriterionStatus) -> u8 {
    match status {
        CriterionStatus::Fail => 5,
        CriterionStatus::Error => 4,
        CriterionStatus::NeedsReview => 3,
        CriterionStatus::NotTested => 2,
        CriterionStatus::Pass => 1,
        CriterionStatus::NotApplicable => 0,
    }
}

type FindingKey = (String, String, Option<String>, Option<String>);

/// Occurrences d'un finding : un lot par sélecteur normalisé, plus un lot sans
/// sélecteur pour les nœuds dont la cible est inconnue.
fn occurrences_by_selector(f: &FindingDigest) -> Vec<(Option<String>, usize)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for s in &f.selectors {
        *counts.entry(s.as_str()).or_default() += 1;
    }
    let rest = f.nodes_affected.saturating_sub(f.selectors.len());
    let mut out: Vec<_> = counts
        .into_iter()
        .map(|(s, n)| (Some(s.to_owned()), n))
        .collect();
    if out.is_empty() || rest > 0 {
        out.push((None, rest));
    }
    out
}

/// Agrège les digests des URLs réussies. `contract_version` est celui de la
/// campagne stockée : v1 regroupe par règle, v2 par sélecteur. `audited` donne
/// `(item_id, url)` dans l'ordre de soumission ; la sortie suit cet ordre, donc
/// elle est déterministe.
#[must_use]
pub fn aggregate(
    audited: &[(usize, &str)],
    digests: &[UrlDigest],
    compte_id: Option<Uuid>,
    contract_version: u32,
) -> CampaignAggregate {
    let mut out = CampaignAggregate::default();
    let mut finding_index: HashMap<FindingKey, usize> = HashMap::new();
    let mut transverse_index: HashMap<(String, String), usize> = HashMap::new();

    for &(item_id, url) in audited {
        let Some(digest) = digests.iter().find(|d| d.item_id == item_id) else {
            continue;
        };
        let site = host(url);

        for f in &digest.findings {
            let site_key = f.transverse.then(|| site.clone());
            // Contrat v1 (campagne reprise après déploiement) : un groupe par règle.
            let occurrences = if contract_version >= 2 {
                occurrences_by_selector(f)
            } else {
                vec![(None, f.nodes_affected)]
            };
            for (selector, nodes) in occurrences {
                let key = (
                    f.criterion_id.clone(),
                    f.rule_id.clone(),
                    site_key.clone(),
                    selector.clone(),
                );
                let idx = *finding_index.entry(key).or_insert_with(|| {
                    out.grouped_findings.push(FindingGroup {
                        criterion_id: f.criterion_id.clone(),
                        rule_id: f.rule_id.clone(),
                        impact: f.impact.clone(),
                        description: f.description.clone(),
                        site: site_key.clone(),
                        selector,
                        occurrences: 0,
                        urls: Vec::new(),
                    });
                    out.grouped_findings.len() - 1
                });
                let group = &mut out.grouped_findings[idx];
                group.occurrences = if f.transverse {
                    group.occurrences.max(nodes)
                } else {
                    group.occurrences + nodes
                };
                if !group.urls.iter().any(|u| u == url) {
                    group.urls.push(url.to_owned());
                }
            }
        }

        for c in &digest.site_criteria {
            let idx = *transverse_index
                .entry((site.clone(), c.criterion_id.clone()))
                .or_insert_with(|| {
                    out.transverse_criteria.push(TransverseCriterion {
                        site: site.clone(),
                        criterion_id: c.criterion_id.clone(),
                        title: c.title.clone(),
                        status: c.status.clone(),
                        source_urls: Vec::new(),
                    });
                    out.transverse_criteria.len() - 1
                });
            let entry = &mut out.transverse_criteria[idx];
            if severity(&c.status) > severity(&entry.status) {
                entry.status = c.status.clone();
            }
            entry.source_urls.push(url.to_owned());
        }

        out.domain_observations
            .extend(digest.observations.iter().map(|o| CampaignObservation {
                domain: o.domain,
                compte_id,
                asset: o.asset.clone(),
                source: o.source.clone(),
                state: o.state,
                provenance: o.provenance.clone(),
                source_url: url.to_owned(),
            }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(rule: &str, nodes: usize, transverse: bool) -> FindingDigest {
        FindingDigest {
            criterion_id: "1.1".into(),
            rule_id: rule.into(),
            impact: "serious".into(),
            description: "image sans alternative".into(),
            nodes_affected: nodes,
            selectors: Vec::new(),
            transverse,
        }
    }

    fn digest(item_id: usize, findings: Vec<FindingDigest>) -> UrlDigest {
        UrlDigest {
            item_id,
            findings,
            ..UrlDigest::default()
        }
    }

    #[test]
    fn identical_findings_are_grouped_and_keep_every_source_url() {
        let digests = [
            digest(0, vec![finding("image-alt", 2, false)]),
            digest(
                1,
                vec![finding("image-alt", 3, false), finding("label", 1, false)],
            ),
        ];
        let out = aggregate(
            &[(0, "https://a.test/x"), (1, "https://a.test/y")],
            &digests,
            None,
            CAMPAIGN_CONTRACT_VERSION,
        );
        assert_eq!(out.grouped_findings.len(), 2);
        let alt = &out.grouped_findings[0];
        assert_eq!(alt.rule_id, "image-alt");
        assert_eq!(alt.occurrences, 5);
        assert_eq!(alt.urls, ["https://a.test/x", "https://a.test/y"]);
        assert_eq!(out.grouped_findings[1].urls, ["https://a.test/y"]);
    }

    fn finding_on(selectors: &[&str], nodes: usize) -> FindingDigest {
        FindingDigest {
            selectors: selectors.iter().map(|s| normaliser_cible(s)).collect(),
            ..finding("image-alt", nodes, false)
        }
    }

    #[test]
    fn two_occurrences_of_one_rule_on_a_url_stay_distinct_and_merge_across_urls() {
        let digests = [
            digest(
                0,
                vec![finding_on(&["ul > li:nth-child(1) > img", "p  >  img"], 2)],
            ),
            // Même occurrence vue d'une autre URL, index `:nth-child` différent.
            digest(1, vec![finding_on(&["ul > li:nth-child(4) > img"], 1)]),
        ];
        let out = aggregate(
            &[(0, "https://a.test/x"), (1, "https://a.test/y")],
            &digests,
            None,
            CAMPAIGN_CONTRACT_VERSION,
        );
        assert_eq!(out.grouped_findings.len(), 2);
        let group = |selector: &str| {
            out.grouped_findings
                .iter()
                .find(|g| g.selector.as_deref() == Some(selector))
                .expect("group")
        };
        let liste = group("ul > li > img");
        assert_eq!(liste.occurrences, 2);
        assert_eq!(liste.urls, ["https://a.test/x", "https://a.test/y"]);
        assert_eq!(group("p > img").urls, ["https://a.test/x"]);
    }

    #[test]
    fn a_resumed_version_1_campaign_keeps_one_group_per_rule() {
        let digests = [digest(0, vec![finding_on(&["img.a", "img.b"], 2)])];
        let audited = [(0, "https://a.test/x")];
        let v1 = aggregate(&audited, &digests, None, 1);
        assert_eq!(v1.grouped_findings.len(), 1);
        assert_eq!(v1.grouped_findings[0].selector, None);
        assert_eq!(v1.grouped_findings[0].occurrences, 2);
        let json = serde_json::to_value(&v1.grouped_findings[0]).unwrap();
        assert!(json.get("selector").is_none(), "{json}");
        let v2 = aggregate(&audited, &digests, None, 2);
        assert_eq!(v2.grouped_findings.len(), 2);
    }

    #[test]
    fn nodes_without_a_selector_form_their_own_group() {
        let digests = [digest(0, vec![finding_on(&["img.a"], 3)])];
        let out = aggregate(
            &[(0, "https://a.test/x")],
            &digests,
            None,
            CAMPAIGN_CONTRACT_VERSION,
        );
        let selectors: Vec<_> = out
            .grouped_findings
            .iter()
            .map(|g| (g.selector.as_deref(), g.occurrences))
            .collect();
        assert_eq!(selectors, [(Some("img.a"), 1), (None, 2)]);
    }

    #[test]
    fn a_transverse_finding_seen_from_two_urls_of_one_site_counts_once() {
        let digests = [
            digest(0, vec![finding("region", 4, true)]),
            digest(1, vec![finding("region", 4, true)]),
            digest(2, vec![finding("region", 4, true)]),
        ];
        let out = aggregate(
            &[
                (0, "https://a.test/x"),
                (1, "https://a.test/y"),
                (2, "https://b.test/"),
            ],
            &digests,
            None,
            CAMPAIGN_CONTRACT_VERSION,
        );
        // Un groupe par site : le même bloc sur a.test n'est pas compté deux fois.
        assert_eq!(out.grouped_findings.len(), 2);
        assert_eq!(out.grouped_findings[0].site.as_deref(), Some("a.test"));
        assert_eq!(out.grouped_findings[0].occurrences, 4);
        assert_eq!(out.grouped_findings[0].urls.len(), 2);
    }

    #[test]
    fn a_site_criterion_is_decided_once_per_site_with_the_worst_status() {
        let site = |status| UrlDigest {
            site_criteria: vec![SiteCriterionDigest {
                criterion_id: "12.1".into(),
                title: "Menu de navigation".into(),
                status,
            }],
            ..UrlDigest::default()
        };
        let digests = [
            UrlDigest {
                item_id: 0,
                ..site(CriterionStatus::Pass)
            },
            UrlDigest {
                item_id: 1,
                ..site(CriterionStatus::Fail)
            },
            UrlDigest {
                item_id: 2,
                ..site(CriterionStatus::Pass)
            },
        ];
        let out = aggregate(
            &[
                (0, "https://a.test/x"),
                (1, "https://a.test/y"),
                (2, "https://b.test/"),
            ],
            &digests,
            None,
            CAMPAIGN_CONTRACT_VERSION,
        );
        assert_eq!(out.transverse_criteria.len(), 2);
        assert_eq!(out.transverse_criteria[0].site, "a.test");
        assert_eq!(out.transverse_criteria[0].status, CriterionStatus::Fail);
        assert_eq!(out.transverse_criteria[0].source_urls.len(), 2);
        assert_eq!(out.transverse_criteria[1].status, CriterionStatus::Pass);
    }

    #[test]
    fn observations_keep_account_asset_and_opaque_provenance() {
        let compte = Uuid::new_v4();
        let digests = [UrlDigest {
            item_id: 0,
            observations: vec![ObservationDigest {
                domain: AuditDomain::Seo,
                asset: "https://a.test/".into(),
                source: "controles-seo:titre".into(),
                state: DomainObservationState::Issue,
                not_applicable: false,
                complete: true,
                provenance: Some(serde_json::json!({"collector": "x"})),
            }],
            ..UrlDigest::default()
        }];
        let out = aggregate(
            &[(0, "https://a.test/")],
            &digests,
            Some(compte),
            CAMPAIGN_CONTRACT_VERSION,
        );
        let o = &out.domain_observations[0];
        assert_eq!(o.compte_id, Some(compte));
        assert_eq!(o.asset, "https://a.test/");
        assert_eq!(o.provenance, Some(serde_json::json!({"collector": "x"})));
        assert!(
            out.grouped_findings.is_empty(),
            "SEO never becomes an RGAA finding"
        );
    }

    #[test]
    fn digest_marks_not_applicable_from_the_verdict_detail() {
        let mut audit: AuditResult = serde_json::from_str(
            r#"{"audit_id":"a","url":"https://a.test","pages":[],"total_criteria":0,"passed":0,"failed":0,"na":0,"overall_compliance":0.0,"taux_global":0.0,"coverage_percent":0.0,"etat_conformite":"non conforme","duration_ms":0}"#,
        )
        .unwrap();
        for statut in ["not_applicable", "pass"] {
            audit
                .domain_observations
                .push(rgaa_core::DomainObservation {
                    domain: AuditDomain::Securite,
                    subject_url: "https://a.test/".into(),
                    source: format!("rgaa-audit-securite:{statut}"),
                    state: DomainObservationState::Observed,
                    detail: serde_json::json!({ "statut": statut }),
                    observed_at: String::new(),
                    complete: true,
                    evidence_sha256: None,
                });
        }
        let flags: Vec<bool> = UrlDigest::of(&audit)
            .observations
            .iter()
            .map(|o| o.not_applicable)
            .collect();
        assert_eq!(flags, [true, false]);
    }

    #[test]
    fn a_stored_campaign_keeps_the_contract_version_it_was_created_with() {
        let c: CampaignConfig = serde_json::from_str(r#"{"contract_version":1}"#).unwrap();
        assert_eq!(c.contract_version, 1);
        assert_eq!(CampaignConfig::default().contract_version, 2);
    }

    #[test]
    fn legacy_digest_json_without_optional_fields_still_loads() {
        let d: UrlDigest = serde_json::from_str("{}").expect("legacy digest");
        assert_eq!(d, UrlDigest::default());
        let c: CampaignConfig = serde_json::from_str("{}").expect("legacy config");
        assert_eq!(c, CampaignConfig::default());
    }
}
