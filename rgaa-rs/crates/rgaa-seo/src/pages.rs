//! Analyse des pages et contrôles qui se décident sur une page seule.

use crate::html::{analyser as analyser_html, Analyse, Bloc};
use crate::schema;
use crate::texte::{self, est_question, mots};
use crate::{Instantane, Page, Sortie};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

/// CLS « bon » (p75), seuil publié sur web.dev ; le même que P03.
const CLS_BON: f64 = 0.1;

pub(crate) struct PageAnalysee<'a> {
    pub page: &'a Page,
    pub url: Option<Url>,
    pub brut: Analyse,
    pub rendu: Option<Analyse>,
    /// Sans `noindex` dans les meta robots ni dans `X-Robots-Tag`.
    pub indexable: bool,
    pub dans_sitemap: bool,
}

impl PageAnalysee<'_> {
    pub(crate) fn ok(&self) -> bool {
        (200..300).contains(&self.page.statut) && !self.page.html.is_empty()
    }

    /// Le canonical résolu, si toutes les déclarations désignent la même URL lisible.
    pub(crate) fn canonical(&self) -> Option<String> {
        canonique(&self.brut)
    }

    pub(crate) fn x_robots(&self) -> String {
        self.page
            .en_tetes
            .get("x-robots-tag")
            .map(|v| v.to_lowercase())
            .unwrap_or_default()
    }
}

pub(crate) struct SitemapLu {
    pub url: String,
    pub bien_forme: bool,
    /// Pages (`urlset/url/loc`).
    pub locs: Vec<String>,
    /// Fichiers sitemap d'un index (`sitemapindex/sitemap/loc`) : pas des pages.
    pub fils: Vec<String>,
    pub lastmods: Vec<String>,
    pub octets: u64,
}

pub(crate) struct Contexte<'a> {
    pub pages: Vec<PageAnalysee<'a>>,
    pub sitemaps: Vec<SitemapLu>,
    pub urls_sitemap: BTreeSet<String>,
    pub site: Option<Url>,
}

impl Contexte<'_> {
    pub(crate) fn page(&self, url: &str) -> Option<&PageAnalysee<'_>> {
        let cle = cle(url)?;
        self.pages
            .iter()
            .find(|p| cle_page(p).as_ref() == Some(&cle))
    }
}

/// URL sans fragment, pour comparer deux adresses.
pub(crate) fn cle(url: &str) -> Option<String> {
    let mut u = Url::parse(url).ok()?;
    u.set_fragment(None);
    Some(u.to_string())
}

pub(crate) fn cle_page(p: &PageAnalysee<'_>) -> Option<String> {
    p.url.as_ref().and_then(|u| cle(u.as_str()))
}

pub(crate) fn resoudre(base: Option<&Url>, href: &str) -> Option<String> {
    let u = match base {
        Some(b) => b.join(href.trim()).ok()?,
        None => Url::parse(href.trim()).ok()?,
    };
    cle(u.as_str())
}

/// La cible commune des déclarations canonical ; `None` si aucune, illisible ou contradictoire.
fn canonique(a: &Analyse) -> Option<String> {
    let mut cibles = a
        .canonicals
        .iter()
        .map(|(h, _)| resoudre(a.base.as_ref(), h));
    let premiere = cibles.next()??;
    cibles
        .all(|c| c.as_ref() == Some(&premiere))
        .then_some(premiere)
}

pub(crate) fn meme_hote(a: &Url, b: &Url) -> bool {
    a.host_str() == b.host_str()
}

fn lire_sitemap(url: &str, contenu: &str, octets: Option<u64>) -> SitemapLu {
    let mut lu = SitemapLu {
        url: url.to_owned(),
        bien_forme: false,
        locs: Vec::new(),
        fils: Vec::new(),
        lastmods: Vec::new(),
        octets: octets.unwrap_or(contenu.len() as u64),
    };
    if let Ok(doc) = roxmltree::Document::parse(contenu) {
        lu.bien_forme = true;
        for n in doc.descendants().filter(roxmltree::Node::is_element) {
            let texte = n.text().unwrap_or_default().trim().to_owned();
            let parent = n.parent_element().map(|p| p.tag_name().name());
            match (n.tag_name().name(), parent) {
                ("loc", Some("url")) => lu.locs.push(texte),
                ("loc", Some("sitemap")) => lu.fils.push(texte),
                ("lastmod", _) => lu.lastmods.push(texte),
                _ => {}
            }
        }
    } else {
        // Google accepte aussi un fichier texte, une URL par ligne.
        let lignes: Vec<&str> = contenu
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let urls = |l: &&str| Url::parse(l).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
        if !lignes.is_empty() && lignes.iter().all(urls) {
            lu.bien_forme = true;
            lu.locs = lignes.into_iter().map(str::to_owned).collect();
        }
    }
    lu
}

pub(crate) fn analyser(instantane: &Instantane) -> Contexte<'_> {
    let sitemaps: Vec<SitemapLu> = instantane
        .sitemaps
        .iter()
        .filter(|f| (200..300).contains(&f.statut))
        .map(|f| lire_sitemap(&f.url, &f.contenu, f.octets))
        .collect();
    let urls_sitemap: BTreeSet<String> = sitemaps
        .iter()
        .flat_map(|s| s.locs.iter().filter_map(|l| cle(l)))
        .collect();
    let pages = instantane
        .pages
        .iter()
        .map(|page| {
            let url = Url::parse(&page.url).ok();
            let brut = analyser_html(&page.html, url.as_ref());
            let rendu = page
                .rendu
                .as_deref()
                .map(|r| analyser_html(r, url.as_ref()));
            let x_robots = page
                .en_tetes
                .get("x-robots-tag")
                .map(|v| v.to_lowercase())
                .unwrap_or_default();
            let indexable = !brut.meta_robots.iter().any(|m| m.contains("noindex"))
                && !x_robots.contains("noindex");
            let dans_sitemap = url
                .as_ref()
                .and_then(|u| cle(u.as_str()))
                .is_some_and(|c| urls_sitemap.contains(&c));
            PageAnalysee {
                page,
                url,
                brut,
                rendu,
                indexable,
                dans_sitemap,
            }
        })
        .collect();
    Contexte {
        pages,
        sitemaps,
        urls_sitemap,
        site: Url::parse(&instantane.site).ok(),
    }
}

fn longueur(t: &str) -> usize {
    t.chars().count()
}

/// Étiquette BCP 47 (RFC 5646, `langtag`) : langue, extlang, script, région, variantes,
/// extensions, partie privée ; ou `x-default`.
// shortcut: ni les étiquettes « grandfathered » (`i-klingon`) ni la partie privée seule
// (`x-acme`), inutiles en hreflang ; à ajouter si un site en déclare.
/// Une balise `<meta>` déclare l'encodage : `charset=` ou `http-equiv="Content-Type"`.
fn meta_charset(html: &str) -> bool {
    let html = html.to_lowercase();
    html.match_indices("<meta").any(|(i, _)| {
        html[i..]
            .split('>')
            .next()
            .is_some_and(|b| b.contains("charset="))
    })
}

/// Les seuls codes que Google prend en charge : langue ISO 639-1 (2 lettres), script ISO 15924
/// facultatif, région ISO 3166-1 alpha-2 facultative. `EU`, `UN` et `UK` n'ont aucun effet.
// shortcut: les tables ISO complètes ne sont pas embarquées, `xx` ou `ZZ` passent ;
// à compléter si un faux négatif gêne.
fn hreflang_google(code: &str) -> bool {
    if code.eq_ignore_ascii_case("x-default") {
        return true;
    }
    let alpha = |t: &str, n: usize| t.len() == n && t.chars().all(|c| c.is_ascii_alphabetic());
    let mut t = code.split('-').peekable();
    if !t.next().is_some_and(|l| alpha(l, 2)) {
        return false;
    }
    t.next_if(|s| alpha(s, 4));
    if let Some(r) = t.next_if(|s| alpha(s, 2)) {
        if matches!(r.to_ascii_uppercase().as_str(), "EU" | "UN" | "UK") {
            return false;
        }
    }
    t.next().is_none()
}

fn hreflang_valide(code: &str) -> bool {
    if code.eq_ignore_ascii_case("x-default") {
        return true;
    }
    let alpha = |t: &&str, n: std::ops::RangeInclusive<usize>| {
        n.contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphabetic())
    };
    let alnum = |t: &&str, n: std::ops::RangeInclusive<usize>| {
        n.contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphanumeric())
    };
    let mut t = code.split('-').peekable();
    if !t.next().is_some_and(|l| alpha(&l, 2..=3)) {
        return false;
    }
    for _ in 0..3 {
        if t.next_if(|s| alpha(s, 3..=3)).is_none() {
            break;
        }
    }
    t.next_if(|s| alpha(s, 4..=4));
    t.next_if(|s| alpha(s, 2..=2) || (s.len() == 3 && s.chars().all(|c| c.is_ascii_digit())));
    while t
        .next_if(|s| {
            alnum(s, 5..=8) || (alnum(s, 4..=4) && s.starts_with(|c: char| c.is_ascii_digit()))
        })
        .is_some()
    {}
    // Extension : un singleton (sauf `x`) suivi d'au moins un sous-tag de 2 à 8 caractères.
    while t
        .next_if(|s| alnum(s, 1..=1) && !s.eq_ignore_ascii_case("x"))
        .is_some()
    {
        if t.next_if(|s| alnum(s, 2..=8)).is_none() {
            return false;
        }
        while t.next_if(|s| alnum(s, 2..=8)).is_some() {}
    }
    // Partie privée : `x` suivi d'au moins un sous-tag de 1 à 8 caractères, jusqu'à la fin.
    if t.next_if(|s| s.eq_ignore_ascii_case("x")).is_some() {
        if t.next_if(|s| alnum(s, 1..=8)).is_none() {
            return false;
        }
        while t.next_if(|s| alnum(s, 1..=8)).is_some() {}
    }
    t.next().is_none()
}

/// Numéro de page lu dans l'URL (`?page=3`, `/page/3/`), s'il dépasse 1.
fn numero_page(url: &Url) -> Option<u32> {
    let par_requete = url
        .query_pairs()
        .find(|(k, _)| k == "page" || k == "p" || k == "paged")
        .and_then(|(_, v)| v.parse().ok());
    let par_chemin = url.path_segments().and_then(|s| {
        let v: Vec<&str> = s.collect();
        v.windows(2)
            .find(|w| w[0] == "page")
            .and_then(|w| w[1].parse().ok())
    });
    par_requete.or(par_chemin).filter(|n: &u32| *n > 1)
}

const CTA: &[&str] = &[
    "contact",
    "devis",
    "essai",
    "essayer",
    "acheter",
    "commander",
    "réserver",
    "reserver",
    "inscri",
    "télécharger",
    "telecharger",
    "demander",
    "démo",
    "demo",
    "buy",
    "order",
    "book",
    "sign up",
    "get started",
    "try",
    "download",
    "request",
    "subscribe",
];

pub(crate) fn evaluer(instantane: &Instantane, ctx: &Contexte<'_>, s: &mut Sortie) {
    let seuils = &instantane.seuils;
    for p in &ctx.pages {
        let sujet = p.page.url.as_str();
        let page = p.page;

        // T12, T13 : chaîne de redirections.
        if !page.redirections.is_empty() {
            let sauts = page
                .redirections
                .iter()
                .filter(|r| (300..400).contains(&r.statut))
                .count();
            s.si("T12", sauts <= 1, sujet, json!({ "sauts": sauts }));
            let mut vus = BTreeSet::new();
            let boucle = page.redirections.iter().any(|r| !vus.insert(r.url.clone()));
            s.si(
                "T13",
                !boucle,
                sujet,
                json!({ "chaine": page.redirections.iter().map(|r| &r.url).collect::<Vec<_>>() }),
            );
        }
        if let Some(url) = &p.url {
            // T20, T21 : forme de l'URL.
            let session = url.query_pairs().any(|(k, _)| {
                matches!(
                    k.to_lowercase().as_str(),
                    "phpsessid" | "jsessionid" | "sessionid" | "aspsessionid"
                )
            }) || url.path().to_lowercase().contains(";jsessionid=");
            s.si("T20", !session, sujet, json!({}));
            s.si(
                "T21",
                url.as_str().len() <= 2048,
                sujet,
                json!({ "longueur": url.as_str().len() }),
            );
        }
        if !p.ok() {
            continue;
        }
        let a = &p.brut;

        // T16 : meta robots contre X-Robots-Tag.
        let x = p.x_robots();
        if !x.is_empty() && !a.meta_robots.is_empty() {
            let meta = a.meta_robots.join(",");
            let dit = |t: &str, mot: &str| t.split(',').any(|d| d.trim() == mot);
            let conflit = (dit(&meta, "noindex") && dit(&x, "index"))
                || (dit(&meta, "index") && dit(&x, "noindex"));
            s.si(
                "T16",
                !conflit,
                sujet,
                json!({ "meta": meta, "x_robots_tag": x }),
            );
        }
        // T17 : soft 404.
        let h1s: Vec<&String> = a
            .titres
            .iter()
            .filter(|(n, _)| *n == 1)
            .map(|(_, t)| t)
            .collect();
        let soft = a.titles.iter().chain(h1s.iter().copied()).any(|t| {
            let t = t.to_lowercase();
            t.contains("404") || t.contains("introuvable") || t.contains("not found")
        });
        s.si("T17", !soft, sujet, json!({}));
        // T18 : profondeur.
        if let Some(prof) = page.profondeur {
            s.si(
                "T18",
                prof <= seuils.profondeur_max,
                sujet,
                json!({ "profondeur": prof }),
            );
        }
        // T22, O22, O23 : liens.
        let internes: Vec<_> = a
            .liens
            .iter()
            .filter(|l| {
                l.url
                    .as_ref()
                    .zip(p.url.as_ref())
                    .is_some_and(|(u, b)| meme_hote(u, b))
            })
            .collect();
        let nofollow = internes.iter().filter(|l| l.nofollow).count();
        s.si(
            "T22",
            nofollow == 0,
            sujet,
            json!({ "liens_internes_nofollow": nofollow }),
        );
        if !a.liens.is_empty() {
            let illisibles: Vec<&str> = a
                .liens
                .iter()
                .filter(|l| l.url.is_none())
                .map(|l| l.brut.as_str())
                .collect();
            s.si(
                "O22",
                illisibles.is_empty(),
                sujet,
                json!({ "href": illisibles }),
            );
        }
        s.si(
            "O23",
            !internes.is_empty(),
            sujet,
            json!({ "liens_internes": internes.len() }),
        );
        // T26 : contenu mixte.
        if p.url.as_ref().is_some_and(|u| u.scheme() == "https") {
            let mut mixtes: Vec<&str> = page
                .ressources
                .iter()
                .filter(|r| r.url.starts_with("http://"))
                .map(|r| r.url.as_str())
                .collect();
            mixtes.extend(
                a.images
                    .iter()
                    .filter(|i| i.src.starts_with("http://"))
                    .map(|i| i.src.as_str()),
            );
            if !page.ressources.is_empty() || !a.images.is_empty() {
                s.si(
                    "T26",
                    mixtes.is_empty(),
                    sujet,
                    json!({ "ressources": mixtes }),
                );
            }
        }
        // T28 : Content-Type.
        if let Some(ct) = page.en_tetes.get("content-type") {
            let ct = ct.to_lowercase();
            let ok =
                ct.contains("text/html") && (ct.contains("charset=") || meta_charset(&page.html));
            s.si("T28", ok, sujet, json!({ "content_type": ct }));
        }
        // T29, T31 : hreflang.
        if !a.hreflang.is_empty() {
            let invalides: Vec<&str> = a
                .hreflang
                .iter()
                .filter(|(l, _)| !(hreflang_valide(l) && hreflang_google(l)))
                .map(|(l, _)| l.as_str())
                .collect();
            s.si(
                "T29",
                invalides.is_empty(),
                sujet,
                json!({ "invalides": invalides }),
            );
            let langues: BTreeSet<String> = a
                .hreflang
                .iter()
                .map(|(l, _)| l.to_lowercase())
                .filter(|l| l != "x-default")
                .collect();
            if langues.len() >= 2 {
                let xd = a
                    .hreflang
                    .iter()
                    .any(|(l, _)| l.eq_ignore_ascii_case("x-default"));
                s.si("T31", xd, sujet, json!({ "langues": langues }));
            }
        }
        // T33 : pagination.
        if let (Some(url), Some(canon)) = (&p.url, p.canonical()) {
            if let Some(n) = numero_page(url) {
                let vers_un = Url::parse(&canon)
                    .ok()
                    .and_then(|c| numero_page(&c))
                    .is_none()
                    && cle(url.as_str()) != Some(canon.clone());
                s.si(
                    "T33",
                    !vers_un,
                    sujet,
                    json!({ "page": n, "canonical": canon }),
                );
            }
        }

        // O01–O03 : title.
        let title = a.titles.first().cloned().unwrap_or_default();
        s.si("O01", !title.is_empty(), sujet, json!({ "title": title }));
        s.si(
            "O02",
            a.titles.len() == 1,
            sujet,
            json!({ "nombre": a.titles.len() }),
        );
        if !title.is_empty() {
            let n = longueur(&title);
            s.si(
                "O03",
                n <= seuils.title_max,
                sujet,
                json!({ "caracteres": n }),
            );
        }
        // O05, O06 : meta description.
        let desc = a.descriptions.first().cloned().unwrap_or_default();
        s.si("O05", !desc.is_empty(), sujet, json!({}));
        if !desc.is_empty() {
            let n = longueur(&desc);
            s.si(
                "O06",
                n <= seuils.description_max,
                sujet,
                json!({ "caracteres": n }),
            );
        }
        // O08, O09 : h1.
        s.si("O08", h1s.len() == 1, sujet, json!({ "nombre": h1s.len() }));
        if let Some(h1) = h1s.first() {
            let n = longueur(h1);
            s.si(
                "O09",
                (seuils.h1_min..=seuils.h1_max).contains(&n),
                sujet,
                json!({ "caracteres": n }),
            );
        }
        // O10–O12, O15 : canonical.
        s.si("O10", !a.canonicals.is_empty(), sujet, json!({}));
        if !a.canonicals.is_empty() {
            let dans_head = a.canonicals.iter().all(|(_, h)| *h);
            s.si(
                "O11",
                a.canonicals.len() == 1 && dans_head,
                sujet,
                json!({ "nombre": a.canonicals.len(), "dans_head": dans_head }),
            );
            let href = &a.canonicals[0].0;
            s.si(
                "O12",
                href.trim().starts_with("https://"),
                sujet,
                json!({ "href": href }),
            );
        }
        if let Some(r) = &p.rendu {
            let rendu = canonique(r);
            let ambigu = |a: &Analyse| !a.canonicals.is_empty() && canonique(a).is_none();
            if ambigu(a) || ambigu(r) {
                s.a_revoir("O15",
                    sujet,
                    json!({ "raison": "canonical contradictoire ou illisible", "brut": a.canonicals, "rendu": r.canonicals }),
                );
            } else {
                // Google permet de poser le canonical par JavaScript et de l'omettre du brut.
                s.si(
                    "O15",
                    p.canonical().is_none() || rendu == p.canonical(),
                    sujet,
                    json!({ "brut": p.canonical(), "rendu": rendu }),
                );
            }
        }
        // O16 : viewport.
        let vp = a.viewport.clone().unwrap_or_default();
        s.si(
            "O16",
            vp.replace(' ', "").contains("width=device-width"),
            sujet,
            json!({ "viewport": vp }),
        );
        // O17, O18 : Open Graph.
        let manquants: Vec<&str> = ["og:title", "og:description", "og:image", "og:url"]
            .into_iter()
            .filter(|k| a.og.get(*k).map_or(true, |v| v.trim().is_empty()))
            .collect();
        s.si(
            "O17",
            manquants.is_empty(),
            sujet,
            json!({ "manquants": manquants }),
        );
        if let (Some(og), Some(canon)) = (a.og.get("og:url"), p.canonical()) {
            let og = resoudre(p.brut.base.as_ref(), og);
            s.si(
                "O18",
                og.as_deref() == Some(canon.as_str()),
                sujet,
                json!({ "og_url": og, "canonical": canon }),
            );
        }
        // O19, O21 : images. Des images sans dimensions ne se signalent que si la page est
        // mesurée instable (CLS CrUX au niveau de l'URL) : sinon rien n'établit le défaut.
        if !a.images.is_empty() {
            let sans: Vec<&str> = a
                .images
                .iter()
                .filter(|i| !i.dimensions)
                .map(|i| i.src.as_str())
                .collect();
            let cle_page = cle(&page.url);
            let cls = instantane
                .crux
                .iter()
                .filter(|c| c.niveau == "url" && cle(&c.cible) == cle_page)
                .find_map(|c| c.cls);
            match cls {
                _ if sans.is_empty() => {
                    s.si("O19", true, sujet, json!({ "sans_dimensions": sans }))
                }
                Some(cls) => s.si(
                    "O19",
                    cls <= CLS_BON,
                    sujet,
                    json!({ "sans_dimensions": sans, "cls": cls, "cls_bon": CLS_BON }),
                ),
                None => s.non_evalue(
                    "O19",
                    sujet,
                    json!({ "sans_dimensions": sans, "raison": "CLS de la page non mesuré" }),
                ),
            }
        }
        let images: Vec<_> = page
            .ressources
            .iter()
            .filter(|r| {
                r.type_mime
                    .as_deref()
                    .is_some_and(|t| t.starts_with("image/"))
                    && r.octets.is_some()
            })
            .collect();
        if !images.is_empty() {
            let lourdes: Vec<Value> = images
                .iter()
                .filter(|r| r.octets.unwrap_or(0) > seuils.image_octets_max)
                .map(|r| json!({ "url": r.url, "octets": r.octets }))
                .collect();
            s.si(
                "O21",
                lourdes.is_empty(),
                sujet,
                json!({ "lourdes": lourdes }),
            );
        }

        // C01–C06, C12 : contenu principal.
        match &a.texte_principal {
            None => s.non_evalue("C01", sujet, json!({ "raison": "ni main ni article" })),
            Some(t) => contenu(t, a, sujet, instantane, s),
        }
        // C09, C10 : date et auteur, sur les articles seulement.
        if schema::est_article(p) {
            let jsonld_cle = |cle: &str| a.jsonld.iter().flatten().any(|v| contient_cle(v, cle));
            s.si(
                "C09",
                a.date_visible || jsonld_cle("dateModified") || jsonld_cle("datePublished"),
                sujet,
                json!({}),
            );
            s.combiner(
                "C10",
                sujet,
                &[
                    ("auteur_affiche", a.auteur_visible, json!({})),
                    (
                        "auteur_donnees_structurees",
                        jsonld_cle("author"),
                        json!({}),
                    ),
                ],
            );
        } else {
            for id in ["C09", "C10"] {
                s.non_applicable(
                    id,
                    sujet,
                    json!({ "raison": "la page n'est pas un article" }),
                );
            }
        }

        // A06–A09, A13 : forme des réponses.
        aeo(a, sujet, instantane, s);
        // A12 : snippets bloqués.
        let directives = format!("{},{}", a.meta_robots.join(","), x);
        let bloque = directives.contains("nosnippet")
            || directives.replace(' ', "").contains("max-snippet:0");
        if bloque {
            s.si("A12", false, sujet, json!({ "directives": directives }));
        } else if a.data_nosnippet {
            s.a_revoir("A12", sujet, json!({ "data_nosnippet": true }));
        } else {
            s.si("A12", true, sujet, json!({}));
        }
        // G07, G08 : sources et citations.
        let chiffres_sans_source = a
            .blocs
            .iter()
            .filter(|b| matches!(b, Bloc::Paragraphe { texte, liens } if *liens == 0 && texte.chars().any(|c| c.is_ascii_digit()) && texte.contains('%')))
            .count();
        s.si(
            "G07",
            chiffres_sans_source == 0,
            sujet,
            json!({ "paragraphes": chiffres_sans_source }),
        );
        if !a.citations.is_empty() {
            let sans = a.citations.iter().filter(|c| !**c).count();
            s.si("G08", sans == 0, sujet, json!({ "sans_attribution": sans }));
        }
    }
}

pub(crate) fn contient_cle(v: &Value, cle: &str) -> bool {
    match v {
        Value::Object(m) => m.contains_key(cle) || m.values().any(|x| contient_cle(x, cle)),
        Value::Array(a) => a.iter().any(|x| contient_cle(x, cle)),
        _ => false,
    }
}

fn contenu(t: &str, a: &Analyse, sujet: &str, instantane: &Instantane, s: &mut Sortie) {
    let seuils = &instantane.seuils;
    let nb = mots(t).len();
    s.si("C01", nb >= seuils.mots_min, sujet, json!({ "mots": nb }));
    let langue = a.langue.clone().unwrap_or_default();
    // C02 : lisibilité mesurée sur les vrais paragraphes (ni listes de liens, ni titres, ni
    // tableaux) ; indice, phrase moyenne et phrases longues donnent un seul résultat.
    let paragraphes = a
        .blocs
        .iter()
        .filter_map(|b| match b {
            Bloc::Paragraphe { texte, .. } => Some(texte.trim()),
            _ => None,
        })
        .map(|t| {
            if t.ends_with(['.', '!', '?', '…']) {
                t.to_owned()
            } else {
                format!("{t}.")
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let nb_paragraphes = mots(&paragraphes).len();
    if !(langue.starts_with("fr") || langue.starts_with("en")) {
        s.non_evalue("C02", sujet, json!({ "raison": "lisibilité mesurée en français et en anglais seulement", "langue": langue }));
    } else if nb_paragraphes < seuils.lisibilite_mots_min {
        s.non_evalue(
            "C02",
            sujet,
            json!({ "raison": "paragraphes trop courts pour un indice stable", "mots": nb_paragraphes, "mots_min": seuils.lisibilite_mots_min }),
        );
    } else if let Some(l) = texte::lisibilite(&paragraphes, &langue) {
        let l = (l * 10.0).round() / 10.0;
        let longueurs: Vec<usize> = texte::phrases(&paragraphes)
            .iter()
            .map(|p| mots(p).len())
            .collect();
        let moyenne = longueurs.iter().sum::<usize>() as f64 / longueurs.len() as f64;
        let moyenne = (moyenne * 10.0).round() / 10.0;
        let longues = longueurs
            .iter()
            .filter(|n| **n > seuils.phrase_longue)
            .count();
        s.combiner(
            "C02",
            sujet,
            &[
                (
                    "indice",
                    l >= seuils.lisibilite_min,
                    json!({ "indice": l, "langue": langue, "min": seuils.lisibilite_min }),
                ),
                (
                    "phrase_moyenne",
                    moyenne <= seuils.phrase_moyenne_max,
                    json!({ "mots": moyenne, "max": seuils.phrase_moyenne_max }),
                ),
                (
                    "phrases_longues",
                    longues == 0,
                    json!({ "nombre": longues, "mots_max": seuils.phrase_longue }),
                ),
            ],
        );
    }
    let longs = a
        .blocs
        .iter()
        .filter(|b| matches!(b, Bloc::Paragraphe { texte, .. } if mots(texte).len() > seuils.paragraphe_max))
        .count();
    s.si(
        "C05",
        longs == 0,
        sujet,
        json!({ "paragraphes_longs": longs }),
    );
    if langue.starts_with("en") {
        if let Some(part) = texte::part_passif_en(t) {
            s.si(
                "C06",
                part <= seuils.passif_max,
                sujet,
                json!({ "part": (part * 100.0).round() / 100.0 }),
            );
        }
    } else {
        s.non_evalue(
            "C06",
            sujet,
            json!({ "raison": "passif mesuré en anglais seulement : aucun seuil réglé sur des textes français", "langue": langue }),
        );
    }
    let debut = mots(t).into_iter().take(500).collect::<Vec<_>>().join(" ");
    let cta = CTA.iter().any(|c| debut.contains(c));
    s.si("C12", cta, sujet, json!({}));
}

fn aeo(a: &Analyse, sujet: &str, instantane: &Instantane, s: &mut Sortie) {
    let seuils = &instantane.seuils;
    let suivant = |i: usize| a.blocs.get(i + 1);
    let mut questions = Vec::new();
    let mut definitions = Vec::new();
    let mut comment = Vec::new();
    for (i, b) in a.blocs.iter().enumerate() {
        let Bloc::Titre(n, titre) = b else { continue };
        if *n < 2 {
            continue;
        }
        let bas = titre.to_lowercase();
        if est_question(titre) {
            let n = match suivant(i) {
                Some(Bloc::Paragraphe { texte, .. }) => mots(texte).len(),
                _ => 0,
            };
            questions.push((
                titre.clone(),
                (seuils.reponse_min..=seuils.reponse_max).contains(&n),
                n,
            ));
        }
        if bas.starts_with("qu'est-ce que")
            || bas.starts_with("qu’est-ce que")
            || bas.starts_with("what is")
        {
            let ok = matches!(suivant(i), Some(Bloc::Paragraphe { texte, .. })
                if texte::phrases(texte).first().is_some_and(|p| { let p = format!(" {} ", p.to_lowercase()); p.contains(" est ") || p.contains(" is ") }));
            definitions.push((titre.clone(), ok));
        }
        if bas.starts_with("comment") || bas.starts_with("how to") {
            // La liste doit suivre le titre ou son paragraphe d'introduction, avant le titre suivant.
            let ok = a.blocs[i + 1..]
                .iter()
                .take_while(|b| !matches!(b, Bloc::Titre(..)))
                .take(2)
                .any(|b| *b == Bloc::ListeOrdonnee);
            comment.push((titre.clone(), ok));
        }
    }
    // A06 : réponse directe, quatre mesures d'une même chose en un seul résultat ; seules les
    // mesures applicables à la page comptent.
    let mut mesures: Vec<(&str, bool, Value)> = Vec::new();
    let mut ajouter = |nom, ecarts: Vec<Value>, total: usize| {
        if total > 0 {
            mesures.push((
                nom,
                ecarts.is_empty(),
                json!({ "ecarts": ecarts, "titres": total }),
            ));
        }
    };
    let total = questions.len();
    ajouter(
        "question_paragraphe",
        questions
            .into_iter()
            .filter(|q| !q.1)
            .map(|q| json!({ "titre": q.0, "mots": q.2 }))
            .collect(),
        total,
    );
    let total = definitions.len();
    ajouter(
        "definition",
        definitions
            .into_iter()
            .filter(|d| !d.1)
            .map(|d| json!(d.0))
            .collect(),
        total,
    );
    let total = comment.len();
    ajouter(
        "comment_liste",
        comment
            .into_iter()
            .filter(|d| !d.1)
            .map(|d| json!(d.0))
            .collect(),
        total,
    );
    if let Some(Bloc::Paragraphe { texte, .. }) = a
        .blocs
        .iter()
        .find(|b| matches!(b, Bloc::Paragraphe { .. }))
    {
        let n = mots(texte).len();
        mesures.push((
            "premier_paragraphe",
            n <= seuils.reponse_max,
            json!({ "mots": n, "max": seuils.reponse_max }),
        ));
    }
    if mesures.is_empty() {
        s.non_applicable("A06", sujet, json!({}));
    } else {
        s.combiner("A06", sujet, &mesures);
    }
    let tableaux: Vec<bool> = a
        .blocs
        .iter()
        .filter_map(|b| match b {
            Bloc::Tableau { en_tetes } => Some(*en_tetes),
            _ => None,
        })
        .collect();
    if !tableaux.is_empty() {
        let sans = tableaux.iter().filter(|t| !**t).count();
        s.si("A09", sans == 0, sujet, json!({ "tableaux_sans_th": sans }));
    }
}

/// Lignes par page (agrégées) : `page -> valeur`.
pub(crate) fn somme_par<T>(
    lignes: &[T],
    cle: impl Fn(&T) -> Option<String>,
    val: impl Fn(&T) -> f64,
) -> BTreeMap<String, f64> {
    let mut m = BTreeMap::new();
    for l in lignes {
        if let Some(k) = cle(l) {
            *m.entry(k).or_insert(0.0) += val(l);
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_contradictoire_et_index_de_sitemaps() {
        let page = Url::parse("https://ex.fr/a").ok();
        let deux = analyser_html(
            r#"<head><link rel="canonical" href="/a"><link rel="canonical" href="/b"></head>"#,
            page.as_ref(),
        );
        assert_eq!(canonique(&deux), None);
        let repete = analyser_html(
            r#"<head><link rel="canonical" href="/a"><link rel="canonical" href="https://ex.fr/a"></head>"#,
            page.as_ref(),
        );
        assert_eq!(canonique(&repete).as_deref(), Some("https://ex.fr/a"));

        let index = lire_sitemap(
            "https://ex.fr/sitemap.xml",
            r#"<sitemapindex><sitemap><loc>https://ex.fr/s1.xml</loc></sitemap></sitemapindex>"#,
            None,
        );
        assert!(index.locs.is_empty());
        assert_eq!(index.fils, ["https://ex.fr/s1.xml"]);
    }

    #[test]
    fn a08_ne_prend_pas_la_liste_d_une_autre_section() {
        let i = crate::lire(br#"{ "date": "2026-12-10", "site": "https://ex.fr/" }"#)
            .unwrap_or_else(|e| panic!("{e}"));
        let html = |corps: &str| analyser_html(&format!("<main>{corps}</main>"), None);
        let verdict = |a: &Analyse| {
            let mut s = Sortie::new();
            aeo(a, "p", &i, &mut s);
            s.resultats
                .iter()
                .find(|c| c.controle == "A06")
                .and_then(|c| c.valeurs["mesures"]["comment_liste"]["respectee"].as_bool())
        };
        let ailleurs = html("<h2>How to install</h2><h2>Release notes</h2><ol><li>x</li></ol>");
        assert_eq!(verdict(&ailleurs), Some(false));
        let intro = html("<h2>How to install</h2><p>Avant tout :</p><ol><li>x</li></ol>");
        assert_eq!(verdict(&intro), Some(true));
    }

    #[test]
    fn hreflang_et_pagination() {
        assert!(hreflang_valide("fr-FR"));
        assert!(hreflang_valide("zh-Hant-TW"));
        assert!(hreflang_valide("es-419"));
        assert!(!hreflang_valide("french"));
        assert!(!hreflang_valide("fr_FR"));
        assert!(hreflang_valide("en-US-x-acme"));
        assert!(!hreflang_valide("en-US-x"));
        assert!(hreflang_valide("de-CH-1901"));
        assert!(hreflang_valide("en-a-bbb-x-a-ccc"));
        assert!(!hreflang_valide("en-a"));
        assert!(!hreflang_valide("en--US"));
        let u = Url::parse("https://ex.fr/blog/page/3/").unwrap();
        assert_eq!(numero_page(&u), Some(3));
        assert_eq!(
            numero_page(&Url::parse("https://ex.fr/?page=1").unwrap()),
            None
        );
    }
}
