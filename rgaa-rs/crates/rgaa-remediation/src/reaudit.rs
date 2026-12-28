//! Réaudit : comparer deux audits d'un même site (#451, manque M7).
//!
//! Le classement s'appuie sur [`compare`](crate::compare) : la clé d'appariement
//! est l'empreinte canonique d'un finding (règle + critère + page + sélecteur +
//! chemin de composant), la même que pour `verify_fix`. Ce module ajoute ce que
//! le diff ne porte pas : le regroupement par critère, par page et pour les
//! éléments transverses, le taux d'appariement, l'évolution du taux de
//! conformité et les décisions humaines de l'audit initial, **proposées** pour
//! les critères inchangés (jamais appliquées : le relecteur confirme, R5).

use std::collections::{BTreeMap, HashSet};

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
            elements.push(ElementReaudit {
                evolution,
                critere,
                page: finding.url,
                cible: finding.target,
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
}
