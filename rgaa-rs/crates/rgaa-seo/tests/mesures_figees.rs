//! Mesures figées (#1031) : O24–O29, G10 et Q10 sont calculés avant le hachage des requêtes,
//! stockés comme agrégats (à partir de `SEUIL_K_ANONYMAT` requêtes distinctes), puis lus à
//! l'évaluation d'un instantané anonymisé.

use rgaa_seo::{
    empreinte_requete, evaluer, figer_mesures, lire, Instantane, Resultat, Verdict,
    MOTIF_ECHANTILLON_TROP_PETIT, SEUIL_K_ANONYMAT, VERSION_CALCUL_MESURES,
};
use serde_json::{json, Value};

const CONTROLES: [&str; 8] = ["O24", "O25", "O26", "O27", "O28", "O29", "G10", "Q10"];
const MOTS: [&str; 12] = [
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet",
    "kilo", "lima",
];

/// Une page par requête, dont le title et le h1 portent la requête : chaque page a sa requête
/// principale, donc `requetes.len()` requêtes principales distinctes.
fn instantane(requetes: &[String]) -> Instantane {
    let pages: Vec<Value> = requetes
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let html = format!(
                "<html lang=\"fr\"><head><title>Page {q}</title></head><body><main><h1>{q}</h1>\
                 <p>Un texte sans rapport.</p><h2>Autre sujet</h2></main></body></html>"
            );
            json!({ "url": format!("https://ex.test/p{i}"), "statut": 200, "html": html })
        })
        .collect();
    let lignes: Vec<Value> = requetes
        .iter()
        .enumerate()
        .map(|(i, q)| json!({ "requete": q, "page": format!("https://ex.test/p{i}"), "clics": 5.0, "impressions": 50.0, "position": 3.0 }))
        .collect();
    let v = json!({
        "date": "2026-12-19", "site": "https://ex.test/", "pages": pages,
        "gsc": { "courant": lignes }
    });
    lire(&serde_json::to_vec(&v).unwrap()).unwrap()
}

/// `n` requêtes courtes, neutres : « alpha », « bravo »…
fn simples(n: usize) -> Vec<String> {
    MOTS[..n].iter().map(|m| (*m).to_owned()).collect()
}

/// Ce que stocke `seo_snapshot` : mesures figées avant le hachage si demandé, requêtes hachées.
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
    // 5 requêtes courtes et 5 questions commerciales de 6 mots ou plus.
    let mut requetes = simples(5);
    requetes.extend(
        MOTS[5..10]
            .iter()
            .map(|m| format!("comment acheter le logiciel {m} pro")),
    );
    let figee = anonymise(instantane(&requetes), true);
    let m = figee.mesures_figees.as_ref().expect("mesures figées");
    assert_eq!(m.version_calcul, VERSION_CALCUL_MESURES);
    assert_eq!(
        (m.requetes, m.conversationnelles, m.commerciales),
        (10, 5, 5)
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
    // Chaque requête principale est dans le title et le h1 de sa page.
    let o24 = rs.iter().find(|r| r.controle == "O24").unwrap();
    assert_eq!(
        (
            o24.valeurs["pages"].as_u64(),
            o24.valeurs["respectees"].as_u64()
        ),
        (Some(10), Some(10))
    );
    // Rejouer le rapport relit les mêmes valeurs.
    assert_eq!(controles(&figee), rs);
}

#[test]
fn memes_agregats_meme_resultat_et_aucun_texte_stocke() {
    // Deux jeux de requêtes de textes opposés qui donnent les mêmes agrégats.
    let a = anonymise(instantane(&simples(10)), true);
    let autres: Vec<String> = MOTS[2..].iter().map(|m| m.to_uppercase()).collect();
    let b = anonymise(instantane(&autres), true);
    assert_eq!(a.mesures_figees, b.mesures_figees);
    assert_eq!(controles(&a), controles(&b));
    // Des agrégats différents donnent un résultat différent.
    let commerciales: Vec<String> = MOTS[..10].iter().map(|m| format!("acheter {m}")).collect();
    let c = anonymise(instantane(&commerciales), true);
    assert_ne!(controles(&a), controles(&c));
    // Ce que l'instantané stocké dit des requêtes : leurs empreintes, jamais leur texte.
    // Les contrôles de page (O01…) citent le title de la page, qui reprend ici
    // le mot de la requête : c'est du contenu public, pas une requête stockée.
    for (i, req) in [(&a, simples(10)), (&c, commerciales)] {
        let stocke = serde_json::to_string(&(&i.mesures_figees, &i.gsc, controles(i))).unwrap();
        for q in &req {
            assert!(
                !stocke.contains(q.as_str()),
                "texte de requête stocké : {q}"
            );
        }
        assert!(!stocke.contains("acheter"));
    }
}

#[test]
fn sous_le_seuil_de_k_anonymat_les_controles_restent_non_evalues() {
    assert_eq!(SEUIL_K_ANONYMAT, 10);
    let neuf = anonymise(instantane(&simples(9)), true);
    let m = neuf.mesures_figees.as_ref().expect("mesures posées, vides");
    assert!(m.pages.is_empty() && (m.requetes, m.conversationnelles, m.commerciales) == (0, 0, 0));
    assert_eq!(m.densite_moyenne_pct, None);
    let rs = controles(&neuf);
    assert_eq!(rs.len(), CONTROLES.len());
    for r in &rs {
        assert_eq!(r.verdict, Verdict::NonEvalue, "{r:?}");
        assert_eq!(r.valeurs["non_collecte"], MOTIF_ECHANTILLON_TROP_PETIT);
        assert!(r.valeurs.get("part").is_none() && r.valeurs.get("pages").is_none());
    }

    let dix = anonymise(instantane(&simples(10)), true);
    let rs = controles(&dix);
    assert_eq!(rs.len(), CONTROLES.len());
    assert!(rs.iter().all(|r| r.verdict != Verdict::NonEvalue), "{rs:?}");
}

#[test]
fn le_seuil_compte_des_requetes_distinctes() {
    // 12 lignes mais 9 requêtes distinctes : sous le seuil.
    let mut requetes = simples(9);
    requetes.extend(simples(3));
    let i = anonymise(instantane(&requetes), true);
    assert!(controles(&i)
        .iter()
        .all(|r| r.verdict == Verdict::NonEvalue));
}

#[test]
fn un_ancien_instantane_sans_mesures_figees_reste_non_evalue() {
    let ancien = anonymise(instantane(&simples(10)), false);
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
