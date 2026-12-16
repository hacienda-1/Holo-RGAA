//! Un test par contrôle corrigé (#933) : le cas publié par la source doit être respecté.

use rgaa_seo::{evaluer, lire, Verdict};
use serde_json::{json, Value};

fn verdict(snap: &Value, id: &str) -> Option<Verdict> {
    let mut snap = snap.clone();
    snap["date"] = json!("2026-12-10");
    snap["site"] = json!("https://ex.fr/");
    evaluer(&lire(snap.to_string().as_bytes()).unwrap())
        .resultats
        .iter()
        .find(|c| c.controle == id)
        .map(|c| c.verdict)
}

fn page(html: &str) -> Value {
    json!({ "pages": [ { "url": "https://ex.fr/", "statut": 200, "html": html } ] })
}

fn jsonld(bloc: &str) -> Value {
    page(&format!(
        r#"<html><head><script type="application/ld+json">{bloc}</script></head><body></body></html>"#
    ))
}

fn sitemap(contenu: &str) -> Value {
    json!({ "sitemaps": [ { "url": "https://ex.fr/sitemap.xml", "statut": 200, "contenu": contenu } ] })
}

#[test]
fn t05_sitemap_texte() {
    let texte = sitemap("https://ex.fr/\nhttps://ex.fr/a\n");
    assert_eq!(verdict(&texte, "T05"), Some(Verdict::Conforme));
    let pas_un_sitemap = sitemap("<html>pas un sitemap");
    assert_eq!(verdict(&pas_un_sitemap, "T05"), Some(Verdict::NonConforme));
}

#[test]
fn t10_lastmod_annee_mois() {
    let xml = |lastmod: &str| {
        sitemap(&format!(
            "<urlset><url><loc>https://ex.fr/</loc><lastmod>{lastmod}</lastmod></url></urlset>"
        ))
    };
    for ok in ["2026", "2026-11", "2026-11-02", "2026-11-02T10:00+01:00"] {
        assert_eq!(verdict(&xml(ok), "T10"), Some(Verdict::Conforme), "{ok}");
    }
    assert_eq!(
        verdict(&xml("02/11/2026"), "T10"),
        Some(Verdict::NonConforme)
    );
}

#[test]
fn t20_sid_de_l_exemple_google() {
    let url = "https://example.com/category?category=dresses&sort=low-to-high&sid=789";
    let snap = json!({ "pages": [ { "url": url, "statut": 200, "html": "<html></html>" } ] });
    assert_eq!(verdict(&snap, "T20"), Some(Verdict::Conforme));
    let php =
        json!({ "pages": [ { "url": "https://ex.fr/?PHPSESSID=1", "statut": 200, "html": "" } ] });
    assert_eq!(verdict(&php, "T20"), Some(Verdict::ARevoir));
}

#[test]
fn t28_meta_http_equiv() {
    let html = r#"<html><head><meta http-equiv="Content-Type" content="text/html; charset=utf-8"></head></html>"#;
    let mut snap = page(html);
    snap["pages"][0]["en_tetes"] = json!({ "content-type": "text/html" });
    assert_eq!(verdict(&snap, "T28"), Some(Verdict::Conforme));
    snap["pages"][0]["html"] = json!("<html><head></head></html>");
    assert_eq!(verdict(&snap, "T28"), Some(Verdict::NonConforme));
}

#[test]
fn t29_codes_pris_en_charge_par_google() {
    let hreflang = |code: &str| {
        page(&format!(
            r#"<html><head><link rel="alternate" hreflang="{code}" href="https://ex.fr/x"></head></html>"#
        ))
    };
    for ok in ["en-GB", "fr", "zh-Hant", "zh-Hans-US", "x-default"] {
        assert_eq!(
            verdict(&hreflang(ok), "T29"),
            Some(Verdict::Conforme),
            "{ok}"
        );
    }
    for ko in ["es-419", "en-UK", "french"] {
        assert_eq!(
            verdict(&hreflang(ko), "T29"),
            Some(Verdict::NonConforme),
            "{ko}"
        );
    }
}

#[test]
fn o15_canonical_pose_par_javascript() {
    let mut snap = page("<html><head></head></html>");
    snap["pages"][0]["rendu"] =
        json!(r#"<html><head><link rel="canonical" href="https://ex.fr/"></head></html>"#);
    assert_eq!(verdict(&snap, "O15"), Some(Verdict::Conforme));
    // Un canonical du brut que JavaScript modifie reste à revoir.
    snap["pages"][0]["html"] =
        json!(r#"<html><head><link rel="canonical" href="https://ex.fr/autre"></head></html>"#);
    assert_eq!(verdict(&snap, "O15"), Some(Verdict::ARevoir));
}

#[test]
fn o20_lighthouse_13() {
    let psi = |audit: &str, score: f64| {
        json!({ "psi": [ { "url": "https://ex.fr/", "strategie": "mobile",
            "audits": { "performance": { audit: score } } } ] })
    };
    assert_eq!(
        verdict(&psi("lcp-discovery-insight", 1.0), "O20"),
        Some(Verdict::Conforme)
    );
    assert_eq!(
        verdict(&psi("lcp-lazy-loaded", 0.0), "O20"),
        Some(Verdict::ARevoir)
    );
}

#[test]
fn s07_fil_d_ariane_de_deux_elements() {
    let fil = |items: &str| {
        jsonld(&format!(
            r#"{{"@context":"https://schema.org","@type":"BreadcrumbList","itemListElement":[{items}]}}"#
        ))
    };
    let un = r#"{"@type":"ListItem","position":1,"name":"A","item":"https://autre.fr/"}"#;
    let deux = format!(r#"{un},{{"@type":"ListItem","position":2,"name":"B"}}"#);
    assert_eq!(verdict(&fil(&deux), "S07"), Some(Verdict::Conforme));
    assert_eq!(verdict(&fil(un), "S07"), Some(Verdict::NonConforme));
}

#[test]
fn s11_prix_en_specification_et_nom_court() {
    let offre = jsonld(
        r#"{"@context":"https://schema.org","@type":"Offer","availability":"BackOrder",
        "priceSpecification":{"@type":"PriceSpecification","price":9.99,"priceCurrency":"AUD"}}"#,
    );
    assert_eq!(verdict(&offre, "S11"), Some(Verdict::Conforme));
    let sans_prix =
        jsonld(r#"{"@context":"https://schema.org","@type":"Offer","priceCurrency":"EUR"}"#);
    assert_eq!(verdict(&sans_prix, "S11"), Some(Verdict::NonConforme));
}

#[test]
fn s12_note_en_pourcentage_ou_fraction() {
    let note = |v: &str| {
        jsonld(&format!(
            r#"{{"@context":"https://schema.org","@type":"AggregateRating","ratingValue":"{v}","reviewCount":3}}"#
        ))
    };
    for ok in ["60%", "6 / 10", "4"] {
        assert_eq!(verdict(&note(ok), "S12"), Some(Verdict::Conforme), "{ok}");
    }
    assert_eq!(verdict(&note("160%"), "S12"), Some(Verdict::NonConforme));
}

#[test]
fn s15_telephone_est_recommande() {
    let commerce = jsonld(
        r#"{"@context":"https://schema.org","@type":"LocalBusiness","name":"Ex",
        "address":{"@type":"PostalAddress","streetAddress":"1 rue A"}}"#,
    );
    assert_eq!(verdict(&commerce, "S15"), Some(Verdict::Conforme));
    let sans_nom = jsonld(
        r#"{"@context":"https://schema.org","@type":"LocalBusiness",
        "address":{"@type":"PostalAddress","streetAddress":"1 rue A"},"telephone":"+33 1"}"#,
    );
    assert_eq!(verdict(&sans_nom, "S15"), Some(Verdict::NonConforme));
}

#[test]
fn a04_seul_le_h1_est_requis() {
    let llms = |contenu: &str| json!({ "llms_txt": { "url": "https://ex.fr/llms.txt", "statut": 200, "contenu": contenu } });
    assert_eq!(verdict(&llms("# Ex\n"), "A04"), Some(Verdict::Conforme));
    assert_eq!(
        verdict(&llms("Ex\n> résumé\n"), "A04"),
        Some(Verdict::NonConforme)
    );
}

#[test]
fn q17_etat_inconnu_a_revoir() {
    let inspection = |etat: &str| json!({ "gsc": { "inspections": [ { "url": "https://ex.fr/", "page_fetch_state": etat } ] } });
    assert_eq!(
        verdict(&inspection("PAGE_FETCH_STATE_UNSPECIFIED"), "Q17"),
        Some(Verdict::ARevoir)
    );
    assert_eq!(
        verdict(&inspection("NOT_FOUND"), "Q17"),
        Some(Verdict::NonConforme)
    );
    assert_eq!(
        verdict(&inspection("SUCCESSFUL"), "Q17"),
        Some(Verdict::Conforme)
    );
}

#[test]
fn q19_les_avertissements_ne_sont_pas_critiques() {
    let sitemap = |errors: u64, warnings: u64| json!({ "gsc": { "sitemaps": [ { "path": "https://ex.fr/sitemap.xml", "errors": errors, "warnings": warnings } ] } });
    assert_eq!(verdict(&sitemap(0, 3), "Q19"), Some(Verdict::Conforme));
    assert_eq!(verdict(&sitemap(1, 0), "Q19"), Some(Verdict::NonConforme));
}
