//! Déclaration de l'équipe pour les exigences RGESN que la page ne peut pas
//! trancher (ticket #612, inspiration `rgesn-audit` / ADR-001 du drop).
//!
//! Format : `declaration-exemple.yaml` (mêmes noms de champs que le drop :
//! `reponses`, `decision`, `par`, `le`, `expire_le`), plus une section
//! `confirmations` : une réponse valide **propose** un verdict (« à confirmer »)
//! et une confirmation humaine le rend **établi**. Une déclaration échue ne
//! propose plus qu'un verdict, même confirmée.
//!
//! C'est l'équipe qui affirme, pas l'outil : l'ADR 0008 interdit tout score
//! RGESN calculé par l'outil. La provenance `declaration` reste explicite sur
//! chaque exigence, avec l'empreinte du fichier de déclaration.

use rgaa_core::{CriterionStatus, MappingRgesn};
use serde::Deserialize;

/// Décision d'une réponse ou d'une confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Conforme,
    NonConforme,
    Na,
}

impl From<Decision> for CriterionStatus {
    fn from(decision: Decision) -> Self {
        match decision {
            Decision::Conforme => CriterionStatus::Pass,
            Decision::NonConforme => CriterionStatus::Fail,
            Decision::Na => CriterionStatus::NotApplicable,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct Reponse {
    pub exigence: String,
    pub decision: Decision,
    pub justification: String,
    #[serde(default)]
    pub publication: Option<String>,
    pub par: String,
    pub le: String,
    pub expire_le: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct Confirmation {
    pub exigence: String,
    pub decision: Decision,
    pub par: String,
    pub le: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct Declaration {
    pub version: u32,
    #[serde(default)]
    pub reponses: Vec<Reponse>,
    #[serde(default)]
    pub confirmations: Vec<Confirmation>,
}

/// Erreurs de lecture d'une déclaration.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErreurDeclaration {
    #[error("YAML de déclaration invalide : {0}")]
    Yaml(String),
    #[error("version de déclaration non prise en charge : {0}")]
    Version(u32),
    #[error("exigence inconnue du mapping : {0}")]
    ExigenceInconnue(String),
    #[error("réponse en double pour {0}")]
    ReponseDouble(String),
    #[error("confirmation en double pour {0}")]
    ConfirmationDouble(String),
    #[error("confirmation sans réponse pour {0}")]
    ConfirmationOrpheline(String),
    #[error("date invalide pour {0} : attendu AAAA-MM-JJ")]
    DateInvalide(String),
}

fn date_valide(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
}

impl Declaration {
    /// Lit une déclaration depuis du YAML et la valide contre le mapping des
    /// exigences (référentiel chargé en données).
    ///
    /// # Errors
    /// Voir [`ErreurDeclaration`]. Une exigence absente du mapping, une date
    /// mal formée ou une réponse en double sont refusés explicitement.
    pub fn from_yaml(yaml: &str) -> Result<Self, ErreurDeclaration> {
        let declaration: Self =
            serde_yaml::from_str(yaml).map_err(|e| ErreurDeclaration::Yaml(e.to_string()))?;
        if declaration.version != 1 {
            return Err(ErreurDeclaration::Version(declaration.version));
        }
        let mutation = MappingRgesn::builtin()
            .map_err(|e| ErreurDeclaration::Yaml(format!("mapping RGESN indisponible : {e}")))?;
        let connues: std::collections::HashSet<&str> = mutation
            .exigences
            .values()
            .flat_map(|exigences| exigences.iter().map(|ex| ex.id.as_str()))
            .collect();
        let mut vues = std::collections::HashSet::new();
        for reponse in &declaration.reponses {
            if !connues.contains(reponse.exigence.as_str()) {
                return Err(ErreurDeclaration::ExigenceInconnue(
                    reponse.exigence.clone(),
                ));
            }
            if !vues.insert(reponse.exigence.as_str()) {
                return Err(ErreurDeclaration::ReponseDouble(reponse.exigence.clone()));
            }
            if !date_valide(&reponse.le) || !date_valide(&reponse.expire_le) {
                return Err(ErreurDeclaration::DateInvalide(reponse.exigence.clone()));
            }
        }
        let mut confirmees = std::collections::HashSet::new();
        for confirmation in &declaration.confirmations {
            if !vues.contains(confirmation.exigence.as_str()) {
                return Err(ErreurDeclaration::ConfirmationOrpheline(
                    confirmation.exigence.clone(),
                ));
            }
            if !confirmees.insert(confirmation.exigence.as_str()) {
                return Err(ErreurDeclaration::ConfirmationDouble(
                    confirmation.exigence.clone(),
                ));
            }
            if !date_valide(&confirmation.le) {
                return Err(ErreurDeclaration::DateInvalide(
                    confirmation.exigence.clone(),
                ));
            }
        }
        Ok(declaration)
    }

    /// Empreinte du fichier de déclaration : une preuve immuable à déposer
    /// aux côtés du rapport (conformément au modèle de preuves du moteur).
    #[must_use]
    pub fn empreinte(&self) -> String {
        // Forme canonique (clés triées), la même que celle des preuves du
        // moteur : l'ordre de sérialisation n'influe pas sur l'empreinte.
        let valeur = serde_json::to_value(self).expect("déclaration sérialisable");
        format!(
            "sha256:{}",
            rgaa_core::domain_observation_detail_sha256(&valeur)
        )
    }

    /// État d'une exigence à la date donnée (`AAAA-MM-JJ`).
    /// Une réponse non échue **propose** ; une confirmation concordante la rend
    /// **établie**. Une réponse échue ne propose que, même confirmée.
    #[must_use]
    pub fn statut_de(&self, exigence: &str, date: &str) -> Option<DeclarationStatut> {
        let reponse = self.reponses.iter().find(|r| r.exigence == exigence)?;
        let expiree = reponse.expire_le.as_str() < date;
        let confirmation = self
            .confirmations
            .iter()
            .find(|c| c.exigence == exigence && c.decision == reponse.decision && !expiree);
        Some(DeclarationStatut {
            statut: reponse.decision.into(),
            etabli: confirmation.is_some(),
            expiree,
            auteur: confirmation
                .map_or(reponse.par.as_str(), |c| c.par.as_str())
                .to_owned(),
            justification: reponse.justification.clone(),
            publication: reponse.publication.clone(),
        })
    }
}

/// Le verdict issu d'une déclaration, avec son degré de certitude.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclarationStatut {
    pub statut: CriterionStatus,
    pub etabli: bool,
    pub expiree: bool,
    pub auteur: String,
    pub justification: String,
    pub publication: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::NaturePreuve;

    const EXEMPLE: &str = include_str!("../declaration-exemple.yaml");

    #[test]
    fn lit_le_fichier_dexemple_et_valide_les_exigences_du_mapping() {
        let d = Declaration::from_yaml(EXEMPLE).expect("déclaration valide");
        assert_eq!(d.version, 1);
        assert_eq!(d.reponses.len(), 3);
        assert_eq!(d.confirmations.len(), 2);
        assert!(d.empreinte().starts_with("sha256:"));
    }

    #[test]
    fn une_reponse_confirmee_est_etablie_et_les_autres_restent_proposees() {
        let d = Declaration::from_yaml(EXEMPLE).expect("déclaration valide");
        let confirme = d
            .statut_de("1.3/referent-identifie", "2026-12-17")
            .expect("réponse 1.3");
        assert!(confirme.etabli);
        assert_eq!(confirme.statut, CriterionStatus::Pass);

        let expiree = d
            .statut_de("3.3/adequation-protocoles", "2026-12-17")
            .expect("réponse 3.3 échue");
        assert!(expiree.expiree);
        assert!(!expiree.etabli, "une réponse échue ne s'établit pas");
    }

    #[test]
    fn une_date_au_format_attendu_est_exigee() {
        let yaml = EXEMPLE.replace("expire_le: 2027-11-20", "expire_le: 20/11/2027");
        let erreur = Declaration::from_yaml(&yaml).expect_err("date invalide");
        assert!(matches!(erreur, ErreurDeclaration::DateInvalide(_)));
    }

    #[test]
    fn une_exigence_inconnue_est_refusee() {
        let yaml = EXEMPLE.replace("1.3/referent-identifie", "9.9/inventee");
        let erreur = Declaration::from_yaml(&yaml).expect_err("exigence inconnue");
        assert!(matches!(erreur, ErreurDeclaration::ExigenceInconnue(id) if id == "9.9/inventee"));
    }

    #[test]
    fn une_confirmation_sans_reponse_est_refusee() {
        // La confirmation porte une exigence qui n'a pas de réponse : refusée.
        let yaml = EXEMPLE.replace(
            "exigence: \"1.3/referent-identifie\"\n    decision: conforme\n    par: \"responsable RSE\"",
            "exigence: \"6.2/strategie-cache-documentee\"\n    decision: conforme\n    par: \"responsable RSE\"",
        );
        let erreur = Declaration::from_yaml(&yaml).expect_err("confirmation orpheline");
        assert!(
            matches!(erreur, ErreurDeclaration::ConfirmationOrpheline(_)),
            "{erreur:?}"
        );
    }

    #[test]
    fn la_nature_des_exigences_declarees_est_celle_du_mapping() {
        let mapping = MappingRgesn::builtin().expect("mapping");
        let exigence = &mapping.exigences["1.3"][0];
        assert_eq!(exigence.nature, NaturePreuve::Declaration);
    }
}
