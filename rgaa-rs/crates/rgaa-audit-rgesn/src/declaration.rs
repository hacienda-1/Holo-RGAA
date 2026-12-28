//! Déclaration de l'équipe pour les exigences RGESN que la page ne peut pas
//! trancher (ticket #612, inspiration `rgesn-audit` / ADR-001 du drop).
//!
//! Format : `declaration-exemple.yaml` (mêmes noms de champs que le drop :
//! `reponses`, `decision`, `par`, `le`, `expire_le`), plus une section
//! `confirmations` et, optionnellement, `service` : le nom de domaine auquel
//! la déclaration s'applique. Une déclaration posée pour un autre service ne
//! vaut rien pour celui-ci ; sans `service`, la portée est indéterminée.
//! Une réponse valide **propose** un verdict (« à confirmer »).
//! Une confirmation établit le verdict uniquement si elle est **signée par la
//! clé du relecteur** (`ReviewSigningKey`) : la signature couvre l'empreinte
//! exacte de la réponse confirmée, donc modifier la réponse invalide la
//! confirmation. Sans clé fournie, aucune confirmation ne rend un verdict
//! établi — un appelant (y compris un agent) ne peut pas s'auto-confirmer.
//!
//! C'est l'équipe qui affirme, pas l'outil : l'ADR 0008 interdit tout score
//! RGESN calculé par l'outil. La provenance `declaration` reste explicite sur
//! chaque exigence, avec l'empreinte du fichier de déclaration.

use rgaa_core::{CriterionStatus, MappingRgesn, ReviewSigningKey};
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
    /// Empreinte canonique de la réponse confirmée : lie la confirmation à
    /// son contenu, pas seulement à l'exigence. Calculée par
    /// [`Declaration::empreinte_reponse`].
    pub empreinte_reponse: String,
    /// Signature de l'empreinte par la clé du relecteur, hexadécimale.
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct Declaration {
    pub version: u32,
    /// Service auquel la déclaration s'applique, sous la forme d'un domaine
    /// (`exemple.fr` ou `app.exemple.fr`). La déclaration d'une équipe ne
    /// vaut que pour le service qu'elle décrit : à l'audit, une déclaration
    /// visant un autre domaine n'établit rien. Absent, la portée est
    /// indéterminée et la déclaration s'applique telle quelle (compatibilité
    /// avec les déclarations existantes).
    #[serde(default)]
    pub service: Option<String>,
    #[serde(default)]
    pub reponses: Vec<Reponse>,
    #[serde(default)]
    pub confirmations: Vec<Confirmation>,
}

/// Normalise un nom de service déclaré : minuscules, sans `www.` initial,
/// sans schéma ni chemin. `None` si la valeur n'est pas un nom de domaine.
#[must_use]
pub fn service_normalise(service: &str) -> Option<String> {
    let nettoye = service
        .trim()
        .to_ascii_lowercase()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_owned();
    let valide = nettoye.len() <= 253
        && nettoye.contains('.')
        && nettoye.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        });
    valide.then_some(nettoye)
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
    #[error("confirmation de {0} : l'empreinte ne correspond pas à la réponse")]
    EmpreinteReponseInvalide(String),
    #[error("confirmation de {0} : signature hexadécimale attendue")]
    SignatureInvalide(String),
    #[error("service invalide : {0} — attendu un nom de domaine, p. ex. « exemple.fr »")]
    ServiceInvalide(String),
}

/// Valide une date `AAAA-MM-JJ` au sens du calendrier grégorien proleptique
/// (année bissextile comprise) — `2026-99-99` n'est pas une date.
#[must_use]
pub fn date_valide(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes
            .iter()
            .enumerate()
            .any(|(i, b)| i != 4 && i != 7 && !b.is_ascii_digit())
    {
        return false;
    }
    let annee: u32 = value[0..4].parse().unwrap_or(0);
    let mois: u32 = value[5..7].parse().unwrap_or(0);
    let jour: u32 = value[8..10].parse().unwrap_or(0);
    if annee == 0 || !(1..=12).contains(&mois) {
        return false;
    }
    let bissextile =
        (annee.is_multiple_of(4) && !annee.is_multiple_of(100)) || annee.is_multiple_of(400);
    let fin_de_mois = match mois {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if bissextile {
                29
            } else {
                28
            }
        }
        _ => unreachable!(),
    };
    (1..=fin_de_mois).contains(&jour)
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
        let mut declaration = declaration;
        declaration.service = match declaration.service.as_deref() {
            None => None,
            Some(service) => Some(
                service_normalise(service)
                    .ok_or_else(|| ErreurDeclaration::ServiceInvalide(service.to_owned()))?,
            ),
        };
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
            let Some(_reponse) = declaration
                .reponses
                .iter()
                .find(|r| r.exigence == confirmation.exigence)
            else {
                return Err(ErreurDeclaration::ConfirmationOrpheline(
                    confirmation.exigence.clone(),
                ));
            };
            // La liaison confirmation ↔ réponse est vérifiée à l'usage, pas au
            // chargement : le fichier reste lisible tel quel, et une
            // confirmation inadaptée ne peut jamais établir un verdict.
            if confirmation.empreinte_reponse.trim().is_empty()
                || !confirmation.empreinte_reponse.starts_with("sha256:")
            {
                return Err(ErreurDeclaration::EmpreinteReponseInvalide(
                    confirmation.exigence.clone(),
                ));
            }
            if confirmation.signature.trim().is_empty()
                || !confirmation
                    .signature
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit())
            {
                return Err(ErreurDeclaration::SignatureInvalide(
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

    /// Empreinte canonique de UNE réponse : la confirmation s'y lie, pas
    /// seulement à l'exigence. Toute modification de la réponse (décision,
    /// justification, dates…) invalide la confirmation associée.
    #[must_use]
    pub fn empreinte_reponse(reponse: &Reponse) -> String {
        let valeur = serde_json::to_value(reponse).expect("réponse sérialisable");
        format!(
            "sha256:{}",
            rgaa_core::domain_observation_detail_sha256(&valeur)
        )
    }

    /// Message signé par une confirmation : l'empreinte de la réponse, sous un
    /// domaine de version. La clé ne signe jamais un contenu libre.
    fn message_confirmation(empreinte_reponse: &str) -> Vec<u8> {
        format!("rgesn-declaration-v1\0{empreinte_reponse}").into_bytes()
    }

    /// Signature de l'empreinte d'une réponse, pour la produire localement
    /// (outil de l'équipe) avant de la déposer dans la déclaration.
    #[must_use]
    pub fn signer_confirmation(cle: &ReviewSigningKey, empreinte_reponse: &str) -> String {
        cle.sign_message(&Self::message_confirmation(empreinte_reponse))
    }

    /// Vérifie une confirmation pour une réponse donnée : empreinte identique
    /// et signature valide pour la clé fournie.
    #[must_use]
    pub fn confirmation_valide(
        cle: &ReviewSigningKey,
        reponse: &Reponse,
        confirmation: &Confirmation,
    ) -> bool {
        Self::empreinte_reponse(reponse) == confirmation.empreinte_reponse
            && cle.verify_message(
                &Self::message_confirmation(&confirmation.empreinte_reponse),
                &confirmation.signature,
            )
    }

    /// État d'une exigence à la date donnée (`AAAA-MM-JJ`).
    ///
    /// Une réponse non échue **propose** un verdict. Une confirmation ne le
    /// rend **établi** que si elle est signée par `cle` et lie exactement cette
    /// réponse (empreinte) ; sinon la réponse reste une proposition. Sans clé,
    /// aucune confirmation n'établit rien.
    #[must_use]
    pub fn statut_de(
        &self,
        exigence: &str,
        date: &str,
        cle: Option<&ReviewSigningKey>,
    ) -> Option<DeclarationStatut> {
        let reponse = self.reponses.iter().find(|r| r.exigence == exigence)?;
        // Une date d'évaluation invalide n'établit jamais rien : la chaîne
        // complète comparaison d'expiration repose sur elle.
        if !date_valide(date) {
            return Some(DeclarationStatut {
                statut: reponse.decision.into(),
                etabli: false,
                expiree: false,
                auteur: reponse.par.clone(),
                justification: format!(
                    "date d'évaluation invalide ({date:?}) — aucune réponse n'est établie"
                ),
                publication: None,
            });
        }
        // Une réponse postérieure à la date d'évaluation n'a pas encore
        // d'effet : elle ne propose rien et n'établit rien.
        if reponse.le.as_str() > date {
            return Some(DeclarationStatut {
                statut: reponse.decision.into(),
                etabli: false,
                expiree: false,
                auteur: reponse.par.clone(),
                justification: format!(
                    "réponse postérieure à la date d'évaluation ({} > {date}) — sans effet",
                    reponse.le
                ),
                publication: None,
            });
        }
        let expiree = reponse.expire_le.as_str() < date;
        // Une confirmation n'établit le verdict que si elle est datée après la
        // réponse et pas après la date d'évaluation : une confirmation posée
        // avant le fait (ou trop tard) ne dit rien.
        let confirmation = self.confirmations.iter().find(|confirmation| {
            confirmation.exigence == exigence
                && confirmation.decision == reponse.decision
                && confirmation.le.as_str() >= reponse.le.as_str()
                && confirmation.le.as_str() <= date
        });
        let etabli = match (confirmation, cle) {
            (Some(confirmation), Some(cle)) if !expiree => {
                Self::confirmation_valide(cle, reponse, confirmation)
            }
            _ => false,
        };
        Some(DeclarationStatut {
            statut: reponse.decision.into(),
            etabli,
            expiree,
            auteur: confirmation
                .filter(|_| etabli)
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
        assert_eq!(d.reponses.len(), 2);
        assert_eq!(d.confirmations.len(), 1);
        assert!(d.empreinte().starts_with("sha256:"));
    }

    const CLE_TEST: &[u8] = b"cle-de-test-pour-les-signatures";

    fn cle() -> ReviewSigningKey {
        ReviewSigningKey::new(CLE_TEST.to_vec())
    }

    /// Construit une déclaration dont les confirmations sont réellement
    /// signées par `cle`, comme le ferait l'outil de l'équipe.
    fn declaration_signee() -> Declaration {
        let mut d = Declaration::from_yaml(EXEMPLE).expect("déclaration valide");
        let cle = cle();
        for confirmation in &mut d.confirmations {
            let reponse = d
                .reponses
                .iter()
                .find(|r| r.exigence == confirmation.exigence)
                .expect("réponse");
            confirmation.empreinte_reponse = Declaration::empreinte_reponse(reponse);
            confirmation.signature =
                Declaration::signer_confirmation(&cle, &confirmation.empreinte_reponse);
        }
        d
    }

    #[test]
    fn une_reponse_confirmee_est_etablie_et_les_autres_restent_proposees() {
        let d = declaration_signee();
        let cle = cle();
        let confirme = d
            .statut_de("1.3/contact-publie", "2026-12-17", Some(&cle))
            .expect("réponse 1.3");
        assert!(confirme.etabli);
        assert_eq!(confirme.statut, CriterionStatus::Pass);

        let expiree = d
            .statut_de("3.3/adequation-protocoles", "2026-12-17", Some(&cle))
            .expect("réponse 3.3 échue");
        assert!(expiree.expiree);
        assert!(!expiree.etabli, "une réponse échue ne s'établit pas");
    }

    #[test]
    fn sans_cle_aucune_confirmation_ne_rend_etabli() {
        let d = declaration_signee();
        let confirme = d
            .statut_de("1.3/contact-publie", "2026-12-17", None)
            .expect("réponse 1.3");
        assert!(!confirme.etabli, "sans clé, pas de verdict établi");
        assert_eq!(confirme.statut, CriterionStatus::Pass);
    }

    #[test]
    fn une_confirmation_signe_une_autre_cle_ne_compte_pas() {
        let d = declaration_signee();
        let autre = ReviewSigningKey::new(b"autre-cle".to_vec());
        let confirme = d
            .statut_de("1.3/contact-publie", "2026-12-17", Some(&autre))
            .expect("réponse 1.3");
        assert!(!confirme.etabli);
    }

    #[test]
    fn une_confirmation_antedee_ou_signature_invalide_la_confirmation() {
        let d = declaration_signee();
        let cle = cle();
        // Confirmation antidatée : posée avant la réponse ou après l'audit, elle n'établit rien.
        let mut avant = d.clone();
        avant.confirmations[0].le = "2026-11-19".parse().unwrap();
        let avant_acquit = avant
            .statut_de("1.3/contact-publie", "2026-10-01", Some(&cle))
            .expect("réponse 1.3");
        assert!(!avant_acquit.etabli);
        let apres = d
            .statut_de("1.3/contact-publie", "2026-11-19", Some(&cle))
            .expect("réponse 1.3");
        assert!(
            !apres.etabli,
            "date d'évaluation trop basse pour comparer : la réponse date du 2026-11-20"
        );
    }

    #[test]
    fn une_reponse_modifiee_apres_signature_invalide_la_confirmation() {
        let mut d = declaration_signee();
        let cle = cle();
        // L'équipe modifie sa réponse : la confirmation liée à l'ancienne
        // version ne doit plus valoir.
        d.reponses
            .iter_mut()
            .find(|r| r.exigence == "1.3/contact-publie")
            .expect("réponse")
            .justification
            .push_str(" (modifiée)");
        let confirme = d
            .statut_de("1.3/contact-publie", "2026-12-17", Some(&cle))
            .expect("réponse 1.3");
        assert!(!confirme.etabli, "la réponse modifiée n'est plus confirmée");
    }

    #[test]
    fn une_date_au_format_attendu_est_exigee() {
        let yaml = EXEMPLE.replace("expire_le: 2027-11-20", "expire_le: 20/11/2027");
        let erreur = Declaration::from_yaml(&yaml).expect_err("date invalide");
        assert!(matches!(erreur, ErreurDeclaration::DateInvalide(_)));
    }

    #[test]
    fn une_exigence_inconnue_est_refusee() {
        let yaml = EXEMPLE.replace("1.3/contact-publie", "9.9/inventee");
        let erreur = Declaration::from_yaml(&yaml).expect_err("exigence inconnue");
        assert!(matches!(erreur, ErreurDeclaration::ExigenceInconnue(id) if id == "9.9/inventee"));
    }

    #[test]
    fn une_confirmation_sans_reponse_est_refusee() {
        // La confirmation porte une exigence qui n'a pas de réponse : refusée.
        let yaml = EXEMPLE.replace(
            "exigence: \"1.3/contact-publie\"\n    decision: conforme\n    par: \"responsable RSE\"",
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
