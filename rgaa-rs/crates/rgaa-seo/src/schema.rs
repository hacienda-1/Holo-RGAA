//! Données structurées JSON-LD : contrôles par `@type` sur une liste de types figée.

use crate::html::Analyse;
use crate::pages::{Contexte, PageAnalysee};
use crate::site::date_w3c;
use crate::texte::{est_question, normaliser};
use crate::{Instantane, Sortie};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

/// Types schema.org reconnus (v1, relevés sur schema.org et Google Search Central, 2026-12).
const TYPES: &[&str] = &[
    "AboutPage",
    "AggregateOffer",
    "AggregateRating",
    "Answer",
    "Article",
    "Audience",
    "Blog",
    "BlogPosting",
    "Book",
    "Brand",
    "BreadcrumbList",
    "Car",
    "CheckoutPage",
    "CollectionPage",
    "ContactPage",
    "ContactPoint",
    "Corporation",
    "Country",
    "Course",
    "CourseInstance",
    "CreativeWork",
    "DataCatalog",
    "Dataset",
    "DiscussionForumPosting",
    "Duration",
    "EducationalOrganization",
    "EmployerAggregateRating",
    "Event",
    "FAQPage",
    "GeoCoordinates",
    "GovernmentOrganization",
    "HowTo",
    "HowToDirection",
    "HowToSection",
    "HowToStep",
    "HowToSupply",
    "HowToTool",
    "ImageObject",
    "ItemList",
    "ItemPage",
    "JobPosting",
    "LearningResource",
    "ListItem",
    "LocalBusiness",
    "Map",
    "MedicalOrganization",
    "MerchantReturnPolicy",
    "MonetaryAmount",
    "Movie",
    "MusicGroup",
    "NewsArticle",
    "NewsMediaOrganization",
    "NGO",
    "OfferShippingDetails",
    "Offer",
    "OpeningHoursSpecification",
    "Organization",
    "Person",
    "Place",
    "PostalAddress",
    "Product",
    "ProductGroup",
    "ProfilePage",
    "PropertyValue",
    "QAPage",
    "QuantitativeValue",
    "Question",
    "Quiz",
    "Rating",
    "Recipe",
    "Review",
    "SearchAction",
    "SearchResultsPage",
    "Service",
    "SiteNavigationElement",
    "SoftwareApplication",
    "SpeakableSpecification",
    "Store",
    "Thing",
    "TechArticle",
    "UnitPriceSpecification",
    "VideoObject",
    "VirtualLocation",
    "WebApplication",
    "WebPage",
    "WebPageElement",
    "WebSite",
    "WPFooter",
    "WPHeader",
    "Restaurant",
    "Hotel",
    "Dentist",
    "Physician",
    "Attorney",
    "AutoDealer",
    "BeautySalon",
    "ProfessionalService",
    "RealEstateAgent",
    "TravelAgency",
    "HealthAndBeautyBusiness",
    "FinancialService",
    "HomeAndConstructionBusiness",
    "SportsActivityLocation",
    "School",
    "CollegeOrUniversity",
    "Library",
    "Museum",
    "Event",
    "MusicEvent",
    "BusinessEvent",
    "EducationEvent",
    "SportsEvent",
    "Claim",
    "ClaimReview",
    "Speakable",
    "EntryPoint",
    "Language",
    "DefinedTerm",
    "DefinedTermSet",
    "Episode",
    "PodcastEpisode",
    "PodcastSeries",
];

const ORGANISATIONS: &[&str] = &[
    "Organization",
    "Corporation",
    "NGO",
    "EducationalOrganization",
    "GovernmentOrganization",
    "NewsMediaOrganization",
    "MedicalOrganization",
];
const ARTICLES: &[&str] = &["Article", "BlogPosting", "NewsArticle", "TechArticle"];
const COMMERCES: &[&str] = &[
    "LocalBusiness",
    "Restaurant",
    "Store",
    "Hotel",
    "Dentist",
    "Physician",
    "Attorney",
    "AutoDealer",
    "BeautySalon",
    "ProfessionalService",
    "RealEstateAgent",
    "TravelAgency",
    "FinancialService",
];
/// `ItemAvailability` de schema.org.
const DISPONIBILITES: &[&str] = &[
    "BackOrder",
    "Discontinued",
    "InStock",
    "InStoreOnly",
    "LimitedAvailability",
    "OnlineOnly",
    "OutOfStock",
    "PreOrder",
    "PreSale",
    "SoldOut",
];
const ISO_4217: &[&str] = &[
    "EUR", "USD", "GBP", "CHF", "CAD", "AUD", "JPY", "CNY", "SEK", "NOK", "DKK", "PLN", "CZK",
    "HUF", "RON", "BGN", "MAD", "TND", "XOF", "XAF", "BRL", "MXN", "INR",
];

/// Tous les nœuds typés d'un bloc, `@graph` et imbrications compris.
fn noeuds(v: &Value, sortie: &mut Vec<Map<String, Value>>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| noeuds(x, sortie)),
        Value::Object(m) => {
            if m.contains_key("@type") {
                sortie.push(m.clone());
            }
            for (k, x) in m {
                if k != "@context" {
                    noeuds(x, sortie);
                }
            }
        }
        _ => {}
    }
}

fn types(m: &Map<String, Value>) -> Vec<String> {
    match m.get("@type") {
        Some(Value::String(t)) => vec![t.clone()],
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|t| t.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
    .into_iter()
    .map(|t| {
        t.trim_start_matches("https://schema.org/")
            .trim_start_matches("http://schema.org/")
            .trim()
            .to_owned()
    })
    .filter(|t| !t.is_empty())
    .collect()
}

fn est(m: &Map<String, Value>, liste: &[&str]) -> bool {
    types(m).iter().any(|t| liste.contains(&t.as_str()))
}

fn texte(m: &Map<String, Value>, cle: &str) -> Option<String> {
    match m.get(cle)? {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Object(o) => o
            .get("name")
            .or_else(|| o.get("url"))
            .or_else(|| o.get("@id"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        Value::Array(a) => a.first().and_then(|x| match x {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => o
                .get("name")
                .or_else(|| o.get("url"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            _ => None,
        }),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// `author.name` non vide sur chaque auteur : une URL ou un `@id` seuls ne nomment personne.
fn auteur_nomme(m: &Map<String, Value>) -> bool {
    let nomme = |a: &Value| {
        a.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| !n.trim().is_empty())
    };
    match m.get("author") {
        Some(Value::Array(a)) => !a.is_empty() && a.iter().all(nomme),
        Some(v) => nomme(v),
        None => false,
    }
}

fn nombre(m: &Map<String, Value>, cle: &str) -> Option<f64> {
    match m.get(cle)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn domaine_reference(raw: &str) -> Option<&'static str> {
    let url = url::Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let host = url.domain()?;
    let host = host.strip_suffix('.').unwrap_or(host);
    ["wikidata.org", "wikipedia.org", "linkedin.com"]
        .into_iter()
        .find(|d| {
            host == *d
                || host
                    .strip_suffix(*d)
                    .is_some_and(|prefix| prefix.ends_with('.'))
        })
}

fn liste(m: &Map<String, Value>, cle: &str) -> Vec<Value> {
    match m.get(cle) {
        Some(Value::Array(a)) => a.clone(),
        Some(v) => vec![v.clone()],
        None => Vec::new(),
    }
}

/// Valeurs d'URL relatives dans les propriétés qui attendent une URL.
fn urls_relatives(v: &Value, sortie: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if matches!(
                    k.as_str(),
                    "url"
                        | "logo"
                        | "image"
                        | "item"
                        | "sameAs"
                        | "@id"
                        | "contentUrl"
                        | "thumbnailUrl"
                ) {
                    for u in match x {
                        Value::Array(a) => a.clone(),
                        v => vec![v.clone()],
                    } {
                        if let Some(u) = u.as_str() {
                            if !u.starts_with('#')
                                && !u.starts_with("http://")
                                && !u.starts_with("https://")
                                && !u.starts_with("_:")
                            {
                                sortie.push(u.to_owned());
                            }
                        }
                    }
                }
                urls_relatives(x, sortie);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| urls_relatives(x, sortie)),
        _ => {}
    }
}

/// Une page d'article : un nœud `Article` (ou dérivé) en JSON-LD, ou `og:type` = `article`.
pub(crate) fn est_article(p: &PageAnalysee<'_>) -> bool {
    p.brut
        .og
        .get("og:type")
        .is_some_and(|t| t.trim().eq_ignore_ascii_case("article"))
        || noeuds_page(p).iter().any(|n| est(n, ARTICLES))
}

pub(crate) fn noeuds_page(p: &PageAnalysee<'_>) -> Vec<Map<String, Value>> {
    let mut n = Vec::new();
    for v in p.brut.jsonld.iter().flatten() {
        noeuds(v, &mut n);
    }
    n
}

pub(crate) fn evaluer(instantane: &Instantane, ctx: &Contexte<'_>, s: &mut Sortie) {
    let mut nap: BTreeSet<String> = BTreeSet::new();
    let mut nap_vu = false;
    for p in ctx.pages.iter().filter(|p| p.ok()) {
        let sujet = p.page.url.as_str();
        let a = &p.brut;
        // S18 : JSON-LD seulement après rendu.
        if let Some(r) = &p.rendu {
            let apres = !r.jsonld.is_empty();
            if apres || !a.jsonld.is_empty() {
                s.si(
                    "S18",
                    !a.jsonld.is_empty(),
                    sujet,
                    json!({ "brut": a.jsonld.len(), "rendu": r.jsonld.len() }),
                );
            }
        }
        // S20 : microdonnées ou RDFa.
        if a.microdonnees {
            s.a_revoir("S20", sujet, json!({ "microdonnees_ou_rdfa": true }));
        } else {
            s.si("S20", true, sujet, json!({}));
        }
        if a.jsonld.is_empty() {
            continue;
        }
        for (i, bloc) in a.jsonld.iter().enumerate() {
            let sujet_bloc = format!("{sujet}#jsonld-{i}");
            let Ok(v) = bloc else { continue };
            // S02 : @context.
            // L'IRI exacte de schema.org, avec ou sans `/` final : pas une sous-chaîne.
            let iri = |c: &str| {
                let c = c.trim().trim_end_matches('/');
                c.eq_ignore_ascii_case("https://schema.org")
                    || c.eq_ignore_ascii_case("http://schema.org")
            };
            let vocab =
                |o: &Map<String, Value>| o.get("@vocab").and_then(Value::as_str).is_some_and(iri);
            let contexte = |v: &Value| match v.get("@context") {
                Some(Value::String(c)) => iri(c),
                Some(Value::Object(o)) => vocab(o),
                Some(Value::Array(a)) => a.iter().any(|c| match c {
                    Value::String(c) => iri(c),
                    Value::Object(o) => vocab(o),
                    _ => false,
                }),
                _ => false,
            };
            let ok = match v {
                Value::Array(a) => !a.is_empty() && a.iter().all(contexte),
                v => contexte(v),
            };
            s.si("S02", ok, &sujet_bloc, json!({}));
            // S03 : @type à la racine ou dans @graph.
            let racines: Vec<&Value> = match v {
                Value::Array(a) => a.iter().collect(),
                Value::Object(m) => match m.get("@graph") {
                    Some(Value::Array(g)) => g.iter().collect(),
                    _ => vec![v],
                },
                _ => vec![v],
            };
            // Un `@type` nul, vide ou non textuel ne type rien ; un `@graph` vide non plus.
            let sans_type = racines
                .iter()
                .filter(|r| r.as_object().map_or(true, |m| types(m).is_empty()))
                .count();
            s.si(
                "S03",
                !racines.is_empty() && sans_type == 0,
                &sujet_bloc,
                json!({ "noeuds_sans_type": sans_type, "noeuds": racines.len() }),
            );
            // S17 : URL relatives.
            let mut relatives = Vec::new();
            urls_relatives(v, &mut relatives);
            s.si(
                "S17",
                relatives.is_empty(),
                &sujet_bloc,
                json!({ "relatives": relatives }),
            );
        }

        let tous = noeuds_page(p);
        // S04 : types connus ; sans aucun type à vérifier, rien à certifier.
        let tous_types: BTreeSet<String> = tous.iter().flat_map(types).collect();
        let inconnus: BTreeSet<&String> = tous_types
            .iter()
            .filter(|t| !TYPES.contains(&t.as_str()))
            .collect();
        if tous_types.is_empty() {
            s.non_applicable("S04", sujet, json!({ "raison": "aucun @type" }));
        } else if inconnus.is_empty() {
            s.si("S04", true, sujet, json!({}));
        } else {
            s.a_revoir("S04", sujet, json!({ "inconnus": inconnus }));
        }
        for n in &tous {
            let t = types(n).join(",");
            let sujet_n = format!("{sujet}#{t}");
            if est(n, ORGANISATIONS) {
                let manque: Vec<&str> = ["name", "url", "logo"]
                    .into_iter()
                    .filter(|k| texte(n, k).is_none())
                    .collect();
                s.si(
                    "S05",
                    manque.is_empty(),
                    &sujet_n,
                    json!({ "manquants": manque }),
                );
                let same = liste(n, "sameAs");
                if !same.is_empty() {
                    let ok = same.iter().all(|u| {
                        u.as_str()
                            .is_some_and(|u| u.starts_with("https://") || u.starts_with("http://"))
                    });
                    s.si("S06", ok, &sujet_n, json!({ "same_as": same }));
                }
                let domaines: BTreeSet<_> = same
                    .iter()
                    .filter_map(Value::as_str)
                    .filter_map(domaine_reference)
                    .collect();
                s.si(
                    "G04",
                    !domaines.is_empty(),
                    &sujet_n,
                    json!({"domaines":domaines}),
                );
            }
            if est(n, &["BreadcrumbList"]) {
                let items = liste(n, "itemListElement");
                let positions: Vec<i64> = items
                    .iter()
                    .filter_map(|i| {
                        i.get("position")
                            .and_then(|p| p.as_i64().or_else(|| p.as_str()?.parse().ok()))
                    })
                    .collect();
                let suite = positions.len() == items.len()
                    && positions
                        .iter()
                        .enumerate()
                        .all(|(i, p)| *p == i as i64 + 1);
                // Google : « at least two ListItems ». Aucune source n'exige le même hôte.
                s.si(
                    "S07",
                    suite && items.len() >= 2,
                    &sujet_n,
                    json!({ "positions": positions }),
                );
            }
            if est(n, ARTICLES) {
                let date = texte(n, "datePublished");
                let date_ok = date.as_deref().and_then(date_w3c).is_some();
                let mut manque: Vec<&str> = ["headline", "image"]
                    .into_iter()
                    .filter(|k| texte(n, k).is_none())
                    .collect();
                if !date_ok {
                    manque.push("datePublished");
                }
                if !auteur_nomme(n) {
                    manque.push("author.name");
                }
                s.si(
                    "S08",
                    manque.is_empty(),
                    &sujet_n,
                    json!({ "manquants": manque }),
                );
            }
            // Deux horodatages complets : comparés à l'instant près, fuseau compris.
            let instant = |k: &str| {
                texte(n, k).and_then(|v| chrono::DateTime::parse_from_rfc3339(v.trim()).ok())
            };
            if let (Some(pub_), Some(modif)) = (instant("datePublished"), instant("dateModified")) {
                s.si(
                    "S09",
                    modif >= pub_,
                    &sujet_n,
                    json!({ "datePublished": pub_.to_rfc3339(), "dateModified": modif.to_rfc3339() }),
                );
            } else if let (Some(pub_), Some(modif)) = (
                texte(n, "datePublished").as_deref().and_then(date_w3c),
                texte(n, "dateModified").as_deref().and_then(date_w3c),
            ) {
                s.si(
                    "S09",
                    modif >= pub_,
                    &sujet_n,
                    json!({ "datePublished": pub_, "dateModified": modif }),
                );
            }
            if est(n, &["Product"]) {
                let ok = texte(n, "name").is_some()
                    && ["offers", "review", "aggregateRating"]
                        .iter()
                        .any(|k| n.contains_key(*k));
                s.si("S10", ok, &sujet_n, json!({}));
            }
            if est(n, &["Offer"]) {
                // `price` ou `priceSpecification.price` ; idem pour la devise.
                let spec = liste(n, "priceSpecification");
                let dans = |cle: &str| {
                    nombre(n, cle).is_some()
                        || spec
                            .iter()
                            .any(|v| v.as_object().is_some_and(|o| nombre(o, cle).is_some()))
                };
                let prix = dans("price");
                // La devise n'est que recommandée pour un extrait produit : vérifiée si présente.
                let devises: Vec<String> = texte(n, "priceCurrency")
                    .into_iter()
                    .chain(
                        spec.iter()
                            .filter_map(|v| texte(v.as_object()?, "priceCurrency")),
                    )
                    .collect();
                let devise = devises.iter().all(|d| {
                    ISO_4217.contains(&d.as_str())
                        || (d.len() == 3 && d.chars().all(|c| c.is_ascii_uppercase()))
                });
                // Les noms courts (`BackOrder`) valent l'URL schema.org.
                let dispo = texte(n, "availability").map_or(true, |d| {
                    let nom = d
                        .strip_prefix("https://schema.org/")
                        .or_else(|| d.strip_prefix("http://schema.org/"))
                        .unwrap_or(&d);
                    DISPONIBILITES.contains(&nom)
                });
                s.si(
                    "S11",
                    prix && devise && dispo,
                    &sujet_n,
                    json!({ "prix": prix, "devise": devise, "disponibilite": dispo }),
                );
            }
            if est(n, &["AggregateRating"]) {
                let pire = nombre(n, "worstRating").unwrap_or(1.0);
                let meilleur = nombre(n, "bestRating").unwrap_or(5.0);
                let note = nombre(n, "ratingValue");
                let compte = nombre(n, "ratingCount")
                    .or_else(|| nombre(n, "reviewCount"))
                    .unwrap_or(0.0);
                // Google accepte aussi une fraction (`6 / 10`) ou un pourcentage (`60%`).
                let relative = n
                    .get("ratingValue")
                    .and_then(Value::as_str)
                    .is_some_and(|v| {
                        let v = v.trim();
                        v.strip_suffix('%')
                            .and_then(|p| p.trim().parse::<f64>().ok())
                            .is_some_and(|p| (0.0..=100.0).contains(&p))
                            || v.split_once('/').is_some_and(|(a, b)| {
                                matches!((a.trim().parse::<f64>(), b.trim().parse::<f64>()),
                                (Ok(a), Ok(b)) if b > 0.0 && (0.0..=b).contains(&a))
                            })
                    });
                let ok =
                    (relative || note.is_some_and(|v| v >= pire && v <= meilleur)) && compte > 0.0;
                s.si(
                    "S12",
                    ok,
                    &sujet_n,
                    json!({ "ratingValue": note, "count": compte }),
                );
            }
            if est(n, &["FAQPage"]) {
                let questions = liste(n, "mainEntity");
                let sans = questions
                    .iter()
                    .filter(|q| {
                        q.get("acceptedAnswer")
                            .and_then(|a| a.get("text"))
                            .and_then(Value::as_str)
                            .map_or(true, |t| t.trim().is_empty())
                    })
                    .count();
                s.si(
                    "S13",
                    !questions.is_empty() && sans == 0,
                    &sujet_n,
                    json!({ "questions": questions.len(), "sans_reponse": sans }),
                );
                // A10 : questions visibles.
                let visibles: BTreeSet<String> = a
                    .titres
                    .iter()
                    .filter(|(_, t)| est_question(t))
                    .map(|(_, t)| normaliser(t).to_lowercase())
                    .collect();
                // Une question en accordéon (`summary`, `button`) n'est pas un titre : elle est
                // cherchée aussi dans le texte principal.
                let principal = a.texte_principal.as_deref().map(str::to_lowercase);
                let absentes: Vec<String> = questions
                    .iter()
                    .filter_map(|q| q.get("name").and_then(Value::as_str))
                    .map(|q| normaliser(q).to_lowercase())
                    .filter(|q| {
                        !visibles.contains(q)
                            && !principal.as_deref().is_some_and(|t| t.contains(q.as_str()))
                    })
                    .collect();
                if absentes.is_empty() || principal.is_some() {
                    s.si(
                        "A10",
                        absentes.is_empty(),
                        &sujet_n,
                        json!({ "absentes_de_la_page": absentes }),
                    );
                } else {
                    // Sans `main` ni `article`, l'absence ne s'établit pas.
                    s.non_evalue("A10",
                        &sujet_n,
                        json!({ "absentes_des_titres": absentes, "raison": "aucun contenu principal" }),
                    );
                }
            }
            if est(n, &["HowTo"]) {
                s.a_revoir(
                    "S14",
                    &sujet_n,
                    json!({ "raison": "résultat enrichi HowTo retiré par Google" }),
                );
            }
            if est(n, COMMERCES) {
                let adresse = n.get("address").is_some_and(|a| {
                    a.get("@type").and_then(Value::as_str) == Some("PostalAddress")
                        || a.get("streetAddress").is_some()
                });
                let tel = texte(n, "telephone");
                s.si(
                    "S15",
                    // Requis par Google : address et name ; telephone est recommandé.
                    adresse && texte(n, "name").is_some(),
                    &sujet_n,
                    json!({ "adresse": adresse, "nom": texte(n, "name").is_some() }),
                );
                nap_vu = true;
                let rue = n
                    .get("address")
                    .and_then(|a| a.get("streetAddress"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let chiffres: String = tel
                    .unwrap_or_default()
                    .chars()
                    .filter(char::is_ascii_digit)
                    .collect();
                nap.insert(format!(
                    "{}|{}|{}",
                    texte(n, "name").unwrap_or_default().to_lowercase(),
                    normaliser(rue).to_lowercase(),
                    chiffres
                ));
            }
            if est(
                n,
                &[
                    "Event",
                    "MusicEvent",
                    "BusinessEvent",
                    "EducationEvent",
                    "SportsEvent",
                ],
            ) {
                let ok = texte(n, "startDate")
                    .as_deref()
                    .and_then(date_w3c)
                    .is_some()
                    && n.contains_key("location");
                s.si("S16", ok, &sujet_n, json!({}));
            }
            // S19 : name/headline contre h1/title.
            if est(n, ARTICLES) || est(n, &["WebPage", "Product"]) {
                if let Some(nom) = texte(n, "headline").or_else(|| texte(n, "name")) {
                    let nom = normaliser(&nom).to_lowercase();
                    let ok = a
                        .titles
                        .iter()
                        .chain(a.titres.iter().filter(|(l, _)| *l == 1).map(|(_, t)| t))
                        .any(|t| normaliser(t).to_lowercase() == nom);
                    s.si("S19", ok, &sujet_n, json!({}));
                }
            }
        }
    }
    // S22 : un site sans aucune donnée structurée (JSON-LD, microdonnées ou RDFa).
    let lues: Vec<&PageAnalysee<'_>> = ctx.pages.iter().filter(|p| p.ok()).collect();
    if !lues.is_empty() {
        let presente = |a: &Analyse| !a.jsonld.is_empty() || a.microdonnees;
        let avec = lues
            .iter()
            .filter(|p| presente(&p.brut) || p.rendu.as_ref().is_some_and(presente))
            .count();
        let valeurs = json!({ "pages_lues": lues.len(), "pages_avec_donnees_structurees": avec });
        // Un HTML tronqué a pu perdre le bloc : l'absence ne s'établit pas.
        if avec == 0 && lues.iter().any(|p| p.page.html_tronque) {
            s.non_evalue("S22", &instantane.site, valeurs);
        } else {
            s.si("S22", avec > 0, &instantane.site, valeurs);
        }
    }
    if nap_vu {
        s.si(
            "G05",
            nap.len() == 1,
            &instantane.site,
            json!({ "variantes": nap.len() }),
        );
    }
}

#[test]
fn g04_verifie_le_domaine_et_non_le_texte_du_lien() {
    for url in [
        "https://example.org/linkedin.com",
        "https://example.org/?site=wikipedia.org",
        "https://notwikidata.org",
        "https://linkedin.com.example.org",
        "https://linkedin.com@example.org/",
        "ftp://linkedin.com/x",
    ] {
        assert_eq!(domaine_reference(url), None, "{url}");
    }
    for (url, domaine) in [
        ("https://fr.WIKIPEDIA.org/wiki/Exemple", "wikipedia.org"),
        ("https://www.linkedin.com/company/test", "linkedin.com"),
        ("https://wikidata.org./", "wikidata.org"),
    ] {
        assert_eq!(domaine_reference(url), Some(domaine));
    }
}
