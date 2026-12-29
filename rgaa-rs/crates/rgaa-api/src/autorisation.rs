//! Frontière d'identité → comptes clients côté API (#1004).
//!
//! Mode par défaut, local mono-agence : aucun répertoire
//! [`ACCORDS_CLIENTS_ENV`] configuré, aucune vérification par compte — le
//! comportement existant (clés de l'organisation, isolation par `org_id` au
//! stockage) reste exactement le même.
//!
//! Déploiement hébergé multi-utilisateurs : le répertoire des accords est
//! configuré, et chaque opération sur un compte client est vérifiée contre
//! l'identité de l'appelant — ici, la clé d'API authentifiée ([`AuthContext`]
//! porte déjà `org_id` et `key_id` ; l'isolation inter-organisations reste
//! celle du stockage, filtré par `org_id` partout).
//!
//! Aucune intégration de fournisseur d'identité (SSO) : cette frontière
//! décide à partir de l'identité que [`crate::routes::auth_middleware`] a
//! déjà établie.

use axum::http::StatusCode;
use rgaa_core::autorisation::{Accords, Action, Decision, ErreurAccords};
use uuid::Uuid;

use crate::routes::AuthContext;

pub use rgaa_core::autorisation::ACCORDS_CLIENTS_ENV;

/// L'identité de l'appelant dans le répertoire des accords : l'identifiant de
/// la clé d'API authentifiée. Le secret de bootstrap n'est pas une clé
/// stockée ; son identité vaut `bootstrap`.
#[must_use]
pub fn identite_depuis_auth(auth: &AuthContext) -> String {
    if auth.key_id.is_nil() {
        "bootstrap".to_owned()
    } else {
        auth.key_id.to_string()
    }
}

/// Charge le répertoire configuré, ou `None` en mode local mono-agence.
///
/// Une valeur présente mais illisible ou invalide est une erreur : les
/// handlers refusent la requête (500, journalisé) au lieu d'élargir
/// silencieusement le droit.
fn accords_configures() -> Result<Option<Accords>, ErreurAccords> {
    Accords::depuis_env(ACCORDS_CLIENTS_ENV)
}

fn erreur_configuration(error: &ErreurAccords) -> StatusCode {
    tracing::error!(error = %error, "client account accords configuration is unreadable; refusing the request");
    StatusCode::INTERNAL_SERVER_ERROR
}

/// Vérifie que l'identité de l'appelant tient un rôle couvrant `action` sur
/// le compte client cible.
///
/// `Ok(())` en mode local (répertoire absent). `Err(FORBIDDEN)` si le
/// répertoire est configuré et refuse la demande (le refus est journalisé).
pub fn ensure_compte_autorise(
    auth: &AuthContext,
    compte_id: Uuid,
    action: Action,
) -> Result<(), StatusCode> {
    let accords = match accords_configures() {
        Ok(Some(accords)) => accords,
        Ok(None) => return Ok(()),
        Err(error) => return Err(erreur_configuration(&error)),
    };
    let identite = identite_depuis_auth(auth);
    match accords.decider(&identite, &compte_id.to_string(), action) {
        Decision::Accorde => Ok(()),
        Decision::Refuse(motif) => {
            tracing::warn!(
                identite = %identite,
                compte_id = %compte_id,
                action = ?action,
                motif = ?motif,
                "client account authorization refused"
            );
            Err(StatusCode::FORBIDDEN)
        }
    }
}

/// La signature EAA échoue fermée : contrairement aux autres actions, le mode
/// local sans répertoire ne l'accorde pas, il faut un accord `signataire_eaa`.
pub fn ensure_signataire_eaa(auth: &AuthContext, compte_id: Uuid) -> Result<(), StatusCode> {
    if !accords_clients_configures()? {
        return Err(StatusCode::FORBIDDEN);
    }
    ensure_compte_autorise(auth, compte_id, Action::SignerEaa)
}

/// Checks whether hosted-account agreements are configured, preserving local
/// single-agency behavior when no agreement directory is installed.
pub fn accords_clients_configures() -> Result<bool, StatusCode> {
    match accords_configures() {
        Ok(accords) => Ok(accords.is_some()),
        Err(error) => Err(erreur_configuration(&error)),
    }
}

/// Vérifie le droit de gérer les comptes clients eux-mêmes (création,
/// import) : sans compte cible, l'identité doit tenir [`Action::GererCompte`]
/// sur au moins un compte de l'organisation (y compris via `*`).
pub fn ensure_gestion_comptes_autorisee(auth: &AuthContext) -> Result<(), StatusCode> {
    let accords = match accords_configures() {
        Ok(Some(accords)) => accords,
        Ok(None) => return Ok(()),
        Err(error) => return Err(erreur_configuration(&error)),
    };
    let identite = identite_depuis_auth(auth);
    if accords.accorde_niveau_agence(&identite, Action::GererCompte) {
        return Ok(());
    }
    tracing::warn!(
        identite = %identite,
        "client account management refused at agency level"
    );
    Err(StatusCode::FORBIDDEN)
}

/// Filtre de liste des comptes : `Ok(None)` = aucun filtrage (mode local ou
/// accord `*`), `Ok(Some(comptes))` = ne garder que ces comptes (vide si
/// l'identité n'a aucun accord). Un répertoire illisible est une erreur : la
/// liste entière ne serait pas filtrable, on refuse la requête.
pub fn filtre_liste_comptes(auth: &AuthContext) -> Result<Option<Vec<String>>, StatusCode> {
    let accords = match accords_configures() {
        Ok(Some(accords)) => accords,
        Ok(None) => return Ok(None),
        Err(error) => return Err(erreur_configuration(&error)),
    };
    let identite = identite_depuis_auth(auth);
    Ok(accords.comptes_visibles(&identite))
}

#[cfg(test)]
mod tests {
    use super::*;

    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn auth(key_id: Uuid) -> AuthContext {
        AuthContext {
            org_id: Uuid::from_u128(1),
            key_id,
            scopes: vec!["compte:write".into()],
        }
    }

    #[test]
    fn local_mode_keeps_existing_access_and_hosted_mode_checks_identity_and_role() {
        let _guard = ENV.lock().unwrap_or_else(|error| error.into_inner());
        std::env::remove_var(ACCORDS_CLIENTS_ENV);
        let identity = Uuid::from_u128(2);
        let account = Uuid::from_u128(3);
        assert_eq!(
            ensure_compte_autorise(&auth(identity), account, Action::Lire),
            Ok(())
        );

        std::env::set_var(
            ACCORDS_CLIENTS_ENV,
            format!(r#"[{{"identite":"{identity}","compte_id":"{account}","role":"collecte"}}]"#),
        );
        assert_eq!(
            ensure_compte_autorise(&auth(identity), account, Action::Lire),
            Ok(())
        );
        assert_eq!(
            ensure_compte_autorise(&auth(identity), account, Action::Approuver),
            Err(StatusCode::FORBIDDEN)
        );
        assert_eq!(
            ensure_compte_autorise(&auth(Uuid::from_u128(4)), account, Action::Lire),
            Err(StatusCode::FORBIDDEN)
        );
        std::env::remove_var(ACCORDS_CLIENTS_ENV);
    }

    #[test]
    fn invalid_hosted_configuration_fails_closed() {
        let _guard = ENV.lock().unwrap_or_else(|error| error.into_inner());
        std::env::set_var(ACCORDS_CLIENTS_ENV, "not-json");
        assert_eq!(
            ensure_compte_autorise(&auth(Uuid::from_u128(2)), Uuid::from_u128(3), Action::Lire),
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        );
        std::env::remove_var(ACCORDS_CLIENTS_ENV);
    }

    #[test]
    fn hosted_audit_visibility_is_limited_to_readable_accounts() {
        let _guard = ENV.lock().unwrap_or_else(|error| error.into_inner());
        let identity = Uuid::from_u128(8);
        let visible = Uuid::from_u128(9);
        let hidden = Uuid::from_u128(10);
        std::env::set_var(
            ACCORDS_CLIENTS_ENV,
            format!(r#"[{{"identite":"{identity}","compte_id":"{visible}","role":"revue"}}]"#),
        );
        let auth = auth(identity);
        assert_eq!(
            filtre_liste_comptes(&auth).expect("configured grants"),
            Some(vec![visible.to_string()])
        );
        assert_eq!(ensure_compte_autorise(&auth, visible, Action::Lire), Ok(()));
        assert_eq!(
            ensure_compte_autorise(&auth, hidden, Action::Lire),
            Err(StatusCode::FORBIDDEN)
        );
        std::env::remove_var(ACCORDS_CLIENTS_ENV);
    }
}
