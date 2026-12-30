//! Déclaration RGESN rendue à partir des observations `Rgesn` d'un audit
//! enregistré (#1058, décision 31).
//!
//! L'outil ne calcule aucun taux ni verdict global (ADR 0008) : il restitue
//! l'état de chaque critère tel qu'observé, avec l'empreinte de la preuve, et
//! c'est le signataire qui affirme. Une preuve absente ou incomplète, un
//! critère `needs_review` ou `unknown` valent « non évalué », jamais conforme.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use rgaa_core::{
    is_verifiable_hash, AuditBundle, AuditDomain, DomainObservation, DomainObservationState,
};

use crate::declaration::echappe;
use crate::ReportError;

const PREFIXE_CRITERE: &str = "rgaa-audit-rgesn:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EtatRgesn {
    Conforme,
    NonConforme,
    NonApplicable,
    NonEvalue,
}

impl EtatRgesn {
    #[must_use]
    pub const fn libelle(self) -> &'static str {
        match self {
            Self::Conforme => "conforme",
            Self::NonConforme => "non conforme",
            Self::NonApplicable => "non applicable",
            Self::NonEvalue => "non évalué",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CritereRgesn {
    pub id: String,
    pub etat: EtatRgesn,
    pub justification: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRgesn {
    pub url: String,
    pub observe_le: String,
    pub criteres: Vec<CritereRgesn>,
    /// Empreintes distinctes de la preuve qui étaye les critères de la page.
    pub empreintes: BTreeSet<String>,
    /// Capture impossible : aucun critère n'a pu être évalué sur cette page.
    pub erreur: Option<String>,
}

fn etat(observation: &DomainObservation) -> EtatRgesn {
    // Une observation incomplète ou sans empreinte vérifiable (sha256) : non évalué.
    if !observation.complete
        || !observation
            .evidence_sha256
            .as_deref()
            .is_some_and(is_verifiable_hash)
    {
        return EtatRgesn::NonEvalue;
    }
    match (observation.state, observation.detail["statut"].as_str()) {
        (DomainObservationState::Issue, _) => EtatRgesn::NonConforme,
        (DomainObservationState::Observed, Some("pass")) => EtatRgesn::Conforme,
        (DomainObservationState::Observed, Some("not_applicable")) => EtatRgesn::NonApplicable,
        _ => EtatRgesn::NonEvalue,
    }
}

/// Regroupe par page les observations `Rgesn` du bundle.
///
/// # Errors
/// [`ReportError`] si l'audit ne porte aucune observation RGESN, ou aucun
/// critère évalué (on ne produit pas de déclaration vide), ou si un critère est
/// observé deux fois pour une même page.
pub fn pages_rgesn(bundle: &AuditBundle) -> Result<Vec<PageRgesn>, ReportError> {
    let mut pages: Vec<PageRgesn> = Vec::new();
    let mut doublons: BTreeSet<String> = BTreeSet::new();
    for observation in bundle
        .domain_observations
        .iter()
        .filter(|o| o.domain == AuditDomain::Rgesn)
    {
        let position = pages
            .iter()
            .position(|p| p.url == observation.subject_url)
            .unwrap_or_else(|| {
                pages.push(PageRgesn {
                    url: observation.subject_url.clone(),
                    observe_le: observation.observed_at.clone(),
                    criteres: Vec::new(),
                    empreintes: BTreeSet::new(),
                    erreur: None,
                });
                pages.len() - 1
            });
        let page = &mut pages[position];
        match observation.source.strip_prefix(PREFIXE_CRITERE) {
            Some(id) => {
                // Two observations of one criterion could contradict each other.
                if page.criteres.iter().any(|c| c.id == id) {
                    doublons.insert(format!("{} ({id})", page.url));
                }
                page.empreintes
                    .extend(observation.evidence_sha256.iter().cloned());
                page.criteres.push(CritereRgesn {
                    id: id.to_owned(),
                    etat: etat(observation),
                    justification: observation.detail["justification"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                });
            }
            None => {
                page.erreur = Some(
                    observation.detail["error"]
                        .as_str()
                        .unwrap_or("capture impossible")
                        .to_owned(),
                );
            }
        }
    }
    if !doublons.is_empty() {
        return Err(ReportError::invalid_input(format!(
            "critères RGESN observés plusieurs fois pour la même page : {}",
            doublons.into_iter().collect::<Vec<_>>().join(", ")
        )));
    }
    if pages.is_empty() {
        return Err(ReportError::invalid_input(
            "aucune observation RGESN dans cet audit".to_string(),
        ));
    }
    if !pages
        .iter()
        .flat_map(|p| &p.criteres)
        .any(|c| c.etat != EtatRgesn::NonEvalue)
    {
        return Err(ReportError::invalid_input(
            "aucun critère RGESN évalué dans cet audit".to_string(),
        ));
    }
    Ok(pages)
}

/// Rend la déclaration RGESN : par page, les critères évalués avec leur état,
/// les critères non évalués listés à part, et l'empreinte de la preuve.
#[must_use]
pub fn render_declaration_rgesn_fr(
    service: &str,
    organisme: &str,
    date_declaration: &str,
    pages: &[PageRgesn],
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "<!DOCTYPE html>\n<html lang=\"fr\">");
    let _ = writeln!(
        out,
        "<head><meta charset=\"utf-8\"><title>Déclaration d'écoconception — {}</title></head>",
        echappe(service)
    );
    let _ = writeln!(
        out,
        "<body><main>\n<h1>Déclaration d'écoconception (RGESN 2024) — {}</h1>\n<p>Organisme : {}. Déclaration du {}.</p>",
        echappe(service),
        echappe(organisme),
        echappe(date_declaration)
    );
    let _ = writeln!(
        out,
        "<p>États issus de mesures sur les pages ci-dessous ; aucun taux de conformité n'est calculé. Les critères non évalués ne sont pas déclarés conformes.</p>"
    );
    for page in pages {
        let _ = writeln!(
            out,
            "<section><h2>{}</h2>\n<p>Observée le {}.</p>",
            echappe(&page.url),
            echappe(&page.observe_le)
        );
        if let Some(erreur) = &page.erreur {
            let _ = writeln!(out, "<p>Capture impossible : {}.</p>", echappe(erreur));
        }
        let _ = writeln!(
            out,
            "<table><thead><tr><th>Critère</th><th>État</th><th>Justification</th></tr></thead><tbody>"
        );
        for critere in page
            .criteres
            .iter()
            .filter(|c| c.etat != EtatRgesn::NonEvalue)
        {
            let _ = writeln!(
                out,
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                echappe(&critere.id),
                critere.etat.libelle(),
                echappe(&critere.justification)
            );
        }
        let _ = writeln!(out, "</tbody></table>");
        let non_evalues: Vec<String> = page
            .criteres
            .iter()
            .filter(|c| c.etat == EtatRgesn::NonEvalue)
            .map(|c| echappe(&c.id))
            .collect();
        let _ = writeln!(
            out,
            "<h3>Critères non évalués ({})</h3>\n<p>{}</p>",
            non_evalues.len(),
            non_evalues.join(", ")
        );
        let empreintes: Vec<String> = page.empreintes.iter().map(|e| echappe(e)).collect();
        let _ = writeln!(
            out,
            "<p>Empreinte de la preuve : {}</p></section>",
            if empreintes.is_empty() {
                "aucune".to_owned()
            } else {
                empreintes.join(", ")
            }
        );
    }
    let _ = writeln!(out, "</main></body></html>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::AuditConfig;
    use serde_json::json;

    const H: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn obs(
        id: &str,
        state: DomainObservationState,
        statut: &str,
        sha: Option<&str>,
    ) -> DomainObservation {
        DomainObservation {
            domain: AuditDomain::Rgesn,
            subject_url: "https://exemple.fr/".into(),
            source: format!("{PREFIXE_CRITERE}{id}"),
            state,
            detail: json!({ "statut": statut, "justification": "j" }),
            observed_at: "2026-12-30T10:00:00Z".into(),
            complete: state != DomainObservationState::NeedsReview,
            evidence_sha256: sha.map(str::to_owned),
        }
    }

    fn bundle(observations: Vec<DomainObservation>) -> AuditBundle {
        let mut bundle = AuditBundle::new("a", "https://exemple.fr/", AuditConfig::default());
        bundle.domain_observations = observations;
        bundle
    }

    #[test]
    fn les_etats_suivent_les_observations_et_les_preuves_incompletes_sont_non_evaluees() {
        let pages = pages_rgesn(&bundle(vec![
            obs(
                "rgesn:6.1",
                DomainObservationState::Observed,
                "pass",
                Some(H),
            ),
            obs("rgesn:6.3", DomainObservationState::Issue, "fail", Some(H)),
            obs(
                "rgesn:5.1",
                DomainObservationState::Observed,
                "not_applicable",
                Some(H),
            ),
            obs(
                "rgesn:4.8",
                DomainObservationState::NeedsReview,
                "needs_review",
                Some(H),
            ),
            obs(
                "rgesn:6.7",
                DomainObservationState::Unknown,
                "pass",
                Some(H),
            ),
            obs("rgesn:2.5", DomainObservationState::Observed, "pass", None),
            obs(
                "rgesn:2.6",
                DomainObservationState::Observed,
                "pass",
                Some("h"),
            ),
        ]))
        .expect("pages");
        let etats: Vec<_> = pages[0].criteres.iter().map(|c| c.etat).collect();
        assert_eq!(
            etats,
            [
                EtatRgesn::Conforme,
                EtatRgesn::NonConforme,
                EtatRgesn::NonApplicable,
                EtatRgesn::NonEvalue,
                EtatRgesn::NonEvalue,
                EtatRgesn::NonEvalue,
                EtatRgesn::NonEvalue,
            ]
        );
        let html = render_declaration_rgesn_fr("Service", "Org", "2026-12-30", &pages);
        assert!(html.contains("Critères non évalués (4)"));
        assert!(html.contains("rgesn:4.8, rgesn:6.7, rgesn:2.5, rgesn:2.6"));
        assert!(html.contains("<td>rgesn:6.3</td><td>non conforme</td>"));
        assert!(html.contains(&format!("Empreinte de la preuve : {H}")));
        assert!(html.contains("https://exemple.fr/"));
    }

    #[test]
    fn sans_observation_rgesn_ou_sans_critere_evalue_la_declaration_est_refusee() {
        let erreur = pages_rgesn(&bundle(vec![])).unwrap_err().to_string();
        assert!(erreur.contains("aucune observation RGESN"), "{erreur}");
        let tout_a_revoir = bundle(vec![obs(
            "rgesn:4.8",
            DomainObservationState::NeedsReview,
            "needs_review",
            Some(H),
        )]);
        let erreur = pages_rgesn(&tout_a_revoir).unwrap_err().to_string();
        assert!(erreur.contains("aucun critère RGESN évalué"), "{erreur}");
    }

    #[test]
    fn un_critere_observe_deux_fois_pour_la_meme_page_refuse_la_declaration() {
        let doublon = bundle(vec![
            obs(
                "rgesn:6.1",
                DomainObservationState::Observed,
                "pass",
                Some(H),
            ),
            obs(
                "rgesn:6.1",
                DomainObservationState::NeedsReview,
                "needs_review",
                Some(H),
            ),
        ]);
        let erreur = pages_rgesn(&doublon).unwrap_err().to_string();
        assert!(
            erreur.contains("https://exemple.fr/ (rgesn:6.1)"),
            "{erreur}"
        );
    }
}
