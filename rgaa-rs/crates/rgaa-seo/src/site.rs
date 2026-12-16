//! Contrôles qui comparent plusieurs pages ou lisent les fichiers du site.

use crate::pages::{cle, cle_page, meme_hote, resoudre, Contexte, PageAnalysee};
use crate::texte::{cinq_grammes, jaccard_grammes, mots, normaliser};
use crate::{sha256, Instantane, Sortie};
use rgaa_robots::RobotsTxt;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

const ROBOTS_OCTETS_MAX: u64 = 500 * 1024;
const SITEMAP_URLS_MAX: usize = 50_000;
const SITEMAP_OCTETS_MAX: u64 = 50 * 1024 * 1024;

fn chemin(url: &str) -> String {
    Url::parse(url)
        .map(|u| match u.query() {
            Some(q) => format!("{}?{q}", u.path()),
            None => u.path().to_owned(),
        })
        .unwrap_or_else(|_| "/".into())
}

/// Un verdict qui suppose la page indexable et sans redirection : sans en-têtes ni
/// redirections capturés, un succès reste `non_evalue`.
fn indexable(
    s: &mut Sortie,
    controle: &str,
    ok: bool,
    page: &PageAnalysee<'_>,
    sujet: &str,
    mut valeurs: Value,
) {
    if ok && page.page.reponse_inconnue {
        valeurs["raison"] = json!("en-têtes et redirections non capturés");
        s.non_evalue(controle, sujet, valeurs);
    } else {
        s.si(controle, ok, sujet, valeurs);
    }
}

/// Les directives `Sitemap:` d'un robots.txt.
pub(crate) fn sitemaps_robots(texte: &str) -> BTreeSet<String> {
    texte
        .lines()
        .filter_map(|l| {
            // Un commentaire commence à `#` (RFC 9309, §2.2) : `Sitemap: /s.xml # principal`.
            let l = l.split('#').next().unwrap_or_default();
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("sitemap")
                .then(|| v.trim().to_owned())
        })
        .filter_map(|u| cle(&u))
        .collect()
}

/// `AAAA`, `AAAA-MM`, `AAAA-MM-JJ` ou date-heure avec fuseau, secondes facultatives (note W3C
/// Datetime), ramenée à sa date (au premier jour pour une année ou un mois).
pub(crate) fn date_w3c(v: &str) -> Option<chrono::NaiveDate> {
    let v = v.trim();
    let chiffres = |t: &str, n: usize| t.len() == n && t.bytes().all(|c| c.is_ascii_digit());
    match v.split_once('-') {
        None if chiffres(v, 4) => return chrono::NaiveDate::from_ymd_opt(v.parse().ok()?, 1, 1),
        Some((a, m)) if chiffres(a, 4) && chiffres(m, 2) => {
            return chrono::NaiveDate::from_ymd_opt(a.parse().ok()?, m.parse().ok()?, 1);
        }
        _ => {}
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d") {
        return Some(d);
    }
    // `AAAA-MM-JJThh:mm` suivi du fuseau : RFC 3339 exige les secondes, pas la note W3C.
    let complete = match (v.get(..16), v.get(16..)) {
        (Some(debut), Some(fuseau)) if !fuseau.starts_with(':') => format!("{debut}:00{fuseau}"),
        _ => v.to_owned(),
    };
    chrono::DateTime::parse_from_rfc3339(&complete)
        .ok()
        .map(|d| d.date_naive())
}

pub(crate) fn evaluer(instantane: &Instantane, ctx: &Contexte<'_>, s: &mut Sortie) {
    let site = instantane.site.as_str();
    let robots = instantane
        .robots_txt
        .as_ref()
        .filter(|r| (200..300).contains(&r.statut));

    // T02–T04, A02 : robots.txt.
    if let Some(r) = robots {
        let lu = RobotsTxt::lire(&r.contenu);
        if !ctx.urls_sitemap.is_empty() {
            let interdites: Vec<&String> = ctx
                .urls_sitemap
                .iter()
                .filter(|u| !lu.decider("Googlebot", &chemin(u)).autorise)
                .collect();
            s.si(
                "T02",
                interdites.is_empty(),
                &r.url,
                json!({ "interdites": interdites }),
            );
        }
        s.si(
            "T03",
            !sitemaps_robots(&r.contenu).is_empty(),
            &r.url,
            json!({}),
        );
        let octets = r.octets.unwrap_or(r.contenu.len() as u64);
        s.si(
            "T04",
            octets <= ROBOTS_OCTETS_MAX,
            &r.url,
            json!({ "octets": octets }),
        );
        let extended = lu.decider("Google-Extended", "/").autorise;
        let googlebot = lu.decider("Googlebot", "/").autorise;
        if !extended && googlebot {
            s.a_revoir(
                "A02",
                &r.url,
                json!({ "google_extended": "bloqué", "googlebot": "autorisé" }),
            );
        } else {
            s.si(
                "A02",
                true,
                &r.url,
                json!({ "google_extended_autorise": extended }),
            );
        }
    }

    // T05, T10 : sitemaps.
    for sm in &ctx.sitemaps {
        let ok = sm.bien_forme
            && sm.locs.len() + sm.fils.len() <= SITEMAP_URLS_MAX
            && sm.octets <= SITEMAP_OCTETS_MAX;
        s.si(
            "T05",
            ok,
            &sm.url,
            json!({ "bien_forme": sm.bien_forme, "urls": sm.locs.len(), "sitemaps": sm.fils.len(), "octets": sm.octets }),
        );
        if !sm.lastmods.is_empty() {
            let fautifs: Vec<&String> = sm
                .lastmods
                .iter()
                .filter(|l| date_w3c(l).map_or(true, |d| d > instantane.date))
                .collect();
            s.si(
                "T10",
                fautifs.is_empty(),
                &sm.url,
                json!({ "lastmod_fautifs": fautifs }),
            );
        }
    }

    // T08, T09, O14 : pages du sitemap.
    for p in ctx.pages.iter().filter(|p| p.dans_sitemap && p.ok()) {
        let sujet = p.page.url.as_str();
        let moi = cle_page(p);
        if let Some(c) = p.canonical() {
            s.si(
                "T08",
                Some(&c) == moi.as_ref(),
                sujet,
                json!({ "canonical": c }),
            );
        }
        indexable(s, "T09", p.indexable, p, sujet, json!({}));
        let canon = p.canonical();
        s.si(
            "O14",
            canon.is_some() && canon == moi,
            sujet,
            json!({ "canonical": canon }),
        );
    }

    // T14, T15 : variantes d'origine.
    for v in &instantane.variantes {
        if v.depart.starts_with("http://") {
            let premier = v.sauts.first().map(|s| s.statut);
            let fin = v.sauts.last().map(|s| s.url.as_str()).unwrap_or_default();
            let meme = Url::parse(&v.depart)
                .ok()
                .zip(Url::parse(fin).ok())
                .is_some_and(|(a, b)| b.scheme() == "https" && a.path() == b.path());
            s.si(
                "T14",
                matches!(premier, Some(301 | 308)) && meme,
                &v.depart,
                json!({ "premier_statut": premier, "fin": fin }),
            );
        }
    }
    if instantane.variantes.len() >= 2 {
        let hotes: BTreeSet<String> = instantane
            .variantes
            .iter()
            .filter_map(|v| v.sauts.last())
            .filter_map(|s| Url::parse(&s.url).ok()?.host_str().map(str::to_owned))
            .collect();
        s.si(
            "T15",
            hotes.len() == 1,
            site,
            json!({ "hotes_finaux": hotes }),
        );
    }

    // Liens internes entrants et cibles.
    let mut entrants: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for p in ctx.pages.iter().filter(|p| p.ok()) {
        let Some(base) = &p.url else { continue };
        let source = cle(base.as_str()).unwrap_or_default();
        for l in &p.brut.liens {
            if let Some(u) = l.url.as_ref().filter(|u| meme_hote(u, base)) {
                if let Some(c) = cle(u.as_str()) {
                    if c != source {
                        entrants.entry(c).or_default().insert(source.clone());
                    }
                }
            }
        }
    }
    // T19 : orphelines.
    if ctx.pages.len() >= 2 {
        for p in ctx.pages.iter().filter(|p| p.dans_sitemap) {
            let n = cle_page(p)
                .and_then(|c| entrants.get(&c))
                .map_or(0, BTreeSet::len);
            s.si("T19", n > 0, &p.page.url, json!({ "liens_entrants": n }));
        }
    }
    // T23 : liens internes cassés.
    for p in &ctx.pages {
        if let Some(sources) = cle_page(p).and_then(|c| entrants.get(&c)) {
            s.si(
                "T23",
                p.page.statut < 400,
                &p.page.url,
                json!({ "statut": p.page.statut, "liee_depuis": sources }),
            );
        }
    }

    // T30, T32 : hreflang entre pages capturées.
    for p in ctx.pages.iter().filter(|p| p.ok()) {
        let moi = cle_page(p);
        for (lang, href) in &p.brut.hreflang {
            let Some(cible) = resoudre(p.brut.base.as_ref(), href) else {
                continue;
            };
            if Some(&cible) == moi.as_ref() {
                continue;
            }
            let Some(autre) = ctx.page(&cible) else {
                continue;
            };
            let retour = autre
                .brut
                .hreflang
                .iter()
                .any(|(_, h)| resoudre(autre.brut.base.as_ref(), h) == moi);
            let sujet = format!("{} -> {cible}", p.page.url);
            s.si("T30", retour, &sujet, json!({ "hreflang": lang }));
            let canon_ok = autre
                .canonical()
                .map_or(true, |c| Some(c) == cle_page(autre));
            s.si(
                "T32",
                autre.page.statut == 200 && canon_ok,
                &sujet,
                json!({ "statut": autre.page.statut, "canonical": autre.canonical() }),
            );
        }
    }

    // O04, O07 : unicité.
    let mut titles: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut descs: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for p in ctx.pages.iter().filter(|p| p.ok() && p.indexable) {
        if let Some(t) = p.brut.titles.first().filter(|t| !t.is_empty()) {
            titles
                .entry(t.to_lowercase())
                .or_default()
                .push(&p.page.url);
        }
        if let Some(d) = p.brut.descriptions.first().filter(|d| !d.is_empty()) {
            descs.entry(d.to_lowercase()).or_default().push(&p.page.url);
        }
    }
    for (id, groupes) in [("O04", &titles), ("O07", &descs)] {
        for urls in groupes.values() {
            for u in urls {
                s.si(id, urls.len() == 1, u, json!(partage(urls, u)));
            }
        }
    }

    // O13 : cible du canonical.
    for p in ctx.pages.iter().filter(|p| p.ok()) {
        let Some(c) = p.canonical() else { continue };
        if Some(&c) == cle_page(p).as_ref() {
            continue;
        }
        if let Some(cible) = ctx.page(&c) {
            let ok = cible.page.statut == 200
                && cible
                    .page
                    .redirections
                    .iter()
                    .all(|r| !(300..400).contains(&r.statut))
                && cible.indexable;
            indexable(
                s,
                "O13",
                ok,
                cible,
                &p.page.url,
                json!({ "canonical": c, "statut_cible": cible.page.statut, "indexable": cible.indexable }),
            );
        }
    }

    // C07, C08 : doublons du contenu principal.
    let textes: Vec<(&str, String)> = ctx
        .pages
        .iter()
        .filter(|p| p.ok() && p.indexable)
        .filter_map(|p| {
            Some((
                p.page.url.as_str(),
                normaliser(p.brut.texte_principal.as_deref()?),
            ))
        })
        .filter(|(_, t)| mots(t).len() >= 50)
        .collect();
    let mut empreintes: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (u, t) in &textes {
        empreintes.entry(sha256(t.as_bytes())).or_default().push(u);
    }
    for (empreinte, urls) in &empreintes {
        for u in urls {
            let mut v = partage(urls, u);
            v["empreinte"] = json!(empreinte);
            s.si("C07", urls.len() == 1, u, v);
        }
    }
    // Comparaison deux à deux : au-delà de C08_PAGES_MAX pages, elle n'est pas faite et le
    // contrôle le dit, plutôt que de comparer un échantillon choisi au hasard.
    if textes.len() > C08_PAGES_MAX {
        s.non_evalue(
            "C08",
            site,
            json!({ "pages_eligibles": textes.len(), "limite": C08_PAGES_MAX }),
        );
    }
    let comparables = if textes.len() > C08_PAGES_MAX {
        &[][..]
    } else {
        &textes[..]
    };
    let grammes: Vec<_> = comparables.iter().map(|(_, t)| cinq_grammes(t)).collect();
    for (i, (a, ta)) in comparables.iter().enumerate() {
        for (k, (b, tb)) in comparables.iter().enumerate().skip(i + 1) {
            if ta == tb {
                continue;
            }
            let j = jaccard_grammes(&grammes[i], &grammes[k]);
            if j >= instantane.seuils.jaccard_doublon {
                let j = (j * 1000.0).round() / 1000.0;
                s.a_revoir("C08", &format!("{a} <> {b}"), json!({ "jaccard": j }));
            }
        }
    }
    if textes.len() >= 2 && !s.contient("C08") {
        s.si(
            "C08",
            true,
            site,
            json!({ "pages_comparees": textes.len() }),
        );
    }

    // C11 : pages de confiance atteignables depuis l'accueil.
    if let Some(accueil) = ctx.site.as_ref().and_then(|u| ctx.page(u.as_str())) {
        let chemins: Vec<String> = accueil
            .brut
            .liens
            .iter()
            .filter_map(|l| l.url.as_ref().map(|u| u.path().to_lowercase()))
            .collect();
        let a = |motifs: &[&str]| chemins.iter().any(|c| motifs.iter().any(|m| c.contains(m)));
        let manquants: Vec<&str> = [
            ("mentions légales", a(&["mention", "legal", "impressum"])),
            ("contact", a(&["contact"])),
            ("à propos", a(&["propos", "about", "qui-sommes"])),
        ]
        .into_iter()
        .filter(|(_, ok)| !ok)
        .map(|(n, _)| n)
        .collect();
        s.si(
            "C11",
            manquants.is_empty(),
            site,
            json!({ "manquants": manquants }),
        );
    }

    // A04, A05 : llms.txt.
    if let Some(l) = instantane
        .llms_txt
        .as_ref()
        .filter(|l| (200..300).contains(&l.statut))
    {
        let lignes: Vec<&str> = l
            .contenu
            .lines()
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .collect();
        let h1 = lignes.first().is_some_and(|x| x.starts_with("# "));
        let resume = lignes.iter().any(|x| x.starts_with("> "));
        let sections = lignes.iter().any(|x| x.starts_with("## "));
        let liens: Vec<&str> = lignes
            .iter()
            .filter_map(|x| {
                let debut = x.find("](")? + 2;
                let fin = x[debut..].find(')')? + debut;
                Some(&x[debut..fin])
            })
            .collect();
        s.si(
            "A04",
            // Seul le H1 est requis par la spécification ; le reste est facultatif.
            h1,
            &l.url,
            json!({ "h1": h1, "resume": resume, "sections_h2": sections, "liens": liens.len() }),
        );
        let mut par_hote: BTreeMap<String, usize> = BTreeMap::new();
        for lien in &liens {
            let hote = Url::parse(&l.url)
                .ok()
                .and_then(|b| b.join(lien).ok())
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_else(|| "?".into());
            *par_hote.entry(hote).or_default() += 1;
        }
        let hote_site = ctx
            .site
            .as_ref()
            .and_then(|u| u.host_str())
            .unwrap_or_default();
        let externes = par_hote.keys().any(|h| h != hote_site);
        s.si(
            "A05",
            !externes,
            &l.url,
            json!({ "liens_par_hote": par_hote }),
        );
    }

    // A14 : IndexNow.
    match &instantane.indexnow {
        Some(f) if (200..300).contains(&f.statut) && !f.contenu.trim().is_empty() => {
            s.si("A14", true, &f.url, json!({}));
        }
        Some(f) => s.non_applicable("A14", &f.url, json!({ "indexnow": "absent" })),
        None => s.non_evalue("A14", site, json!({ "non_collecte": "clé IndexNow" })),
    }
}

/// Pages au plus comparées deux à deux par C08.
const C08_PAGES_MAX: usize = 1_000;
/// URL au plus citées dans un résultat de doublon : la liste complète ferait grandir le
/// rapport comme le carré du nombre de pages qui partagent la même valeur.
const PARTAGE_MAX: usize = 10;

fn partage(urls: &[&str], u: &str) -> serde_json::Value {
    let mut autres = Vec::with_capacity(PARTAGE_MAX);
    let mut total = 0;
    for url in urls.iter().filter(|x| **x != u) {
        total += 1;
        if autres.len() < PARTAGE_MAX {
            autres.push(url);
        }
    }
    json!({
        "partage_avec": autres,
        "partage_total": total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lectures_de_base() {
        let r = "User-agent: *\nSitemap: https://ex.fr/sitemap.xml\n";
        assert_eq!(sitemaps_robots(r).len(), 1);
        let commente = "Sitemap: https://ex.fr/sitemap.xml # principal\n";
        assert_eq!(sitemaps_robots(commente), sitemaps_robots(r));
        assert!(date_w3c("2026-01-02").is_some());
        assert!(date_w3c("2026-01-02T10:00:00+01:00").is_some());
        // L'exemple d'événement publié par Google, sans secondes.
        assert!(date_w3c("2025-07-21T19:00-05:00").is_some());
        assert!(date_w3c("2025-07-21T19:00Z").is_some());
        assert!(date_w3c("2025-07-21T19:00").is_none());
        assert!(date_w3c("02/01/2026").is_none());
        assert_eq!(chemin("https://ex.fr/a?b=1"), "/a?b=1");
    }

    #[test]
    fn partage_borne_les_urls_tout_en_gardant_le_total() {
        let urls = (0..20)
            .map(|i| format!("https://ex.fr/{i}"))
            .collect::<Vec<_>>();
        let urls = urls.iter().map(String::as_str).collect::<Vec<_>>();

        let partage = partage(&urls, "https://ex.fr/0");

        assert_eq!(
            partage["partage_avec"].as_array().unwrap().len(),
            PARTAGE_MAX
        );
        assert_eq!(partage["partage_avec"][0], "https://ex.fr/1");
        assert_eq!(partage["partage_total"], 19);
    }
}
