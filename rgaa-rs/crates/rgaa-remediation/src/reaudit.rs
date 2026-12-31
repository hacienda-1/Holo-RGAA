//! Réaudit : comparer deux audits d'un même site (#451, manque M7).
//!
//! Le classement s'appuie sur [`compare`](crate::compare) : la clé d'appariement
//! est l'empreinte canonique d'un finding (règle + critère + page + sélecteur +
//! chemin de composant), la même que pour `verify_fix`. Un finding d'image dont
//! le sélecteur a changé reste apparié quand les deux audits portent son pHash
//! (preuves du plugin images) : voir [`apparier_par_phash`]. Ce module ajoute ce que
//! le diff ne porte pas : le regroupement par critère, par page et pour les
//! éléments transverses, le taux d'appariement, l'évolution du taux de
//! conformité et les décisions humaines de l'audit initial, **proposées** pour
//! les critères inchangés (jamais appliquées : le relecteur confirme, R5).
//!
//! Politique de classement des transitions (voir `compare`) : `NeedsReview` et
//! `Fail` sont deux états ouverts. `NeedsReview`↔`Fail` = toujours présente,
//! `NeedsReview`→`Pass` = corrigée, `Pass`→`NeedsReview` = régressée.

use std::collections::{BTreeMap, HashMap, HashSet};

use rgaa_core::phash;
use rgaa_core::{
    AuditBundle, CriterionResult, CriterionStatus, Finding, FindingFingerprint, TRANSVERSE_PAGE_URL,
};
use schemars::JsonSchema;
use serde::Serialize;

use crate::compare;

/// Sort d'un élément entre l'audit initial et le réaudit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Evolution {
    /// Ouverte avant, disparue ou conforme maintenant.
    Corrigee,
    /// Ouverte avant, toujours ouverte.
    ToujoursPresente,
    /// Conforme avant, en échec maintenant.
    Regressee,
    /// Absente de l'audit initial.
    Nouvelle,
}

impl Evolution {
    #[must_use]
    pub fn libelle(self) -> &'static str {
        match self {
            Self::Corrigee => "corrigée",
            Self::ToujoursPresente => "toujours présente",
            Self::Regressee => "régressée",
            Self::Nouvelle => "nouvelle",
        }
    }
}

/// Un finding classé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ElementReaudit {
    pub evolution: Evolution,
    pub critere: String,
    /// URL de la page, ou `transverses` pour un élément de site.
    pub page: String,
    pub cible: String,
}

/// Effectifs par sort.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Compteurs {
    pub corrigees: usize,
    pub toujours_presentes: usize,
    pub regressees: usize,
    pub nouvelles: usize,
}

impl Compteurs {
    fn ajouter(&mut self, evolution: Evolution) {
        match evolution {
            Evolution::Corrigee => self.corrigees += 1,
            Evolution::ToujoursPresente => self.toujours_presentes += 1,
            Evolution::Regressee => self.regressees += 1,
            Evolution::Nouvelle => self.nouvelles += 1,
        }
    }
}

/// Décision d'un relecteur sur l'audit initial, reprise **à titre de
/// proposition** pour un critère dont le verdict machine n'a pas changé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct DecisionProposee {
    pub page: String,
    pub critere: String,
    pub statut: CriterionStatus,
    pub auteur: Option<String>,
    pub raison: Option<String>,
}

/// Résultat de la comparaison de deux audits.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Reaudit {
    pub audit_initial: String,
    pub reaudit: String,
    pub elements: Vec<ElementReaudit>,
    pub par_critere: BTreeMap<String, Compteurs>,
    /// Les éléments de site sont rangés sous la clé `transverses`.
    pub par_page: BTreeMap<String, Compteurs>,
    /// Clés présentes dans les deux audits.
    pub apparies: usize,
    /// Clés distinctes des deux audits réunis.
    pub total_cles: usize,
    /// `100 * apparies / total_cles`, `None` quand aucun finding n'est comparé.
    pub taux_appariement_percent: Option<f64>,
    pub taux_conformite_initial_percent: Option<f64>,
    pub taux_conformite_reaudit_percent: Option<f64>,
    pub decisions_proposees: Vec<DecisionProposee>,
}

/// Compare l'audit initial au réaudit.
#[must_use]
pub fn reaudit(initial: &AuditBundle, courant: &AuditBundle) -> Reaudit {
    let mut courant = courant.clone();
    // L'image d'abord (la plus proche l'emporte), le sélecteur ensuite sur le reste.
    let mut renommes = apparier_par_phash(initial, &mut courant);
    renommes.extend(apparier_par_selecteur(initial, &mut courant));
    let courant = &courant;
    let diff = compare(initial, courant);
    let ouverte = |f: &Finding| f.status != CriterionStatus::Pass;

    let classes = [
        (Evolution::Corrigee, diff.resolved_findings),
        (
            Evolution::ToujoursPresente,
            diff.unchanged
                .into_iter()
                .filter(ouverte)
                .chain(diff.unresolved_findings)
                .collect(),
        ),
        (Evolution::Regressee, diff.regressions),
        (
            Evolution::Nouvelle,
            diff.new_findings.into_iter().filter(ouverte).collect(),
        ),
    ];

    let mut elements = Vec::new();
    let mut par_critere: BTreeMap<String, Compteurs> = BTreeMap::new();
    let mut par_page: BTreeMap<String, Compteurs> = BTreeMap::new();
    for (evolution, findings) in classes {
        for finding in findings {
            let critere = finding
                .criterion_id
                .as_ref()
                .map_or_else(|| "sans critère".to_owned(), |id| id.id().to_owned());
            par_critere
                .entry(critere.clone())
                .or_default()
                .ajouter(evolution);
            par_page
                .entry(finding.url.clone())
                .or_default()
                .ajouter(evolution);
            // Un finding apparié par pHash porte la cible de l'audit initial pour
            // la comparaison ; le rapport montre celle de la page actuelle. La clé
            // est l'identité complète : un finding disparu n'y figure jamais.
            let cible = renommes
                .get(&FindingFingerprint::from_finding(&finding))
                .cloned()
                .unwrap_or(finding.target);
            elements.push(ElementReaudit {
                evolution,
                critere,
                page: finding.url,
                cible,
            });
        }
    }

    let avant = cles(initial);
    let apres = cles(courant);
    let apparies = avant.intersection(&apres).count();
    let total_cles = avant.union(&apres).count();

    Reaudit {
        audit_initial: initial.audit_id.clone(),
        reaudit: courant.audit_id.clone(),
        elements,
        par_critere,
        par_page,
        apparies,
        total_cles,
        taux_appariement_percent: pourcentage(apparies, total_cles),
        taux_conformite_initial_percent: taux_conformite(initial),
        taux_conformite_reaudit_percent: taux_conformite(courant),
        decisions_proposees: decisions_proposees(initial, courant),
    }
}

/// pHash des images d'un audit, par (page, cible normalisée), lus dans les
/// preuves du plugin images (`selecteur` et `p_hash` de leurs mesures).
fn phash_par_cible(bundle: &AuditBundle) -> HashMap<(String, String), u64> {
    bundle
        .preuves_plugins
        .iter()
        .filter(|preuve| preuve["plugin"] == "images")
        .filter_map(|preuve| {
            let page = preuve["page_url"].as_str()?;
            let mesures = &preuve["mesures"];
            let cible = espaces_css(mesures["selecteur"].as_str()?);
            let hash = u64::from_str_radix(mesures["p_hash"].as_str()?, 16).ok()?;
            Some(((page.to_owned(), cible), hash))
        })
        .collect()
}

/// Empreintes exactes (cibles brutes), la clé de classement de `compare`.
fn empreintes(bundle: &AuditBundle) -> HashSet<String> {
    bundle
        .findings
        .iter()
        .chain(bundle.pages.iter().flat_map(|page| page.findings.iter()))
        .map(FindingFingerprint::from_finding)
        .collect()
}

/// pHash du finding : la cible axe est le plus souvent `#id`, alors que le
/// plugin note `img#id` ou un chemin qui se termine par `tag#id` ; un id étant
/// unique dans la page, on relie aussi les deux. Les autres cibles axe (classes,
/// `:nth-child`) ne se relient que si elles sont identiques au sélecteur du plugin.
fn phash_de(hashes: &HashMap<(String, String), u64>, url: &str, cible: &str) -> Option<u64> {
    let cible = espaces_css(cible);
    if let Some(hash) = hashes.get(&(url.to_owned(), cible.clone())) {
        return Some(*hash);
    }
    let est_id = cible.starts_with('#') && !cible.contains([' ', '>', '.', '[', ':', '|']);
    est_id
        .then(|| {
            hashes.iter().find_map(|((page, selecteur), hash)| {
                let dernier = selecteur.rsplit(" > ").next().unwrap_or(selecteur);
                (page == url && dernier.ends_with(&cible)).then_some(*hash)
            })
        })
        .flatten()
}

/// pHash des images d'un finding : sa cible et les sélecteurs de ses nœuds
/// (`Finding::cibles_noeuds`, que seul le réaudit lit).
fn phashes_de(hashes: &HashMap<(String, String), u64>, finding: &Finding) -> Vec<u64> {
    std::iter::once(&finding.target)
        .chain(&finding.cibles_noeuds)
        .filter_map(|cible| phash_de(hashes, &finding.url, cible))
        .collect()
}

fn apparier_par_selecteur(
    initial: &AuditBundle,
    courant: &mut AuditBundle,
) -> HashMap<String, String> {
    let hash_initial = phash_par_cible(initial);
    let hash_courant = phash_par_cible(courant);
    let exacts = empreintes(courant);
    let orphelins: Vec<&Finding> = findings(initial)
        .filter(|f| !exacts.contains(&FindingFingerprint::from_finding(f)))
        .collect();
    let deja_presents = empreintes(initial);
    let mut paires = Vec::new();
    for (i, finding) in findings(courant).enumerate() {
        if deja_presents.contains(&FindingFingerprint::from_finding(finding)) {
            continue;
        }
        let selecteur = normaliser_cible(&finding.target);
        let empreinte = FindingFingerprint::from_finding(finding);
        for (j, precedent) in orphelins.iter().enumerate() {
            if precedent.rule == finding.rule
                && precedent.criterion_id == finding.criterion_id
                && precedent.url == finding.url
                && precedent.component_path == finding.component_path
                && normaliser_cible(&precedent.target) == selecteur
                && phash_compatible(&hash_initial, &hash_courant, precedent, finding)
            {
                let initiale = FindingFingerprint::from_finding(precedent);
                paires.push((empreinte.clone(), initiale, i, j));
            }
        }
    }
    paires.sort();
    // Une identité initiale ne sert qu'une fois : deux frères courants alignés sur
    // la même cible fusionneraient en une seule clé.
    let (mut pris_courants, mut pris_initiaux) = (HashSet::new(), HashSet::new());
    let mut choisies = HashMap::new();
    for (_, initiale, i, j) in paires {
        if pris_courants.contains(&i) || pris_initiaux.contains(&initiale) {
            continue;
        }
        pris_courants.insert(i);
        pris_initiaux.insert(initiale);
        choisies.insert(i, j);
    }
    let mut renommes = HashMap::new();
    for (i, finding) in findings_mut(courant).enumerate() {
        if let Some(j) = choisies.get(&i) {
            let cible_courante =
                std::mem::replace(&mut finding.target, orphelins[*j].target.clone());
            renommes.insert(FindingFingerprint::from_finding(finding), cible_courante);
        }
    }
    renommes
}

fn phash_compatible(
    initial: &HashMap<(String, String), u64>,
    courant: &HashMap<(String, String), u64>,
    precedent: &Finding,
    finding: &Finding,
) -> bool {
    let precedents = phashes_de(initial, precedent);
    let courants = phashes_de(courant, finding);
    precedents.is_empty()
        || courants.is_empty()
        || precedents.iter().any(|a| {
            courants
                .iter()
                .any(|b| phash::distance(*a, *b) <= phash::DISTANCE_MAX_REPETITION)
        })
}

pub(crate) fn findings(bundle: &AuditBundle) -> impl Iterator<Item = &Finding> {
    bundle
        .findings
        .iter()
        .chain(bundle.pages.iter().flat_map(|page| page.findings.iter()))
}

fn findings_mut(bundle: &mut AuditBundle) -> impl Iterator<Item = &mut Finding> {
    bundle.findings.iter_mut().chain(
        bundle
            .pages
            .iter_mut()
            .flat_map(|page| page.findings.iter_mut()),
    )
}

/// Apparie un finding d'image du réaudit à un finding de l'audit initial sans
/// homologue exact quand ils partagent règle, critère, page et composant et que
/// les pHash des deux audits sont à une distance de Hamming
/// ≤ [`phash::DISTANCE_MAX_REPETITION`] (le seuil du dédoublonnage des images).
/// Chaque finding initial sert une seule fois, au plus proche d'abord : les
/// paires sont prises par distance croissante, départagées par empreinte, donc
/// indépendamment de l'ordre des findings.
///
/// Le finding apparié reprend la cible initiale, ce qui laisse `compare` et le
/// taux d'appariement inchangés. Sans pHash des deux côtés, rien ne bouge.
/// Renvoie empreinte du finding réécrit → cible du réaudit, pour le rapport.
fn apparier_par_phash(initial: &AuditBundle, courant: &mut AuditBundle) -> HashMap<String, String> {
    let hash_initial = phash_par_cible(initial);
    let hash_courant = phash_par_cible(courant);
    let mut renommes = HashMap::new();
    if hash_initial.is_empty() || hash_courant.is_empty() {
        return renommes;
    }
    let exacts = empreintes(courant);
    let orphelins: Vec<(&Finding, Vec<u64>)> = findings(initial)
        .filter(|f| !exacts.contains(&FindingFingerprint::from_finding(f)))
        .map(|f| (f, phashes_de(&hash_initial, f)))
        .filter(|(_, hashes)| !hashes.is_empty())
        .collect();
    let deja_presents = empreintes(initial);
    // (distance, empreinte courante, empreinte initiale, rang courant, rang initial)
    let mut paires = Vec::new();
    for (i, finding) in findings(courant).enumerate() {
        let empreinte = FindingFingerprint::from_finding(finding);
        if deja_presents.contains(&empreinte) {
            continue;
        }
        let hashes = phashes_de(&hash_courant, finding);
        if hashes.is_empty() {
            continue;
        }
        for (j, (precedent, hashes_initiaux)) in orphelins.iter().enumerate() {
            if precedent.rule != finding.rule
                || precedent.criterion_id != finding.criterion_id
                || precedent.url != finding.url
                || precedent.component_path != finding.component_path
            {
                continue;
            }
            // Un finding peut couvrir plusieurs images : la plus proche décide.
            let plus_proche = hashes_initiaux
                .iter()
                .flat_map(|a| hashes.iter().map(move |b| phash::distance(*a, *b)))
                .min();
            if let Some(distance) = plus_proche.filter(|d| *d <= phash::DISTANCE_MAX_REPETITION) {
                let initiale = FindingFingerprint::from_finding(precedent);
                paires.push((distance, empreinte.clone(), initiale, i, j));
            }
        }
    }
    paires.sort();
    let (mut pris_courants, mut pris_initiaux) = (HashSet::new(), HashSet::new());
    let mut choisies = HashMap::new();
    for (_, _, _, i, j) in paires {
        if pris_courants.contains(&i) || pris_initiaux.contains(&j) {
            continue;
        }
        pris_courants.insert(i);
        pris_initiaux.insert(j);
        choisies.insert(i, j);
    }
    for (i, finding) in findings_mut(courant).enumerate() {
        if let Some(j) = choisies.get(&i) {
            let ancienne = std::mem::replace(&mut finding.target, orphelins[*j].0.target.clone());
            renommes.insert(FindingFingerprint::from_finding(finding), ancienne);
        }
    }
    renommes
}

fn cles(bundle: &AuditBundle) -> HashSet<String> {
    bundle
        .findings
        .iter()
        .chain(bundle.pages.iter().flat_map(|page| page.findings.iter()))
        .map(cle_reeaudit)
        .collect()
}

fn cle_reeaudit(finding: &Finding) -> String {
    // Les findings appariés sont alignés plus haut; les cibles brutes distinguent les frères.
    FindingFingerprint::from_finding(finding)
}

/// Les seuls blancs CSS : U+00A0 peut faire partie d'un identifiant.
const BLANCS_CSS: [char; 5] = [' ', '\t', '\n', '\x0c', '\r'];

/// Clé d'identité des preuves pHash : espaces seulement, les frères `:nth-child`
/// gardent chacun leur empreinte.
fn espaces_css(cible: &str) -> String {
    if cible.contains(['[', ']', '\'', '"', '\\']) {
        return cible.to_owned();
    }
    cible
        .split(BLANCS_CSS)
        .filter(|morceau| !morceau.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Normalise les espaces, l'ordre des classes et les index numériques `:nth-child`.
/// Les sélecteurs avec attributs ou échappements restent inchangés pour éviter de
/// modifier leurs valeurs ou leur syntaxe; shortcut: les normaliser nécessiterait
/// un parseur CSS.
pub fn normaliser_cible(cible: &str) -> String {
    if cible.contains(['[', ']', '\'', '"', '\\']) {
        return cible.to_owned();
    }
    let mut cible = cible.to_owned();
    let mut depuis = 0;
    while let Some(trouve) = cible[depuis..].find(":nth-child(") {
        let start = depuis + trouve;
        let Some(end) = cible[start..].find(')').map(|end| start + end) else {
            break;
        };
        let index = &cible[start + ":nth-child(".len()..end];
        if !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit()) {
            cible.replace_range(start..=end, "");
            depuis = start;
        } else {
            // `:nth-child(odd)` reste tel quel ; la suite est examinée.
            depuis = end + 1;
        }
    }
    let mut espacee = String::with_capacity(cible.len());
    for caractere in cible.chars() {
        if matches!(caractere, '>' | '+' | '~' | ',') {
            while espacee.ends_with(' ') {
                espacee.pop();
            }
            espacee.push(' ');
            espacee.push(caractere);
            espacee.push(' ');
        } else {
            espacee.push(caractere);
        }
    }
    espacee
        .split(BLANCS_CSS)
        .filter(|morceau| !morceau.is_empty())
        .map(normaliser_classes)
        .collect::<Vec<_>>()
        .join(" ")
}

// L'ordre des classes dans un sélecteur CSS ne change pas l'élément ciblé.
fn normaliser_classes(compound: &str) -> String {
    // Un identifiant non ASCII serait coupé par le balayage octet par octet.
    if compound.contains(['(', ')']) || !compound.is_ascii() {
        return compound.to_owned();
    }
    let mut autre = String::with_capacity(compound.len());
    let mut classes = Vec::new();
    let mut debut = 0;
    let bytes = compound.as_bytes();
    while debut < bytes.len() {
        if bytes[debut] == b'.'
            && bytes
                .get(debut + 1)
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        {
            let fin = (debut + 1..bytes.len())
                .find(|index| {
                    !(bytes[*index].is_ascii_alphanumeric() || matches!(bytes[*index], b'_' | b'-'))
                })
                .unwrap_or(bytes.len());
            classes.push(&compound[debut..fin]);
            debut = fin;
        } else {
            let Some(caractere) = compound[debut..].chars().next() else {
                break;
            };
            autre.push(caractere);
            debut += caractere.len_utf8();
        }
    }
    // Les classes générées changent à chaque build : on les écarte, sauf si elles
    // sont la seule trace du composé (un `.css-abc` nu deviendrait vide et
    // s'apparierait à n'importe quel autre).
    let stables: Vec<&str> = classes
        .iter()
        .copied()
        .filter(|classe| !est_classe_generee(&classe[1..]))
        .collect();
    if !stables.is_empty() || !autre.is_empty() {
        classes = stables;
    }
    classes.sort_unstable();
    autre.push_str(&classes.concat());
    autre
}

/// Classes produites par un outil de build (CSS modules `Bouton_primaire__x3Yz9`,
/// emotion `css-1a2b3c`, styled-components `sc-bdfBwQ`, JSS `jss42`). Un suffixe
/// `__mot` tout en minuscules sans chiffre reste du BEM (`card__title`).
/// shortcut: heuristique de nommage, à remplacer par la liste des classes
/// réellement émises si un faux appariement est mesuré sur audits réels.
fn est_classe_generee(nom: &str) -> bool {
    let apres = |prefixe: &str| {
        nom.strip_prefix(prefixe).is_some_and(|reste| {
            reste.len() >= 5 && reste.bytes().all(|b| b.is_ascii_alphanumeric())
        })
    };
    if apres("css-") || apres("sc-") || apres("emotion-") {
        return true;
    }
    if nom
        .strip_prefix("jss")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        return true;
    }
    nom.rsplit_once("__").is_some_and(|(avant, hash)| {
        !avant.is_empty()
            && hash.len() >= 5
            && hash.bytes().all(|b| b.is_ascii_alphanumeric())
            && (hash.bytes().any(|b| b.is_ascii_digit())
                || hash.bytes().any(|b| b.is_ascii_uppercase()))
    })
}

fn pourcentage(partie: usize, total: usize) -> Option<f64> {
    (total > 0).then(|| 100.0 * partie as f64 / total as f64)
}

fn taux_conformite(bundle: &AuditBundle) -> Option<f64> {
    let resume = &bundle.summary;
    pourcentage(resume.passed, resume.passed + resume.failed)
}

/// Critères de l'audit, avec leur page (`transverses` pour un critère de site).
fn criteres(bundle: &AuditBundle) -> impl Iterator<Item = (&str, &CriterionResult)> {
    bundle
        .pages
        .iter()
        .flat_map(|page| page.criteria.iter().map(|c| (page.url.as_str(), c)))
        .chain(
            bundle
                .site_criteria
                .iter()
                .map(|c| (TRANSVERSE_PAGE_URL, c)),
        )
}

fn decisions_proposees(initial: &AuditBundle, courant: &AuditBundle) -> Vec<DecisionProposee> {
    let statuts: BTreeMap<(&str, &str), &CriterionStatus> = criteres(courant)
        .map(|(page, c)| ((page, c.criterion_id.as_str()), &c.status))
        .collect();
    criteres(initial)
        .filter_map(|(page, c)| {
            let decision = c.verified_status.clone()?;
            // Un verdict machine qui a bougé invalide la décision : on ne la
            // propose pas, le relecteur doit réexaminer le critère.
            (statuts.get(&(page, c.criterion_id.as_str())).copied() == Some(&c.status)).then(|| {
                let evenement = c.review_events.last();
                DecisionProposee {
                    page: page.to_owned(),
                    critere: c.criterion_id.clone(),
                    statut: decision,
                    auteur: evenement.map(|e| e.author.clone()),
                    raison: evenement.map(|e| e.reason.clone()),
                }
            })
        })
        .collect()
}

fn format_taux(taux: Option<f64>) -> String {
    taux.map_or_else(|| "n/d".to_owned(), |t| format!("{t:.1} %"))
}

/// Rapport de réaudit en Markdown.
#[must_use]
pub fn render_markdown(r: &Reaudit) -> String {
    let mut out = format!(
        "# Rapport de réaudit\n\nAudit initial : `{}` — réaudit : `{}`\n\n\
         ## Évolution du taux de conformité\n\n\
         - Audit initial : {}\n- Réaudit : {}\n\n\
         ## Appariement\n\n{} élément(s) apparié(s) sur {} ({}).\n",
        r.audit_initial,
        r.reaudit,
        format_taux(r.taux_conformite_initial_percent),
        format_taux(r.taux_conformite_reaudit_percent),
        r.apparies,
        r.total_cles,
        format_taux(r.taux_appariement_percent),
    );
    tableau(&mut out, "Par critère", "Critère", &r.par_critere);
    tableau(
        &mut out,
        "Par page (et éléments transverses)",
        "Page",
        &r.par_page,
    );
    out.push_str("\n## Décisions proposées\n\n");
    if r.decisions_proposees.is_empty() {
        out.push_str("Aucune décision humaine à reprendre.\n");
    }
    for d in &r.decisions_proposees {
        out.push_str(&format!(
            "- {} — critère {} : {:?} (proposé, à confirmer par le relecteur{})\n",
            d.page,
            d.critere,
            d.statut,
            d.auteur
                .as_ref()
                .map_or_else(String::new, |a| format!(" ; décision initiale de {a}")),
        ));
    }
    out
}

fn tableau(out: &mut String, titre: &str, colonne: &str, lignes: &BTreeMap<String, Compteurs>) {
    out.push_str(&format!(
        "\n## {titre}\n\n| {colonne} | Corrigées | Toujours présentes | Régressées | Nouvelles |\n|---|---|---|---|---|\n"
    ));
    for (cle, c) in lignes {
        out.push_str(&format!(
            "| {cle} | {} | {} | {} | {} |\n",
            c.corrigees, c.toujours_presentes, c.regressees, c.nouvelles
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::ReviewEvent;

    fn finding(criterion: &str, url: &str, target: &str, status: CriterionStatus) -> Finding {
        let mut f = Finding::new(format!("{criterion}-{target}"));
        f.rule = "image-alt".into();
        f.criterion_id = Some(criterion.parse().unwrap());
        f.url = url.into();
        f.target = target.into();
        f.status = status;
        f
    }

    fn bundle(id: &str, findings: Vec<Finding>) -> AuditBundle {
        let mut b = AuditBundle::new(id, "https://example.test", Default::default());
        b.findings = findings;
        b
    }

    const A: &str = "https://example.test/a";

    #[test]
    fn classe_corrigee_presente_regressee_et_nouvelle() {
        use CriterionStatus::{Fail, Pass};
        let initial = bundle(
            "i",
            vec![
                finding("1.1", A, "#corrigee", Fail),
                finding("1.1", A, "#presente", Fail),
                finding("3.2", A, "#regressee", Pass),
            ],
        );
        let courant = bundle(
            "r",
            vec![
                finding("1.1", A, "#presente", Fail),
                finding("3.2", A, "#regressee", Fail),
                finding("8.5", TRANSVERSE_PAGE_URL, "#nouvelle", Fail),
            ],
        );

        let r = reaudit(&initial, &courant);

        let sort_de = |cible: &str| {
            r.elements
                .iter()
                .find(|e| e.cible == cible)
                .unwrap()
                .evolution
        };
        assert_eq!(sort_de("#corrigee"), Evolution::Corrigee);
        assert_eq!(sort_de("#presente"), Evolution::ToujoursPresente);
        assert_eq!(sort_de("#regressee"), Evolution::Regressee);
        assert_eq!(sort_de("#nouvelle"), Evolution::Nouvelle);
        assert_eq!(r.par_critere["1.1"].corrigees, 1);
        assert_eq!(r.par_critere["1.1"].toujours_presentes, 1);
        assert_eq!(r.par_page[TRANSVERSE_PAGE_URL].nouvelles, 1);
    }

    #[test]
    fn taux_d_appariement_sur_l_union_des_cles() {
        use CriterionStatus::Fail;
        let initial = bundle(
            "i",
            vec![finding("1.1", A, "#x", Fail), finding("1.1", A, "#y", Fail)],
        );
        let courant = bundle(
            "r",
            vec![finding("1.1", A, "#x", Fail), finding("1.1", A, "#z", Fail)],
        );
        let r = reaudit(&initial, &courant);
        assert_eq!((r.apparies, r.total_cles), (1, 3));
        assert!((r.taux_appariement_percent.unwrap() - 100.0 / 3.0).abs() < 1e-9);
        assert_eq!(
            reaudit(&bundle("a", vec![]), &bundle("b", vec![])).taux_appariement_percent,
            None
        );
    }

    #[test]
    fn le_taux_d_appariement_distingue_les_freres_nth_child() {
        use CriterionStatus::Fail;
        let initial = bundle(
            "i",
            vec![
                finding("1.1", A, "li:nth-child(2)", Fail),
                finding("1.1", A, "li:nth-child(3)", Fail),
            ],
        );
        let courant = bundle("r", vec![finding("1.1", A, "li:nth-child(3)", Fail)]);

        let result = reaudit(&initial, &courant);

        assert_eq!((result.apparies, result.total_cles), (1, 2));
    }

    #[test]
    fn un_finding_reformule_par_classes_et_nth_child_reste_present() {
        use CriterionStatus::Fail;
        let initial = bundle(
            "i",
            vec![finding(
                "1.1",
                A,
                "div.card.promo:nth-child(2)   > img#logo",
                Fail,
            )],
        );
        let courant = bundle(
            "r",
            vec![finding(
                "1.1",
                A,
                "div.promo.card:nth-child(9) > img#logo",
                Fail,
            )],
        );

        let result = reaudit(&initial, &courant);

        assert_eq!((result.apparies, result.total_cles), (1, 1));
        assert_eq!(result.elements.len(), 1);
        assert_eq!(result.elements[0].evolution, Evolution::ToujoursPresente);
        assert_eq!(
            result.elements[0].cible,
            "div.promo.card:nth-child(9) > img#logo"
        );
    }

    #[test]
    fn normalisation_ne_change_pas_les_valeurs_d_attributs() {
        use CriterionStatus::Fail;
        let initial = bundle("i", vec![finding("1.1", A, "img[alt=\"a  b\"]", Fail)]);
        let courant = bundle("r", vec![finding("1.1", A, "img[alt=\"a b\"]", Fail)]);

        let result = reaudit(&initial, &courant);

        assert_eq!((result.apparies, result.total_cles), (0, 2));
    }

    #[test]
    fn un_finding_conforme_et_inchange_n_est_pas_compte_comme_present() {
        use CriterionStatus::Pass;
        let b = bundle("i", vec![finding("1.1", A, "#ok", Pass)]);
        assert!(reaudit(&b, &b.clone()).elements.is_empty());
    }

    fn avec_critere(
        mut b: AuditBundle,
        statut: CriterionStatus,
        decision: Option<CriterionStatus>,
    ) -> AuditBundle {
        let mut c: CriterionResult = serde_json::from_value(serde_json::json!({
            "criterion_id": "1.1", "title": "t", "classification": "Deterministe",
            "status": "fail", "violations": [], "confidence": null,
            "justification": null, "source": "test"
        }))
        .unwrap();
        c.status = statut;
        c.verified_status = decision.clone();
        if let Some(status) = decision {
            c.review_events.push(ReviewEvent {
                status,
                author: "Camille".into(),
                reviewed_at: "2026-01-01T00:00:00Z".into(),
                reason: "vérifié".into(),
                evidence: vec![],
                qualification: None,
            });
        }
        let mut page = rgaa_core::PageAudit {
            page_id: "p".into(),
            url: A.into(),
            title: None,
            criteria: vec![c],
            findings: vec![],
            errors: vec![],
            completed: true,
            duration_ms: 0,
        };
        page.url = A.into();
        b.pages.push(page);
        b
    }

    #[test]
    fn la_decision_humaine_est_proposee_seulement_si_le_verdict_machine_est_inchange() {
        use CriterionStatus::{Fail, NotApplicable, Pass};
        let initial = avec_critere(bundle("i", vec![]), Fail, Some(NotApplicable));

        let inchange = reaudit(&initial, &avec_critere(bundle("r", vec![]), Fail, None));
        assert_eq!(inchange.decisions_proposees.len(), 1);
        assert_eq!(inchange.decisions_proposees[0].statut, NotApplicable);
        assert_eq!(
            inchange.decisions_proposees[0].auteur.as_deref(),
            Some("Camille")
        );

        let change = reaudit(&initial, &avec_critere(bundle("r", vec![]), Pass, None));
        assert!(change.decisions_proposees.is_empty());
    }

    #[test]
    fn le_rapport_markdown_porte_les_taux_et_la_proposition() {
        use CriterionStatus::{Fail, NotApplicable};
        let initial = avec_critere(
            bundle("i", vec![finding("1.1", A, "#x", Fail)]),
            Fail,
            Some(NotApplicable),
        );
        let courant = avec_critere(bundle("r", vec![finding("1.1", A, "#x", Fail)]), Fail, None);
        let texte = render_markdown(&reaudit(&initial, &courant));
        assert!(texte.contains("100.0 %"), "{texte}");
        assert!(texte.contains("| 1.1 | 0 | 1 | 0 | 0 |"), "{texte}");
        assert!(texte.contains("à confirmer par le relecteur"), "{texte}");
    }

    fn preuve_image(page: &str, selecteur: &str, hash: u64) -> serde_json::Value {
        serde_json::json!({
            "plugin": "images",
            "page_url": page,
            "mesures": {"selecteur": selecteur, "p_hash": format!("{hash:016x}")},
        })
    }

    fn avec_images(mut b: AuditBundle, images: &[(&str, u64)]) -> AuditBundle {
        b.preuves_plugins = images
            .iter()
            .map(|(selecteur, hash)| preuve_image(A, selecteur, *hash))
            .collect();
        b
    }

    #[test]
    fn image_identique_deplacee_reste_toujours_presente() {
        use CriterionStatus::Fail;
        let initial = avec_images(
            bundle("i", vec![finding("1.1", A, "#logo", Fail)]),
            &[("#logo", 0)],
        );
        let courant = avec_images(
            bundle("r", vec![finding("1.1", A, ".entete img", Fail)]),
            &[(".entete img", 0)],
        );

        let r = reaudit(&initial, &courant);

        assert_eq!(r.elements.len(), 1);
        assert_eq!(r.elements[0].evolution, Evolution::ToujoursPresente);
        assert_eq!(r.elements[0].cible, ".entete img");
        assert_eq!((r.apparies, r.total_cles), (1, 1));
    }

    #[test]
    fn image_differente_est_corrigee_et_nouvelle() {
        use CriterionStatus::Fail;
        let initial = avec_images(
            bundle("i", vec![finding("1.1", A, "img:nth-child(2)", Fail)]),
            &[("img:nth-child(2)", 0)],
        );
        // 7 bits d'écart : au-delà du seuil.
        let courant = avec_images(
            bundle("r", vec![finding("1.1", A, "img:nth-child(3)", Fail)]),
            &[("img:nth-child(3)", 0b111_1111)],
        );

        let r = reaudit(&initial, &courant);

        let sorts: Vec<_> = r.elements.iter().map(|e| e.evolution).collect();
        assert!(sorts.contains(&Evolution::Corrigee) && sorts.contains(&Evolution::Nouvelle));
        assert_eq!((r.apparies, r.total_cles), (0, 2));
    }

    #[test]
    fn l_image_la_plus_proche_l_emporte_quel_que_soit_l_ordre() {
        use CriterionStatus::Fail;
        let initial = || {
            avec_images(
                bundle("i", vec![finding("1.1", A, "img.a.b:nth-child(1)", Fail)]),
                &[("img.a.b:nth-child(1)", 0)],
            )
        };
        let proche = "img.b.a:nth-child(2)";
        let identique = "img.a.b:nth-child(3)";
        for ordre in [[proche, identique], [identique, proche]] {
            let courant = avec_images(
                bundle(
                    "r",
                    ordre.iter().map(|c| finding("1.1", A, c, Fail)).collect(),
                ),
                &[(proche, 0b11_1111), (identique, 0)],
            );

            let r = reaudit(&initial(), &courant);

            let sort_de = |cible: &str| {
                r.elements
                    .iter()
                    .find(|e| e.cible == cible)
                    .unwrap()
                    .evolution
            };
            assert_eq!(sort_de(identique), Evolution::ToujoursPresente);
            assert_eq!(sort_de(proche), Evolution::Nouvelle);
        }
    }

    #[test]
    fn deux_freres_alignes_sur_une_meme_identite_initiale_restent_distincts() {
        use CriterionStatus::Fail;
        let mut doublon = finding("1.1", A, "img.a.b", Fail);
        doublon.id = "autre".into();
        let initial = bundle("i", vec![finding("1.1", A, "img.a.b", Fail), doublon]);
        let courant = bundle(
            "r",
            vec![
                finding("1.1", A, "img.b.a:nth-child(2)", Fail),
                finding("1.1", A, "img.a.b:nth-child(3)", Fail),
            ],
        );

        let r = reaudit(&initial, &courant);

        for cible in ["img.a.b:nth-child(3)", "img.b.a:nth-child(2)"] {
            assert!(r.elements.iter().any(|e| e.cible == cible), "{cible}");
        }
        // Une seule identité initiale : un seul frère l'occupe, l'autre reste distinct.
        assert_eq!((r.apparies, r.total_cles), (1, 2));
    }

    #[test]
    fn les_images_freres_gardent_chacune_leur_phash() {
        use CriterionStatus::Fail;
        let initial = avec_images(
            bundle("i", vec![finding("1.1", A, "img:nth-child(1)", Fail)]),
            &[("img:nth-child(1)", 0), ("img:nth-child(2)", 0b111_1111)],
        );
        let courant = avec_images(
            bundle("r", vec![finding("1.1", A, "img:nth-child(3)", Fail)]),
            &[("img:nth-child(3)", 0b111_1111)],
        );

        let r = reaudit(&initial, &courant);

        assert_eq!((r.apparies, r.total_cles), (0, 2));
    }

    #[test]
    fn normalisation_des_selecteurs_cas_limites() {
        assert_eq!(
            normaliser_cible("li:nth-child(odd) > img:nth-child(2)"),
            normaliser_cible("li:nth-child(odd) > img:nth-child(3)")
        );
        assert_eq!(
            normaliser_cible("li:nth-child(odd) > img"),
            "li:nth-child(odd) > img"
        );
        assert_ne!(
            normaliser_cible("div.foo\u{a0}bar"),
            normaliser_cible("div.foo bar")
        );
        assert_ne!(normaliser_cible(".aé.b"), normaliser_cible(".a.bé"));
    }

    #[test]
    fn les_classes_generees_ne_comptent_pas_dans_l_appariement() {
        assert_eq!(
            normaliser_cible("div.Carte_titre__x3Yz9.promo > img.css-1a2b3c"),
            normaliser_cible("div.Carte_titre__q7Lm2.promo > img.css-9z8y7x")
        );
        // BEM : le suffixe est un mot, pas un hash.
        assert_ne!(
            normaliser_cible("div.card__title"),
            normaliser_cible("div.card__image")
        );
        // Une classe générée seule est conservée : sinon deux cibles distinctes se confondraient.
        assert_ne!(
            normaliser_cible(".css-1a2b3c"),
            normaliser_cible(".css-9z8y7x")
        );
        // Les classes stables restent discriminantes.
        assert_ne!(
            normaliser_cible("div.promo.css-1a2b3c"),
            normaliser_cible("div.autre.css-1a2b3c")
        );
    }

    #[test]
    fn un_finding_dont_les_classes_generees_changent_reste_present() {
        use CriterionStatus::Fail;
        let initial = bundle("i", vec![finding("1.1", A, "img.Carte_logo__x3Yz9", Fail)]);
        let courant = bundle("r", vec![finding("1.1", A, "img.Carte_logo__q7Lm2", Fail)]);

        let result = reaudit(&initial, &courant);

        assert_eq!((result.apparies, result.total_cles), (1, 1));
        assert_eq!(result.elements[0].evolution, Evolution::ToujoursPresente);
    }

    #[test]
    fn sans_phash_des_deux_cotes_l_appariement_est_inchange() {
        use CriterionStatus::Fail;
        let sans = |id| bundle(id, vec![finding("1.1", A, "#logo", Fail)]);
        let avec = |id, selecteur| {
            avec_images(
                bundle(id, vec![finding("1.1", A, selecteur, Fail)]),
                &[(selecteur, 0)],
            )
        };
        let mut sans_hash = avec("i", "#logo");
        sans_hash.preuves_plugins[0]["mesures"]
            .as_object_mut()
            .unwrap()
            .remove("p_hash");

        for (initial, courant) in [
            (sans("i"), avec("r", ".autre")),
            (
                avec("i", "#logo"),
                bundle("r", vec![finding("1.1", A, ".autre", Fail)]),
            ),
            (sans_hash, avec("r", ".autre")),
        ] {
            let r = reaudit(&initial, &courant);
            assert_eq!((r.apparies, r.total_cles), (0, 2));
            assert_eq!(r.par_critere["1.1"].toujours_presentes, 0);
        }
    }

    #[test]
    fn le_phash_n_apparie_pas_d_une_page_a_l_autre() {
        use CriterionStatus::Fail;
        let ailleurs = "https://example.test/b";
        let initial = avec_images(
            bundle("i", vec![finding("1.1", A, "#logo", Fail)]),
            &[("#logo", 0)],
        );
        let mut courant = bundle("r", vec![finding("1.1", ailleurs, "#logo2", Fail)]);
        courant.preuves_plugins = vec![preuve_image(ailleurs, "#logo2", 0)];

        assert_eq!(reaudit(&initial, &courant).apparies, 0);
    }

    #[test]
    fn la_cible_axe_en_id_est_reliee_au_selecteur_du_plugin() {
        use CriterionStatus::Fail;
        let initial = avec_images(
            bundle("i", vec![finding("1.1", A, "#logo", Fail)]),
            &[("div#entete > img#logo", 0)],
        );
        let courant = avec_images(
            bundle("r", vec![finding("1.1", A, "#logo-neuf", Fail)]),
            &[("img#logo-neuf", 0b1)],
        );

        let r = reaudit(&initial, &courant);

        assert_eq!(r.elements.len(), 1);
        assert_eq!(r.elements[0].evolution, Evolution::ToujoursPresente);
        assert_eq!(r.elements[0].cible, "#logo-neuf");
    }
    /// Audit tel que le produisent la CLI et le MCP : un `AuditResult` converti
    /// par `AuditBundle::try_from`, avec une violation `image-alt` par image.
    fn bundle_de_production(id: &str, images: &[(&str, u64)]) -> AuditBundle {
        let violation = |selecteur: &str| {
            serde_json::json!({
                "rule_id": "image-alt", "impact": "critical", "description": "alt manquant",
                "nodes_affected": 1, "targets": [{"selector": selecteur}],
            })
        };
        let resultat: rgaa_core::AuditResult = serde_json::from_value(serde_json::json!({
            "audit_id": id, "url": A,
            "pages": [{
                "url": A, "title": null, "compliance_rate": 0.0, "crawl_depth": 0,
                "criteria": [{
                    "criterion_id": "1.1", "title": "t", "classification": "Deterministe",
                    "status": "fail", "confidence": null, "justification": null, "source": "axe",
                    "violations": images.iter().map(|(s, _)| violation(s)).collect::<Vec<_>>(),
                }],
            }],
            "site_criteria": [], "total_criteria": 106, "passed": 0, "failed": 1, "na": 0,
            "overall_compliance": 0.0, "taux_global": 0.0, "coverage_percent": 100.0,
            "automatic_verdict_coverage_percent": 0.0, "test_evidence_coverage_percent": 0.0,
            "verified_compliance_percent": 0.0, "etat_conformite": "non_conforme",
            "duration_ms": 1, "audit_complete": true, "audit_type": "complet",
            "domain_observations": [],
            "preuves_plugins": images.iter().map(|(s, h)| preuve_image(A, s, *h)).collect::<Vec<_>>(),
        }))
        .unwrap();
        AuditBundle::try_from(resultat).unwrap()
    }

    #[test]
    fn un_audit_converti_comme_en_production_garde_ses_totaux_et_expose_les_phash() {
        let initial = bundle_de_production("i", &[("#logo", 0), ("#banniere", 0xff00)]);
        let courant = bundle_de_production("r", &[(".entete img", 0b1), ("#banniere", 0xff00)]);

        // Un finding par violation, cible de repli : les totaux ne bougent pas.
        assert_eq!(courant.findings.len(), 2);
        assert!(courant.findings[0]
            .target
            .starts_with("[data-rgaa-criterion"));
        // Les sélecteurs des nœuds permettent pourtant de retrouver chaque pHash.
        let hashes = phash_par_cible(&courant);
        let trouves: Vec<_> = courant
            .findings
            .iter()
            .map(|f| phashes_de(&hashes, f))
            .collect();
        assert_eq!(trouves, [vec![0b1], vec![0xff00]]);

        let r = reaudit(&initial, &courant);
        assert_eq!(r.par_critere["1.1"].toujours_presentes, 2);
    }

    #[test]
    fn le_phash_d_un_finding_multi_noeuds_apparie_sur_l_image_la_plus_proche() {
        use CriterionStatus::Fail;
        let avec_noeuds = |critere, cible: &str, noeuds: &[&str]| {
            let mut f = finding(critere, A, cible, Fail);
            f.cibles_noeuds = noeuds.iter().map(|s| (*s).to_owned()).collect();
            f
        };
        let initial = avec_images(
            bundle("i", vec![avec_noeuds("1.1", "[repli-i]", &["#a", "#b"])]),
            &[("#a", 0xf0f0), ("#b", 0)],
        );
        let courant = avec_images(
            bundle("r", vec![avec_noeuds("1.1", "[repli-r]", &[".x", ".y"])]),
            &[(".x", 0xffff_0000), (".y", 0b11)],
        );

        let r = reaudit(&initial, &courant);

        assert_eq!(r.elements.len(), 1);
        assert_eq!(r.elements[0].evolution, Evolution::ToujoursPresente);
        assert_eq!(r.elements[0].cible, "[repli-r]");
    }

    #[test]
    fn un_finding_apparie_devenu_conforme_montre_la_cible_actuelle() {
        use CriterionStatus::{Fail, Pass};
        let initial = avec_images(
            bundle("i", vec![finding("1.1", A, "#logo", Fail)]),
            &[("#logo", 0)],
        );
        let courant = avec_images(
            bundle("r", vec![finding("1.1", A, ".entete img", Pass)]),
            &[(".entete img", 0b1)],
        );

        let r = reaudit(&initial, &courant);

        assert_eq!(r.elements.len(), 1);
        assert_eq!(r.elements[0].evolution, Evolution::Corrigee);
        assert_eq!(r.elements[0].cible, ".entete img");
    }

    #[test]
    fn la_paire_la_plus_proche_gagne_quel_que_soit_l_ordre() {
        use CriterionStatus::Fail;
        let initial = avec_images(
            bundle("i", vec![finding("1.1", A, "#old", Fail)]),
            &[("#old", 0x100)],
        );
        let images = [("#near", 0x11f), ("#same", 0x100)];
        for ordre in [[0, 1], [1, 0]] {
            let courant = avec_images(
                bundle(
                    "r",
                    ordre.map(|i| finding("1.1", A, images[i].0, Fail)).to_vec(),
                ),
                &images,
            );

            let r = reaudit(&initial, &courant);

            let sort_de = |cible: &str| {
                r.elements
                    .iter()
                    .find(|e| e.cible == cible)
                    .unwrap()
                    .evolution
            };
            assert_eq!(sort_de("#same"), Evolution::ToujoursPresente, "{ordre:?}");
            assert_eq!(sort_de("#near"), Evolution::Nouvelle, "{ordre:?}");
            assert_eq!(r.apparies, 1);
        }
    }

    #[test]
    fn la_cible_restauree_depend_de_l_identite_complete_du_finding() {
        use CriterionStatus::Fail;
        // 1.1 change de sélecteur ; 1.2, sur la même cible initiale, reste exact.
        let initial = avec_images(
            bundle(
                "i",
                vec![
                    finding("1.1", A, "#old", Fail),
                    finding("1.2", A, "#old", Fail),
                ],
            ),
            &[("#old", 0)],
        );
        let courant = avec_images(
            bundle(
                "r",
                vec![
                    finding("1.1", A, "#new", Fail),
                    finding("1.2", A, "#old", Fail),
                ],
            ),
            &[("#new", 0b1), ("#old", 0)],
        );

        let r = reaudit(&initial, &courant);

        let cible_de = |critere: &str| {
            r.elements
                .iter()
                .find(|e| e.critere == critere)
                .unwrap()
                .cible
                .clone()
        };
        assert_eq!(cible_de("1.1"), "#new");
        assert_eq!(cible_de("1.2"), "#old");
    }

    #[test]
    fn les_transitions_a_relire_sont_classees_et_comptees() {
        use CriterionStatus::{Fail, NeedsReview, Pass};
        // Cibles identiques (sans pHash), puis cible changée et appariée par pHash.
        let initial = avec_images(
            bundle(
                "i",
                vec![
                    finding("1.1", A, "#a", NeedsReview),
                    finding("1.2", A, "#b", Fail),
                    finding("1.3", A, "#c", NeedsReview),
                    finding("1.4", A, "#d", NeedsReview),
                ],
            ),
            &[("#d", 0)],
        );
        let courant = avec_images(
            bundle(
                "r",
                vec![
                    finding("1.1", A, "#a", Fail),
                    finding("1.2", A, "#b", NeedsReview),
                    finding("1.3", A, "#c", Pass),
                    finding("1.4", A, "#d2", Fail),
                ],
            ),
            &[("#d2", 0b1)],
        );

        let r = reaudit(&initial, &courant);

        let sorts: BTreeMap<_, _> = r
            .elements
            .iter()
            .map(|e| (e.critere.as_str(), e.evolution))
            .collect();
        assert_eq!(sorts.len(), 4, "{:?}", r.elements);
        assert_eq!(sorts["1.1"], Evolution::ToujoursPresente);
        assert_eq!(sorts["1.2"], Evolution::ToujoursPresente);
        assert_eq!(sorts["1.3"], Evolution::Corrigee);
        assert_eq!(sorts["1.4"], Evolution::ToujoursPresente);
        let total = r
            .par_critere
            .values()
            .map(|c| c.corrigees + c.toujours_presentes + c.regressees + c.nouvelles)
            .sum::<usize>();
        assert_eq!(total, 4);
    }
}
