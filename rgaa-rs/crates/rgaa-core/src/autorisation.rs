//! Frontière d'identité → comptes clients (#1004).
//!
//! Chaque personne authentifiée appartient à une agence (l'organisation,
//! cf. `GLOSSARY.md`). Ce module modélise le droit dont cette personne dispose
//! sur un *compte client* précis : les rôles de l'agence et les actions
//! vérifiées aux coutures API et MCP.
//!
//! Le répertoire des accords est piloté par configuration
//! ([`Accords::depuis_env`]) : absent, le déploiement reste en mode local
//! mono-agence et aucune vérification par compte n'est effectuée. Ce module
//! ne contient aucune intégration de fournisseur d'identité (SSO) : il decide
//! à partir de l'identité que la coutelle appelante a déjà authentifiée.

use serde::{Deserialize, Serialize};

/// Nom de la variable d'environnement portant le répertoire des accords
/// clients (JSON, tableau de [`Accord`]). Partagé par les coutures API et MCP
/// pour qu'un seul contrat de configuration serve les deux.
pub const ACCORDS_CLIENTS_ENV: &str = "RGAA_ACCORDS_CLIENTS";

/// Compte « tous » : un accord porté par [`COMPTE_TOUS`] vaut pour tous les
/// comptes clients de l'organisation.
pub const COMPTE_TOUS: &str = "*";

/// Longueur maximale d'un identifiant d'accord (compte comme identité).
const MAX_ID_LEN: usize = 128;

/// Le rôle qu'une personne de l'agence porte sur un compte client.
///
/// Rôles distincts par construction (#1004 ; signataires RGAA #1058 et EAA #1053) :
/// collecte en lecture seule, revue, approbation, administration et gestion
/// des connecteurs, et le signataire des déclarations RGAA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Lecture du compte et de ses audits, lancement des collectes.
    Collecte,
    /// Décisions de revue sur les tests et les contrôles du compte.
    Revue,
    /// Approbation des livrables destinés au compte.
    Approbation,
    /// Gestion complète du compte : actifs, mandat, imports, suivi.
    /// Ne signe aucune déclaration (#1058, décision 32).
    Administration,
    /// Gestion des connecteurs de fournisseurs du compte.
    Connecteurs,
    /// Signataire habilité des déclarations RGAA du compte.
    SignataireRgaa,
    /// Signataire habilité des déclarations RGESN du compte (#1058, décision 32).
    SignataireRgesn,
    /// Approbation ou rejet d'un dossier EAA (#1053), attribué par
    /// l'administrateur ; l'administration seule ne signe pas.
    SignataireEaa,
}

impl Role {
    /// `true` si le rôle couvre l'action demandée sur un compte client.
    #[must_use]
    pub fn autorise(self, action: Action) -> bool {
        match self {
            Role::Collecte => matches!(action, Action::Lire | Action::Collecter),
            Role::Revue => matches!(action, Action::Lire | Action::PoserRevue),
            Role::Approbation => matches!(action, Action::Lire | Action::Approuver),
            Role::Connecteurs => matches!(action, Action::Lire | Action::GererConnecteurs),
            // L'administration ne signe ni déclaration RGAA (#1058) ni dossier EAA (#1053).
            Role::Administration => !matches!(
                action,
                Action::SignerRgaa | Action::SignerRgesn | Action::SignerEaa
            ),
            Role::SignataireRgaa => matches!(action, Action::Lire | Action::SignerRgaa),
            Role::SignataireRgesn => matches!(action, Action::Lire | Action::SignerRgesn),
            Role::SignataireEaa => matches!(action, Action::Lire | Action::SignerEaa),
        }
    }
}

/// Une action vérifiée à la frontière identité → compte client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Lire un compte, ses actifs et ses audits.
    Lire,
    /// Lancer une collecte (audit) sur le compte.
    Collecter,
    /// Gérer le compte : actifs, mandat, imports, fin de suivi.
    GererCompte,
    /// Poser une décision de revue sur le compte.
    PoserRevue,
    /// Approuver un livrable destiné au compte.
    Approuver,
    /// Gérer les connecteurs de fournisseurs du compte.
    GererConnecteurs,
    /// Signer ou révoquer une déclaration RGAA du compte.
    SignerRgaa,
    /// Signer ou révoquer une déclaration RGESN du compte.
    SignerRgesn,
    /// Approuver ou rejeter un dossier EAA.
    SignerEaa,
}

/// Un accord : une identité, un compte client, un rôle.
///
/// `identite` est la chaîne que la coutelle appelante a déjà établie à
/// l'authentification (identifiant de clé d'API côté API, nom porté par le
/// jeton côté MCP). `compte_id` est l'identifiant du compte client, ou
/// [`COMPTE_TOUS`] pour tous les comptes de l'organisation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accord {
    pub identite: String,
    pub compte_id: String,
    pub role: Role,
}

/// Pourquoi une décision a été refusée. Les deux cas existent pour que le
/// journal d'exploitation distingue « aucun accord » de « rôle insuffisant ».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotifRefus {
    /// L'identité n'a aucun accord sur ce compte.
    PasDAccord,
    /// L'identité a un accord sur ce compte, mais aucun de ses rôles ne
    /// couvre l'action demandée.
    RoleInsuffisant,
}

/// La décision du répertoire sur une demande ponctuelle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Accorde,
    Refuse(MotifRefus),
}

/// Erreur de chargement ou de validation du répertoire des accords.
#[derive(Debug, thiserror::Error)]
pub enum ErreurAccords {
    #[error("accords clients illisibles ({0})")]
    Illisible(#[source] serde_json::Error),
    #[error("accords clients non Unicode")]
    NonUnicode,
    #[error("accord #{index} invalide : {message}")]
    Invalide { index: usize, message: String },
}

/// Le répertoire des accords clients d'un déploiement.
///
/// Une identité peut porter plusieurs rôles sur un même compte : ses droits
/// sont l'union des actions couvertes par chacun. Un accord [`COMPTE_TOUS`]
/// vaut pour tous les comptes de l'organisation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Accords {
    accords: Vec<Accord>,
}

impl Accords {
    /// Construit un répertoire à partir d'accords déjà validés.
    #[must_use]
    pub fn depuis(accords: Vec<Accord>) -> Self {
        Self { accords }
    }

    /// Parse le répertoire depuis le JSON configuré (tableau d'accords) et
    /// le valide : identités et comptes non vides, sans caractère de
    /// contrôle, bornés en longueur.
    pub fn depuis_json(json: &str) -> Result<Self, ErreurAccords> {
        let accords: Vec<Accord> = serde_json::from_str(json).map_err(ErreurAccords::Illisible)?;
        let directory = Self::depuis(accords);
        directory.valider()?;
        Ok(directory)
    }

    /// Lit et parse la variable d'environnement `var`.
    ///
    /// `Ok(None)` quand la variable est absente ou blanche : mode local
    /// mono-agence, aucune vérification par compte. Une valeur présente mais
    /// illisible ou invalide est une erreur : la frontière appelante refuse
    /// alors la requête au lieu d'élargir silencieusement le droit.
    pub fn depuis_env(var: &str) -> Result<Option<Self>, ErreurAccords> {
        match std::env::var(var) {
            Ok(valeur) if !valeur.trim().is_empty() => Ok(Some(Self::depuis_json(valeur.trim())?)),
            Ok(_) | Err(std::env::VarError::NotPresent) => Ok(None),
            Err(std::env::VarError::NotUnicode(_)) => Err(ErreurAccords::NonUnicode),
        }
    }

    fn valider(&self) -> Result<(), ErreurAccords> {
        for (index, accord) in self.accords.iter().enumerate() {
            valider_identifiant(&accord.identite, "identité")
                .map_err(|message| ErreurAccords::Invalide { index, message })?;
            if accord.compte_id != COMPTE_TOUS {
                valider_identifiant(&accord.compte_id, "compte client")
                    .map_err(|message| ErreurAccords::Invalide { index, message })?;
            }
        }
        Ok(())
    }

    /// `true` si le répertoire ne porte aucun accord.
    #[must_use]
    pub fn est_vide(&self) -> bool {
        self.accords.is_empty()
    }

    /// Décide si `identite` peut effectuer `action` sur le compte client
    /// `compte_id`.
    #[must_use]
    pub fn decider(&self, identite: &str, compte_id: &str, action: Action) -> Decision {
        let mut au_moins_un_accord = false;
        for accord in &self.accords {
            if accord.identite != identite {
                continue;
            }
            if !meme_compte(&accord.compte_id, compte_id) && accord.compte_id != COMPTE_TOUS {
                continue;
            }
            au_moins_un_accord = true;
            if accord.role.autorise(action) {
                return Decision::Accorde;
            }
        }
        let motif = if au_moins_un_accord {
            MotifRefus::RoleInsuffisant
        } else {
            MotifRefus::PasDAccord
        };
        Decision::Refuse(motif)
    }

    /// `true` si l'identité tient l'action `action` sur au moins un compte de
    /// l'organisation (y compris via [`COMPTE_TOUS`]) : les opérations de
    /// gestion des comptes eux-mêmes (création, import) n'ont pas de compte
    /// cible et se décident ainsi.
    #[must_use]
    pub fn accorde_niveau_agence(&self, identite: &str, action: Action) -> bool {
        self.accords
            .iter()
            .any(|accord| accord.identite == identite && accord.role.autorise(action))
    }

    /// Comptes qu'une identité peut voir dans une liste.
    ///
    /// `None` : tous les comptes de l'organisation (accord [`COMPTE_TOUS`]).
    /// `Some(liste)` : uniquement ces comptes — vide si l'identité n'a aucun
    /// accord, donc aucune lecture de liste.
    #[must_use]
    pub fn comptes_visibles(&self, identite: &str) -> Option<Vec<String>> {
        let mut visibles: Vec<String> = Vec::new();
        for accord in &self.accords {
            if accord.identite != identite {
                continue;
            }
            if accord.compte_id == COMPTE_TOUS {
                return None;
            }
            if !visibles.contains(&accord.compte_id) {
                visibles.push(accord.compte_id.clone());
            }
        }
        Some(visibles)
    }
}

/// Deux formes d'un même UUID (casse, accolades…) désignent le même compte : la frontière
/// met certains `compte_id` sous forme canonique, l'accord configuré peut ne pas l'être.
fn meme_compte(accord: &str, demande: &str) -> bool {
    accord == demande
        || matches!(
            (uuid::Uuid::parse_str(accord), uuid::Uuid::parse_str(demande)),
            (Ok(a), Ok(b)) if a == b
        )
}

fn valider_identifiant(valeur: &str, label: &str) -> Result<(), String> {
    if valeur.trim().is_empty() {
        return Err(format!("{label} vide"));
    }
    if valeur.chars().count() > MAX_ID_LEN {
        return Err(format!("{label} supérieure à {MAX_ID_LEN} caractères"));
    }
    if valeur.chars().any(char::is_control) {
        return Err(format!("{label} avec caractère de contrôle"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accord(identite: &str, compte: &str, role: Role) -> Accord {
        Accord {
            identite: identite.into(),
            compte_id: compte.into(),
            role,
        }
    }

    #[test]
    fn un_accord_en_majuscules_couvre_l_uuid_canonique() {
        let accords = Accords::depuis(vec![accord(
            "alice",
            "00000000-0000-0000-0000-0000000000A1",
            Role::Revue,
        )]);
        for compte in [
            "00000000-0000-0000-0000-0000000000a1",
            "00000000-0000-0000-0000-0000000000A1",
        ] {
            assert_eq!(
                accords.decider("alice", compte, Action::Lire),
                Decision::Accorde,
                "{compte}"
            );
        }
        assert_ne!(
            accords.decider(
                "alice",
                "00000000-0000-0000-0000-0000000000b2",
                Action::Lire
            ),
            Decision::Accorde
        );
    }

    #[test]
    fn les_cinq_rôles_se_distinguent_sur_les_actions() {
        // Collecte : lecture seule + collecte, rien d'écriture.
        assert!(Role::Collecte.autorise(Action::Lire));
        assert!(Role::Collecte.autorise(Action::Collecter));
        assert!(!Role::Collecte.autorise(Action::GererCompte));
        assert!(!Role::Collecte.autorise(Action::PoserRevue));
        assert!(!Role::Collecte.autorise(Action::Approuver));
        assert!(!Role::Collecte.autorise(Action::GererConnecteurs));
        // Revue : lecture + décision de revue seulement.
        assert!(Role::Revue.autorise(Action::Lire));
        assert!(Role::Revue.autorise(Action::PoserRevue));
        assert!(!Role::Revue.autorise(Action::Collecter));
        assert!(!Role::Revue.autorise(Action::GererCompte));
        // Approbation : lecture + approbation seulement.
        assert!(Role::Approbation.autorise(Action::Approuver));
        assert!(!Role::Approbation.autorise(Action::PoserRevue));
        // Connecteurs : lecture + gestion des connecteurs seulement.
        assert!(Role::Connecteurs.autorise(Action::GererConnecteurs));
        assert!(!Role::Connecteurs.autorise(Action::GererCompte));
        // Administration : tout.
        for action in [
            Action::Lire,
            Action::Collecter,
            Action::GererCompte,
            Action::PoserRevue,
            Action::Approuver,
            Action::GererConnecteurs,
        ] {
            assert!(Role::Administration.autorise(action), "{action:?}");
        }
    }

    #[test]
    fn seul_le_role_signataire_signe() {
        assert!(Role::SignataireRgaa.autorise(Action::SignerRgaa));
        assert!(!Role::SignataireRgaa.autorise(Action::GererCompte));
        for role in [
            Role::Collecte,
            Role::Revue,
            Role::Approbation,
            Role::Administration,
            Role::Connecteurs,
            Role::SignataireEaa,
            Role::SignataireRgesn,
        ] {
            assert!(!role.autorise(Action::SignerRgaa), "{role:?}");
        }
        assert!(Role::SignataireRgesn.autorise(Action::SignerRgesn));
        for role in [
            Role::Administration,
            Role::SignataireRgaa,
            Role::SignataireEaa,
        ] {
            assert!(!role.autorise(Action::SignerRgesn), "{role:?}");
        }
    }

    #[test]
    fn un_compte_etranger_est_refuse_meme_avec_un_rôle_porteur() {
        let accords = Accords::depuis(vec![accord("alice", "compte-a", Role::Administration)]);
        assert_eq!(
            accords.decider("alice", "compte-a", Action::GererCompte),
            Decision::Accorde
        );
        assert_eq!(
            accords.decider("alice", "compte-b", Action::GererCompte),
            Decision::Refuse(MotifRefus::PasDAccord)
        );
    }

    #[test]
    fn un_rôle_insuffisant_se_distingue_de_l_absence_d_accord() {
        let accords = Accords::depuis(vec![accord("alice", "compte-a", Role::Revue)]);
        assert_eq!(
            accords.decider("alice", "compte-a", Action::GererCompte),
            Decision::Refuse(MotifRefus::RoleInsuffisant)
        );
        assert_eq!(
            accords.decider("bob", "compte-a", Action::Lire),
            Decision::Refuse(MotifRefus::PasDAccord)
        );
    }

    #[test]
    fn plusieurs_rôles_sur_un_même_compte_font_union_des_droits() {
        let accords = Accords::depuis(vec![
            accord("alice", "compte-a", Role::Revue),
            accord("alice", "compte-a", Role::Connecteurs),
        ]);
        assert_eq!(
            accords.decider("alice", "compte-a", Action::PoserRevue),
            Decision::Accorde
        );
        assert_eq!(
            accords.decider("alice", "compte-a", Action::GererConnecteurs),
            Decision::Accorde
        );
        assert_eq!(
            accords.decider("alice", "compte-a", Action::GererCompte),
            Decision::Refuse(MotifRefus::RoleInsuffisant)
        );
    }

    #[test]
    fn le_compte_tous_couvre_tous_les_comptes() {
        let accords = Accords::depuis(vec![accord("alice", COMPTE_TOUS, Role::Collecte)]);
        assert_eq!(
            accords.decider("alice", "compte-x", Action::Collecter),
            Decision::Accorde
        );
        assert_eq!(
            accords.decider("alice", "compte-y", Action::Lire),
            Decision::Accorde
        );
        assert!(!accords.accorde_niveau_agence("alice", Action::GererCompte));
        assert_eq!(accords.comptes_visibles("alice"), None);
    }

    #[test]
    fn le_niveau_agence_tient_compte_des_accords_tous_comptes() {
        let specifiques = Accords::depuis(vec![accord("alice", "compte-a", Role::Administration)]);
        assert!(specifiques.accorde_niveau_agence("alice", Action::GererCompte));
        let wildcard = Accords::depuis(vec![accord("bob", COMPTE_TOUS, Role::Administration)]);
        assert!(wildcard.accorde_niveau_agence("bob", Action::GererCompte));
        assert!(!specifiques.accorde_niveau_agence("bob", Action::GererCompte));
    }

    #[test]
    fn la_visibilite_d_un_compte_sans_accord_est_vide() {
        let accords = Accords::depuis(vec![
            accord("alice", "compte-a", Role::Revue),
            accord("alice", "compte-b", Role::Approbation),
        ]);
        assert_eq!(
            accords.comptes_visibles("alice"),
            Some(vec!["compte-a".into(), "compte-b".into()])
        );
        // Une identité sans aucun accord ne voit aucun compte.
        assert_eq!(accords.comptes_visibles("carla"), Some(Vec::new()));
    }

    #[test]
    fn le_json_configuré_se_parse_et_se_valide() {
        let accords =
            Accords::depuis_json(r#"[{"identite":"alice","compte_id":"compte-a","role":"revue"}]"#)
                .expect("accords valides");
        assert_eq!(accords.accords.len(), 1);
        assert!(!accords.est_vide());

        // Rôle inconnu, champ inconnu, JSON cassé : tous des erreurs.
        assert!(
            Accords::depuis_json(r#"[{"identite":"a","compte_id":"c","role":"maitre"}]"#).is_err()
        );
        assert!(
            Accords::depuis_json(r#"[{"identite":"a","compte_id":"c","role":"revue","x":1}]"#)
                .is_err()
        );
        assert!(Accords::depuis_json("[invalid").is_err());
        // Identité vide, compte trop long, caractère de contrôle.
        assert!(
            Accords::depuis_json(r#"[{"identite":"","compte_id":"c","role":"revue"}]"#).is_err()
        );
        assert!(Accords::depuis_json(&format!(
            r#"[{{"identite":"a","compte_id":"{}","role":"revue"}}]"#,
            "c".repeat(MAX_ID_LEN + 1)
        ))
        .is_err());
        assert!(
            Accords::depuis_json(r#"[{"identite":"a\n","compte_id":"c","role":"revue"}]"#).is_err()
        );
    }

    #[test]
    fn l_environnement_absent_ou_blanc_est_le_mode_local() {
        let variable = "RGAA_CORE_ACCORDS_TEST_ABSENT";
        std::env::remove_var(variable);
        assert!(matches!(Accords::depuis_env(variable), Ok(None)));
        std::env::set_var(variable, "   ");
        assert!(matches!(Accords::depuis_env(variable), Ok(None)));
        std::env::set_var(variable, "[]");
        assert!(matches!(
            Accords::depuis_env(variable),
            Ok(Some(accords)) if accords.est_vide()
        ));
        std::env::remove_var(variable);
    }

    #[cfg(unix)]
    #[test]
    fn un_repertoire_non_unicode_est_refuse_au_lieu_de_revenir_au_mode_local() {
        use std::os::unix::ffi::OsStringExt;

        let variable = "RGAA_CORE_ACCORDS_TEST_NON_UNICODE";
        std::env::set_var(variable, std::ffi::OsString::from_vec(vec![0xff]));
        assert!(matches!(
            Accords::depuis_env(variable),
            Err(ErreurAccords::NonUnicode)
        ));
        std::env::remove_var(variable);
    }

    #[test]
    fn seul_le_signataire_eaa_signe() {
        for role in [
            Role::Collecte,
            Role::Revue,
            Role::Approbation,
            Role::Connecteurs,
            Role::Administration,
            Role::SignataireRgaa,
        ] {
            assert!(!role.autorise(Action::SignerEaa), "{role:?}");
        }
        let role: Role = serde_json::from_str("\"signataire_eaa\"").expect("rôle");
        assert!(role.autorise(Action::SignerEaa) && role.autorise(Action::Lire));
        assert!(!role.autorise(Action::GererCompte));
    }
}
