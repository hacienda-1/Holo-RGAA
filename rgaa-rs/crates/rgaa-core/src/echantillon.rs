//! Échantillon de pages d'un audit et sa validation par l'auditeur (#452).
//!
//! Le pipeline enregistre sa proposition dans l'audit (`AuditResult::echantillon_propose`),
//! qui reste immuable (ADR 0009). La décision de l'auditeur est un [`ReviewDecision`] à part,
//! en ajout seul, de cible [`ReviewTarget::Echantillon`], lié à l'`audit_id` et à
//! l'empreinte de l'audit lu : accepter la proposition, ou la remplacer par une liste
//! d'URL avec une justification obligatoire. [`echantillon_retenu`] relit ces décisions.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{AuditResult, CriterionStatus, ReviewDecision, ReviewEvent, ReviewTarget};

/// Où en est l'échantillon : seuls `Valide` et `Remplace` sont définitifs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EtatEchantillon {
    /// Aucune décision de l'auditeur pour cet audit.
    Propose,
    /// Proposition acceptée telle quelle.
    Valide,
    /// Proposition remplacée par la liste de l'auditeur.
    Remplace,
    /// Les décisions existantes portent sur une autre empreinte de l'audit.
    Perime,
}

/// Une page de l'échantillon, avec ce qui justifie sa présence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageProposee {
    pub id: String,
    #[serde(rename = "type")]
    pub page_type: String,
    pub url: String,
    pub justification: String,
}

/// Échantillon en vigueur pour un audit, déduit de sa proposition et des décisions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EchantillonRetenu {
    pub etat: EtatEchantillon,
    pub pages: Vec<PageProposee>,
    /// Empreinte de l'audit sur laquelle une décision doit porter.
    pub empreinte_audit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decide_par: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decide_le: Option<String>,
}

impl EchantillonRetenu {
    #[must_use]
    pub fn est_definitif(&self) -> bool {
        matches!(
            self.etat,
            EtatEchantillon::Valide | EtatEchantillon::Remplace
        )
    }

    /// URL retenues que l'audit n'a pas couvertes : à auditer avant de déclarer.
    #[must_use]
    pub fn non_auditees(&self, audit: &AuditResult) -> Vec<String> {
        self.pages
            .iter()
            .filter(|p| {
                !audit.pages.iter().any(|page| {
                    page.url == p.url
                        && (page.criteria.is_empty()
                            || !page
                                .criteria
                                .iter()
                                .all(|criterion| criterion.source == "audit-error"))
                })
            })
            .map(|p| p.url.clone())
            .collect()
    }
}

/// Ce que l'auditeur décide de l'échantillon proposé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecisionEchantillon {
    Accepter,
    Remplacer {
        urls: Vec<String>,
        justification: String,
    },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EchantillonError {
    #[error("l'auteur de la décision ne doit pas être vide")]
    AuteurVide,
    #[error("un remplacement exige une justification")]
    JustificationVide,
    #[error("un remplacement exige au moins une URL")]
    AucuneUrl,
    #[error("URL invalide (http ou https attendu) : {0}")]
    UrlInvalide(String),
    #[error("cet audit n'a pas d'échantillon proposé à accepter ; remplacez-le par vos URL")]
    AucuneProposition,
}

/// Empreinte canonique de l'audit (clés triées), stable d'une sérialisation à l'autre.
#[must_use]
pub fn empreinte_audit(audit: &AuditResult) -> String {
    let value = serde_json::to_value(audit).expect("AuditResult is serializable");
    format!(
        "sha256:{}",
        crate::domain_observation::detail_sha256(&value)
    )
}

/// Construit la décision de l'auditeur, à ajouter au journal des décisions.
/// Accepter enregistre une liste d'URL vide (la proposition telle quelle) ;
/// remplacer enregistre les URL retenues (doublons ignorés) et la justification.
pub fn decider_echantillon(
    audit: &AuditResult,
    decision: &DecisionEchantillon,
    par: &str,
    le: &str,
) -> Result<ReviewDecision, EchantillonError> {
    let par = par.trim();
    if par.is_empty() {
        return Err(EchantillonError::AuteurVide);
    }
    let (urls, reason) = match decision {
        DecisionEchantillon::Accepter => {
            if audit.echantillon_propose.is_empty() {
                return Err(EchantillonError::AucuneProposition);
            }
            (Vec::new(), "échantillon proposé accepté".to_owned())
        }
        DecisionEchantillon::Remplacer {
            urls,
            justification,
        } => {
            let justification = justification.trim();
            if justification.is_empty() {
                return Err(EchantillonError::JustificationVide);
            }
            let mut retenues: Vec<String> = Vec::new();
            for url in urls.iter().map(|u| u.trim()) {
                let valide = reqwest::Url::parse(url)
                    .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host());
                if !valide {
                    return Err(EchantillonError::UrlInvalide(url.to_owned()));
                }
                if !retenues.iter().any(|r| r == url) {
                    retenues.push(url.to_owned());
                }
            }
            if retenues.is_empty() {
                return Err(EchantillonError::AucuneUrl);
            }
            (retenues, justification.to_owned())
        }
    };
    Ok(ReviewDecision {
        target: ReviewTarget::Echantillon {
            audit_id: audit.audit_id.clone(),
            urls,
        },
        // Nom libre, comme une revue CLI : aucun compte authentifié n'est prouvé ici.
        account: None,
        evidence_digest: Some(empreinte_audit(audit)),
        control_version: None,
        signature: None,
        business_impact: None,
        geste: None,
        carried_from: None,
        contests: None,
        event: ReviewEvent {
            status: CriterionStatus::Pass,
            author: par.to_owned(),
            reviewed_at: le.to_owned(),
            reason,
            evidence: Vec::new(),
            qualification: None,
        },
    })
}

/// Échantillon en vigueur : la dernière décision (dans l'ordre d'ajout) qui porte sur
/// cet audit et sur son empreinte actuelle. Sans décision, la proposition reste
/// `Propose` ; si seules des décisions sur une autre empreinte existent, `Perime`.
#[must_use]
pub fn echantillon_retenu(audit: &AuditResult, decisions: &[ReviewDecision]) -> EchantillonRetenu {
    let empreinte = empreinte_audit(audit);
    let sur_audit = decisions.iter().filter_map(|d| match &d.target {
        ReviewTarget::Echantillon { audit_id, urls } if *audit_id == audit.audit_id => {
            Some((d, urls))
        }
        _ => None,
    });
    let (mut perime, mut derniere) = (false, None);
    for (d, urls) in sur_audit {
        if d.evidence_digest.as_deref() == Some(empreinte.as_str()) {
            derniere = Some((d, urls));
        } else {
            perime = true;
        }
    }
    let Some((d, urls)) = derniere else {
        return EchantillonRetenu {
            etat: if perime {
                EtatEchantillon::Perime
            } else {
                EtatEchantillon::Propose
            },
            pages: audit.echantillon_propose.clone(),
            empreinte_audit: empreinte,
            decide_par: None,
            decide_le: None,
        };
    };
    let (etat, pages) = if urls.is_empty() {
        (EtatEchantillon::Valide, audit.echantillon_propose.clone())
    } else {
        let pages = urls
            .iter()
            .enumerate()
            .map(|(i, url)| PageProposee {
                id: format!("P{:02}", i + 1),
                page_type: "Choix de l'auditeur".into(),
                url: url.clone(),
                justification: d.event.reason.clone(),
            })
            .collect();
        (EtatEchantillon::Remplace, pages)
    };
    EchantillonRetenu {
        etat,
        pages,
        empreinte_audit: empreinte,
        decide_par: Some(d.event.author.clone()),
        decide_le: Some(d.event.reviewed_at.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audit() -> AuditResult {
        let mut audit: AuditResult = serde_json::from_value(serde_json::json!({
            "audit_id": "a", "url": "https://e.test/", "pages": [{
                "url": "https://e.test/", "title": null, "criteria": [],
                "compliance_rate": 0.0, "crawl_depth": 0
            }],
            "total_criteria": 0, "passed": 0, "failed": 0, "na": 0,
            "overall_compliance": 0.0, "taux_global": 0.0, "coverage_percent": 0.0,
            "etat_conformite": "incomplet", "duration_ms": 0
        }))
        .unwrap();
        audit.echantillon_propose = vec![PageProposee {
            id: "P01".into(),
            page_type: "Page obligatoire".into(),
            url: "https://e.test/".into(),
            justification: "accueil".into(),
        }];
        audit
    }

    fn remplacer(urls: &[&str], justification: &str) -> DecisionEchantillon {
        DecisionEchantillon::Remplacer {
            urls: urls.iter().map(|u| (*u).to_owned()).collect(),
            justification: justification.into(),
        }
    }

    #[test]
    fn sans_decision_l_echantillon_reste_propose() {
        let a = audit();
        let e = echantillon_retenu(&a, &[]);
        assert_eq!(e.etat, EtatEchantillon::Propose);
        assert!(!e.est_definitif());
        assert_eq!(e.pages, a.echantillon_propose);
    }

    #[test]
    fn accepter_valide_la_proposition() {
        let a = audit();
        let d = decider_echantillon(&a, &DecisionEchantillon::Accepter, " Alice ", "t").unwrap();
        let e = echantillon_retenu(&a, &[d]);
        assert_eq!(e.etat, EtatEchantillon::Valide);
        assert_eq!(e.decide_par.as_deref(), Some("Alice"));
        assert_eq!(e.pages, a.echantillon_propose);
    }

    #[test]
    fn decision_invalide_refusee() {
        let a = audit();
        let urls = ["https://e.test/a"];
        let refus = |d: &DecisionEchantillon, par: &str| decider_echantillon(&a, d, par, "t");
        assert_eq!(
            refus(&remplacer(&urls, "  "), "Alice"),
            Err(EchantillonError::JustificationVide)
        );
        assert_eq!(
            refus(&remplacer(&urls, "motif"), " "),
            Err(EchantillonError::AuteurVide)
        );
        assert_eq!(
            refus(&remplacer(&[], "motif"), "Alice"),
            Err(EchantillonError::AucuneUrl)
        );
        assert_eq!(
            refus(&remplacer(&["ftp://e.test/"], "motif"), "Alice"),
            Err(EchantillonError::UrlInvalide("ftp://e.test/".into()))
        );
        let mut sans = audit();
        sans.echantillon_propose.clear();
        assert_eq!(
            decider_echantillon(&sans, &DecisionEchantillon::Accepter, "Alice", "t"),
            Err(EchantillonError::AucuneProposition)
        );
        // Sans proposition, l'auditeur peut quand même fournir sa liste.
        assert!(
            decider_echantillon(&sans, &remplacer(&urls, "liste client"), "Alice", "t").is_ok()
        );
    }

    #[test]
    fn remplacer_dedoublonne_et_signale_les_pages_non_auditees() {
        let a = audit();
        let d = decider_echantillon(
            &a,
            &remplacer(
                &[
                    "https://e.test/",
                    " https://e.test/ ",
                    "https://e.test/panier",
                ],
                "gabarit panier oublié",
            ),
            "Alice",
            "t",
        )
        .unwrap();
        let e = echantillon_retenu(&a, &[d]);
        assert_eq!(e.etat, EtatEchantillon::Remplace);
        let urls: Vec<&str> = e.pages.iter().map(|p| p.url.as_str()).collect();
        assert_eq!(urls, ["https://e.test/", "https://e.test/panier"]);
        assert_eq!(e.pages[1].id, "P02");
        assert_eq!(e.pages[1].justification, "gabarit panier oublié");
        assert_eq!(e.non_auditees(&a), ["https://e.test/panier"]);
    }

    #[test]
    fn une_page_en_echec_reste_signalee_non_auditee() {
        let mut a = audit();
        a.pages[0].criteria = vec![serde_json::from_value(serde_json::json!({
            "criterion_id": "1.1",
            "title": "Images",
            "classification": "Deterministe",
            "status": "not_tested",
            "violations": [],
            "confidence": null,
            "justification": "Page audit failed: timeout",
            "source": "audit-error"
        }))
        .expect("critère en échec")];
        let decision = decider_echantillon(&a, &DecisionEchantillon::Accepter, "Alice", "t")
            .expect("decision");

        assert_eq!(
            echantillon_retenu(&a, &[decision]).non_auditees(&a),
            ["https://e.test/"]
        );
    }

    #[test]
    fn la_derniere_decision_sur_l_empreinte_courante_l_emporte() {
        let a = audit();
        let remplace = decider_echantillon(&a, &remplacer(&["https://e.test/x"], "m"), "A", "t1");
        let accepte = decider_echantillon(&a, &DecisionEchantillon::Accepter, "B", "t2");
        let journal = [remplace.unwrap(), accepte.unwrap()];
        let e = echantillon_retenu(&a, &journal);
        assert_eq!(
            (e.etat, e.decide_par.as_deref()),
            (EtatEchantillon::Valide, Some("B"))
        );

        // Une décision prise sur une autre version de l'audit ne vaut plus.
        let mut modifie = a.clone();
        modifie.taux_global = 50.0;
        assert_eq!(
            echantillon_retenu(&modifie, &journal).etat,
            EtatEchantillon::Perime
        );
        // Ni une décision sur un autre audit.
        let mut autre = a.clone();
        autre.audit_id = "b".into();
        assert_eq!(
            echantillon_retenu(&autre, &journal).etat,
            EtatEchantillon::Propose
        );
    }

    #[test]
    fn empreinte_stable_apres_aller_retour_json() {
        let a = audit();
        let relu: AuditResult = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(empreinte_audit(&a), empreinte_audit(&relu));
    }
}
