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
    let renommes = apparier_par_phash(initial, &mut courant);
    let courant = &courant;
    let diff = compare(initial, courant);
    let ouverte = |f: &Finding| f.status != CriterionStatus::Pass;

    let classes = [
        (Evolution::Corrigee, diff.resolved_findings),
        (
            Evolution::ToujoursPresente,
            diff.unchanged.into_iter().filter(ouverte).collect(),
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
            // la comparaison ; le rapport montre celle de la page actuelle.
            let cible = match evolution {
                Evolution::Corrigee => finding.target,
                _ => renommes
                    .get(&(finding.url.clone(), finding.target.clone()))
                    .cloned()
                    .unwrap_or(finding.target),
            };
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
            let cible = normaliser_cible(mesures["selecteur"].as_str()?);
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
    let cible = normaliser_cible(cible);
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
/// Chaque finding initial sert une seule fois, au plus proche d'abord.
///
/// Le finding apparié reprend la cible initiale, ce qui laisse `compare` et le
/// taux d'appariement inchangés. Sans pHash des deux côtés, rien ne bouge.
/// Renvoie (page, cible initiale) → cible du réaudit, pour le rapport.
fn apparier_par_phash(
    initial: &AuditBundle,
    courant: &mut AuditBundle,
) -> HashMap<(String, String), String> {
    let hash_initial = phash_par_cible(initial);
    let hash_courant = phash_par_cible(courant);
    let mut renommes = HashMap::new();
    if hash_initial.is_empty() || hash_courant.is_empty() {
        return renommes;
    }
    let exacts = empreintes(courant);
    let mut orphelins: Vec<(&Finding, u64)> = initial
        .findings
        .iter()
        .chain(initial.pages.iter().flat_map(|page| page.findings.iter()))
        .filter(|f| !exacts.contains(&FindingFingerprint::from_finding(f)))
        .filter_map(|f| Some((f, phash_de(&hash_initial, &f.url, &f.target)?)))
        .collect();
    let deja_presents = empreintes(initial);
    for finding in findings_mut(courant) {
        if deja_presents.contains(&FindingFingerprint::from_finding(finding)) {
            continue;
        }
        let Some(hash) = phash_de(&hash_courant, &finding.url, &finding.target) else {
            continue;
        };
        let meilleur = orphelins
            .iter()
            .enumerate()
            .filter(|(_, (f, h))| {
                f.rule == finding.rule
                    && f.criterion_id == finding.criterion_id
                    && f.url == finding.url
                    && f.component_path == finding.component_path
                    && phash::sont_des_copies(*h, hash)
            })
            .min_by_key(|(_, (_, h))| phash::distance(*h, hash))
            .map(|(i, _)| i);
        if let Some(i) = meilleur {
            let (precedent, _) = orphelins.swap_remove(i);
            renommes.insert(
                (finding.url.clone(), precedent.target.clone()),
                std::mem::replace(&mut finding.target, precedent.target.clone()),
            );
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
    let mut finding = finding.clone();
    finding.target = normaliser_cible(&finding.target);
    FindingFingerprint::from_finding(&finding)
}

fn normaliser_cible(cible: &str) -> String {
    if cible.contains(['[', ']', '\'', '"', '\\']) {
        return cible.to_owned();
    }
    cible.split_whitespace().collect::<Vec<_>>().join(" ")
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
    fn normalisation_conserve_les_selecteurs_structurels() {
        use CriterionStatus::Fail;
        let initial = bundle(
            "i",
            vec![
                finding("1.1", A, "div.card:nth-child(2)   > img#logo", Fail),
                finding("1.1", A, "div.card:nth-child(3) > img#logo", Fail),
            ],
        );
        let courant = bundle(
            "r",
            vec![
                finding("1.1", A, "div.card:nth-child(2) > img#logo", Fail),
                finding("1.1", A, "div.card:nth-child(3) > img#logo", Fail),
            ],
        );

        let result = reaudit(&initial, &courant);

        assert_eq!((result.apparies, result.total_cles), (2, 2));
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
    fn meme_image_et_selecteur_different_reste_toujours_presente() {
        use CriterionStatus::Fail;
        let initial = avec_images(
            bundle("i", vec![finding("1.1", A, "#logo", Fail)]),
            &[("#logo", 0)],
        );
        // 6 bits d'écart : exactement le seuil du dédoublonnage des images.
        let courant = avec_images(
            bundle("r", vec![finding("1.1", A, ".entete img", Fail)]),
            &[(".entete img", 0b11_1111)],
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
            bundle("i", vec![finding("1.1", A, "#logo", Fail)]),
            &[("#logo", 0)],
        );
        // 7 bits d'écart : au-delà du seuil.
        let courant = avec_images(
            bundle("r", vec![finding("1.1", A, ".autre", Fail)]),
            &[(".autre", 0b111_1111)],
        );

        let r = reaudit(&initial, &courant);

        let sorts: Vec<_> = r.elements.iter().map(|e| e.evolution).collect();
        assert!(sorts.contains(&Evolution::Corrigee) && sorts.contains(&Evolution::Nouvelle));
        assert_eq!((r.apparies, r.total_cles), (0, 2));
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
}
