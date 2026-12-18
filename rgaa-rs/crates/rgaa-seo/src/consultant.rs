use crate::{referentiel, Affichage, Rapport, Resultat, Verdict, EN_COURS_DE_RELECTURE};
use rgaa_remediation::ApprovalKey;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

fn texte(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn niveau(v: Verdict) -> (u8, &'static str) {
    match v {
        Verdict::NonConforme => (0, "Non conforme"),
        Verdict::ARevoir => (1, "À revoir"),
        Verdict::NonEvalue => (2, "Non évalué"),
        Verdict::Conforme => (3, "Conforme"),
        Verdict::RienASignaler => (4, "Rien à signaler"),
        Verdict::NonApplicable => (5, "Non applicable"),
    }
}

/// Rapport interne autonome, sans observations brutes ni taux RGAA.
#[must_use]
pub fn rapport_consultant(rapport: &Rapport, cle: Option<&ApprovalKey>) -> String {
    let mut groupes: BTreeMap<&str, Vec<&Resultat>> = BTreeMap::new();
    let mut absences: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for r in &rapport.resultats {
        groupes.entry(&r.controle).or_default().push(r);
        if let Some(source) = r.valeurs["non_collecte"].as_str() {
            absences.entry(source).or_default().insert(&r.controle);
        }
    }
    let mut lignes = Vec::new();
    for (id, mut groupe) in groupes {
        groupe.sort_by_key(|r| niveau(r.verdict));
        let pages = groupe
            .iter()
            .map(|r| &r.sujet)
            .collect::<BTreeSet<_>>()
            .len();
        lignes.push((
            niveau(groupe[0].verdict),
            std::cmp::Reverse(pages),
            id,
            groupe,
        ));
    }
    lignes.sort_by_key(|(gravite, pages, id, _)| (*gravite, *pages, *id));
    let mut html = String::from("<!doctype html><html lang=fr><meta charset=utf-8><meta name=viewport content=\"width=device-width, initial-scale=1\"><title>Rapport SEO consultant</title><style>body{font:1rem/1.6 system-ui;color:#172439;background:white;max-width:70rem;margin:auto;padding:1rem;overflow-wrap:anywhere}details{border-top:1px solid #687689;padding:.6rem}summary{cursor:pointer;font-weight:bold}summary:focus-visible{outline:3px solid #174bb3}</style><main><h1>Rapport SEO consultant</h1>");
    write!(html, "<p>Instantané du {}</p>", rapport.date_instantane).unwrap();
    if !absences.is_empty() {
        html.push_str("<h2>Données manquantes</h2><ul>");
        for (source, ids) in absences {
            write!(
                html,
                "<li>{} — contrôles à débloquer : {}</li>",
                texte(source),
                ids.len()
            )
            .unwrap();
        }
        html.push_str("</ul>");
    }
    html.push_str("<h2>Verdicts par contrôle</h2>");
    let date = chrono::Utc::now().date_naive();
    for ((_, gravite), std::cmp::Reverse(pages), id, groupe) in lignes {
        let c = referentiel().controles.iter().find(|c| c.id == id);
        write!(
            html,
            "<details><summary>{gravite} — {} {} — sujets : {pages}</summary>",
            texte(id),
            texte(c.map_or("", |c| &c.intitule))
        )
        .unwrap();
        if let Some(c) = c {
            write!(html, "<p>Source : {}</p>", texte(&c.source)).unwrap();
        }
        if let Some(Affichage::Texte(e)) = c.zip(cle).map(|(c, k)| c.affichage(k, date)) {
            for (titre, champ) in [
                ("Mesure", &e.mesure),
                ("Utilité", &e.utilite),
                ("Correction", &e.correction),
                ("Réserves", &e.reserves),
                ("Source vérifiée", &e.source_adresse),
                ("Date", &e.source_date),
                ("Extrait", &e.source_phrase),
            ] {
                if let Some(valeur) = champ {
                    write!(html, "<p><strong>{titre}</strong> — {}</p>", texte(valeur)).unwrap();
                }
            }
        } else {
            write!(html, "<p>{EN_COURS_DE_RELECTURE}</p>").unwrap();
        }
        html.push_str("<ul>");
        for r in groupe {
            write!(
                html,
                "<li>{} — {} — <code>{}</code></li>",
                niveau(r.verdict).1,
                texte(&r.sujet),
                texte(&r.valeurs.to_string())
            )
            .unwrap();
        }
        html.push_str("</ul></details>");
    }
    html.push_str("</main></html>");
    html
}

#[test]
fn regroupe_et_protege_les_valeurs() {
    let mut rapport = Rapport {
        version_referentiel: referentiel().version,
        date_instantane: chrono::NaiveDate::default(),
        empreinte_instantane: String::new(),
        comptes: BTreeMap::new(),
        resultats: vec![],
    };
    for i in 0..1460 {
        rapport.resultats.push(Resultat {
            controle: format!("T{:02}", 1 + i / 50),
            sujet: format!("page {i}<script>"),
            valeurs: serde_json::json!({"non_collecte":"<test>"}),
            empreinte: String::new(),
            verdict: if i == 1459 {
                Verdict::NonConforme
            } else {
                Verdict::NonEvalue
            },
        });
    }
    let html = rapport_consultant(&rapport, None);
    assert_eq!(html.matches("<summary>").count(), 30);
    assert!(html.contains("<summary>Non conforme — T30"));
    assert!(html.contains("débloquer : 30"));
    assert_eq!(html.matches("&lt;script&gt;").count(), 1460);
    assert!(!html.contains("<test>"));
    assert!(html.contains(EN_COURS_DE_RELECTURE));
}
