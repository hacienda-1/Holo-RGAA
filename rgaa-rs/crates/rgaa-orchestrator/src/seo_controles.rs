//! Contrôles déterministes `rgaa-seo` appliquées aux pages que le cycle a déjà
//! capturées : aucune nouvelle requête réseau.

use rgaa_core::{AuditDomain, DomainObservation, DomainObservationState, SOURCE_CONTROLE_SEO};
use rgaa_seo::{Fichier, Instantane, Page, Verdict};
use std::collections::{BTreeMap, HashMap};

/// Les fichiers du site que l'audit a déjà lus ; une absence vaut « non évalué ».
#[derive(Debug, Default, Clone)]
pub(crate) struct FichiersSite {
    pub robots_txt: Vec<Fichier>,
    pub sitemaps: Vec<Fichier>,
    pub llms_txt: Option<Fichier>,
}

/// Garde un fichier seulement s'il est lisible en entier et n'est pas une page HTML.
/// Un `llms.txt` ou un sitemap redirigé vers l'accueil, ou servi en HTML, n'est pas un
/// fichier : il est traité comme absent (`None`), donc « non évalué », jamais « conforme ».
pub(crate) fn fichier_lu(
    url: &str,
    url_finale: Option<&str>,
    statut: u16,
    type_contenu: Option<&str>,
    contenu: &str,
    complet: bool,
) -> Option<Fichier> {
    let debut = contenu
        .trim_start()
        .get(..15)
        .unwrap_or(contenu.trim_start());
    let debut = debut.to_ascii_lowercase();
    let html = type_contenu.is_some_and(|t| t.to_ascii_lowercase().contains("html"))
        || debut.starts_with("<!doctype html")
        || debut.starts_with("<html");
    let accueil = |u: &str| url::Url::parse(u).is_ok_and(|u| u.path() == "/");
    let vers_accueil = url_finale.is_some_and(|f| accueil(f) && !accueil(url));
    ((200..300).contains(&statut) && statut != 206 && complet && !html && !vers_accueil).then(
        || Fichier {
            url: url.to_owned(),
            statut,
            contenu: contenu.to_owned(),
            octets: None,
        },
    )
}

/// Une observation par contrôle et par sujet, avec l'empreinte de l'instantané évalué.
pub(crate) fn observations(
    site: &str,
    pages: &HashMap<String, rgaa_spider::PageSummary>,
    fichiers: &FichiersSite,
) -> Vec<DomainObservation> {
    if pages.is_empty() {
        return Vec::new();
    }
    let maintenant = chrono::Utc::now();
    let mut capturees: Vec<&rgaa_spider::PageSummary> = pages.values().collect();
    // HashMap : l'ordre est fixé ici pour que l'empreinte soit stable.
    capturees.sort_by(|a, b| a.url.cmp(&b.url));
    let instantane = Instantane {
        date: maintenant.date_naive(),
        site: site.to_owned(),
        pages: capturees
            .into_iter()
            .map(|p| Page {
                url: p.url.clone(),
                statut: p.status_code,
                html: p.html.clone(),
                html_tronque: p.truncated,
                en_tetes: p.headers.clone(),
                // Le crawl ne garde pas le statut de chaque saut : une page redirigée garde
                // `reponse_inconnue`, et aucune chaîne n'est inventée.
                reponse_inconnue: p.headers.is_empty() || p.redirected_to.is_some(),
                ..Page::default()
            })
            .collect(),
        // Un seul `robots.txt` par instantané : celui de l'origine du site.
        robots_txt: fichiers
            .robots_txt
            .iter()
            .find(|f| meme_origine(&f.url, site))
            .cloned(),
        sitemaps: fichiers.sitemaps.clone(),
        llms_txt: fichiers.llms_txt.clone(),
        indexnow: None,
        variantes: Vec::new(),
        gsc: None,
        ga4: None,
        crux: Vec::new(),
        crux_absents: Vec::new(),
        psi: Vec::new(),
        trends: Vec::new(),
        seuils: rgaa_seo::Seuils::default(),
        mesures_figees: None,
    };
    let rapport = rgaa_seo::evaluer(&instantane);
    // shortcut: un résultat ne dit pas quelles captures il a lues (une page, plusieurs, le
    // site) ; une seule capture tronquée rend donc tous les résultats incomplets. À affiner
    // si `rgaa-seo` expose un jour les pages sources de chaque constat.
    let complete = pages.values().all(|p| !p.truncated);
    // Le cycle garde la première observation par (sujet, source) : tous les résultats d'un
    // contrôle sur un sujet sont regroupés ici, et le plus grave donne l'état.
    let mut groupes: BTreeMap<(String, String), Vec<rgaa_seo::Resultat>> = BTreeMap::new();
    for c in rapport.resultats {
        groupes
            .entry((c.controle.clone(), c.sujet.clone()))
            .or_default()
            .push(c);
    }
    let versions: BTreeMap<_, _> = rgaa_seo::referentiel()
        .controles
        .iter()
        .map(|c| (c.id.as_str(), c.version))
        .collect();
    groupes
        .into_iter()
        .map(|((controle, sujet), resultats)| {
            let verdict = resultats
                .iter()
                .map(|c| c.verdict)
                .max_by_key(|v| gravite(*v))
                .unwrap_or(Verdict::NonApplicable);
            let details: Vec<_> = resultats
                .iter()
                .map(|c| serde_json::json!({ "verdict": c.verdict, "valeurs": c.valeurs }))
                .collect();
            DomainObservation {
                domain: AuditDomain::Seo,
                state: match verdict {
                    Verdict::Conforme | Verdict::RienASignaler => DomainObservationState::Observed,
                    Verdict::NonConforme => DomainObservationState::Issue,
                    Verdict::ARevoir => DomainObservationState::NeedsReview,
                    Verdict::NonEvalue | Verdict::NonApplicable => DomainObservationState::Unknown,
                },
                complete,
                source: format!("{SOURCE_CONTROLE_SEO}{controle}"),
                detail: serde_json::json!({
                    "controle": controle,
                    "verdict": verdict,
                    "resultats": details,
                    "version_referentiel": rapport.version_referentiel,
                    "version_controle": versions.get(controle.as_str()),
                }),
                subject_url: sujet,
                observed_at: maintenant.to_rfc3339(),
                evidence_sha256: Some(rapport.empreinte_instantane.clone()),
            }
        })
        .collect()
}

fn meme_origine(a: &str, b: &str) -> bool {
    url::Url::parse(a)
        .ok()
        .zip(url::Url::parse(b).ok())
        .is_some_and(|(a, b)| a.origin() == b.origin())
}

const fn gravite(v: Verdict) -> u8 {
    match v {
        Verdict::NonApplicable | Verdict::NonEvalue => 0,
        Verdict::Conforme | Verdict::RienASignaler => 1,
        Verdict::ARevoir => 2,
        Verdict::NonConforme => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(url: &str, html: &str, truncated: bool) -> rgaa_spider::PageSummary {
        rgaa_spider::PageSummary {
            url: url.into(),
            html: html.into(),
            links: Vec::new(),
            status_code: 200,
            truncated,
            headers: BTreeMap::new(),
            redirected_to: None,
        }
    }

    #[test]
    fn les_pages_capturees_deviennent_des_observations_seo_tracees() {
        let pages: HashMap<_, _> = [
            (
                "https://ex.fr/",
                "<html lang=fr><head><title>Accueil</title></head><body><h1>A</h1></body></html>",
                false,
            ),
            (
                "https://ex.fr/b",
                "<html><head></head><body></body></html>",
                true,
            ),
        ]
        .into_iter()
        .map(|(u, h, t)| (u.to_owned(), page(u, h, t)))
        .collect();

        let a = observations("https://ex.fr/", &pages, &FichiersSite::default());
        assert!(!a.is_empty());
        assert!(a
            .iter()
            .all(|o| o.domain == AuditDomain::Seo && o.est_controle_seo()));
        let empreinte = a[0].evidence_sha256.clone();
        assert!(empreinte.is_some() && a.iter().all(|o| o.evidence_sha256 == empreinte));
        // Une capture tronquée rend tous les résultats incomplets, y compris ceux dont le
        // sujet n'est pas l'URL de la page (`…#Organization`, sujet du site).
        assert!(a.iter().all(|o| !o.complete));
        // Même capture, mêmes résultats : l'ordre de la HashMap ne compte pas.
        let b = observations("https://ex.fr/", &pages, &FichiersSite::default());
        let cle = |v: &[DomainObservation]| {
            v.iter()
                .map(|o| (o.source.clone(), o.subject_url.clone(), o.state))
                .collect::<Vec<_>>()
        };
        assert_eq!(cle(&a), cle(&b));
        assert!(
            observations("https://ex.fr/", &HashMap::new(), &FichiersSite::default()).is_empty()
        );
    }

    #[test]
    fn sans_en_tetes_une_cible_canonique_n_est_pas_evaluee() {
        let pages: HashMap<_, _> = [
            (
                "a".to_owned(),
                page(
                    "https://ex.fr/a",
                    r#"<html><head><link rel="canonical" href="https://ex.fr/b"></head></html>"#,
                    false,
                ),
            ),
            (
                "b".to_owned(),
                page("https://ex.fr/b", "<html></html>", false),
            ),
        ]
        .into();
        let obs = observations("https://ex.fr/", &pages, &FichiersSite::default());
        let o13: Vec<_> = obs
            .iter()
            .filter(|o| o.detail["controle"] == "O13")
            .collect();
        assert_eq!(o13.len(), 1);
        // Un `X-Robots-Tag: noindex` a pu être perdu avec les en-têtes : l'indexabilité de la
        // cible n'est pas mesurée, donc le contrôle n'est pas évalué (jamais « conforme »).
        assert_eq!(o13[0].state, DomainObservationState::Unknown);
        assert_eq!(o13[0].detail["verdict"], "non_evalue");
    }

    #[test]
    fn un_resultat_conforme_n_efface_pas_un_ecart_sur_le_meme_sujet() {
        let jsonld =
            |corps: &str| format!(r#"<script type="application/ld+json">{corps}</script>"#);
        let html = format!(
            "<html lang=fr><head><title>A</title>{}{}</head><body></body></html>",
            jsonld(
                r#"{"@context":"https://schema.org","@type":"Organization","name":"A","url":"https://ex.fr/","logo":"https://ex.fr/l.png"}"#
            ),
            jsonld(
                r#"{"@context":"https://schema.org","@type":"Organization","name":"B","url":"https://ex.fr/"}"#
            ),
        );
        let pages: HashMap<_, _> = [(
            "https://ex.fr/".to_owned(),
            page("https://ex.fr/", &html, false),
        )]
        .into_iter()
        .collect();
        let obs = observations("https://ex.fr/", &pages, &FichiersSite::default());
        assert!(obs.iter().all(|o| o.complete));
        let s05: Vec<_> = obs
            .iter()
            .filter(|o| o.source == format!("{SOURCE_CONTROLE_SEO}S05"))
            .collect();
        assert_eq!(s05.len(), 1, "un seul S05 par sujet : {s05:?}");
        // S05 est une recommandation : l'écart vaut « à revoir », pas « non conforme ».
        assert_eq!(s05[0].state, DomainObservationState::NeedsReview);
        assert_eq!(s05[0].detail["resultats"].as_array().map(Vec::len), Some(2));
    }

    fn deux_pages(en_tetes: bool, redirigee: bool) -> HashMap<String, rgaa_spider::PageSummary> {
        let mut a = page(
            "https://ex.fr/a",
            r#"<html><head><link rel="canonical" href="https://ex.fr/b"></head></html>"#,
            false,
        );
        let mut b = page("https://ex.fr/b", "<html></html>", false);
        if en_tetes {
            b.headers = [("content-type".to_owned(), "text/html".to_owned())].into();
            b.redirected_to = redirigee.then(|| "https://ex.fr/c".to_owned());
        }
        a.headers = b.headers.clone();
        [("a".to_owned(), a), ("b".to_owned(), b)].into()
    }

    fn etat(obs: &[DomainObservation], controle: &str) -> Vec<DomainObservationState> {
        obs.iter()
            .filter(|o| o.detail["controle"] == controle)
            .map(|o| o.state)
            .collect()
    }

    #[test]
    fn des_en_tetes_connus_levent_l_incertitude_sur_la_cible_canonique() {
        let vide = FichiersSite::default();
        let obs = observations("https://ex.fr/", &deux_pages(true, false), &vide);
        assert_eq!(etat(&obs, "O13"), [DomainObservationState::Observed]);
        // Une redirection observée sans ses sauts garde la page « inconnue ».
        let obs = observations("https://ex.fr/", &deux_pages(true, true), &vide);
        assert_eq!(etat(&obs, "O13"), [DomainObservationState::Unknown]);
    }

    #[test]
    fn un_fichier_qui_n_en_est_pas_un_est_traite_comme_absent() {
        let ok = |url, fin, statut, ct, texte: &str, complet| {
            fichier_lu(url, fin, statut, ct, texte, complet).is_some()
        };
        let llms = "https://ex.fr/llms.txt";
        assert!(ok(llms, Some(llms), 200, Some("text/plain"), "# A", true));
        assert!(!ok(
            "https://ex.fr/sitemap.xml",
            None,
            206,
            None,
            "<urlset/>",
            true
        ));
        // Redirigé vers l'accueil, même servi en 200.
        assert!(!ok(
            llms,
            Some("https://ex.fr/"),
            200,
            Some("text/plain"),
            "# A",
            true
        ));
        // Servi en HTML : par l'en-tête, ou par le contenu quand l'en-tête manque.
        assert!(!ok(
            llms,
            None,
            200,
            Some("text/html; charset=utf-8"),
            "# A",
            true
        ));
        assert!(!ok(llms, None, 200, None, "\n <!DOCTYPE html><html>", true));
        // Absent, en erreur, tronqué.
        assert!(!ok(llms, None, 404, Some("text/plain"), "", true));
        assert!(!ok(llms, None, 200, Some("text/plain"), "# A", false));
    }

    #[test]
    fn les_fichiers_lus_sont_evalues_et_l_absent_reste_non_evalue() {
        let pages: HashMap<_, _> = [(
            "https://ex.fr/".to_owned(),
            page("https://ex.fr/", "<html></html>", false),
        )]
        .into();
        let llms = fichier_lu(
            "https://ex.fr/llms.txt",
            None,
            200,
            Some("text/plain"),
            "# Ex\n> Résumé\n## Docs\n- [A](https://ex.fr/a)\n",
            true,
        );
        assert!(llms.is_some());
        let lus = FichiersSite {
            llms_txt: llms,
            ..FichiersSite::default()
        };
        let obs = observations("https://ex.fr/", &pages, &lus);
        assert_eq!(etat(&obs, "A04"), [DomainObservationState::Observed]);
        let obs = observations("https://ex.fr/", &pages, &FichiersSite::default());
        assert!(etat(&obs, "A04")
            .iter()
            .all(|e| *e == DomainObservationState::Unknown));
    }
}
