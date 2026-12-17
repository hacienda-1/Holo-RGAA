//! Retraits et ajout (#934, décision #924) : O09 et C12 n'existent plus ; S22 signale un site
//! sans aucune donnée structurée.

use rgaa_seo::{evaluer, lire, referentiel, Resultat, Verdict};
use serde_json::{json, Value};

fn resultats(pages: Vec<Value>) -> Vec<Resultat> {
    let i = json!({ "date": "2026-12-10", "site": "https://ex.fr/", "pages": pages });
    evaluer(&lire(i.to_string().as_bytes()).unwrap()).resultats
}

fn page(url: &str, tete: &str, corps: &str) -> Value {
    let html = format!("<html lang=\"fr\"><head><title>T</title>{tete}</head><body><main><h1>H</h1>{corps}</main></body></html>");
    json!({ "url": url, "statut": 200, "html": html })
}

fn s22(r: &[Resultat]) -> Vec<(&str, Verdict)> {
    r.iter()
        .filter(|c| c.controle == "S22")
        .map(|c| (c.sujet.as_str(), c.verdict))
        .collect()
}

#[test]
fn o09_et_c12_sont_retires() {
    for id in ["O09", "C12"] {
        assert!(!referentiel().controles.iter().any(|c| c.id == id), "{id}");
    }
    let r = resultats(vec![page(
        "https://ex.fr/",
        "",
        "<p>Demander un devis.</p>",
    )]);
    assert!(r.iter().all(|c| c.controle != "O09" && c.controle != "C12"));
}

#[test]
fn s22_signale_un_site_sans_donnee_structuree() {
    let sans = resultats(vec![
        page("https://ex.fr/", "", "<p>a</p>"),
        page("https://ex.fr/b", "", "<p>b</p>"),
    ]);
    assert_eq!(s22(&sans), [("https://ex.fr/", Verdict::ARevoir)]);

    // Une seule page avec JSON-LD, ou avec microdonnées, suffit ; un JSON-LD illisible
    // compte aussi (S01 le signale).
    let ld = r#"<script type="application/ld+json">{"@context":"https://schema.org","@type":"Organization","name":"X"}</script>"#;
    for tete in [ld, r#"<script type="application/ld+json">{</script>"#] {
        let r = resultats(vec![
            page("https://ex.fr/", "", "<p>a</p>"),
            page("https://ex.fr/b", tete, "<p>b</p>"),
        ]);
        assert_eq!(s22(&r), [("https://ex.fr/", Verdict::RienASignaler)]);
    }
    let micro = page(
        "https://ex.fr/",
        "",
        r#"<div itemscope itemtype="https://schema.org/Thing"></div>"#,
    );
    assert_eq!(
        s22(&resultats(vec![micro])),
        [("https://ex.fr/", Verdict::RienASignaler)]
    );
}

#[test]
fn s22_sans_page_lue_n_est_pas_evalue() {
    let r = resultats(vec![]);
    assert_eq!(s22(&r), [("https://ex.fr/", Verdict::NonEvalue)]);
    let mut tronquee = page("https://ex.fr/", "", "<p>a</p>");
    tronquee["html_tronque"] = json!(true);
    assert_eq!(
        s22(&resultats(vec![tronquee])),
        [("https://ex.fr/", Verdict::NonEvalue)]
    );
}
