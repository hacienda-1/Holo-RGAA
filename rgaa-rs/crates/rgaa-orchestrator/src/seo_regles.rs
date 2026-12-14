//! Règles déterministes `rgaa-seo` appliquées aux pages que le cycle a déjà
//! capturées : aucune nouvelle requête réseau.

use rgaa_core::{AuditDomain, DomainObservation, DomainObservationState};
use rgaa_seo::{Instantane, Page, Verdict};
use std::collections::HashMap;

/// Un constat par règle et par sujet, avec l'empreinte de l'instantané évalué.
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
    let tronquee = |sujet: &str| pages.get(sujet).is_some_and(|p| p.truncated);
    rapport
        .constats
        .into_iter()
        .map(|c| DomainObservation {
            domain: AuditDomain::Seo,
            state: match c.verdict {
                Verdict::Conforme => DomainObservationState::Observed,
                Verdict::NonConforme => DomainObservationState::Issue,
                Verdict::NeedsReview => DomainObservationState::NeedsReview,
                Verdict::NonApplicable => DomainObservationState::Unknown,
            },
            complete: !tronquee(&c.sujet),
            source: format!("regles-seo:{}", c.regle),
            detail: serde_json::json!({
                "regle": c.regle,
                "verdict": c.verdict,
                "valeurs": c.valeurs,
                "version_catalogue": rapport.version_catalogue,
            }),
            subject_url: c.sujet,
            observed_at: maintenant.to_rfc3339(),
            evidence_sha256: Some(rapport.empreinte_instantane.clone()),
        })
        .collect()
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
            .all(|o| o.domain == AuditDomain::Seo && o.source.starts_with("regles-seo:")));
        let empreinte = a[0].evidence_sha256.clone();
        assert!(empreinte.is_some() && a.iter().all(|o| o.evidence_sha256 == empreinte));
        // Une page tronquée ne donne jamais un constat présenté comme complet.
        assert!(a
            .iter()
            .filter(|o| o.subject_url == "https://ex.fr/b")
            .all(|o| !o.complete));
        // Même capture, mêmes constats : l'ordre de la HashMap ne compte pas.
        let b = observations("https://ex.fr/", &pages);
        let cle = |v: &[DomainObservation]| {
            v.iter()
                .map(|o| (o.source.clone(), o.subject_url.clone(), o.state))
                .collect::<Vec<_>>()
        };
        assert_eq!(cle(&a), cle(&b));
        assert!(observations("https://ex.fr/", &HashMap::new()).is_empty());
    }
}
