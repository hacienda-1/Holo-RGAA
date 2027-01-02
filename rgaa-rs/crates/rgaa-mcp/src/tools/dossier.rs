//! Dossier de mission (#562) : entrées des outils `dossier.*` et opérations sur
//! le stockage Local (`rgaa_local_store`), partagées avec la CLI `rgaa audit dossier`.
//!
//! `declared_actor` est un texte libre déclaré par l'appelant : il n'est pas
//! authentifié (décision ouverte, à relier au compte avec #447 / #433).

use rgaa_local_store::{EtapeDossier, NewDecision, NewDossier, Storage, StorageError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::server::LocalStoreOp;

/// Référentiel du dossier quand l'appelant n'en nomme pas un autre.
pub const REFERENTIEL_PAR_DEFAUT: &str = "RGAA 4.1.2";

/// Entrée de `dossier.creer`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DossierCreerInput {
    /// Entité cliente.
    pub client: String,
    /// Site ou service audité.
    pub site: String,
    /// Périmètre que le client a autorisé.
    pub perimetre: String,
    /// Défaut : `RGAA 4.1.2`.
    #[serde(default)]
    pub referentiel_version: Option<String>,
    /// Version du moteur. Défaut : la version de ce serveur MCP.
    #[serde(default)]
    pub moteur_version: Option<String>,
    /// Qui crée le dossier, tel que l'appelant le déclare (texte libre, non authentifié).
    #[serde(default)]
    pub declared_actor: Option<String>,
}

/// Entrée de `dossier.lister`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DossierListerInput {
    /// Borné à 1..=200. Les dossiers modifiés le plus récemment d'abord.
    #[serde(default = "limite_par_defaut")]
    pub limit: u32,
}

fn limite_par_defaut() -> u32 {
    50
}

/// Entrée de `dossier.rattacher_audit`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DossierRattacherInput {
    pub dossier_id: String,
    /// Audit déjà stocké (`audit_id` renvoyé par `audit_url` avec `stored: true`).
    pub audit_id: String,
    /// D'où vient l'audit. Défaut : `mcp`.
    #[serde(default)]
    pub source: Option<String>,
}

/// Entrée de la décision de dossier, enregistrée par la CLI seulement (aucun outil MCP
/// n'enregistre de décision) : les quatre premiers champs sont obligatoires.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DossierDecisionInput {
    pub dossier_id: String,
    /// Qui décide, tel que l'appelant le déclare (texte libre, non authentifié).
    pub declared_actor: String,
    /// Justification de la décision.
    pub reason: String,
    /// Référence de la preuve (par exemple `audit-1#contraste`).
    pub evidence_ref: String,
    /// Détail structuré. Une clé qui nomme un cookie ou un secret de session est refusée.
    #[serde(default)]
    pub detail: Option<Value>,
}

/// Entrée de `dossier.journal`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DossierRefInput {
    pub dossier_id: String,
}

/// Entrée de `dossier.changer_etape`. L’étape est choisie explicitement; cela ne
/// déclare pas que les critères de cette étape sont satisfaits.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DossierEtapeInput {
    pub dossier_id: String,
    /// Une valeur de l’énumération `EtapeDossier` en snake_case : cadrage, pieces_et_perimetre, echantillon, collecte_automatique, tests_guides, revue_humaine, remediation, re_audit, revue_finale, export, publication.
    pub etape: String,
}

pub fn creer(input: DossierCreerInput) -> LocalStoreOp {
    Box::new(move |store| {
        let dossier = store.create_dossier(&NewDossier {
            client: input.client,
            site: input.site,
            perimetre: input.perimetre,
            referentiel_version: input
                .referentiel_version
                .unwrap_or_else(|| REFERENTIEL_PAR_DEFAUT.to_owned()),
            moteur_version: input
                .moteur_version
                .unwrap_or_else(|| format!("rgaa-mcp {}", env!("CARGO_PKG_VERSION"))),
            declared_actor: input.declared_actor,
        })?;
        Ok(serde_json::to_value(dossier)?)
    })
}

pub fn lister(input: DossierListerInput) -> LocalStoreOp {
    Box::new(move |store| Ok(serde_json::to_value(store.list_dossiers(input.limit)?)?))
}

pub fn rattacher_audit(input: DossierRattacherInput) -> LocalStoreOp {
    Box::new(move |store| {
        store.link_snapshot(
            &input.dossier_id,
            &input.audit_id,
            input.source.as_deref().unwrap_or("mcp"),
        )?;
        Ok(json!({
            "dossier_id": input.dossier_id,
            "snapshots": store.list_snapshots(&input.dossier_id)?,
        }))
    })
}

pub fn noter_arbitrage(input: DossierDecisionInput) -> LocalStoreOp {
    Box::new(move |store| {
        // By `seq`, not "the last event": another caller may have appended since.
        let seq = store.record_decision(
            &input.dossier_id,
            &NewDecision {
                declared_actor: input.declared_actor,
                reason: input.reason,
                evidence_ref: input.evidence_ref,
                detail: input.detail.unwrap_or_else(|| json!({})),
            },
        )?;
        let evenement = store
            .list_events(&input.dossier_id)?
            .into_iter()
            .find(|event| event.seq == seq);
        Ok(json!({ "dossier_id": input.dossier_id, "evenement": evenement }))
    })
}

pub fn journal(input: DossierRefInput) -> LocalStoreOp {
    Box::new(move |store| journal_de(store, &input.dossier_id))
}

pub fn changer_etape(input: DossierEtapeInput) -> LocalStoreOp {
    Box::new(move |store| {
        let etape = EtapeDossier::ALL
            .into_iter()
            .find(|etape| etape.as_str() == input.etape)
            .ok_or_else(|| {
                let valeurs = EtapeDossier::ALL.map(EtapeDossier::as_str).join(", ");
                StorageError::InvalidDossier(format!(
                    "étape inconnue : {} (valeurs acceptées : {valeurs})",
                    input.etape
                ))
            })?;
        Ok(serde_json::to_value(store.set_etape(
            &input.dossier_id,
            etape,
            None,
            None,
        )?)?)
    })
}

/// Les pièces fournies au dossier (toutes les versions, sans leur contenu). Aucune n'est comptée
/// comme vérifiée sans analyse : `nombre_verifiees` le rend lisible.
pub fn lister_pieces(input: DossierRefInput) -> LocalStoreOp {
    Box::new(move |store| {
        if store.get_dossier(&input.dossier_id)?.is_none() {
            return Err(StorageError::NotFound(input.dossier_id));
        }
        let pieces = store.list_pieces(&input.dossier_id)?;
        let verifiees = pieces
            .iter()
            .filter(|piece| piece.statut.compte_comme_verifiee())
            .count();
        Ok(json!({
            "dossier_id": input.dossier_id,
            "nombre_verifiees": verifiees,
            "pieces": pieces,
        }))
    })
}

/// Le dossier, ses snapshots et son journal complet : de quoi le reprendre.
pub fn journal_de(store: &Storage, dossier_id: &str) -> Result<Value, StorageError> {
    let dossier = store
        .get_dossier(dossier_id)?
        .ok_or_else(|| StorageError::NotFound(dossier_id.to_owned()))?;
    Ok(json!({
        "dossier": dossier,
        "snapshots": store.list_snapshots(dossier_id)?,
        "events": store.list_events(dossier_id)?,
    }))
}
