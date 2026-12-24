//! Frontière d'identité → comptes clients côté MCP (#1004).
//!
//! Le serveur MCP lui-même ne connaît pas l'appelant : en local (stdio), le
//! serveur mono-agence d'une agence n'a rien à vérifier. C'est le transport
//! HTTP (`rgaa-mcp-http`) qui établit l'identité du porteur du jeton, puis
//! demande à ce module quelle action un appel d'outil exige sur quel compte
//! client, et au répertoire [`Accords`] de décisionner.
//!
//! Ce module est donc la table de correspondance outil → cible, partagée
//! entre le transport et ses tests : aucun corps d'outil n'est modifié, la
//! vérification a lieu avant la distribution.

pub use rgaa_core::autorisation::{
    Accord, Accords, Action, Decision, ErreurAccords, MotifRefus, Role, ACCORDS_CLIENTS_ENV,
    COMPTE_TOUS,
};

/// L'outil MCP ciblé par l'appel, avec l'action exigée sur le compte client.
///
/// `tool` est le nom de distribution (cf. [`crate::groups::dispatch_name`]) :
/// les deux formes, canonique (`compte.get_compte_client` réduit à
/// `get_compte_client`) et historique (`compte_get`), sont acceptées.
/// `arguments` est l'objet JSON passé à l'outil.
///
/// `None` pour : un outil sans compte cible (proposition de levier, analyse
/// d'URL…), un appel dont l'identifiant de compte est absent ou vide — la
/// validation propre à l'outil rejettera alors l'appel mal formé.
#[must_use]
pub fn cible_compte_outil(tool: &str, arguments: &serde_json::Value) -> Option<(String, Action)> {
    let champ = match tool {
        "get_compte_client" | "compte_get" => "id",
        "cartographier_compte_client"
        | "opportunites_compte_client"
        | "veille_ecarts"
        | "brief_de_compte"
        | "compte_brief"
        | "auditer_compte_client"
        | "compte_demander_validation"
        | "verifier_rapport"
        | "compte.verifier_rapport"
        | "ajouter_actif"
        | "compte_add_asset"
        | "compte_proposer_recherche"
        | "connecteur_connecter"
        | "compte.connecteur_connecter"
        | "connecteur_lister"
        | "compte.connecteur_lister"
        | "connecteur_importer"
        | "compte.connecteur_importer"
        | "connecteur_inspecter"
        | "compte.connecteur_inspecter"
        | "connecteur_revoquer"
        | "compte.connecteur_revoquer"
        | "batch_run"
        | "batch_status"
        | "batch_result"
        | "audit.batch_run"
        | "audit.batch_status"
        | "audit.batch_result" => "compte_id",
        _ => return None,
    };
    let action = match tool {
        "auditer_compte_client"
        | "compte_proposer_recherche"
        | "connecteur_importer"
        | "compte.connecteur_importer"
        | "batch_run"
        | "audit.batch_run" => Action::Collecter,
        "ajouter_actif" | "compte_add_asset" => Action::GererCompte,
        "connecteur_connecter"
        | "compte.connecteur_connecter"
        | "connecteur_revoquer"
        | "compte.connecteur_revoquer" => Action::GererConnecteurs,
        "compte_demander_validation" => Action::PoserRevue,
        _ => Action::Lire,
    };
    let compte_id = arguments.get(champ)?.as_str()?.trim();
    if compte_id.is_empty() {
        return None;
    }
    let compte_id = if tool.starts_with("connecteur_") || tool.starts_with("compte.connecteur_") {
        uuid::Uuid::parse_str(compte_id)
            .map(|id| id.to_string())
            .unwrap_or_else(|_| compte_id.to_owned())
    } else {
        compte_id.to_owned()
    };
    Some((compte_id, action))
}

/// Les outils de gestion des comptes eux-mêmes (création, import) : sans
/// compte cible, leur droit se décide au niveau de l'agence — l'identité doit
/// tenir [`Action::GererCompte`] sur au moins un compte (y compris via
/// [`COMPTE_TOUS`]).
#[must_use]
pub fn outil_niveau_agence(tool: &str) -> Option<Action> {
    match tool {
        "creer_compte_client" | "compte_create" | "importer_comptes_clients" | "compte_import" => {
            Some(Action::GererCompte)
        }
        _ => None,
    }
}

/// L'outil de liste des comptes clients : sa réponse est filtrée aux comptes
/// accordés à l'identité appelante, pour qu'un rôle limité ne puisse pas
/// lire la liste entière de l'organisation.
#[must_use]
pub fn est_outil_liste_comptes(tool: &str) -> bool {
    matches!(tool, "list_comptes_clients" | "compte_list")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn les_deux_formes_de_nom_d_un_même_outil_partagent_sa_cible() {
        for name in ["get_compte_client", "compte_get"] {
            assert_eq!(
                cible_compte_outil(name, &json!({"id": "compte-1"})),
                Some(("compte-1".to_string(), Action::Lire)),
                "{name}"
            );
        }
        for name in ["ajouter_actif", "compte_add_asset"] {
            assert_eq!(
                cible_compte_outil(name, &json!({"compte_id": "compte-1"})),
                Some(("compte-1".to_string(), Action::GererCompte)),
                "{name}"
            );
        }
        for name in ["connecteur_connecter", "compte.connecteur_connecter"] {
            assert_eq!(
                cible_compte_outil(name, &json!({"compte_id": "compte-1"})),
                Some(("compte-1".to_string(), Action::GererConnecteurs)),
                "{name}"
            );
        }
    }

    #[test]
    fn chaque_outil_compte_cible_reçoit_son_action() {
        let cases = [
            ("cartographier_compte_client", Action::Lire),
            ("opportunites_compte_client", Action::Lire),
            ("veille_ecarts", Action::Lire),
            ("brief_de_compte", Action::Lire),
            ("compte_brief", Action::Lire),
            ("auditer_compte_client", Action::Collecter),
            ("compte_proposer_recherche", Action::Collecter),
            ("compte_demander_validation", Action::PoserRevue),
            ("verifier_rapport", Action::Lire),
            ("compte.verifier_rapport", Action::Lire),
            ("ajouter_actif", Action::GererCompte),
            ("connecteur_connecter", Action::GererConnecteurs),
            ("compte.connecteur_connecter", Action::GererConnecteurs),
            ("connecteur_lister", Action::Lire),
            ("compte.connecteur_lister", Action::Lire),
            ("connecteur_importer", Action::Collecter),
            ("compte.connecteur_importer", Action::Collecter),
            ("connecteur_inspecter", Action::Lire),
            ("compte.connecteur_inspecter", Action::Lire),
            ("connecteur_revoquer", Action::GererConnecteurs),
            ("compte.connecteur_revoquer", Action::GererConnecteurs),
            ("audit.batch_run", Action::Collecter),
            ("batch_run", Action::Collecter),
            ("audit.batch_status", Action::Lire),
            ("batch_result", Action::Lire),
        ];
        for (name, action) in cases {
            assert_eq!(
                cible_compte_outil(name, &json!({"compte_id": "c"})),
                Some(("c".to_string(), action)),
                "{name}"
            );
        }
    }

    #[test]
    fn un_outil_sans_compte_ou_sans_identifiant_n_est_pas_ciblé() {
        // Sans compte cible : analyse, catalogue, proposition de levier…
        assert_eq!(cible_compte_outil("analyze", &json!({"url": "x"})), None);
        assert_eq!(cible_compte_outil("proposer_levier", &json!({})), None);
        assert_eq!(cible_compte_outil("outil_inconnu", &json!({})), None);
        // Compte cible absent, vide ou non texte : la validation de l'outil
        // rejettera l'appel, la frontière n'a rien à décider.
        assert_eq!(
            cible_compte_outil("auditer_compte_client", &json!({})),
            None
        );
        assert_eq!(
            cible_compte_outil("auditer_compte_client", &json!({"compte_id": "  "})),
            None
        );
        assert_eq!(
            cible_compte_outil("auditer_compte_client", &json!({"compte_id": 7})),
            None
        );
    }

    #[test]
    fn les_outils_de_gestion_des_comptes_sont_decidés_au_niveau_agence() {
        for name in [
            "creer_compte_client",
            "compte_create",
            "importer_comptes_clients",
            "compte_import",
        ] {
            assert_eq!(
                outil_niveau_agence(name),
                Some(Action::GererCompte),
                "{name}"
            );
        }
        assert_eq!(outil_niveau_agence("get_compte_client"), None);
        assert_eq!(outil_niveau_agence("analyze"), None);
    }

    #[test]
    fn la_liste_des_comptes_est_reconnaissable_ses_deux_formes() {
        assert!(est_outil_liste_comptes("list_comptes_clients"));
        assert!(est_outil_liste_comptes("compte_list"));
        assert!(!est_outil_liste_comptes("get_compte_client"));
    }
}
