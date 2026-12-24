//! Contrôles Search Console, GA4, GEO et Trends, sur exports figés.

use crate::pages::{cle, somme_par, Contexte};
use crate::schema::noeuds_page;
use crate::site::{date_w3c, sitemaps_robots};
use crate::texte::{contient, est_question, mots, occurrences};
use crate::{
    empreinte_requete as empreinte, est_empreinte_requete, Instantane, LigneGa4, LigneGsc,
    MesuresFigees, Part, Sortie, MOTIF_ECHANTILLON_TROP_PETIT, SEUIL_K_ANONYMAT,
    VERSION_CALCUL_MESURES,
};
use rgaa_robots::RobotsTxt;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

/// Sources GA4 des assistants IA, et le robot de recherche que chacun utilise.
const ASSISTANTS: &[(&str, Option<&str>)] = &[
    ("chatgpt.com", Some("OAI-SearchBot")),
    ("chat.openai.com", Some("OAI-SearchBot")),
    ("perplexity.ai", Some("PerplexityBot")),
    ("claude.ai", Some("Claude-SearchBot")),
    ("copilot.microsoft.com", Some("bingbot")),
    ("gemini.google.com", None),
    ("you.com", None),
    ("poe.com", None),
    ("mistral.ai", None),
];

/// Termes d'intention commerciale (v1).
const COMMERCIAL: &[&str] = &[
    "acheter",
    "achat",
    "prix",
    "tarif",
    "tarifs",
    "devis",
    "meilleur",
    "meilleure",
    "comparatif",
    "avis",
    "pas cher",
    "promo",
    "abonnement",
    "buy",
    "price",
    "pricing",
    "best",
    "vs",
    "review",
    "reviews",
    "cheap",
    "discount",
    "quote",
    "alternative",
    "alternatives",
];

fn assistant(source: &str) -> Option<(&'static str, Option<&'static str>)> {
    let s = source.to_lowercase();
    ASSISTANTS
        .iter()
        .copied()
        .find(|(d, _)| s == *d || s.ends_with(&format!(".{d}")))
}

/// Premier quartile : élément à l'indice `⌊(n−1)/4⌋` de la liste triée.
fn quartile(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[(v.len() - 1) / 4])
}

fn tranche(position: f64) -> Option<&'static str> {
    match position {
        p if p < 1.5 => Some("1"),
        p if p < 2.5 => Some("2"),
        p if p < 3.5 => Some("3"),
        p if p < 5.5 => Some("4-5"),
        p if p <= 10.5 => Some("6-10"),
        _ => None,
    }
}

fn evolution(courant: f64, base: f64) -> Option<f64> {
    (base > 0.0).then(|| ((courant - base) / base * 1000.0).round() / 1000.0)
}

/// Clé de page Search Console ou GA4, résolue contre le site.
/// Une seule vue par page et par période : les lignes sans requête (page, ou page×appareil)
/// quand l'export en contient, sinon les lignes requête×page. Additionner les deux compterait
/// deux fois les mêmes clics ; la vue sans requête est aussi la seule complète, puisque
/// Google retire les requêtes anonymisées des lignes requête×page.
fn vue_pages(v: &[LigneGsc]) -> Vec<&LigneGsc> {
    let pages_sans_requete: BTreeSet<Option<&str>> = v
        .iter()
        .filter(|l| l.requete.is_none())
        .map(|l| l.page.as_deref())
        .collect();
    v.iter()
        .filter(|l| l.requete.is_none() || !pages_sans_requete.contains(&l.page.as_deref()))
        .collect()
}

fn page_cle(site: Option<&Url>, page: &str) -> Option<String> {
    match site {
        Some(s) => cle(s.join(page).ok()?.as_str()),
        None => cle(page),
    }
}

fn est_organique(l: &LigneGa4) -> bool {
    l.canal.eq_ignore_ascii_case("Organic Search")
}

/// Contrôles qui lisent le texte des requêtes.
const CONTROLES_DE_REQUETE: [&str; 8] = ["O24", "O25", "O26", "O27", "O28", "O29", "G10", "Q10"];

/// Marque posée sur chaque résultat lu des mesures figées.
const MESURE_FIGEE: &str = "mesure figée à la collecte";

fn requetes_en_clair(g: &crate::Gsc) -> impl Iterator<Item = &str> {
    g.courant
        .iter()
        .filter_map(|l| l.requete.as_deref())
        .filter(|q| !est_empreinte_requete(q))
}

fn conversationnelle(q: &str) -> bool {
    mots(q).len() >= 6 || est_question(q)
}

fn commerciale(q: &str) -> bool {
    COMMERCIAL.iter().any(|t| contient(q, t))
}

fn part(n: usize, sur: usize) -> f64 {
    (n as f64 / sur as f64 * 1000.0).round() / 1000.0
}

/// Les pages capturées avec leur requête principale (la plus cliquée), requêtes en clair seules.
fn pages_et_requete<'a>(
    g: &'a crate::Gsc,
    ctx: &'a Contexte<'a>,
) -> Vec<(&'a crate::pages::PageAnalysee<'a>, &'a str)> {
    let site = ctx.site.as_ref();
    let mut top: BTreeMap<String, (&str, f64)> = BTreeMap::new();
    for l in g.courant.iter().filter(|l| l.requete.is_some()) {
        let (Some(q), Some(p)) = (&l.requete, &l.page) else {
            continue;
        };
        if est_empreinte_requete(q) {
            continue;
        }
        let Some(k) = page_cle(site, p) else { continue };
        let e = top.entry(k).or_insert((q.as_str(), -1.0));
        if l.clics > e.1 || (l.clics == e.1 && q.as_str() < e.0) {
            *e = (q.as_str(), l.clics);
        }
    }
    ctx.pages
        .iter()
        .filter(|p| p.ok())
        .filter_map(|p| {
            let k = p.url.as_ref().and_then(|u| cle(u.as_str()))?;
            Some((p, top.get(&k)?.0))
        })
        .collect()
}

/// O24–O29 pour une page et sa requête principale.
struct VerifsPage {
    o24: bool,
    o25: bool,
    o26: bool,
    o27: bool,
    /// Densité de la requête en % du contenu principal, si ce contenu a des mots.
    densite: Option<f64>,
    /// `(h2, h2 avec un terme de la requête)`, s'il y a des h2.
    h2: Option<(usize, usize)>,
}

fn verifier_page(a: &crate::html::Analyse, q: &str) -> VerifsPage {
    let principal = a.texte_principal.clone().unwrap_or_default();
    let debut = mots(&principal)
        .into_iter()
        .take(100)
        .collect::<Vec<_>>()
        .join(" ");
    let total = mots(&principal).len();
    let densite = (total > 0).then(|| {
        let d = occurrences(&principal, q) as f64 * mots(q).len() as f64 / total as f64 * 100.0;
        (d * 100.0).round() / 100.0
    });
    let h2: Vec<&String> = a
        .titres
        .iter()
        .filter(|(n, _)| *n == 2)
        .map(|(_, t)| t)
        .collect();
    let h2 = (!h2.is_empty()).then(|| {
        let termes: Vec<String> = mots(q)
            .into_iter()
            .filter(|m| m.chars().count() > 3)
            .collect();
        let avec = h2
            .iter()
            .filter(|t| termes.iter().any(|m| mots(t).contains(m)))
            .count();
        (h2.len(), avec)
    });
    VerifsPage {
        o24: a.titles.iter().any(|t| contient(t, q)),
        o25: a.titres.iter().any(|(n, t)| *n == 1 && contient(t, q)),
        o26: contient(&debut, q),
        o27: a.descriptions.iter().any(|d| contient(d, q)),
        densite,
        h2,
    }
}

/// Calcule, sur un instantané dont les requêtes sont encore en clair, les agrégats des contrôles
/// O24–O29, G10 et Q10 : à figer dans l'instantané avant de hacher les requêtes. `None` sans
/// requête en clair (rien à figer).
#[must_use]
pub fn figer_mesures(instantane: &Instantane) -> Option<MesuresFigees> {
    let g = instantane.gsc.as_ref()?;
    let requetes: BTreeSet<&str> = requetes_en_clair(g).collect();
    if requetes.is_empty() {
        return None;
    }
    let ctx = crate::pages::analyser(instantane);
    // Par contrôle : la part et les requêtes principales distinctes qu'elle couvre.
    let mut pages: BTreeMap<&str, (Part, BTreeSet<&str>)> = BTreeMap::new();
    let mut compter = |id: &'static str, q, ok: bool| {
        let (p, qs) = pages.entry(id).or_insert((
            Part {
                evaluees: 0,
                respectees: 0,
            },
            BTreeSet::new(),
        ));
        p.evaluees += 1;
        p.respectees += usize::from(ok);
        qs.insert(q);
    };
    let (mut somme_densite, mut avec_densite) = (0.0, 0_u32);
    for (p, q) in pages_et_requete(g, &ctx) {
        let m = verifier_page(&p.brut, q);
        compter("O24", q, m.o24);
        compter("O25", q, m.o25);
        compter("O26", q, m.o26);
        compter("O27", q, m.o27);
        if let Some(d) = m.densite {
            compter("O28", q, d <= instantane.seuils.densite_max);
            somme_densite += d;
            avec_densite += 1;
        }
        if let Some((h2, avec)) = m.h2 {
            compter("O29", q, avec * 3 >= h2);
        }
    }
    let pages: BTreeMap<String, Part> = pages
        .into_iter()
        .filter(|(_, (_, qs))| qs.len() >= SEUIL_K_ANONYMAT)
        .map(|(id, (p, _))| (id.to_owned(), p))
        .collect();
    let assez = requetes.len() >= SEUIL_K_ANONYMAT;
    Some(MesuresFigees {
        version_calcul: VERSION_CALCUL_MESURES,
        densite_moyenne_pct: (pages.contains_key("O28") && avec_densite > 0)
            .then(|| (somme_densite / f64::from(avec_densite) * 100.0).round() / 100.0),
        pages,
        requetes: if assez { requetes.len() } else { 0 },
        conversationnelles: if assez {
            requetes.iter().filter(|q| conversationnelle(q)).count()
        } else {
            0
        },
        commerciales: if assez {
            requetes.iter().filter(|q| commerciale(q)).count()
        } else {
            0
        },
    })
}

/// Les résultats O24–O29, G10 et Q10 d'un instantané anonymisé, lus des mesures figées : un seul
/// résultat par contrôle, sur le site, marqué « mesure figée à la collecte ».
fn evaluer_mesures_figees(m: &MesuresFigees, site: &str, s: &mut Sortie) {
    let base = |v: Value| {
        let mut v = v;
        v["mesure"] = json!(MESURE_FIGEE);
        v["version_calcul"] = json!(m.version_calcul);
        v
    };
    let trop_petit = |s: &mut Sortie, id: &str| {
        s.non_evalue(
            id,
            site,
            base(
                json!({ "non_collecte": MOTIF_ECHANTILLON_TROP_PETIT, "seuil": SEUIL_K_ANONYMAT }),
            ),
        );
    };
    for id in ["O24", "O25", "O26", "O27", "O28", "O29"] {
        if s.contient(id) {
            continue;
        }
        let Some(p) = m.pages.get(id) else {
            trop_petit(s, id);
            continue;
        };
        let mut v = json!({ "pages": p.evaluees, "respectees": p.respectees });
        if id == "O28" {
            v["densite_moyenne_pct"] = json!(m.densite_moyenne_pct);
        }
        s.si(id, p.respectees == p.evaluees, site, base(v));
    }
    if m.requetes < SEUIL_K_ANONYMAT {
        for id in ["G10", "Q10"] {
            if !s.contient(id) {
                trop_petit(s, id);
            }
        }
        return;
    }
    if !s.contient("G10") {
        s.si(
            "G10",
            true,
            site,
            base(json!({ "requetes": m.requetes, "conversationnelles": m.conversationnelles, "part": part(m.conversationnelles, m.requetes) })),
        );
    }
    if !s.contient("Q10") {
        s.si(
            "Q10",
            true,
            site,
            base(json!({ "requetes": m.requetes, "commerciales": m.commerciales, "informationnelles": m.requetes.saturating_sub(m.commerciales) })),
        );
    }
}

pub(crate) fn evaluer(instantane: &Instantane, ctx: &Contexte<'_>, s: &mut Sortie) {
    let seuils = &instantane.seuils;
    let site = ctx.site.as_ref();
    let site_txt = instantane.site.as_str();

    if let Some(g) = &instantane.gsc {
        let avec_requete = |l: &&LigneGsc| l.requete.is_some();
        // O24–O29 : requête principale de chaque page.
        for (p, q) in pages_et_requete(g, ctx) {
            let sujet = p.page.url.as_str();
            let m = verifier_page(&p.brut, q);
            let v = json!({ "requete": empreinte(q) });
            s.si("O24", m.o24, sujet, v.clone());
            s.si("O25", m.o25, sujet, v.clone());
            s.si("O26", m.o26, sujet, v.clone());
            s.si("O27", m.o27, sujet, v.clone());
            if let Some(densite) = m.densite {
                s.si(
                    "O28",
                    densite <= seuils.densite_max,
                    sujet,
                    json!({ "requete": empreinte(q), "densite_pct": densite }),
                );
            }
            if let Some((h2, avec)) = m.h2 {
                s.si(
                    "O29",
                    avec * 3 >= h2,
                    sujet,
                    json!({ "h2": h2, "avec_terme": avec }),
                );
            }
        }

        // G10, Q10 : forme et intention des requêtes, mesurées avant hachage.
        let requetes: BTreeSet<&str> = requetes_en_clair(g).collect();
        if !requetes.is_empty() {
            let longues = requetes.iter().filter(|q| conversationnelle(q)).count();
            s.si(
                "G10",
                true,
                site_txt,
                json!({ "requetes": requetes.len(), "conversationnelles": longues, "part": part(longues, requetes.len()) }),
            );
            for q in &requetes {
                s.si("Q10", true, &empreinte(q), json!({ "intention": if commerciale(q) { "commerciale" } else { "informationnelle" } }));
            }
        }

        // Un instantané stocké ne garde que l'empreinte des requêtes : ces contrôles lisent leur
        // texte, les mesurer sur l'empreinte donnerait des verdicts faux. Ils lisent les mesures
        // figées à la collecte, ou sont non évalués si l'instantané n'en porte pas.
        if g.courant
            .iter()
            .any(|l| l.requete.as_deref().is_some_and(est_empreinte_requete))
        {
            match &instantane.mesures_figees {
                Some(m) => evaluer_mesures_figees(m, site_txt, s),
                None => {
                    for id in CONTROLES_DE_REQUETE {
                        if !s.contient(id) {
                            s.non_evalue(
                                id,
                                site_txt,
                                json!({ "non_collecte": "requêtes anonymisées" }),
                            );
                        }
                    }
                }
            }
        }

        // Q04 : CTR sous le premier quartile de sa tranche.
        let mut tranches: BTreeMap<&str, Vec<(&LigneGsc, f64)>> = BTreeMap::new();
        for l in g
            .courant
            .iter()
            .filter(avec_requete)
            .filter(|l| l.impressions >= seuils.impressions_min)
        {
            if let Some(t) = tranche(l.position) {
                tranches
                    .entry(t)
                    .or_default()
                    .push((l, l.clics / l.impressions));
            }
        }
        for (t, lignes) in &tranches {
            if lignes.len() < 4 {
                continue;
            }
            let Some(q1) = quartile(lignes.iter().map(|(_, c)| *c).collect()) else {
                continue;
            };
            for (l, ctr) in lignes {
                let sujet = format!(
                    "{}|{}",
                    empreinte(l.requete.as_deref().unwrap_or_default()),
                    l.page.as_deref().unwrap_or_default()
                );
                s.si("Q04", *ctr >= q1, &sujet, json!({ "tranche": t, "ctr": (ctr * 10000.0).round() / 10000.0, "q1": (q1 * 10000.0).round() / 10000.0 }));
            }
        }

        // Q05 : pages en déclin.
        let par_page = |v: &[LigneGsc]| {
            somme_par(
                &vue_pages(v),
                |l: &&LigneGsc| l.page.as_deref().and_then(|p| page_cle(site, p)),
                |l| l.clics,
            )
        };
        let (clics_c, clics_b) = (par_page(&g.courant), par_page(&g.base));
        for (p, base) in &clics_b {
            if *base < seuils.clics_base_min {
                continue;
            }
            let courant = clics_c.get(p).copied().unwrap_or(0.0);
            s.si("Q05", courant >= base * (1.0 - seuils.declin), p, json!({ "clics": courant, "clics_base": base, "evolution": evolution(courant, *base) }));
        }

        // Q06, Q07 : requêtes.
        fn par_requete(v: &[LigneGsc]) -> BTreeMap<&str, (f64, f64)> {
            let mut m: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
            for l in v {
                if let Some(q) = &l.requete {
                    let e = m.entry(q.as_str()).or_insert((0.0, 0.0));
                    e.0 += l.impressions;
                    e.1 += l.position * l.impressions;
                }
            }
            m.into_iter()
                .map(|(q, (i, p))| (q, (i, if i > 0.0 { p / i } else { 0.0 })))
                .collect()
        }
        let (rq_c, rq_b) = (par_requete(&g.courant), par_requete(&g.base));
        for (q, (imp, pos)) in &rq_c {
            let Some((imp_b, pos_b)) = rq_b.get(q) else {
                continue;
            };
            if *imp >= seuils.impressions_min {
                let perte = ((pos - pos_b) * 10.0).round() / 10.0;
                s.si("Q06", perte < seuils.perte_position, &empreinte(q), json!({ "position": (pos * 10.0).round() / 10.0, "position_base": (pos_b * 10.0).round() / 10.0 }));
            }
            if *imp >= seuils.impressions_min && *imp_b > 0.0 {
                let hausse = imp / imp_b - 1.0 >= seuils.hausse;
                let v = json!({ "impressions": imp, "impressions_base": imp_b });
                if hausse {
                    s.a_revoir("Q07", &empreinte(q), v);
                } else {
                    s.si("Q07", true, &empreinte(q), v);
                }
            }
        }

        // Q08, Q09 : sitemap contre impressions.
        let source_90 = if g.pages_90j.is_empty() {
            &g.courant
        } else {
            &g.pages_90j
        };
        let vues: BTreeSet<String> = somme_par(
            source_90,
            |l: &LigneGsc| l.page.as_deref().and_then(|p| page_cle(site, p)),
            |l| l.impressions,
        )
        .into_iter()
        .filter(|(_, i)| *i > 0.0)
        .map(|(p, _)| p)
        .collect();
        if !g.pages_90j.is_empty() {
            for u in &ctx.urls_sitemap {
                s.si("Q08", vues.contains(u), u, json!({}));
            }
        }
        if !ctx.urls_sitemap.is_empty() {
            for u in &vues {
                s.si("Q09", ctx.urls_sitemap.contains(u), u, json!({}));
            }
        }

        // Q11 : CTR mobile contre desktop.
        let mut appareils: BTreeMap<String, BTreeMap<String, (f64, f64)>> = BTreeMap::new();
        for l in vue_pages(&g.courant) {
            let (Some(p), Some(a)) = (&l.page, &l.appareil) else {
                continue;
            };
            let Some(k) = page_cle(site, p) else { continue };
            let e = appareils
                .entry(k)
                .or_default()
                .entry(a.to_uppercase())
                .or_insert((0.0, 0.0));
            e.0 += l.clics;
            e.1 += l.impressions;
        }
        for (p, m) in &appareils {
            let (Some(mo), Some(de)) = (m.get("MOBILE"), m.get("DESKTOP")) else {
                continue;
            };
            if mo.1 < seuils.impressions_min || de.1 < seuils.impressions_min {
                continue;
            }
            let (cm, cd) = (mo.0 / mo.1, de.0 / de.1);
            // Aucun clic desktop : écart nul si le mobile n'en a pas non plus, sinon non borné.
            let ecart = if cd > 0.0 {
                (cm - cd).abs() / cd
            } else if cm > 0.0 {
                f64::INFINITY
            } else {
                0.0
            };
            s.si("Q11", ecart <= seuils.ecart_ctr_appareil, p, json!({ "ctr_mobile": (cm * 10000.0).round() / 10000.0, "ctr_desktop": (cd * 10000.0).round() / 10000.0 }));
        }

        // Q13–Q18, S21 : URL Inspection.
        for i in &g.inspections {
            let u = i.url.as_str();
            if let Some(c) = &i.coverage_state {
                let bas = c.to_lowercase();
                let indexee = bas.contains("indexed")
                    && !bas.contains("not indexed")
                    && !bas.contains("non indexée");
                // Q13 ne porte que sur les URL dont l'appartenance au sitemap est établie.
                if cle(u).is_some_and(|k| ctx.urls_sitemap.contains(&k)) {
                    s.si("Q13", indexee, u, json!({ "coverage_state": c }));
                }
            }
            if let (Some(gc), Some(uc)) = (&i.google_canonical, &i.user_canonical) {
                s.si(
                    "Q14",
                    cle(gc) == cle(uc),
                    u,
                    json!({ "google": gc, "declare": uc }),
                );
            }
            if let Some(r) = &i.robots_txt_state {
                if r.ends_with("_UNSPECIFIED") {
                    s.non_evalue("Q15", u, json!({ "robots_txt_state": r }));
                } else {
                    s.si(
                        "Q15",
                        r != "DISALLOWED",
                        u,
                        json!({ "robots_txt_state": r }),
                    );
                }
            }
            if let Some(x) = &i.indexing_state {
                if x.ends_with("_UNSPECIFIED") {
                    s.non_evalue("Q16", u, json!({ "indexing_state": x }));
                } else {
                    s.si(
                        "Q16",
                        !matches!(x.as_str(), "BLOCKED_BY_META_TAG" | "BLOCKED_BY_HTTP_HEADER"),
                        u,
                        json!({ "indexing_state": x }),
                    );
                }
            }
            if let Some(f) = &i.page_fetch_state {
                if f.ends_with("_UNSPECIFIED") {
                    s.a_revoir("Q17", u, json!({ "page_fetch_state": f }));
                } else {
                    s.si(
                        "Q17",
                        f == "SUCCESSFUL",
                        u,
                        json!({ "page_fetch_state": f }),
                    );
                }
            }
            if let Some(t) = &i.last_crawl_time {
                match date_w3c(t) {
                    Some(d) => {
                        let jours = (instantane.date - d).num_days();
                        s.si(
                            "Q18",
                            jours <= seuils.crawl_jours,
                            u,
                            json!({ "jours": jours }),
                        );
                    }
                    None => s.non_evalue("Q18", u, json!({ "last_crawl_time": t })),
                }
            }
            for (t, v) in &i.resultats_enrichis {
                let sujet = format!("{u}#{t}");
                let valeurs = json!({ "verdict": v });
                match v.as_str() {
                    "PASS" | "FAIL" => s.si("S21", v == "PASS", &sujet, valeurs),
                    "PARTIAL" => s.a_revoir("S21", &sujet, valeurs),
                    // NEUTRAL, VERDICT_UNSPECIFIED, INDETERMINE : rien d'établi pour ce type.
                    _ => s.non_evalue("S21", &sujet, valeurs),
                }
            }
        }

        // Q19–Q21 : sitemaps soumis.
        for sm in &g.sitemaps {
            s.si(
                "Q19",
                // Les avertissements sont « généralement non critiques » : seuls les errors comptent.
                sm.errors == 0,
                &sm.path,
                json!({ "errors": sm.errors, "warnings": sm.warnings }),
            );
            let jours = sm
                .last_downloaded
                .as_deref()
                .and_then(date_w3c)
                .map(|d| (instantane.date - d).num_days());
            s.si(
                "Q20",
                !sm.is_pending && jours.is_some_and(|j| j <= seuils.sitemap_jours),
                &sm.path,
                json!({ "is_pending": sm.is_pending, "jours": jours }),
            );
        }
        if let Some(r) = instantane
            .robots_txt
            .as_ref()
            .filter(|r| (200..300).contains(&r.statut))
        {
            if !g.sitemaps.is_empty() {
                let robots = sitemaps_robots(&r.contenu);
                let soumis: BTreeSet<String> =
                    g.sitemaps.iter().filter_map(|x| cle(&x.path)).collect();
                s.si("Q21", robots == soumis, site_txt, json!({ "robots_seulement": robots.difference(&soumis).collect::<Vec<_>>(), "soumis_seulement": soumis.difference(&robots).collect::<Vec<_>>() }));
            }
        }

        // Q22 : apparences enrichies.
        if !g.apparences.is_empty() {
            let total: f64 = vue_pages(&g.courant).iter().map(|l| l.impressions).sum();
            let parts: BTreeMap<&str, Value> = g
                .apparences
                .iter()
                .map(|(a, i)| {
                    (
                        a.as_str(),
                        json!(if total > 0.0 {
                            (i / total * 1000.0).round() / 1000.0
                        } else {
                            0.0
                        }),
                    )
                })
                .collect();
            s.si("Q22", true, site_txt, json!({ "parts": parts }));
        }

        // G09 : fraîcheur des pages qui reçoivent des impressions.
        for p in ctx.pages.iter().filter(|p| p.ok()) {
            if !p
                .url
                .as_ref()
                .and_then(|u| cle(u.as_str()))
                .is_some_and(|k| vues.contains(&k))
            {
                continue;
            }
            let modif = noeuds_page(p)
                .iter()
                .filter_map(|n| {
                    n.get("dateModified")
                        .and_then(Value::as_str)
                        .and_then(date_w3c)
                })
                .max();
            if let Some(d) = modif {
                let jours = (instantane.date - d).num_days();
                s.si(
                    "G09",
                    jours <= seuils.fraicheur_jours,
                    &p.page.url,
                    json!({ "jours": jours }),
                );
            }
        }
    }

    if let Some(g) = &instantane.ga4 {
        ga4(instantane, ctx, g, s);
    }
    trends(instantane, ctx, s);
}

fn ga4(instantane: &Instantane, ctx: &Contexte<'_>, g: &crate::Ga4, s: &mut Sortie) {
    let seuils = &instantane.seuils;
    let site = ctx.site.as_ref();
    let cle_ga4 = |l: &LigneGa4| page_cle(site, &l.page_entree);
    let organiques = |v: &[LigneGa4]| {
        somme_par(
            v,
            |l: &LigneGa4| est_organique(l).then(|| cle_ga4(l)).flatten(),
            |l| l.sessions,
        )
    };
    let (org_c, org_b) = (organiques(&g.courant), organiques(&g.base));

    // Y01 : déclin organique.
    for (p, base) in &org_b {
        if *base < seuils.clics_base_min {
            continue;
        }
        let courant = org_c.get(p).copied().unwrap_or(0.0);
        s.si(
            "Y01",
            courant >= base * (1.0 - seuils.declin),
            p,
            json!({ "sessions": courant, "sessions_base": base }),
        );
    }
    // Y02 : engagement sous le premier quartile.
    let engagees: Vec<(&LigneGa4, f64)> = g
        .courant
        .iter()
        .filter(|l| l.sessions >= seuils.sessions_engagement_min)
        .filter_map(|l| Some((l, l.taux_engagement?)))
        .collect();
    if engagees.len() >= 4 {
        if let Some(q1) = quartile(engagees.iter().map(|(_, t)| *t).collect()) {
            for (l, t) in &engagees {
                let sujet = cle_ga4(l).unwrap_or_else(|| l.page_entree.clone());
                s.si(
                    "Y02",
                    *t >= q1,
                    &format!("{sujet}|{}", l.source),
                    json!({ "taux": t, "q1": q1 }),
                );
            }
        }
    }
    // Y03 : pages organiques sans conversion.
    let mut conv: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for l in g.sur_90j.iter().filter(|l| est_organique(l)) {
        if let (Some(k), Some(ev)) = (cle_ga4(l), l.evenements_cles) {
            let e = conv.entry(k).or_insert((0.0, 0.0));
            e.0 += l.sessions;
            e.1 += ev;
        }
    }
    for (p, (sessions, ev)) in &conv {
        if *sessions >= seuils.sessions_conversion_min {
            s.si(
                "Y03",
                *ev > 0.0,
                p,
                json!({ "sessions": sessions, "evenements_cles": ev }),
            );
        }
    }
    // Y04, Y05 : pages vues par GA4.
    let toutes = somme_par(&g.courant, |l: &LigneGa4| cle_ga4(l), |l| l.sessions);
    if !ctx.urls_sitemap.is_empty() {
        for (p, n) in toutes.iter().filter(|(_, n)| **n > 0.0) {
            s.si(
                "Y04",
                ctx.urls_sitemap.contains(p),
                p,
                json!({ "sessions": n }),
            );
        }
    }
    for page in &ctx.pages {
        if let Some(n) = page
            .url
            .as_ref()
            .and_then(|u| cle(u.as_str()))
            .and_then(|k| toutes.get(&k))
        {
            if *n > 0.0 {
                s.si(
                    "Y05",
                    page.page.statut != 404,
                    &page.page.url,
                    json!({ "statut": page.page.statut, "sessions": n }),
                );
            }
        }
    }
    // Y06 : clics GSC contre sessions organiques.
    if let Some(gsc) = &instantane.gsc {
        let clics = somme_par(
            &vue_pages(&gsc.courant),
            |l: &&LigneGsc| l.page.as_deref().and_then(|p| page_cle(site, p)),
            |l| l.clics,
        );
        for (p, c) in &clics {
            let Some(sess) = org_c.get(p) else { continue };
            if *c <= 0.0 || *sess <= 0.0 {
                continue;
            }
            let ecart = (c - sess).abs() / c.max(*sess);
            s.si(
                "Y06",
                ecart <= seuils.ecart_gsc_ga4,
                p,
                json!({ "clics_gsc": c, "sessions_ga4": sess }),
            );
        }
    }

    // G01–G03 : trafic venu des assistants IA.
    let ia = |v: &[LigneGa4]| -> BTreeMap<String, BTreeMap<&'static str, f64>> {
        let mut m: BTreeMap<String, BTreeMap<&'static str, f64>> = BTreeMap::new();
        for l in v {
            if let (Some((dom, _)), Some(k)) = (assistant(&l.source), cle_ga4(l)) {
                *m.entry(k).or_default().entry(dom).or_default() += l.sessions;
            }
        }
        m
    };
    let (ia_c, ia_b) = (ia(&g.courant), ia(&g.base));
    let total = |m: &BTreeMap<String, BTreeMap<&str, f64>>| {
        m.values().flat_map(BTreeMap::values).sum::<f64>()
    };
    for (p, sources) in &ia_c {
        s.si("G01", true, p, json!({ "sessions_par_assistant": sources }));
    }
    if !g.courant.is_empty() {
        let (c, b) = (total(&ia_c), total(&ia_b));
        s.si(
            "G02",
            true,
            &instantane.site,
            json!({ "sessions": c, "sessions_base": b, "evolution": evolution(c, b) }),
        );
    }
    if let Some(r) = instantane
        .robots_txt
        .as_ref()
        .filter(|r| (200..300).contains(&r.statut))
    {
        let robots = RobotsTxt::lire(&r.contenu);
        for (p, sources) in &ia_c {
            let chemin = Url::parse(p)
                .map(|u| u.path().to_owned())
                .unwrap_or_else(|_| "/".into());
            for dom in sources.keys() {
                let Some((_, Some(bot))) = assistant(dom) else {
                    continue;
                };
                let ok = robots.decider(bot, &chemin).autorise;
                s.si("G03", ok, &format!("{p}|{dom}"), json!({ "robot": bot }));
            }
        }
    }
}

fn moyenne(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

fn trends(instantane: &Instantane, ctx: &Contexte<'_>, s: &mut Sortie) {
    // Part de clics de chaque requête dans sa page (pour R03).
    let mut parts: BTreeMap<String, f64> = BTreeMap::new();
    if let Some(g) = &instantane.gsc {
        let par_page = somme_par(
            &vue_pages(&g.courant),
            |l: &&LigneGsc| l.page.clone(),
            |l| l.clics,
        );
        for l in &g.courant {
            let (Some(q), Some(p)) = (&l.requete, &l.page) else {
                continue;
            };
            if let Some(t) = par_page.get(p).filter(|t| **t > 0.0) {
                let e = parts.entry(q.to_lowercase()).or_insert(0.0);
                *e = e.max(l.clics / t);
            }
        }
    }
    for serie in &instantane.trends {
        let sujet = empreinte(&serie.terme);
        let valeurs: Vec<f64> = serie.mois.iter().map(|(_, v)| *v).collect();
        // R01 : saisonnalité.
        let mut tri = valeurs.clone();
        tri.sort_by(f64::total_cmp);
        if valeurs.len() >= 24 {
            let mediane = tri[tri.len() / 2];
            let pic = tri.last().copied().unwrap_or(0.0);
            s.si(
                "R01",
                mediane <= 0.0 || pic < 2.0 * mediane,
                &sujet,
                json!({ "pic": pic, "mediane": mediane }),
            );
        }
        // R02, R03, R04 : 12 derniers mois contre les 12 précédents.
        if valeurs.len() < 24 {
            continue;
        }
        let n = valeurs.len();
        let (Some(recent), Some(avant)) = (
            moyenne(&valeurs[n - 12..]),
            moyenne(&valeurs[n - 24..n - 12]),
        ) else {
            continue;
        };
        let evo = evolution(recent, avant);
        let monte = evo.is_some_and(|e| e >= 0.5);
        if monte {
            s.a_revoir("R02", &sujet, json!({ "evolution": evo }));
        } else {
            s.si("R02", true, &sujet, json!({ "evolution": evo }));
        }
        if let Some(part) = parts
            .get(&serie.terme.to_lowercase())
            .filter(|p| **p >= 0.2)
        {
            s.si(
                "R03",
                evo.map_or(true, |e| e > -0.3),
                &sujet,
                json!({ "evolution": evo, "part_clics_page": (part * 1000.0).round() / 1000.0 }),
            );
        }
        if monte {
            let couverte = ctx.pages.iter().filter(|p| p.ok()).any(|p| {
                p.brut
                    .titles
                    .iter()
                    .chain(p.brut.titres.iter().map(|(_, t)| t))
                    .any(|t| contient(t, &serie.terme))
            });
            s.si("R04", couverte, &sujet, json!({}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quartile_et_tranches() {
        assert_eq!(quartile(vec![4.0, 1.0, 3.0, 2.0, 5.0]), Some(2.0));
        assert_eq!(tranche(1.2), Some("1"));
        assert_eq!(tranche(7.0), Some("6-10"));
        assert_eq!(tranche(11.0), None);
        assert!(assistant("chatgpt.com").is_some());
        assert!(assistant("www.perplexity.ai").is_some());
        assert!(assistant("google").is_none());
    }

    #[test]
    fn les_totaux_par_page_ne_comptent_pas_deux_fois_les_memes_clics() {
        let ligne =
            |page: &str, requete: Option<&str>, appareil: Option<&str>, clics: f64| LigneGsc {
                requete: requete.map(str::to_owned),
                page: Some(page.into()),
                appareil: appareil.map(str::to_owned),
                clics,
                impressions: clics * 10.0,
                position: 3.0,
            };
        let requetes = vec![
            ligne("https://ex.fr/", Some("a"), None, 20.0),
            ligne("https://ex.fr/", Some("b"), None, 15.0),
        ];
        let total = |v: &[LigneGsc]| vue_pages(v).iter().map(|l| l.clics).sum::<f64>();
        assert_eq!(total(&requetes), 35.0);
        // La vue page×appareil (60 clics, requêtes anonymisées comprises) remplace la vue
        // requête×page au lieu de s'y ajouter : 60, pas 95.
        let mut les_deux = requetes.clone();
        les_deux.extend([
            ligne("https://ex.fr/", None, Some("MOBILE"), 40.0),
            ligne("https://ex.fr/", None, Some("DESKTOP"), 20.0),
        ]);
        assert_eq!(total(&les_deux), 60.0);

        // Les vues peuvent différer entre pages dans un export : garder les deux pages.
        let vues_mixtes = vec![
            ligne("https://ex.fr/a", Some("a"), None, 20.0),
            ligne("https://ex.fr/a", Some("b"), None, 15.0),
            ligne("https://ex.fr/b", None, Some("MOBILE"), 40.0),
            ligne("https://ex.fr/b", None, Some("DESKTOP"), 20.0),
        ];
        assert_eq!(total(&vues_mixtes), 95.0);
    }
}
