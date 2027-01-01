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
    // #1160 : un audit RGESN rattaché à un `audit_run` porte son compte dans le run fourni ;
    // l'outil vérifie ensuite que ce run est bien celui du stockage.
    if matches!(tool, "rgesn_audit" | "a11y.rgesn_audit") {
        let compte_id = arguments
            .get("audit_run")?
            .get("account_id")?
            .as_str()?
            .trim();
        return (!compte_id.is_empty()).then(|| (compte_id.to_owned(), Action::Collecter));
    }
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
        | "audit.batch_result"
        | "audit_url"
        | "a11y.audit_url" => "compte_id",
        // #1202 : le rejeu porte le compte de l'audit source sous `account_id`.
        "verify_replay" | "a11y.verify_replay" => "account_id",
        _ => return None,
    };
    let action = match tool {
        "auditer_compte_client"
        | "compte_proposer_recherche"
        | "connecteur_importer"
        | "compte.connecteur_importer"
        | "batch_run"
        | "audit.batch_run"
        | "audit_url"
        | "a11y.audit_url" => Action::Collecter,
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
    // L'outil enregistre l'UUID canonique : la frontière décide sur la même forme.
    let compte_id = if tool.starts_with("connecteur_")
        || tool.starts_with("compte.connecteur_")
        || matches!(
            tool,
            "audit_url"
                | "a11y.audit_url"
                | "batch_run"
                | "audit.batch_run"
                | "batch_status"
                | "audit.batch_status"
                | "batch_result"
                | "audit.batch_result"
        ) {
        uuid::Uuid::parse_str(compte_id)
            .map(|id| id.to_string())
            .unwrap_or_else(|_| compte_id.to_owned())
    } else {
        compte_id.to_owned()
    };
    Some((compte_id, action))
}

/// Les audits stockés qu'un outil lit ou modifie par identifiant, avec l'action exigée sur
/// le compte propriétaire de chacun (#1160).
///
/// Un identifiant ne prouve rien : la frontière HTTP résout chaque audit, prend son compte
/// ([`compte_de_l_audit`]) et le soumet aux accords comme un `compte_id` direct. Les
/// identifiants absents ou vides sont omis : l'outil rejettera l'appel mal formé.
#[must_use]
pub fn audits_cibles_outil(
    tool: &str,
    arguments: &serde_json::Value,
) -> Option<(Vec<String>, Action)> {
    let (champs, action): (&[&str], Action) = match tool {
        "get_audit_result" | "a11y.get_audit_result" | "verify_replay" | "a11y.verify_replay" => {
            (&["audit_id"], Action::Lire)
        }
        "reaudit" | "a11y.reaudit" => (&["audit_id", "reference_audit_id"], Action::Lire),
        "valider_echantillon" | "a11y.valider_echantillon" => (&["audit_id"], Action::PoserRevue),
        _ => return None,
    };
    let ids = champs
        .iter()
        .filter_map(|champ| arguments.get(*champ)?.as_str())
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    Some((ids, action))
}

/// Le compte client propriétaire d'un audit stocké : celui de son `audit_run`. `None` pour un
/// audit sans rattachement, que la frontière refuse dès qu'un contrôle par compte est configuré.
#[must_use]
pub fn compte_de_l_audit(audit: &rgaa_core::AuditResult) -> Option<&str> {
    audit
        .audit_run
        .as_ref()
        .map(|run| run.account_id.trim())
        .filter(|compte_id| !compte_id.is_empty())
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
        // #564 : un dossier n'est pas rattaché à un compte client ; l'import d'une pièce
        // exige donc la gestion d'au moins un compte, jamais un simple droit de lecture.
        "importer_piece" | "compte.importer_piece" => Some(Action::GererCompte),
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
    fn seul_verify_replay_lit_account_id() {
        // Un outil compte appelé avec `compte_id` doit rester ciblé : un champ mal
        // nommé dans la table ferait sauter le contrôle d'accès (`None`).
        for name in [
            "ajouter_actif",
            "connecteur_connecter",
            "batch_run",
            "audit_url",
        ] {
            assert!(
                cible_compte_outil(name, &json!({"compte_id": "compte-1"})).is_some(),
                "{name}"
            );
            assert_eq!(
                cible_compte_outil(name, &json!({"account_id": "compte-1"})),
                None,
                "{name}"
            );
        }
    }

    #[test]
    fn les_outils_d_audit_stocké_ciblent_leurs_identifiants() {
        assert_eq!(
            cible_compte_outil(
                "a11y.verify_replay",
                &json!({"account_id": "compte-1", "audit_id": "a1"})
            ),
            Some(("compte-1".to_string(), Action::Lire))
        );
        assert_eq!(
            audits_cibles_outil(
                "a11y.verify_replay",
                &json!({"account_id": "compte-1", "audit_id": "a1"})
            ),
            Some((vec!["a1".to_string()], Action::Lire))
        );
        assert_eq!(
            audits_cibles_outil("a11y.get_audit_result", &json!({"audit_id": "a1"})),
            Some((vec!["a1".to_string()], Action::Lire))
        );
        assert_eq!(
            audits_cibles_outil(
                "reaudit",
                &json!({"audit_id": "a2", "reference_audit_id": " a1 "})
            ),
            Some((vec!["a2".to_string(), "a1".to_string()], Action::Lire))
        );
        assert_eq!(
            audits_cibles_outil("valider_echantillon", &json!({"audit_id": ""})),
            Some((vec![], Action::PoserRevue))
        );
        assert_eq!(
            audits_cibles_outil("analyze", &json!({"audit_id": "a1"})),
            None
        );
    }

    #[test]
    fn un_audit_rgesn_rattaché_cible_le_compte_de_son_run() {
        assert_eq!(
            cible_compte_outil(
                "a11y.rgesn_audit",
                &json!({"audit_run": {"account_id": "compte-1"}})
            ),
            Some(("compte-1".to_string(), Action::Collecter))
        );
        assert_eq!(
            cible_compte_outil("rgesn_audit", &json!({"asset_url": "https://x"})),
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
        for name in ["importer_piece", "compte.importer_piece"] {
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
