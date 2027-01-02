//! « Méthode et usage de l'IA » (tickets #448, #450 critère 3).
//!
//! Chaque ligne est construite depuis la provenance enregistrée dans l'`AuditBundle` :
//! sources des verdicts, `version_modele` des preuves de plugins, base de verdict,
//! événements de relecture. Une donnée absente s'écrit « non renseigné », jamais
//! déduite. Le modèle n'est jamais présenté comme auditeur ni certificateur : la
//! décision finale est celle du relecteur nommé, ou son absence est dite.
//!
//! La section est obligatoire : ni la marque blanche ni un profil ne la retirent.
//! L'export Ara n'a pas de champ pour elle et n'en reçoit pas.

use std::collections::BTreeMap;
use std::fmt::Write;

use rgaa_core::{AuditBundle, CriterionResult, CriterionStatus, VerdictBasis};

use crate::declaration::echappe;

pub const TITRE_METHODE: &str = "Méthode et usage de l'IA";
const NON_RENSEIGNE: &str = "non renseigné";

/// Sources qui ne désignent pas un outil : décision humaine, routage sans moteur
/// (`*-plan`, `partially-automatable`), repli du catalogue, renvoi transverse, erreur.
fn est_outil(source: &str) -> bool {
    !source.starts_with("agent")
        && !matches!(
            source,
            "manual"
                | "manuel"
                | "transverse-reference"
                | "human-plan"
                | "axe-core-plan"
                | "deterministic-plan"
                | "holo-plan"
                | "partially-automatable"
                | "unrouted"
                | "catalogued"
        )
        && !source.ends_with("-error")
        && !source.trim().is_empty()
}

/// Source produite par un modèle de langage (`agent`, `agent-estimate`, `agent-batch`…).
/// Une erreur, un disjoncteur ouvert ou une estimation sautée (budget épuisé, disjoncteur)
/// n'a pas appelé le modèle ; `agent-estimate-incomplete` suit un appel réel.
fn est_modele(source: &str) -> bool {
    source.starts_with("agent")
        && !matches!(
            source,
            "agent-error" | "agent-circuit-breaker" | "agent-estimate-skipped"
        )
}

fn sources(c: &CriterionResult) -> impl Iterator<Item = &str> {
    std::iter::once(c.source.as_str())
        .chain(c.considered_sources.iter().map(String::as_str))
        .chain(c.tests.iter().map(|t| t.source.as_str()))
}

fn utilise_un_modele(c: &CriterionResult) -> bool {
    c.verdict_basis.contains(&VerdictBasis::ModelEstimate) || sources(c).any(est_modele)
}

fn relecture_validee(c: &CriterionResult) -> Option<&rgaa_core::ReviewEvent> {
    crate::verified_status_for(c)
        .is_some()
        .then(|| c.review_events.last())
        .flatten()
}

/// (relu par au moins deux auteurs distincts, nombre de changements de statut) pour un résultat :
/// un changement de statut est un événement d'un autre auteur que le précédent, avec un autre
/// statut. Ce n'est pas une contestation signée : le bundle ne porte pas ce lien.
fn seconde_relecture(evenements: &[rgaa_core::ReviewEvent]) -> (bool, usize) {
    let auteur = |e: &rgaa_core::ReviewEvent| e.author.trim().to_lowercase();
    let contestations = evenements
        .windows(2)
        .filter(|p| {
            !auteur(&p[1]).is_empty()
                && auteur(&p[0]) != auteur(&p[1])
                && p[0].status != p[1].status
        })
        .count();
    let distincts: std::collections::BTreeSet<String> = evenements
        .iter()
        .map(auteur)
        .filter(|a| !a.is_empty())
        .collect();
    (distincts.len() > 1, contestations)
}

/// `version_modele` n'est une preuve d'usage que si un avis a été rendu : le plugin `text`
/// l'inscrit même avec son client par défaut, qui ne contacte personne.
/// shortcut: seul `text` a un client débrayable ; les autres plugins (`lang`) exécutent
/// leur modèle à chaque preuve. À généraliser si un autre plugin gagne un client.
fn modele_appele(preuve: &serde_json::Value, plugin: &str) -> bool {
    plugin != "text"
        || preuve
            .get("mesures")
            .and_then(|m| m.get("avis_modele"))
            .is_some_and(|avis| !avis.is_null())
}

fn texte(valeur: &serde_json::Value, champ: &str) -> Option<String> {
    let t = valeur.get(champ)?.as_str()?.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

/// Lignes de la section, dans l'ordre de lecture ; jamais vide.
#[must_use]
pub fn lignes_methode(bundle: &AuditBundle) -> Vec<String> {
    let criteres: Vec<&CriterionResult> = bundle
        .pages
        .iter()
        .flat_map(|page| page.criteria.iter())
        .chain(bundle.site_criteria.iter())
        .collect();
    let mut lignes = Vec::new();

    // Outils : ceux dont le bundle garde la trace, avec la version quand elle existe.
    let mut outils: BTreeMap<String, Option<String>> = BTreeMap::new();
    for source in criteres
        .iter()
        .flat_map(|c| sources(c))
        .filter(|s| est_outil(s))
    {
        outils.entry(source.to_owned()).or_insert(None);
    }
    let mut modeles: BTreeMap<String, String> = BTreeMap::new();
    for preuve in &bundle.preuves_plugins {
        let Some(plugin) = texte(preuve, "plugin") else {
            continue;
        };
        let version = texte(preuve, "version_plugin");
        outils.insert(plugin.clone(), version);
        if let Some(modele) =
            texte(preuve, "version_modele").filter(|_| modele_appele(preuve, &plugin))
        {
            modeles.insert(plugin, modele);
        }
    }
    let outils: Vec<String> = outils
        .into_iter()
        .map(|(nom, version)| {
            format!(
                "{nom} (version {})",
                version.as_deref().unwrap_or("non renseignée")
            )
        })
        .collect();
    lignes.push(if outils.is_empty() {
        format!("Outils invoqués : {NON_RENSEIGNE}.")
    } else {
        format!("Outils invoqués : {}.", outils.join(" ; "))
    });

    // Modèles : seulement ceux que le bundle enregistre comme invoqués.
    let mut modeles: Vec<String> = modeles
        .into_iter()
        .map(|(plugin, version)| format!("modèle du plugin {plugin} (version {version})"))
        .collect();
    if criteres.iter().any(|c| utilise_un_modele(c)) {
        modeles.push(format!(
            "modèle de langage de l'agent (nom et version : {NON_RENSEIGNE})"
        ));
    }
    lignes.push(if modeles.is_empty() {
        "Modèles d'IA invoqués : aucun.".to_owned()
    } else {
        format!("Modèles d'IA invoqués : {}.", modeles.join(" ; "))
    });

    // Portée, une seule catégorie par résultat de critère : la dernière main.
    let (mut humain, mut assiste, mut auto, mut ouvert) = (0, 0, 0, 0);
    for c in &criteres {
        if relecture_validee(c).is_some() {
            humain += 1;
        } else if utilise_un_modele(c) {
            assiste += 1;
        } else if matches!(
            c.status,
            CriterionStatus::Pass | CriterionStatus::Fail | CriterionStatus::NotApplicable
        ) {
            auto += 1;
        } else {
            ouvert += 1;
        }
    }
    lignes.push(format!(
        "Portée, sur {} résultats de critères : {humain} décidés par un relecteur humain ; \
         {assiste} avec estimation d'un modèle, sans relecture ; {auto} automatisés seuls ; \
         {ouvert} non évalués ou en attente de relecture.",
        criteres.len()
    ));

    // Environnements et technologies d'assistance réellement testés.
    let environnements = crate::environnements::environnements_du_bundle(bundle);
    let mut navigateurs: Vec<&str> = Vec::new();
    for navigateur in environnements
        .iter()
        .filter_map(|e| e.navigateur.as_deref())
    {
        if !navigateurs.contains(&navigateur) {
            navigateurs.push(navigateur);
        }
    }
    lignes.push(if navigateurs.is_empty() {
        format!("Navigateur : {NON_RENSEIGNE}.")
    } else {
        format!("Navigateurs : {}.", navigateurs.join(" ; "))
    });
    let assistances: Vec<&str> = environnements
        .iter()
        .filter_map(|e| e.technologie_assistance.as_deref())
        .collect();
    lignes.push(if assistances.is_empty() {
        "Aucune technologie d'assistance n'a été testée.".to_owned()
    } else {
        format!(
            "Technologies d'assistance testées : {}.",
            assistances.join(" ; ")
        )
    });

    // Décision finale et décisions nominatives.
    let mut relecteurs: BTreeMap<String, usize> = BTreeMap::new();
    // Une seule décision finale par résultat : la dernière, celle dont `verified_status_for`
    // publie le statut.
    for evenement in criteres.iter().filter_map(|c| relecture_validee(c)) {
        let auteur = evenement.author.trim();
        let auteur = if auteur.is_empty() {
            NON_RENSEIGNE
        } else {
            auteur
        };
        *relecteurs.entry(auteur.to_owned()).or_default() += 1;
    }
    if relecteurs.is_empty() {
        lignes.push(
            "Décision finale non validée par un auditeur : aucune relecture humaine enregistrée."
                .to_owned(),
        );
    } else {
        let noms: Vec<String> = relecteurs
            .iter()
            .map(|(nom, n)| format!("{nom} ({n} décision{})", if *n > 1 { "s" } else { "" }))
            .collect();
        lignes.push(format!("Décision finale prise par : {}.", noms.join(" ; ")));
        let sans = criteres.len() - humain;
        if sans > 0 {
            lignes.push(format!(
                "Décision finale non validée par un auditeur pour {sans} résultats de critères."
            ));
        }
    }

    // Seconde relecture facultative (#447) : mentionnée quand elle a eu lieu, sans rien effacer.
    let (secondes, divergences) = criteres
        .iter()
        .filter(|c| relecture_validee(c).is_some())
        .map(|c| seconde_relecture(&c.review_events))
        .fold((0, 0), |(s, n), (seconde, contestee)| {
            (s + usize::from(seconde), n + contestee)
        });
    if secondes > 0 {
        lignes.push(format!(
            "Seconde relecture par un autre relecteur sur {secondes} résultat(s), dont \
             {divergences} avec un statut différent de la décision précédente ; toutes les décisions \
             restent consultables dans le détail des critères."
        ));
    }

    // Limites, toutes tirées du bundle.
    let mut limites = vec![format!(
        "résultats limités à {} page(s) auditée(s)",
        bundle.pages.len()
    )];
    if let Some(mention) = bundle.config.audit_type.partial_notice() {
        limites.push(mention.to_owned());
    }
    if ouvert > 0 {
        limites.push(format!(
            "{ouvert} résultats non évalués ou en attente de relecture"
        ));
    }
    if assiste > 0 {
        limites.push(
            "une estimation de modèle n'est pas un statut vérifié tant qu'un relecteur ne l'a pas décidée"
                .to_owned(),
        );
    }
    lignes.push(format!("Limites : {}.", limites.join(" ; ")));
    lignes.push(format!(
        "Empreinte du bundle : {}.",
        match bundle.empreinte_bundle.as_deref() {
            None => NON_RENSEIGNE,
            Some(hash) if hash == bundle.calculer_empreinte() => hash,
            Some(_) => "invalide",
        }
    ));
    lignes
}

/// Texte brut dans du Markdown : ni HTML, ni lien, ni image distante.
fn echappe_markdown(ligne: &str) -> String {
    echappe(ligne)
        .replace(['\r', '\n'], " ")
        .replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
        .replace('!', "\\!")
}

/// Section Markdown.
pub fn write_markdown_methode(out: &mut String, bundle: &AuditBundle) {
    let _ = writeln!(out, "## {TITRE_METHODE}");
    let _ = writeln!(out);
    for ligne in lignes_methode(bundle) {
        let _ = writeln!(out, "- {}", echappe_markdown(&ligne));
    }
    let _ = writeln!(out);
}

/// Liste HTML `<ul>` des lignes, échappées.
#[must_use]
pub fn liste_html(lignes: &[String]) -> String {
    let mut html = String::from("<ul>\n");
    for ligne in lignes {
        let _ = writeln!(html, "<li>{}</li>", echappe(ligne));
    }
    html.push_str("</ul>\n");
    html
}

/// Section HTML du rapport (titre de niveau 2, comme les autres sections du rapport).
pub fn write_html_methode(html: &mut String, bundle: &AuditBundle) {
    let _ = writeln!(html, "        <h2>{TITRE_METHODE}</h2>");
    html.push_str(&liste_html(&lignes_methode(bundle)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::{AuditConfig, PageAudit, ReviewEvent};

    fn critere(source: &str, status: CriterionStatus) -> CriterionResult {
        let mut c: CriterionResult = serde_json::from_str(
            r#"{"criterion_id":"1.1","title":"images","classification":"Deterministe","status":"pass","violations":[],"confidence":1.0,"justification":"constat","source":"axe-core","citations":[],"considered_sources":[],"tests":[]}"#,
        )
        .expect("fixture");
        c.source = source.into();
        c.status = status;
        c
    }

    fn bundle(criteres: Vec<CriterionResult>) -> AuditBundle {
        let mut b = AuditBundle::new("a", "https://example.test", AuditConfig::default());
        b.pages.push(PageAudit {
            page_id: "p".into(),
            url: "https://example.test".into(),
            title: None,
            criteria: criteres,
            findings: Vec::new(),
            errors: Vec::new(),
            completed: true,
            duration_ms: 0,
        });
        b
    }

    fn relecture(auteur: &str) -> ReviewEvent {
        ReviewEvent {
            status: CriterionStatus::Pass,
            author: auteur.into(),
            reviewed_at: "2026-12-30T10:00:00Z".into(),
            reason: "vu".into(),
            evidence: vec![rgaa_core::EvidenceRef::new("dom", "sha256:review")],
            qualification: None,
        }
    }

    fn rendu(b: &AuditBundle) -> String {
        lignes_methode(b).join("\n")
    }

    #[test]
    fn un_modele_invoque_est_liste_avec_sa_version() {
        let mut b = bundle(vec![critere("agent", CriterionStatus::NeedsReview)]);
        b.preuves_plugins.push(serde_json::json!({
            "plugin": "lang", "version_plugin": "0.2.0", "version_modele": "fasttext-1.4"
        }));
        let texte = rendu(&b);
        assert!(
            texte.contains("modèle du plugin lang (version fasttext-1.4)"),
            "{texte}"
        );
        assert!(texte.contains("lang (version 0.2.0)"), "{texte}");
        // Le modèle de l'agent n'est pas nommé par le bundle : dit, pas inventé.
        assert!(texte.contains("nom et version : non renseigné"), "{texte}");
    }

    #[test]
    fn sans_ia_aucun_modele_n_est_cite() {
        let b = bundle(vec![critere("axe-core", CriterionStatus::Pass)]);
        let texte = rendu(&b);
        assert!(texte.contains("Modèles d'IA invoqués : aucun."), "{texte}");
        assert!(!texte.contains("agent"), "{texte}");
        assert!(!texte.contains("modèle du plugin"), "{texte}");
    }

    #[test]
    fn sans_relecteur_la_decision_est_dite_non_validee() {
        let texte = rendu(&bundle(vec![critere("axe-core", CriterionStatus::Pass)]));
        assert!(
            texte.contains("Décision finale non validée par un auditeur"),
            "{texte}"
        );
        assert!(
            texte.contains("Aucune technologie d'assistance n'a été testée."),
            "{texte}"
        );
    }

    #[test]
    fn l_empreinte_affichee_est_celle_du_bundle() {
        let mut b = bundle(vec![critere("axe-core", CriterionStatus::Pass)]);
        b.actualiser_empreinte();
        assert!(rendu(&b).contains(&format!(
            "Empreinte du bundle : {}.",
            b.empreinte_bundle.as_deref().expect("empreinte")
        )));
        b.url.push_str("/modifie");
        assert!(rendu(&b).contains("Empreinte du bundle : invalide."));
        assert!(!rendu(&b).contains(b.empreinte_bundle.as_deref().unwrap()));
    }

    #[test]
    fn un_relecteur_nomme_porte_la_decision_et_le_reste_est_signale() {
        let mut revu = critere("agent-estimate", CriterionStatus::Pass);
        revu.review_events.push(relecture("Camille"));
        let b = bundle(vec![
            revu,
            critere("agent-estimate", CriterionStatus::NeedsReview),
        ]);
        let texte = rendu(&b);
        assert!(
            texte.contains("Décision finale prise par : Camille (1 décision)"),
            "{texte}"
        );
        assert!(
            texte.contains("non validée par un auditeur pour 1 résultats"),
            "{texte}"
        );
        assert!(
            texte.contains("1 décidés par un relecteur humain"),
            "{texte}"
        );
        assert!(texte.contains("1 avec estimation d'un modèle"), "{texte}");
    }

    #[test]
    fn routage_sans_moteur_et_disjoncteur_ne_sont_ni_outil_ni_modele() {
        let b = bundle(vec![
            critere("human-plan", CriterionStatus::NeedsReview),
            critere("unrouted", CriterionStatus::NeedsReview),
            critere("agent-circuit-breaker", CriterionStatus::NeedsReview),
        ]);
        let texte = rendu(&b);
        assert!(
            texte.contains("Outils invoqués : non renseigné."),
            "{texte}"
        );
        assert!(texte.contains("Modèles d'IA invoqués : aucun."), "{texte}");
    }

    #[test]
    fn la_decision_finale_est_celle_de_la_derniere_relecture_saisie() {
        // Même sélection que `verified_status_for` : `last()`, même si sa date est plus ancienne.
        let mut revu = critere("axe-core", CriterionStatus::Pass);
        let mut ancienne = relecture("Alex");
        ancienne.reviewed_at = "2026-12-01T10:00:00Z".into();
        revu.review_events = vec![relecture("Camille"), ancienne];
        let texte = rendu(&bundle(vec![revu]));
        assert!(
            texte.contains("Décision finale prise par : Alex (1 décision)"),
            "{texte}"
        );
        assert!(!texte.contains("Camille"), "{texte}");
    }

    #[test]
    fn une_seconde_relecture_et_son_changement_de_statut_sont_mentionnes() {
        let mut contestee = critere("axe-core", CriterionStatus::Pass);
        let mut seconde = relecture("Alex");
        seconde.status = CriterionStatus::Fail;
        contestee.review_events = vec![relecture("Camille"), seconde];
        let mut confirmee = critere("axe-core", CriterionStatus::Pass);
        confirmee.review_events = vec![relecture("Camille"), relecture("alex")];
        let mut seul = critere("axe-core", CriterionStatus::Pass);
        seul.review_events = vec![relecture("Camille"), relecture("camille ")];

        let texte = rendu(&bundle(vec![contestee, confirmee, seul]));
        assert!(
            texte.contains("Seconde relecture par un autre relecteur sur 2 résultat(s), dont 1 avec un statut différent"),
            "{texte}"
        );
        let texte = rendu(&bundle(vec![{
            let mut c = critere("axe-core", CriterionStatus::Pass);
            c.review_events = vec![relecture("Camille")];
            c
        }]));
        assert!(!texte.contains("Seconde relecture"), "{texte}");
    }

    #[test]
    fn les_valeurs_de_routage_ne_sont_pas_des_outils() {
        let b = bundle(
            [
                "axe-core-plan",
                "deterministic-plan",
                "holo-plan",
                "partially-automatable",
            ]
            .map(|source| critere(source, CriterionStatus::NotTested))
            .to_vec(),
        );
        let texte = rendu(&b);
        assert!(
            texte.contains("Outils invoqués : non renseigné."),
            "{texte}"
        );
    }

    #[test]
    fn une_estimation_sautee_n_est_pas_un_usage_du_modele() {
        let sautee = bundle(vec![critere(
            "agent-estimate-skipped",
            CriterionStatus::NeedsReview,
        )]);
        assert!(rendu(&sautee).contains("Modèles d'IA invoqués : aucun."));
        // Une estimation incomplète après un appel réel reste un usage.
        let appelee = bundle(vec![critere(
            "agent-estimate-incomplete",
            CriterionStatus::NeedsReview,
        )]);
        assert!(rendu(&appelee).contains("modèle de langage de l'agent"));
    }

    #[test]
    fn une_relecture_invalide_ne_compte_pas_comme_decision_humaine() {
        let mut c = critere("axe-core", CriterionStatus::Pass);
        c.review_events.push(ReviewEvent {
            status: CriterionStatus::Pass,
            author: "Camille".into(),
            reviewed_at: "2026-12-30T10:00:00Z".into(),
            reason: "vu".into(),
            evidence: Vec::new(),
            qualification: None,
        });
        let texte = rendu(&bundle(vec![c]));
        assert!(
            texte.contains("Décision finale non validée par un auditeur"),
            "{texte}"
        );
        assert!(texte.contains("1 automatisés seuls"), "{texte}");
        assert!(!texte.contains("Camille"), "{texte}");
    }

    #[test]
    fn la_version_du_modele_du_plugin_text_sans_avis_n_est_pas_une_preuve_d_usage() {
        let mut b = bundle(vec![critere("axe-core", CriterionStatus::Pass)]);
        b.preuves_plugins.push(serde_json::json!({
            "plugin": "text", "version_plugin": "0.1.0", "version_modele": "mistral-large-4",
            "mesures": {"critere": "6.1"}
        }));
        let texte = rendu(&b);
        assert!(texte.contains("text (version 0.1.0)"), "{texte}");
        assert!(texte.contains("Modèles d'IA invoqués : aucun."), "{texte}");
        // Avec un avis rendu, le modèle a bien été appelé.
        b.preuves_plugins.push(serde_json::json!({
            "plugin": "text", "version_plugin": "0.1.0", "version_modele": "mistral-large-4",
            "mesures": {"critere": "6.1", "avis_modele": {"pertinent": "oui", "explication": "x"}}
        }));
        assert!(
            rendu(&b).contains("modèle du plugin text (version mistral-large-4)"),
            "{}",
            rendu(&b)
        );
    }

    #[test]
    fn le_markdown_n_embarque_ni_html_ni_image_distante() {
        let mut revu = critere("axe-core", CriterionStatus::Pass);
        revu.review_events.push(relecture(
            r#"<img src="https://example.invalid/p"> ![x](https://example.invalid/q)
# injection"#,
        ));
        let mut md = String::new();
        write_markdown_methode(&mut md, &bundle(vec![revu.clone()]));
        assert!(!md.contains("<img"), "{md}");
        assert!(!md.contains("!["), "{md}");
        assert!(!md.contains("\n# injection"), "{md}");
        assert!(md.contains("&lt;img"), "{md}");
        let mut html = String::new();
        write_html_methode(&mut html, &bundle(vec![revu]));
        assert!(!html.contains("<img"), "{html}");
    }

    #[test]
    fn jamais_de_formule_audite_par_l_ia() {
        let mut html = String::new();
        write_html_methode(
            &mut html,
            &bundle(vec![critere("agent", CriterionStatus::Pass)]),
        );
        let bas = html.to_lowercase();
        assert!(!bas.contains("audité par l'ia") && !bas.contains("audité par l’ia"));
    }
}
