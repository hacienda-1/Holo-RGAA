//! Extraction, en une passe, de tout ce que les contrôles lisent dans une page.

use crate::texte::normaliser;
use ego_tree::iter::Edge;
use scraper::{ElementRef, Html, Node, Selector};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use url::Url;

#[derive(Debug, Clone, Default)]
pub(crate) struct Lien {
    /// URL résolue ; `None` si le `href` est vide, `javascript:` ou illisible.
    pub url: Option<Url>,
    pub brut: String,
    pub nofollow: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Image {
    pub src: String,
    pub dimensions: bool,
}

/// Un bloc du contenu principal, dans l'ordre du DOM.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Bloc {
    Titre(u8, String),
    Paragraphe { texte: String, liens: usize },
    ListeOrdonnee,
    Liste,
    Tableau { en_tetes: bool },
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Analyse {
    /// Base des URL relatives : le premier `<base href>`, sinon l'URL de la page.
    pub base: Option<Url>,
    pub langue: Option<String>,
    pub titles: Vec<String>,
    pub descriptions: Vec<String>,
    pub titres: Vec<(u8, String)>,
    /// `(href, dans <head>)`.
    pub canonicals: Vec<(String, bool)>,
    pub meta_robots: Vec<String>,
    pub viewport: Option<String>,
    pub og: BTreeMap<String, String>,
    /// `(hreflang, href)`.
    pub hreflang: Vec<(String, String)>,
    pub images: Vec<Image>,
    pub liens: Vec<Lien>,
    /// Blocs JSON-LD : `Ok(valeur)` ou `Err(())` s'ils ne se lisent pas.
    pub jsonld: Vec<Result<Value, ()>>,
    pub microdonnees: bool,
    pub data_nosnippet: bool,
    /// Texte du premier `main`, sinon du premier `article` ; `None` si aucun.
    pub texte_principal: Option<String>,
    pub blocs: Vec<Bloc>,
    /// Citations : `(a une attribution)`.
    pub citations: Vec<bool>,
    pub date_visible: bool,
    pub auteur_visible: bool,
}

fn sel(css: &'static str, cache: &'static OnceLock<Selector>) -> &'static Selector {
    cache.get_or_init(|| Selector::parse(css).unwrap_or_else(|_| unreachable!("sélecteur fixe")))
}

macro_rules! s {
    ($css:literal) => {{
        static C: OnceLock<Selector> = OnceLock::new();
        sel($css, &C)
    }};
}

/// Éléments en ligne : leur texte se colle à celui des voisins (`inter<b>national</b>`).
/// Tout autre élément sépare les mots.
fn en_ligne(nom: &str) -> bool {
    matches!(
        nom,
        "a" | "abbr"
            | "b"
            | "bdi"
            | "bdo"
            | "cite"
            | "code"
            | "data"
            | "del"
            | "dfn"
            | "em"
            | "font"
            | "i"
            | "ins"
            | "kbd"
            | "mark"
            | "q"
            | "s"
            | "samp"
            | "small"
            | "span"
            | "strong"
            | "sub"
            | "sup"
            | "time"
            | "u"
            | "var"
    )
}

fn exclu(noeud: &Node) -> bool {
    noeud
        .as_element()
        .is_some_and(|e| matches!(e.name(), "script" | "style" | "noscript" | "template"))
}

/// Texte visible de `el`, en une descente : l'état « sous un élément exclu » se tient à jour
/// en entrant et en sortant, sans remonter les ancêtres de chaque nœud de texte.
fn texte_de(el: ElementRef<'_>) -> String {
    if el.ancestors().any(|a| exclu(a.value())) {
        return String::new();
    }
    let mut sortie = String::new();
    let mut exclusions = 0usize;
    for bord in el.traverse() {
        match bord {
            Edge::Open(n) if exclu(n.value()) => exclusions += 1,
            Edge::Close(n) if exclu(n.value()) => exclusions = exclusions.saturating_sub(1),
            Edge::Open(n) | Edge::Close(n) if exclusions == 0 => match n.value() {
                Node::Text(t) if matches!(bord, Edge::Open(_)) => sortie.push_str(t),
                Node::Element(e) if !en_ligne(e.name()) => sortie.push(' '),
                _ => {}
            },
            _ => {}
        }
    }
    normaliser(&sortie)
}

/// Recherche la citation dans le texte visible, sans le balisage ni les scripts.
#[must_use]
pub fn contient_citation(page: &str, citation: &str) -> bool {
    let phrase = normaliser(citation);
    !phrase.is_empty() && texte_de(Html::parse_document(page).root_element()).contains(&phrase)
}

#[test]
fn citation_visible_sur_plusieurs_balises() {
    let page = "<p>Une <em>phrase</em> exacte.</p><script>cachée</script>";
    assert!(contient_citation(page, "Une phrase  exacte."));
    assert!(!contient_citation(page, "cachée"));
}

fn attr(el: ElementRef<'_>, nom: &str) -> Option<String> {
    el.value().attr(nom).map(str::to_owned)
}

pub(crate) fn analyser(html: &str, base: Option<&Url>) -> Analyse {
    let doc = Html::parse_document(html);
    // Le premier `<base href>` du document fixe la base ; résolu lui-même contre la page.
    let base_doc = doc
        .select(s!("base[href]"))
        .next()
        .and_then(|b| attr(b, "href"))
        .and_then(|h| match base {
            Some(b) => b.join(h.trim()).ok(),
            None => Url::parse(h.trim()).ok(),
        });
    let base = base_doc.as_ref().or(base);
    let mut a = Analyse {
        base: base.cloned(),
        langue: doc
            .select(s!("html"))
            .next()
            .and_then(|h| attr(h, "lang"))
            .map(|l| l.trim().to_lowercase()),
        ..Analyse::default()
    };
    let dans_head = |el: ElementRef<'_>| {
        el.ancestors()
            .any(|n| n.value().as_element().is_some_and(|e| e.name() == "head"))
    };

    // Le `<title>` d'un SVG nomme le dessin, pas la page.
    let dans_svg = |el: &ElementRef<'_>| {
        el.ancestors()
            .any(|n| n.value().as_element().is_some_and(|e| e.name() == "svg"))
    };
    a.titles = doc
        .select(s!("title"))
        .filter(|t| !dans_svg(t))
        .map(texte_de)
        .collect();
    for meta in doc.select(s!("meta")) {
        let nom = attr(meta, "name").map(|n| n.to_lowercase());
        let prop = attr(meta, "property").map(|n| n.to_lowercase());
        let contenu = attr(meta, "content").unwrap_or_default();
        match nom.as_deref() {
            Some("description") => a.descriptions.push(normaliser(&contenu)),
            Some("robots" | "googlebot") => a.meta_robots.push(contenu.to_lowercase()),
            Some("viewport") => a.viewport = Some(contenu.to_lowercase()),
            _ => {}
        }
        if let Some(p) = prop.filter(|p| p.starts_with("og:")) {
            a.og.entry(p).or_insert(contenu);
        }
    }
    for h in doc.select(s!("h1, h2, h3, h4, h5, h6")) {
        let niveau = h.value().name().as_bytes()[1] - b'0';
        a.titres.push((niveau, texte_de(h)));
    }
    for link in doc.select(s!("link[rel]")) {
        let rel = attr(link, "rel").unwrap_or_default().to_lowercase();
        let href = attr(link, "href").unwrap_or_default();
        let rels: Vec<&str> = rel.split_whitespace().collect();
        if rels.contains(&"canonical") {
            a.canonicals.push((href.clone(), dans_head(link)));
        }
        if rels.contains(&"alternate") {
            if let Some(lang) = attr(link, "hreflang") {
                a.hreflang.push((lang, href.clone()));
            }
        }
        if rels.contains(&"author") {
            a.auteur_visible = true;
        }
    }
    for img in doc.select(s!("img")) {
        a.images.push(Image {
            src: attr(img, "src").unwrap_or_default(),
            dimensions: attr(img, "width").is_some() && attr(img, "height").is_some(),
        });
    }
    // Une ancre sans `href` (`<a name>`, `<a id>`) n'est pas un lien.
    for lien in doc.select(s!("a[href]")) {
        let brut = attr(lien, "href").unwrap_or_default();
        let t = brut.trim();
        let url = if t.is_empty() || t.to_lowercase().starts_with("javascript:") {
            None
        } else {
            match base {
                Some(b) => b.join(t).ok(),
                None => Url::parse(t).ok(),
            }
        };
        let nofollow = attr(lien, "rel")
            .unwrap_or_default()
            .to_lowercase()
            .split_whitespace()
            .any(|r| r == "nofollow");
        a.liens.push(Lien {
            url,
            brut,
            nofollow,
        });
    }
    for script in doc.select(s!("script[type]")) {
        let type_ = attr(script, "type").unwrap_or_default().to_lowercase();
        if type_.trim() == "application/ld+json" {
            let corps: String = script.text().collect();
            a.jsonld.push(serde_json::from_str(&corps).map_err(|_| ()));
        }
    }
    a.microdonnees = doc.select(s!("[itemscope], [typeof]")).next().is_some();
    a.data_nosnippet = doc.select(s!("[data-nosnippet]")).next().is_some();
    // « Publié le … » en toutes lettres compte comme une date visible, balisée ou non.
    let libelle_date = {
        let texte = texte_de(doc.root_element()).to_lowercase();
        texte.contains("publié le") || texte.contains("mis à jour le")
    };
    a.date_visible = libelle_date
        || doc
            .select(s!(
                "time[datetime], [itemprop=dateModified], [itemprop=datePublished]"
            ))
            .next()
            .is_some();
    a.auteur_visible |= doc
        .select(s!(
            "[rel~=author], [itemprop=author], .author, .byline, [class*=auteur]"
        ))
        .next()
        .is_some();
    for q in doc.select(s!("blockquote, q")) {
        let attribuee = attr(q, "cite").is_some()
            || q.select(s!("cite, footer")).next().is_some()
            || q.parent().and_then(ElementRef::wrap).is_some_and(|p| {
                p.value().name() == "figure" && p.select(s!("figcaption")).next().is_some()
            });
        a.citations.push(attribuee);
    }

    let principal = doc
        .select(s!("main"))
        .next()
        .or_else(|| doc.select(s!("article")).next());
    if let Some(p) = principal {
        a.texte_principal = Some(texte_de(p));
        // Blocs de premier niveau sous l'élément principal, en une descente : un bloc dans un
        // paragraphe, une liste ou un tableau appartient à son conteneur.
        let conteneur = |nom: &str| matches!(nom, "p" | "ol" | "ul" | "table");
        let mut ouverts = 0usize;
        for bord in p.traverse() {
            let el = match bord {
                Edge::Close(n) => {
                    if n.value().as_element().is_some_and(|e| conteneur(e.name())) {
                        ouverts = ouverts.saturating_sub(1);
                    }
                    continue;
                }
                Edge::Open(n) => match ElementRef::wrap(n) {
                    Some(el) => el,
                    None => continue,
                },
            };
            let nom = el.value().name();
            let est_bloc = conteneur(nom) || matches!(nom, "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
            let premier_niveau = ouverts == 0;
            if conteneur(nom) {
                ouverts += 1;
            }
            if !est_bloc || !premier_niveau {
                continue;
            }
            a.blocs.push(match nom {
                "p" => Bloc::Paragraphe {
                    texte: texte_de(el),
                    liens: el.select(s!("a[href]")).count(),
                },
                "ol" => Bloc::ListeOrdonnee,
                "ul" => Bloc::Liste,
                "table" => Bloc::Tableau {
                    en_tetes: el.select(s!("th")).next().is_some(),
                },
                _ => Bloc::Titre(nom.as_bytes()[1] - b'0', texte_de(el)),
            });
        }
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrait_les_elements_utiles() {
        let html = r#"<html lang="FR"><head><title> Titre </title>
            <meta name="description" content="Desc">
            <link rel="canonical" href="/a"><script type="application/ld+json">{"@type":"Thing"}</script></head>
            <body><main><h1>Un</h1><p>Texte <a href="/b">lien</a></p><script>x()</script><ol><li>a</li></ol>
            <table><tr><th>h</th></tr></table></main><a href="javascript:void(0)">x</a></body></html>"#;
        let base = Url::parse("https://ex.fr/").ok();
        let a = analyser(html, base.as_ref());
        assert_eq!(a.langue.as_deref(), Some("fr"));
        assert_eq!(a.titles, ["Titre"]);
        assert_eq!(a.canonicals, [("/a".to_owned(), true)]);
        assert_eq!(a.jsonld.len(), 1);
        assert_eq!(a.texte_principal.as_deref(), Some("Un Texte lien a h"));
        assert_eq!(a.blocs.len(), 4);
        assert!(a.liens.iter().any(|l| l.url.is_none()));
    }

    #[test]
    fn une_page_profonde_s_analyse_en_une_descente() {
        // 5 000 niveaux : la remontée des ancêtres pour chaque nœud coûtait des millions de pas.
        let profondeur = 5_000;
        let html = format!(
            "<html><body><main>{}<p>fond</p><script>x()</script>{}<table><tr><td><p>dans le tableau</p></td></tr></table></main></body></html>",
            "<div>".repeat(profondeur),
            "</div>".repeat(profondeur),
        );
        let a = analyser(&html, None);
        assert_eq!(a.texte_principal.as_deref(), Some("fond dans le tableau"));
        // Le paragraphe du tableau appartient au tableau : deux blocs, pas trois.
        assert_eq!(a.blocs.len(), 2);
    }

    #[test]
    fn base_mots_et_ancres() {
        let html = r#"<html><head><base href="/assets/"><link rel="canonical" href="doc"></head>
            <body><main><p>inter<b>national</b><br>suite</p></main>
            <a name="haut">ancre</a><a href="doc">lien</a><a href="">vide</a></body></html>"#;
        let page = Url::parse("https://ex.fr/dir/page").ok();
        let a = analyser(html, page.as_ref());
        // `<base>` gouverne la résolution des liens relatifs.
        assert_eq!(
            a.base.as_ref().map(Url::as_str),
            Some("https://ex.fr/assets/")
        );
        let urls: Vec<_> = a
            .liens
            .iter()
            .map(|l| l.url.as_ref().map(Url::as_str))
            .collect();
        // L'ancre sans `href` n'est pas un lien ; le `href` vide reste illisible.
        assert_eq!(urls, [Some("https://ex.fr/assets/doc"), None]);
        // Un élément en ligne ne coupe pas le mot ; `<br>` sépare.
        assert_eq!(a.texte_principal.as_deref(), Some("international suite"));
    }
}
