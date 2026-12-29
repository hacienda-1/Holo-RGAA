//! Échantillon par gabarits (#452) : regroupe les pages explorées par structure
//! DOM et points de repère, puis propose les pages obligatoires plus un
//! représentant par gabarit, chacun avec sa justification écrite.
//!
//! La proposition n'est pas un verdict : elle est enregistrée dans
//! `AuditResult::echantillon_propose` et l'auditeur l'accepte ou la remplace
//! (`rgaa audit echantillon`, outil MCP `a11y.valider_echantillon`) ;
//! `rgaa_report::guard` reste la référence du minimum de pages.

use std::collections::{BTreeSet, HashMap};

use rgaa_core::PageProposee;
use rgaa_spider::PageSummary;
use scraper::Html;

/// Balises dont la présence caractérise un gabarit (formulaire, tableau, média…).
const BALISES: [&str; 9] = [
    "table", "form", "video", "audio", "iframe", "ul", "ol", "dl", "canvas",
];
/// Points de repère, par balise ou par `role`.
const REPERES: [(&str, &str); 7] = [
    ("header", "banner"),
    ("nav", "navigation"),
    ("main", "main"),
    ("aside", "complementary"),
    ("footer", "contentinfo"),
    ("form", "form"),
    ("article", "article"),
];

/// Signature de structure : points de repère dans l'ordre du document, niveaux de
/// titres, balises structurantes et ordre de grandeur des images.
fn signature(html: &str) -> String {
    let doc = Html::parse_document(html);
    let mut reperes: Vec<&str> = Vec::new();
    let mut balises = BTreeSet::new();
    let mut titres = BTreeSet::new();
    let mut images = 0usize;
    for el in doc
        .root_element()
        .descendants()
        .filter_map(|n| n.value().as_element())
    {
        let nom = el.name();
        let role = el.attr("role");
        let repere = REPERES
            .iter()
            .find(|(balise, r)| role == Some(*r) || (role.is_none() && nom == *balise))
            .map(|(_, r)| *r);
        if let Some(r) = repere {
            // Deux repères identiques consécutifs (liste d'`article`) ne changent pas le gabarit.
            if reperes.last() != Some(&r) {
                reperes.push(r);
            }
        }
        if let Some(b) = BALISES.iter().find(|b| **b == nom) {
            balises.insert(*b);
        }
        if matches!(nom, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
            titres.insert(nom);
        }
        if nom == "img" {
            images += 1;
        }
    }
    let images = match images {
        0 => "0",
        1..=5 => "1-5",
        _ => "6+",
    };
    let join = |v: Vec<&str>| v.join(",");
    format!(
        "reperes[{}] titres[{}] balises[{}] images[{}]",
        join(reperes),
        join(titres.into_iter().collect()),
        join(balises.into_iter().collect()),
        images
    )
}

/// Motif d'URL (indice secondaire) : tout segment contenant un chiffre devient `{id}`.
fn motif_url(url: &str) -> String {
    let Ok(parsed) = url::Url::parse(url) else {
        return "/".into();
    };
    let segments: Vec<&str> = parsed.path_segments().map_or_else(Vec::new, |s| {
        s.filter(|seg| !seg.is_empty())
            .map(|seg| {
                if seg.chars().any(|c| c.is_ascii_digit()) {
                    "{id}"
                } else {
                    seg
                }
            })
            .collect()
    });
    format!("/{}", segments.join("/"))
}

struct Groupe<'a> {
    signature: String,
    membres: Vec<&'a PageSummary>,
}

/// Propose l'échantillon : `obligatoires` d'abord, puis un représentant par gabarit.
/// Un gabarit dont toutes les pages sont déjà obligatoires n'ajoute rien.
#[must_use]
pub fn proposer_echantillon(pages: &[PageSummary], obligatoires: &[String]) -> Vec<PageProposee> {
    let mut groupes: Vec<Groupe> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    // Une page en erreur ou sans HTML n'a pas de structure à comparer.
    for page in pages
        .iter()
        .filter(|p| (200..300).contains(&p.status_code) && !p.html.trim().is_empty())
    {
        let sig = signature(&page.html);
        let i = *index.entry(sig.clone()).or_insert_with(|| {
            groupes.push(Groupe {
                signature: sig,
                membres: Vec::new(),
            });
            groupes.len() - 1
        });
        groupes[i].membres.push(page);
    }

    let mut echantillon: Vec<PageProposee> = Vec::new();
    let mut ajoute = |page_type: String, url: &str, justification: String| {
        echantillon.push(PageProposee {
            id: format!("P{:02}", echantillon.len() + 1),
            page_type,
            url: url.to_string(),
            justification,
        });
    };
    for url in obligatoires {
        ajoute(
            "Page obligatoire".into(),
            url,
            "page obligatoire du référentiel (accueil, contact, mentions légales, accessibilité, aide, plan du site, authentification)".into(),
        );
    }
    for (rang, groupe) in groupes.iter().enumerate() {
        let candidats: Vec<&&PageSummary> = groupe
            .membres
            .iter()
            .filter(|p| !obligatoires.contains(&p.url))
            .collect();
        // Motif d'URL dominant du gabarit ; à égalité, le premier rencontré.
        let mut compte: Vec<(String, usize)> = Vec::new();
        for p in &groupe.membres {
            let m = motif_url(&p.url);
            match compte.iter_mut().find(|(k, _)| *k == m) {
                Some((_, n)) => *n += 1,
                None => compte.push((m, 1)),
            }
        }
        let Some(dominant) = compte
            .iter()
            .enumerate()
            .max_by_key(|(i, (_, n))| (*n, std::cmp::Reverse(*i)))
            .map(|(_, (m, _))| m.clone())
        else {
            continue;
        };
        let Some(representant) = candidats
            .iter()
            .find(|p| motif_url(&p.url) == dominant)
            .or_else(|| candidats.first())
        else {
            continue;
        };
        ajoute(
            format!("Gabarit G{:02}", rang + 1),
            &representant.url,
            format!(
                "gabarit {dominant}, {} pages, représentant {} (structure : {})",
                groupe.membres.len(),
                representant.url,
                groupe.signature
            ),
        );
    }
    echantillon
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(url: &str, html: &str) -> PageSummary {
        PageSummary {
            url: url.into(),
            html: html.into(),
            links: vec![],
            status_code: 200,
            truncated: false,
            headers: Default::default(),
            redirected_to: None,
        }
    }

    const FICHE: &str =
        "<header></header><nav></nav><main><h1>x</h1><form></form></main><footer></footer>";
    const ARTICLE: &str = "<header></header><main><h1>x</h1><h2>y</h2><article></article></main>";

    #[test]
    fn un_representant_par_gabarit_avec_justification() {
        let mut pages: Vec<PageSummary> = (1..=3)
            .map(|i| page(&format!("https://e.test/produit/{i}"), FICHE))
            .collect();
        pages.push(page("https://e.test/blog/mon-billet", ARTICLE));
        let e = proposer_echantillon(&pages, &["https://e.test/".into()]);
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].url, "https://e.test/");
        assert_eq!(e[1].url, "https://e.test/produit/1");
        let j = &e[1].justification;
        assert!(
            j.starts_with("gabarit /produit/{id}, 3 pages, représentant https://e.test/produit/1")
        );
        assert_eq!(e[2].url, "https://e.test/blog/mon-billet");
        assert_eq!(e[2].id, "P03");
    }

    #[test]
    fn gabarit_deja_couvert_par_les_obligatoires_n_ajoute_rien() {
        let pages = [page("https://e.test/contact", ARTICLE)];
        let e = proposer_echantillon(&pages, &["https://e.test/contact".into()]);
        assert_eq!(e.len(), 1);
    }

    #[test]
    fn pages_en_erreur_ignorees() {
        let mut p = page("https://e.test/404", FICHE);
        p.status_code = 404;
        assert!(proposer_echantillon(&[p], &[]).is_empty());
    }

    #[test]
    fn la_structure_prime_sur_le_motif_d_url() {
        // Même motif d'URL, deux structures : deux gabarits.
        let pages = [
            page("https://e.test/p/1", FICHE),
            page("https://e.test/p/2", ARTICLE),
        ];
        assert_eq!(proposer_echantillon(&pages, &[]).len(), 2);
    }
}
