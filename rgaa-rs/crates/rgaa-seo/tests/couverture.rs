//! Un instantané complet : chaque contrôle du moteur `seo` doit produire au moins
//! un résultat, et deux évaluations du même instantané doivent être identiques.

use rgaa_seo::{evaluer, lire, referentiel, Moteur, Nature, Verdict};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const ACCUEIL: &str = r#"<!DOCTYPE html><html lang="fr"><head>
<meta charset="utf-8"><title>Logiciel CRM pour les petites entreprises françaises</title>
<meta name="description" content="Un logiciel CRM simple pour suivre vos clients, vos devis et vos relances commerciales sans tableur, avec essai gratuit.">
<meta name="robots" content="index,follow">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta property="og:title" content="CRM"><meta property="og:description" content="CRM">
<meta property="og:image" content="https://ex.fr/og.png"><meta property="og:url" content="https://ex.fr/">
<link rel="canonical" href="https://ex.fr/">
<link rel="alternate" hreflang="fr" href="https://ex.fr/"><link rel="alternate" hreflang="en" href="https://ex.fr/en/">
<link rel="alternate" hreflang="x-default" href="https://ex.fr/">
<script type="application/ld+json">{"@context":"https://schema.org","@graph":[
 {"@type":"Organization","name":"Ex","url":"https://ex.fr/","logo":"https://ex.fr/logo.png","sameAs":["https://www.wikidata.org/wiki/Q1"]},
 {"@type":"BreadcrumbList","itemListElement":[{"@type":"ListItem","position":1,"item":"https://ex.fr/"}]},
 {"@type":"Article","headline":"Logiciel CRM pour les petites entreprises françaises","image":"https://ex.fr/a.png","datePublished":"2026-01-01","dateModified":"2026-06-01","author":{"@type":"Person","name":"Ana"}},
 {"@type":"Product","name":"CRM","offers":{"@type":"Offer","price":"19","priceCurrency":"EUR","availability":"https://schema.org/InStock"},
  "aggregateRating":{"@type":"AggregateRating","ratingValue":"4.5","ratingCount":"12"}},
 {"@type":"FAQPage","mainEntity":[{"@type":"Question","name":"Combien coûte un CRM ?","acceptedAnswer":{"@type":"Answer","text":"19 euros."}}]},
 {"@type":"HowTo","name":"x"},
 {"@type":"LocalBusiness","name":"Ex","telephone":"+33 1 23 45 67 89","address":{"@type":"PostalAddress","streetAddress":"1 rue A"}},
 {"@type":"Event","name":"Salon","startDate":"2026-03-01","location":{"@type":"Place","name":"Paris"}},
 {"@type":"MachinInconnu","url":"/relative"}
]}</script>
</head><body>
<div itemscope itemtype="https://schema.org/Thing"></div>
<main>
<h1>Logiciel CRM pour les petites entreprises</h1>
<p>Le logiciel CRM aide les équipes à suivre leurs clients. Demander une démo.</p>
<h2>Combien coûte un CRM ?</h2>
<p>Un logiciel CRM coûte en général entre dix et cinquante euros par utilisateur et par mois, selon les fonctions choisies, le nombre de contacts, les intégrations souhaitées et le niveau de support attendu par votre équipe commerciale au quotidien.</p>
<h2>Qu'est-ce que un CRM</h2>
<p>Un CRM est un outil de gestion de la relation client.</p>
<h2>Comment choisir un CRM</h2>
<ol><li>Lister les besoins</li><li>Comparer</li></ol>
<table><tr><th>Offre</th><th>Prix</th></tr><tr><td>A</td><td>19</td></tr></table>
<p>Selon une étude, 72 % des PME utilisent un tableur.</p>
<blockquote>Un CRM change tout.</blockquote>
<time datetime="2026-06-01">1er juin 2026</time>
<img src="https://ex.fr/a.png" width="10" height="10"><img src="http://ex.fr/b.png">
</main>
<a href="/contact">Contact</a><a href="/mentions-legales">Mentions</a><a href="/a-propos">À propos</a>
<a href="/blog/page/2/">Blog</a><a href="/old" rel="nofollow">Ancien</a><a href="/en/">EN</a>
<a href="javascript:void(0)">x</a>
</body></html>"#;

fn page_simple(url: &str, lang: &str, corps: &str, extra_head: &str) -> String {
    format!(
        r#"<html lang="{lang}"><head><title>Page {url} du site exemple pour les tests</title>
<meta name="description" content="Description de la page {url} utilisée pour vérifier les contrôles du référentiel SEO.">
{extra_head}</head><body><main><h1>Titre principal de la page {url}</h1>{corps}</main>
<a href="https://ex.fr/">Accueil</a></body></html>"#
    )
}

fn long_texte(graine: &str) -> String {
    (0..80)
        .map(|i| format!("{graine}{i}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn instantane() -> Value {
    let anglais = format!(
        "<p>The page was updated by the team. It is short. {}</p>",
        long_texte("word")
    );
    let mois: Vec<Value> = (0..24)
        .map(|i| {
            json!([
                format!("2025-{:02}", i % 12 + 1),
                if i < 12 { 20.0 } else { 40.0 + f64::from(i) }
            ])
        })
        .collect();
    let ligne = |q: &str, p: &str, c: f64, i: f64, pos: f64| json!({ "requete": q, "page": p, "clics": c, "impressions": i, "position": pos });
    json!({
        "date": "2026-12-10",
        "site": "https://ex.fr/",
        "pages": [
            { "url": "https://ex.fr/", "statut": 200, "html": ACCUEIL, "rendu": ACCUEIL,
              "en_tetes": { "content-type": "text/html; charset=utf-8", "x-robots-tag": "noarchive" },
              "redirections": [ { "url": "http://ex.fr/", "statut": 301 }, { "url": "https://ex.fr/", "statut": 200 } ],
              "ressources": [ { "url": "https://ex.fr/a.png", "octets": 300000, "type_mime": "image/png" }, { "url": "http://cdn.ex.fr/x.js" } ],
              "profondeur": 0 },
            { "url": "https://ex.fr/en/", "statut": 200,
              "html": page_simple("en", "en", &anglais, r#"<link rel="alternate" hreflang="fr" href="https://ex.fr/"><link rel="alternate" hreflang="en" href="https://ex.fr/en/">"#) },
            { "url": "https://ex.fr/blog/page/2/", "statut": 200,
              "html": page_simple("blog2", "fr", &format!("<p>{}</p>", long_texte("mot")), r#"<link rel="canonical" href="https://ex.fr/blog/">"#) },
            { "url": "https://ex.fr/blog/", "statut": 200,
              "html": page_simple("blog", "fr", &format!("<p>{}</p>", long_texte("mot")), r#"<link rel="canonical" href="https://ex.fr/blog/">"#) },
            { "url": "https://ex.fr/old", "statut": 404, "html": "" },
            { "url": "https://ex.fr/orpheline?PHPSESSID=1", "statut": 200, "html": page_simple("orph", "de", "<p>Kurz.</p>", "") }
        ],
        "robots_txt": { "url": "https://ex.fr/robots.txt", "statut": 200,
            "contenu": "User-agent: Google-Extended\nDisallow: /\n\nUser-agent: *\nAllow: /\n\nSitemap: https://ex.fr/sitemap.xml\n" },
        "sitemaps": [ { "url": "https://ex.fr/sitemap.xml", "statut": 200, "contenu":
            "<?xml version=\"1.0\"?><urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\"><url><loc>https://ex.fr/</loc><lastmod>2026-11-01</lastmod></url><url><loc>https://ex.fr/en/</loc><lastmod>2027-01-01</lastmod></url><url><loc>https://ex.fr/blog/</loc></url><url><loc>https://ex.fr/orpheline?PHPSESSID=1</loc></url></urlset>" } ],
        "llms_txt": { "url": "https://ex.fr/llms.txt", "statut": 200, "contenu": "# Ex\n\n> CRM simple.\n\n## Docs\n- [Prix](https://ex.fr/prix)\n- [Ailleurs](https://autre.fr/x)\n" },
        "indexnow": { "url": "https://ex.fr/abc.txt", "statut": 200, "contenu": "abc" },
        "variantes": [
            { "depart": "http://ex.fr/", "sauts": [ { "url": "http://ex.fr/", "statut": 301 }, { "url": "https://ex.fr/", "statut": 200 } ] },
            { "depart": "https://www.ex.fr/", "sauts": [ { "url": "https://www.ex.fr/", "statut": 301 }, { "url": "https://ex.fr/", "statut": 200 } ] }
        ],
        "gsc": {
            "courant": [
                ligne("logiciel crm", "https://ex.fr/", 30.0, 1000.0, 1.2),
                ligne("crm gratuit", "https://ex.fr/", 5.0, 1000.0, 1.3),
                ligne("crm pme", "https://ex.fr/blog/", 40.0, 800.0, 1.1),
                ligne("meilleur crm", "https://ex.fr/blog/", 2.0, 900.0, 1.4),
                ligne("comment choisir un logiciel crm pour une pme", "https://ex.fr/en/", 9.0, 200.0, 1.0),
                { "page": "https://ex.fr/", "appareil": "MOBILE", "clics": 10.0, "impressions": 1000.0, "position": 2.0 },
                { "page": "https://ex.fr/", "appareil": "DESKTOP", "clics": 50.0, "impressions": 1000.0, "position": 2.0 }
            ],
            "base": [
                ligne("logiciel crm", "https://ex.fr/", 100.0, 300.0, 4.5),
                ligne("crm pme", "https://ex.fr/blog/", 41.0, 820.0, 1.0)
            ],
            "pages_90j": [ { "page": "https://ex.fr/", "clics": 1.0, "impressions": 10.0, "position": 2.0 },
                           { "page": "https://ex.fr/hors-sitemap", "clics": 1.0, "impressions": 5.0, "position": 9.0 } ],
            "inspections": [ { "url": "https://ex.fr/en/", "coverage_state": "Crawled - currently not indexed",
                "indexing_state": "BLOCKED_BY_META_TAG", "robots_txt_state": "ALLOWED", "page_fetch_state": "SUCCESSFUL",
                "google_canonical": "https://ex.fr/", "user_canonical": "https://ex.fr/en/",
                "last_crawl_time": "2026-05-01T00:00:00Z", "resultats_enrichis": [ ["FAQ", "FAIL"] ] } ],
            "sitemaps": [ { "path": "https://ex.fr/sitemap.xml", "errors": 0, "warnings": 2, "last_downloaded": "2026-12-01T00:00:00Z" } ],
            "apparences": [ ["FAQ_RICH_RESULT", 100.0] ]
        },
        "ga4": {
            "courant": [
                { "page_entree": "/", "source": "google", "canal": "Organic Search", "sessions": 20.0, "taux_engagement": 0.6 },
                { "page_entree": "/blog/", "source": "google", "canal": "Organic Search", "sessions": 150.0, "taux_engagement": 0.2 },
                { "page_entree": "/en/", "source": "bing", "canal": "Organic Search", "sessions": 120.0, "taux_engagement": 0.5 },
                { "page_entree": "/old", "source": "direct", "canal": "Direct", "sessions": 110.0, "taux_engagement": 0.4 },
                { "page_entree": "/", "source": "chatgpt.com", "canal": "Referral", "sessions": 300.0, "taux_engagement": 0.7 }
            ],
            "base": [
                { "page_entree": "/", "source": "google", "canal": "Organic Search", "sessions": 200.0 },
                { "page_entree": "/", "source": "chatgpt.com", "canal": "Referral", "sessions": 100.0 }
            ],
            "sur_90j": [ { "page_entree": "/blog/", "source": "google", "canal": "Organic Search", "sessions": 500.0, "evenements_cles": 0.0 } ]
        },
        "crux": [
            { "cible": "https://ex.fr/", "niveau": "url", "lcp_ms": 3000.0, "inp_ms": 150.0, "cls": 0.3, "fcp_ms": 1500.0, "ttfb_ms": 900.0 },
            { "cible": "https://ex.fr", "niveau": "origin", "lcp_ms": 2000.0 }
        ],
        "crux_absents": [ "https://ex.fr/blog/", "https://autre.fr/" ],
        "psi": [
            { "url": "https://ex.fr/", "strategie": "mobile", "audits": {
                "performance": { "render-blocking-resources": 0.4, "lcp-lazy-loaded": 0.0 },
                "seo": { "document-title": 1.0, "crawlable-anchors": 0.0 },
                "accessibility": { "image-alt": 0.0 } } },
            { "url": "https://ex.fr/", "strategie": "desktop", "audits": { "performance": {} } }
        ],
        "trends": [ { "terme": "logiciel crm", "mois": mois } ]
    })
}

fn rapport() -> rgaa_seo::Rapport {
    let octets = serde_json::to_vec(&instantane()).unwrap();
    evaluer(&lire(&octets).unwrap())
}

#[test]
fn chaque_controle_du_moteur_seo_produit_un_resultat() {
    let r = rapport();
    let emises: BTreeSet<&str> = r.resultats.iter().map(|c| c.controle.as_str()).collect();
    let attendues: BTreeSet<&str> = referentiel()
        .controles
        .iter()
        .filter(|r| r.moteur == Moteur::Seo)
        .map(|r| r.id.as_str())
        .collect();
    let manquantes: Vec<_> = attendues.difference(&emises).collect();
    assert!(
        manquantes.is_empty(),
        "contrôles jamais émis : {manquantes:?}"
    );
    let inconnues: Vec<_> = emises.difference(&attendues).collect();
    assert!(
        inconnues.is_empty(),
        "contrôles hors référentiel : {inconnues:?}"
    );
}

#[test]
fn evaluation_rejouable() {
    let a = serde_json::to_string(&rapport()).unwrap();
    let b = serde_json::to_string(&rapport()).unwrap();
    assert_eq!(a, b);
}

#[test]
fn verdicts_attendus_sur_l_instantane() {
    let r = rapport();
    let verdict = |regle: &str, sujet: &str| {
        r.resultats
            .iter()
            .find(|c| c.controle == regle && c.sujet.starts_with(sujet))
            .map(|c| c.verdict)
    };
    // Exigence : conforme ou non conforme.
    assert_eq!(verdict("T13", "https://ex.fr/"), Some(Verdict::Conforme));
    assert_eq!(verdict("T26", "https://ex.fr/"), Some(Verdict::NonConforme));
    assert_eq!(
        verdict("T10", "https://ex.fr/sitemap.xml"),
        Some(Verdict::NonConforme)
    );
    // Recommandation : un écart vaut « à revoir ».
    assert_eq!(
        verdict("T20", "https://ex.fr/orpheline"),
        Some(Verdict::ARevoir)
    );
    assert_eq!(verdict("T23", "https://ex.fr/old"), Some(Verdict::ARevoir));
    assert_eq!(
        verdict("A02", "https://ex.fr/robots.txt"),
        Some(Verdict::ARevoir)
    );
    assert_eq!(
        verdict("O13", "https://ex.fr/blog/page/2/"),
        Some(Verdict::Conforme)
    );
    // Repère : un écart vaut « à revoir ».
    assert_eq!(verdict("Q14", "https://ex.fr/en/"), Some(Verdict::ARevoir));
    assert_eq!(
        verdict("S21", "https://ex.fr/en/#FAQ"),
        Some(Verdict::NonConforme)
    );
    assert_eq!(
        verdict("P01", "https://ex.fr/ (url)"),
        Some(Verdict::ARevoir)
    );
    assert_eq!(
        verdict("P03", "https://ex.fr/ (url)"),
        Some(Verdict::ARevoir)
    );
    // Repère : un repli sur l'origine ne vaut jamais « conforme » ; sans donnée, rien n'est mesuré.
    assert_eq!(
        verdict("P06", "https://ex.fr/blog/"),
        Some(Verdict::RienASignaler)
    );
    assert_eq!(
        verdict("P06", "https://autre.fr/"),
        Some(Verdict::NonEvalue)
    );
    assert_eq!(verdict("Y05", "https://ex.fr/old"), Some(Verdict::ARevoir));
    assert_eq!(verdict("S04", "https://ex.fr/"), Some(Verdict::ARevoir));
    assert_eq!(
        verdict("S17", "https://ex.fr/#jsonld-0"),
        Some(Verdict::ARevoir)
    );
}

fn natures() -> std::collections::BTreeMap<&'static str, Nature> {
    referentiel()
        .controles
        .iter()
        .map(|c| (c.id.as_str(), c.nature))
        .collect()
}

/// Les trois règles de verdict, sur l'instantané de référence qui exerce les 165 contrôles :
/// seule une exigence conclut « non conforme », un repère ne conclut jamais « conforme »,
/// et une recommandation ne conclut jamais « rien à signaler ».
#[test]
fn le_verdict_depend_de_la_nature_du_controle() {
    let r = rapport();
    let natures = natures();
    for c in &r.resultats {
        let nature = natures[c.controle.as_str()];
        match c.verdict {
            Verdict::NonConforme => {
                assert_eq!(nature, Nature::Exigence, "{} rend non_conforme", c.controle);
            }
            Verdict::Conforme => {
                assert_ne!(nature, Nature::Repere, "{} rend conforme", c.controle);
            }
            Verdict::RienASignaler => {
                assert_eq!(
                    nature,
                    Nature::Repere,
                    "{} rend rien_a_signaler",
                    c.controle
                );
            }
            _ => {}
        }
    }
    // Les trois natures sont exercées, sinon le test ne prouve rien.
    for nature in [Nature::Exigence, Nature::Recommandation, Nature::Repere] {
        assert!(
            r.resultats
                .iter()
                .any(|c| natures[c.controle.as_str()] == nature),
            "aucun résultat pour {nature:?}"
        );
    }
    assert!(r
        .resultats
        .iter()
        .any(|c| c.verdict == Verdict::NonConforme));
    assert!(r
        .resultats
        .iter()
        .any(|c| c.verdict == Verdict::RienASignaler));
}

/// Un instantané sans donnée Google ni fichier du site ne mesure rien de ce qui en dépend :
/// ces contrôles sont « non évalués », jamais « à revoir » ni « conforme ».
#[test]
fn rien_de_mesure_donne_non_evalue() {
    let i = lire(br#"{ "date": "2026-12-10", "site": "https://ex.fr/" }"#).unwrap();
    let r = evaluer(&i);
    assert!(!r.resultats.is_empty());
    assert!(
        r.resultats.iter().all(|c| c.verdict == Verdict::NonEvalue),
        "{:?}",
        r.resultats
            .iter()
            .filter(|c| c.verdict != Verdict::NonEvalue)
            .collect::<Vec<_>>()
    );
    let ids: BTreeSet<&str> = r.resultats.iter().map(|c| c.controle.as_str()).collect();
    for id in [
        "T03", "Q01", "Q05", "Y01", "P01", "P07", "R02", "O01", "S02",
    ] {
        let attendu = id != "Q01"; // Q01 est du moteur « existant ».
        assert_eq!(ids.contains(id), attendu, "{id}");
    }
}

#[test]
fn aucune_requete_en_clair_dans_le_rapport() {
    let texte = serde_json::to_string(&rapport()).unwrap();
    for q in ["logiciel crm", "crm gratuit", "crm pme", "meilleur crm"] {
        assert!(
            !texte.contains(&format!("\"{q}\"")),
            "requête en clair : {q}"
        );
    }
}

#[test]
fn instantane_trop_gros_refuse() {
    let gros = vec![b' '; rgaa_seo::INSTANTANE_OCTETS_MAX + 1];
    assert_eq!(lire(&gros).unwrap_err(), rgaa_seo::Erreur::TropGros);
}

#[test]
fn referentiel_coherent() {
    let c = referentiel();
    assert_eq!(c.controles.len(), 165);
    let ids: BTreeSet<&str> = c.controles.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids.len(), c.controles.len(), "IDs en double");
}

/// #933 : le catalogue ne doit pas contredire le code des contrôles « existant ».
/// Q01 (striking distance) est porté par `rgaa-research::Seuils::default()` qui
/// applique la décision D10 (#751) : positions 5 à 20 et ≥ 100 impressions.
/// L'intitulé du référentiel doit décrire cette même plage, pas une autre.
#[test]
fn q01_intitule_aligne_sur_la_decision_d10() {
    let q01 = referentiel()
        .controles
        .iter()
        .find(|c| c.id == "Q01")
        .expect("Q01 au référentiel");
    assert!(
        q01.intitule.contains("5 à 20"),
        "Q01 doit décrire la plage D10 (positions 5 à 20), trouvé : {:?}",
        q01.intitule
    );
    assert!(
        q01.intitule.contains("impressions"),
        "Q01 doit mentionner le seuil d'impressions, trouvé : {:?}",
        q01.intitule
    );
}

#[test]
fn une_mesure_vide_ou_en_erreur_ne_vaut_pas_couverture() {
    let i = rgaa_seo::lire(
        br#"{ "date": "2026-12-10", "site": "https://ex.fr/",
          "crux": [{ "cible": "https://ex.fr", "niveau": "origin" }],
          "crux_absents": ["https://ex.fr/a"],
          "psi": [
            { "url": "https://ex.fr/", "strategie": "mobile", "audits": { "performance": { "lcp": 0.95 } } },
            { "url": "https://ex.fr/", "strategie": "desktop", "audits": {} },
            { "url": "https://ex.fr/b", "strategie": "mobile", "audits": { "performance": { "lcp": null } } }
          ] }"#,
    )
    .unwrap();
    let r = rgaa_seo::evaluer(&i);
    let v = |regle: &str, sujet: &str| {
        r.resultats
            .iter()
            .find(|c| c.controle == regle && c.sujet == sujet)
            .map(|c| c.verdict)
    };
    // Une origine CrUX sans métrique n'est pas un repli : rien n'est mesuré.
    assert_eq!(v("P06", "https://ex.fr/a"), Some(Verdict::NonEvalue));
    // Un résultat desktop sans audit noté ne couvre pas le desktop.
    assert_eq!(v("P10", "https://ex.fr/"), Some(Verdict::ARevoir));
    // Un audit sans score n'est pas un audit réussi : rien n'est mesuré.
    assert_eq!(
        v("P07", "https://ex.fr/b (mobile)"),
        Some(Verdict::NonEvalue)
    );
}

#[test]
fn q11_et_q13_ne_concluent_pas_sans_preuve() {
    let i = lire(
        br#"{ "date": "2026-12-10", "site": "https://ex.fr/",
          "gsc": {
            "courant": [
              { "page": "https://ex.fr/", "appareil": "MOBILE", "clics": 20.0, "impressions": 1000.0, "position": 2.0 },
              { "page": "https://ex.fr/", "appareil": "DESKTOP", "clics": 0.0, "impressions": 1000.0, "position": 2.0 }
            ],
            "inspections": [ { "url": "https://ex.fr/exclue", "coverage_state": "Excluded by noindex tag" } ]
          } }"#,
    )
    .unwrap();
    let r = evaluer(&i);
    let verdict = |regle: &str| {
        r.resultats
            .iter()
            .find(|c| c.controle == regle)
            .map(|c| c.verdict)
    };
    // Aucun clic desktop face à 20 clics mobiles : pas un écart nul.
    assert_eq!(verdict("Q11"), Some(Verdict::ARevoir));
    // Sans sitemap, l'appartenance de la page n'est pas établie : Q13 n'est pas évalué.
    assert_eq!(verdict("Q13"), Some(Verdict::NonEvalue));
}

#[test]
fn donnees_structurees_sans_faux_conforme() {
    let html = r#"<html><head>
      <script type="application/ld+json">{"@context":"https://example.org/schema.org","@type":null}</script>
      <script type="application/ld+json">{"@context":["https://schema.org/"],"@type":"Article","headline":"H","image":"https://ex.fr/i.png",
        "author":{"url":"https://ex.fr/bio"},"datePublished":"2026-12-01T16:00:00Z","dateModified":"2026-12-01T09:00:00Z"}</script>
      <script type="application/ld+json">{"@context":"https://schema.org","@type":"FAQPage","mainEntity":[
        {"@type":"Question","name":"Qu'est-ce que NFC ?","acceptedAnswer":{"@type":"Answer","text":"Une norme."}}]}</script>
      </head><body><main><details><summary>Qu'est-ce que NFC ?</summary><p>Une norme.</p></details></main></body></html>"#;
    let snap = json!({ "date": "2026-12-10", "site": "https://ex.fr/",
        "pages": [ { "url": "https://ex.fr/", "statut": 200, "html": html } ] });
    let i = lire(snap.to_string().as_bytes()).unwrap();
    let r = evaluer(&i);
    let v = |regle: &str, fin: &str| {
        r.resultats
            .iter()
            .find(|c| c.controle == regle && c.sujet.ends_with(fin))
            .map(|c| c.verdict)
    };
    // Un chemin qui contient « schema.org » n'est pas le contexte schema.org.
    assert_eq!(v("S02", "#jsonld-0"), Some(Verdict::ARevoir));
    assert_eq!(v("S02", "#jsonld-1"), Some(Verdict::Conforme));
    // `@type: null` ne type rien.
    assert_eq!(v("S03", "#jsonld-0"), Some(Verdict::ARevoir));
    // Un auteur sans `name` ; une modification sept heures avant la publication.
    assert_eq!(v("S08", "#Article"), Some(Verdict::ARevoir));
    assert_eq!(v("S09", "#Article"), Some(Verdict::ARevoir));
    // La question en accordéon est visible.
    assert_eq!(v("A10", "#FAQPage"), Some(Verdict::Conforme));
}

#[test]
fn deux_bugs_corriges_o02_et_s16() {
    // O02 : le <title> d'une icône SVG ne compte pas comme un second titre de page.
    // S16 : la date d'événement de l'exemple officiel de Google (sans secondes) est valide.
    let html = r#"<html><head><title>Accueil</title>
      <script type="application/ld+json">{"@context":"https://schema.org","@type":"Event","name":"Salon",
        "startDate":"2025-07-21T19:00-05:00","location":{"@type":"Place","name":"Paris"}}</script>
      </head><body><main><h1>Accueil</h1><svg><title>Logo</title></svg></main></body></html>"#;
    let snap = json!({ "date": "2026-12-10", "site": "https://ex.fr/",
        "pages": [ { "url": "https://ex.fr/", "statut": 200, "html": html } ] });
    let r = evaluer(&lire(snap.to_string().as_bytes()).unwrap());
    let v = |id: &str| {
        r.resultats
            .iter()
            .find(|c| c.controle == id)
            .map(|c| c.verdict)
    };
    assert_eq!(v("O02"), Some(Verdict::Conforme));
    assert_eq!(v("S16"), Some(Verdict::Conforme));
}
