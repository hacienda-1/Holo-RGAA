//! Contrôles recalibrés (#934, décision #924) : O19, C09, C10 (avec G06), C11, O03, O06, C06,
//! S13, S14. Chaque test pose une page et lit le verdict rendu.

use rgaa_seo::{evaluer, lire, Rapport, Verdict};
use serde_json::{json, Value};

fn rapport(pages: Vec<(&str, String)>, crux: Value) -> Rapport {
    let pages: Vec<Value> = pages
        .into_iter()
        .map(|(u, h)| json!({ "url": u, "statut": 200, "html": h }))
        .collect();
    let i = json!({ "date": "2026-12-10", "site": "https://ex.fr/", "pages": pages, "crux": crux });
    evaluer(&lire(i.to_string().as_bytes()).unwrap())
}

fn verdicts(r: &Rapport, id: &str) -> Vec<Verdict> {
    r.resultats
        .iter()
        .filter(|c| c.controle == id)
        .map(|c| c.verdict)
        .collect()
}

fn html(tete: &str, corps: &str) -> String {
    format!("<html lang=\"fr\"><head><title>T</title>{tete}</head><body><main><h1>Titre</h1>{corps}</main></body></html>")
}

#[test]
fn o19_ne_signale_que_si_le_cls_de_la_page_est_mesure() {
    let corps = r#"<img src="a.png"><img src="b.png" width="1" height="1">"#;
    let p = || vec![("https://ex.fr/", html("", corps))];
    let cls = |v: f64| json!([{ "cible": "https://ex.fr/", "niveau": "url", "cls": v }]);
    assert_eq!(verdicts(&rapport(p(), cls(0.3)), "O19"), [Verdict::ARevoir]);
    assert_eq!(
        verdicts(&rapport(p(), cls(0.05)), "O19"),
        [Verdict::Conforme]
    );
    // Sans CLS de la page (ni CrUX, ni origine seule), rien n'est mesuré.
    assert_eq!(
        verdicts(&rapport(p(), json!([])), "O19"),
        [Verdict::NonEvalue]
    );
    let origine = json!([{ "cible": "https://ex.fr", "niveau": "origin", "cls": 0.5 }]);
    assert_eq!(
        verdicts(&rapport(p(), origine), "O19"),
        [Verdict::NonEvalue]
    );
}

#[test]
fn c09_et_c10_ne_concernent_que_les_articles() {
    let accueil = ("https://ex.fr/", html("", "<p>Accueil.</p>"));
    let r = rapport(vec![accueil], json!([]));
    assert_eq!(verdicts(&r, "C09"), [Verdict::NonApplicable]);
    assert_eq!(verdicts(&r, "C10"), [Verdict::NonApplicable]);
    assert!(verdicts(&r, "G06").is_empty());

    // « Publié le » en toutes lettres suffit ; l'auteur affiché sans données structurées
    // est un désaccord : « à revoir », avec les deux mesures dans `valeurs`.
    let tete = r#"<meta property="og:type" content="article">"#;
    let corps = r#"<p>Publié le 3 mars 2026</p><p class="byline">Par Ana</p>"#;
    let r = rapport(vec![("https://ex.fr/a", html(tete, corps))], json!([]));
    assert_eq!(verdicts(&r, "C09"), [Verdict::RienASignaler]);
    let c10 = r.resultats.iter().find(|c| c.controle == "C10").unwrap();
    assert_eq!(c10.verdict, Verdict::ARevoir);
    assert_eq!(c10.valeurs["accord"], false);
    assert_eq!(c10.valeurs["mesures"]["auteur_affiche"]["respectee"], true);
    assert_eq!(
        c10.valeurs["mesures"]["auteur_donnees_structurees"]["respectee"],
        false
    );

    // Les deux mesures d'accord : un seul résultat, rien à signaler.
    let ld = r#"<script type="application/ld+json">{"@context":"https://schema.org","@type":"BlogPosting","headline":"H","author":{"@type":"Person","name":"Ana"},"datePublished":"2026-03-03"}</script>"#;
    let r = rapport(vec![("https://ex.fr/a", html(ld, corps))], json!([]));
    assert_eq!(verdicts(&r, "C10"), [Verdict::RienASignaler]);
}

#[test]
fn c11_ne_demande_plus_la_page_a_propos() {
    let accueil = r#"<a href="/contact">Contact</a><a href="/mentions-legales">Mentions</a>"#;
    let r = rapport(vec![("https://ex.fr/", html("", accueil))], json!([]));
    assert_eq!(verdicts(&r, "C11"), [Verdict::RienASignaler]);
}

#[test]
fn o03_et_o06_gardent_le_maximum_seulement() {
    let page = |titre: &str, desc: &str| {
        format!("<html><head><title>{titre}</title><meta name=\"description\" content=\"{desc}\"></head><body></body></html>")
    };
    let court = rapport(vec![("https://ex.fr/", page("Ok", "Court"))], json!([]));
    assert_eq!(verdicts(&court, "O03"), [Verdict::RienASignaler]);
    assert_eq!(verdicts(&court, "O06"), [Verdict::RienASignaler]);
    let (t, d) = ("t".repeat(61), "d".repeat(161));
    let long = rapport(vec![("https://ex.fr/", page(&t, &d))], json!([]));
    assert_eq!(verdicts(&long, "O03"), [Verdict::ARevoir]);
    assert_eq!(verdicts(&long, "O06"), [Verdict::ARevoir]);
}

#[test]
fn c06_reste_non_evalue_en_francais() {
    let r = rapport(
        vec![(
            "https://ex.fr/",
            html("", &"<p>Le texte a été écrit par nous.</p>".repeat(30)),
        )],
        json!([]),
    );
    assert_eq!(verdicts(&r, "C06"), [Verdict::NonEvalue]);
}

#[test]
fn s13_et_s14_sont_des_reperes_et_seulement_si_le_balisage_est_present() {
    let sans = rapport(vec![("https://ex.fr/", html("", "<p>x</p>"))], json!([]));
    assert!(verdicts(&sans, "S13").is_empty() && verdicts(&sans, "S14").is_empty());
    let ld = r#"<script type="application/ld+json">{"@context":"https://schema.org","@graph":[
      {"@type":"FAQPage","mainEntity":[{"@type":"Question","name":"Q ?","acceptedAnswer":{"@type":"Answer","text":"R."}}]},
      {"@type":"HowTo","name":"x"}]}</script>"#;
    let r = rapport(vec![("https://ex.fr/", html(ld, "<p>x</p>"))], json!([]));
    // Jamais « conforme » ni « non conforme » : Google n'affiche plus ces résultats.
    assert_eq!(verdicts(&r, "S13"), [Verdict::RienASignaler]);
    assert_eq!(verdicts(&r, "S14"), [Verdict::ARevoir]);
}
