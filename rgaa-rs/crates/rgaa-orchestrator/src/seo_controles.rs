//! Contrôles déterministes `rgaa-seo` appliquées aux pages que le cycle a déjà
//! capturées : aucune nouvelle requête réseau.

use rgaa_core::{AuditDomain, DomainObservation, DomainObservationState, SOURCE_CONTROLE_SEO};
use rgaa_seo::{Instantane, Page, Verdict};
use std::collections::{BTreeMap, HashMap};

/// Une observation par contrôle et par sujet, avec l'empreinte de l'instantané évalué.
pub(crate) fn observations(
    site: &str,
    pages: &HashMap<String, rgaa_spider::PageSummary>,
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
                // `PageSummary` ne garde ni en-têtes ni redirections.
                reponse_inconnue: true,
                ..Page::default()
            })
            .collect(),
        robots_txt: None,
        sitemaps: Vec::new(),
        llms_txt: None,
        indexnow: None,
        variantes: Vec::new(),
        gsc: None,
        ga4: None,
        crux: Vec::new(),
        crux_absents: Vec::new(),
        psi: Vec::new(),
        trends: Vec::new(),
        seuils: rgaa_seo::Seuils::default(),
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
                }),
                subject_url: sujet,
                observed_at: maintenant.to_rfc3339(),
                evidence_sha256: Some(rapport.empreinte_instantane.clone()),
            }
        })
        .collect()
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

        let a = observations("https://ex.fr/", &pages);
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
        let b = observations("https://ex.fr/", &pages);
        let cle = |v: &[DomainObservation]| {
            v.iter()
                .map(|o| (o.source.clone(), o.subject_url.clone(), o.state))
                .collect::<Vec<_>>()
        };
        assert_eq!(cle(&a), cle(&b));
        assert!(observations("https://ex.fr/", &HashMap::new()).is_empty());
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
        let obs = observations("https://ex.fr/", &pages);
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
        let obs = observations("https://ex.fr/", &pages);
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
}
