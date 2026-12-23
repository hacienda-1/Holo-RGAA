//! Mesures figées (#1031) : O24–O29, G10 et Q10 sont calculés avant le hachage des requêtes,
//! stockés comme agrégats, puis lus à l'évaluation d'un instantané anonymisé.

use rgaa_seo::{
    empreinte_requete, evaluer, figer_mesures, lire, Instantane, Resultat, Verdict,
    VERSION_CALCUL_MESURES,
};
use serde_json::{json, Value};

const CONTROLES: [&str; 8] = ["O24", "O25", "O26", "O27", "O28", "O29", "G10", "Q10"];

fn instantane(titre: &str, requetes: &[&str]) -> Instantane {
    let html = format!(
        "<html lang=\"fr\"><head><title>{titre}</title></head><body><main><h1>{titre}</h1>\
         <p>Un texte sans rapport.</p><h2>Autre sujet</h2></main></body></html>"
    );
    let lignes: Vec<Value> = requetes
        .iter()
        .zip([9.0, 5.0, 2.0])
        .map(|(q, clics)| json!({ "requete": q, "page": "https://ex.test/", "clics": clics, "impressions": 50.0, "position": 3.0 }))
        .collect();
    let v = json!({
        "date": "2026-12-19", "site": "https://ex.test/",
        "pages": [{ "url": "https://ex.test/", "statut": 200, "html": html }],
        "gsc": { "courant": lignes }
    });
    lire(&serde_json::to_vec(&v).unwrap()).unwrap()
}

/// Ce que stocke `seo_snapshot` : requêtes hachées, mesures figées avant le hachage si demandé.
fn anonymise(mut i: Instantane, avec_mesures: bool) -> Instantane {
    if avec_mesures {
        i.mesures_figees = figer_mesures(&i);
    }
    for l in &mut i.gsc.as_mut().unwrap().courant {
        l.requete = l.requete.as_deref().map(empreinte_requete);
    }
    i
}

fn controles(i: &Instantane) -> Vec<Resultat> {
    evaluer(i)
        .resultats
        .into_iter()
        .filter(|r| CONTROLES.contains(&r.controle.as_str()))
        .collect()
}

#[test]
fn les_controles_sont_evalues_a_partir_des_mesures_figees() {
    let figee = anonymise(
        instantane(
            "Logiciel CRM",
            &["crm", "comment acheter un crm pas cher avec devis"],
        ),
        true,
    );
    let m = figee.mesures_figees.as_ref().expect("mesures figées");
    assert_eq!(m.version_calcul, VERSION_CALCUL_MESURES);
    assert_eq!(
        (m.requetes, m.conversationnelles, m.commerciales),
        (2, 1, 1)
    );

    let rs = controles(&figee);
    assert_eq!(rs.len(), CONTROLES.len());
    for r in &rs {
        assert_ne!(r.verdict, Verdict::NonEvalue, "{r:?}");
        assert_eq!(r.valeurs["mesure"], "mesure figée à la collecte", "{r:?}");
        assert_eq!(r.valeurs["version_calcul"], VERSION_CALCUL_MESURES);
    }
    let g10 = rs.iter().find(|r| r.controle == "G10").unwrap();
    assert_eq!(g10.valeurs["part"], 0.5);
    // La requête principale (la plus cliquée, « crm ») est dans le title et le h1 de l'unique page.
    let o24 = rs.iter().find(|r| r.controle == "O24").unwrap();
    assert_eq!(o24.valeurs["respectees"], 1);
    // Rejouer le rapport relit les mêmes valeurs.
    assert_eq!(controles(&figee), rs);
}

#[test]
fn memes_agregats_meme_resultat_et_aucun_texte_stocke() {
    // Deux requêtes de forme opposée (texte, mots, page) qui donnent les mêmes agrégats.
    let a = anonymise(instantane("Logiciel CRM", &["crm"]), true);
    let b = anonymise(instantane("Guide ERP", &["erp"]), true);
    assert_eq!(a.mesures_figees, b.mesures_figees);
    assert_eq!(controles(&a), controles(&b));
    // Des agrégats différents donnent un résultat différent.
    let c = anonymise(
        instantane("Logiciel CRM", &["comment acheter un crm pas cher"]),
        true,
    );
    assert_ne!(controles(&a), controles(&c));
    // Ni l'instantané stocké ni le rapport ne portent de texte de requête.
    for (i, q) in [(&a, "crm"), (&c, "acheter")] {
        let stocke = serde_json::to_string(&(i, evaluer(i))).unwrap();
        assert!(!stocke.contains(&format!("\"{q}")) && !stocke.contains("pas cher"));
    }
}

#[test]
fn un_ancien_instantane_sans_mesures_figees_reste_non_evalue() {
    let ancien = anonymise(instantane("Logiciel CRM", &["crm"]), false);
    assert!(ancien.mesures_figees.is_none());
    let rs = controles(&ancien);
    assert_eq!(rs.len(), CONTROLES.len());
    for r in &rs {
        assert_eq!(r.verdict, Verdict::NonEvalue, "{r:?}");
        assert_eq!(r.valeurs["non_collecte"], "requêtes anonymisées");
    }
    // Et sans mesures figées, le JSON de l'instantané ne change pas.
    assert!(!serde_json::to_string(&ancien)
        .unwrap()
        .contains("mesures_figees"));
}
