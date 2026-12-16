//! Mesures combinées (#934, décision #924) : lisibilité (C02), réponse directe (A06). Deux
//! mesures ou plus donnent un seul résultat ; en désaccord, « à revoir » avec chaque mesure
//! visible dans `valeurs`. C03, C04, C08, A07, A08 et A13 n'existent plus.

use rgaa_seo::{evaluer, lire, referentiel, Resultat, Verdict};
use serde_json::{json, Value};

fn resultats(corps: &str) -> Vec<Resultat> {
    let html = format!("<html lang=\"fr\"><head><title>T</title></head><body><main><h1>Titre</h1>{corps}</main></body></html>");
    let i = json!({ "date": "2026-12-10", "site": "https://ex.fr/",
        "pages": [{ "url": "https://ex.fr/", "statut": 200, "html": html }] });
    evaluer(&lire(i.to_string().as_bytes()).unwrap()).resultats
}

fn un<'a>(r: &'a [Resultat], id: &str) -> &'a Resultat {
    let v: Vec<_> = r.iter().filter(|c| c.controle == id).collect();
    assert_eq!(v.len(), 1, "{id} : {v:?}");
    v[0]
}

fn respectee(r: &Resultat, mesure: &str) -> Option<bool> {
    r.valeurs["mesures"][mesure]["respectee"].as_bool()
}

#[test]
fn les_controles_combines_ou_retires_n_existent_plus() {
    for id in ["C03", "C04", "C08", "A07", "A08", "A13"] {
        assert!(!referentiel().controles.iter().any(|c| c.id == id), "{id}");
    }
    let r = resultats("<p>Un.</p>");
    for c in &r {
        assert!(!["C03", "C04", "C08", "A07", "A08", "A13"].contains(&c.controle.as_str()));
    }
}

#[test]
fn lisibilite_trois_mesures_un_seul_resultat() {
    // Paragraphes courts et simples ; une liste de liens sans ponctuation ne compte pas
    // comme une phrase de soixante mots.
    let liens: String = (0..60)
        .map(|i| format!("<li><a href=\"/p{i}\">Page numéro {i}</a></li>"))
        .collect();
    let simple = "<p>Le chat dort sur le lit. Il fait beau ce jour.</p>".repeat(12);
    let r = resultats(&format!("<ul>{liens}</ul>{simple}"));
    let c02 = un(&r, "C02");
    assert_eq!(c02.verdict, Verdict::RienASignaler, "{c02:?}");
    assert_eq!(c02.valeurs["accord"], true);
    for m in ["indice", "phrase_moyenne", "phrases_longues"] {
        assert_eq!(respectee(c02, m), Some(true), "{m}");
    }

    // Désaccord : indice bon (mots courts) mais phrases de 45 mots : « à revoir », les trois
    // mesures restent lisibles.
    let phrase = format!("{} fin.", "le chat dort sur le lit et il a bon ".repeat(5));
    let r = resultats(&format!("<p>{phrase}</p>").repeat(3));
    let c02 = un(&r, "C02");
    assert_eq!(c02.verdict, Verdict::ARevoir);
    assert_eq!(c02.valeurs["accord"], false);
    assert_eq!(respectee(c02, "indice"), Some(true));
    assert_eq!(respectee(c02, "phrase_moyenne"), Some(false));
    assert_eq!(respectee(c02, "phrases_longues"), Some(false));
}

#[test]
fn lisibilite_non_evaluee_sur_un_texte_trop_court() {
    let r = resultats("<p>Un texte bref.</p>");
    assert_eq!(un(&r, "C02").verdict, Verdict::NonEvalue);
}

#[test]
fn reponse_directe_quatre_mesures_un_seul_resultat() {
    let long = "mot ".repeat(80);
    // « Comment » suivi d'une liste : respecté ; premier paragraphe de 80 mots : écart.
    let r = resultats(&format!(
        "<p>{long}.</p><h2>Comment installer</h2><ol><li>a</li></ol>"
    ));
    let a06 = un(&r, "A06");
    assert_eq!(a06.verdict, Verdict::ARevoir);
    assert_eq!(a06.valeurs["accord"], false);
    assert_eq!(respectee(a06, "comment_liste"), Some(true));
    assert_eq!(respectee(a06, "premier_paragraphe"), Some(false));
    // Les mesures sans titre correspondant n'existent pas.
    assert!(a06.valeurs["mesures"].get("definition").is_none());

    // Question, définition et premier paragraphe d'accord : un seul résultat, rien à signaler.
    let reponse = format!(
        "<h2>Qu'est-ce que le CRM ?</h2><p>Un CRM est un outil. {}.</p>",
        "mot ".repeat(46)
    );
    let a06 = un(&resultats(&reponse), "A06").clone();
    assert_eq!(a06.verdict, Verdict::RienASignaler, "{a06:?}");
    assert_eq!(respectee(&a06, "definition"), Some(true));
    // Aucune mesure applicable (pas de paragraphe) : non applicable.
    let r = resultats("<h2>Sans paragraphe</h2>");
    assert_eq!(un(&r, "A06").verdict, Verdict::NonApplicable);
    let _: Value = un(&r, "A06").valeurs.clone();
}
