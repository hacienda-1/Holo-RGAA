//! Propositions structurées de `seeds` et d'`axes` par le modèle (F-AR-1, #830).
//!
//! Le modèle propose, le moteur ne valide que des entrées structurées (B9/#613) :
//! aucun champ de prix, de statut ou de validation ne peut être fabriqué ici, et
//! aucune horloge ni aucun réseau n'est utilisé (rejouabilité par cassette).

use std::collections::HashSet;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Cassette déterministe livrée (aucune horloge, aucun réseau) : propositions
/// structurées du modèle pour un site de démonstration francophone.
pub const CASSETTE_PROPOSITIONS: &str =
    include_str!("../../rgaa-test-corpus/research/propositions.json");

/// Nombre maximal de seeds retenus.
pub const MAX_SEEDS: usize = 200;
/// Nombre maximal d'axes retenus.
pub const MAX_AXES: usize = 50;
/// Longueur maximale d'un seed ou d'un axe.
pub const MAX_ITEM_CHARS: usize = 200;
/// Taille maximale d'une cassette de propositions.
pub const MAX_CASSETTE_BYTES: usize = 64 * 1024;

/// Propositions de recherche émises par le modèle, sans prix ni décision.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PropositionsRecherche {
    /// Requêtes-amorces proposées par le modèle.
    pub seeds: Vec<String>,
    /// Angles éditoriaux proposés par le modèle.
    pub axes: Vec<String>,
}

/// Erreurs de lecture ou de validation des propositions du modèle.
#[derive(Debug, Error)]
pub enum ErreurPropositions {
    /// Cassette au-delà de [`MAX_CASSETTE_BYTES`].
    #[error("cassette de propositions trop volumineuse")]
    TropVolumineuse,
    /// Cassette absente ou illisible.
    #[error("cassette de propositions illisible")]
    Lecture(#[source] std::io::Error),
    /// Contenu de la cassette non UTF-8.
    #[error("cassette de propositions non UTF-8")]
    Utf8(#[source] std::str::Utf8Error),
    /// Réponse du modèle non conforme au contrat structuré.
    #[error("propositions structurées invalides")]
    Invalides(#[source] serde_json::Error),
    /// Liste vide ou dépassant une borne.
    #[error("propositions vides ou hors bornes")]
    HorsBornes,
}

fn valider_et_dedupliquer(
    entrees: Vec<String>,
    limite: usize,
) -> Result<Vec<String>, ErreurPropositions> {
    if entrees.len() > limite {
        return Err(ErreurPropositions::HorsBornes);
    }
    let mut retenus = Vec::with_capacity(entrees.len());
    let mut vus = HashSet::with_capacity(entrees.len());
    for entree in &entrees {
        let valeur = entree.trim();
        if valeur.is_empty() || valeur.chars().count() > MAX_ITEM_CHARS {
            return Err(ErreurPropositions::HorsBornes);
        }
        if vus.insert(valeur) {
            retenus.push(valeur.to_owned());
        }
    }
    Ok(retenus)
}

/// Valide une réponse structurée du modèle en `seeds` et `axes`.
///
/// # Errors
///
/// [`ErreurPropositions::Invalides`] si le JSON comporte un champ inattendu
/// (prix, statut, validation…), [`ErreurPropositions::HorsBornes`] si une liste
/// est manquante, vide, trop longue, ou contient une valeur vide / trop longue.
pub fn extraire_propositions(json: &str) -> Result<PropositionsRecherche, ErreurPropositions> {
    let brut: PropositionsRecherche =
        serde_json::from_str(json).map_err(ErreurPropositions::Invalides)?;
    let seeds = valider_et_dedupliquer(brut.seeds, MAX_SEEDS)?;
    let axes = valider_et_dedupliquer(brut.axes, MAX_AXES)?;
    if seeds.is_empty() || axes.is_empty() {
        return Err(ErreurPropositions::HorsBornes);
    }
    Ok(PropositionsRecherche { seeds, axes })
}

/// Lit une cassette déterministe de propositions (fichier local borné, sans blocage).
///
/// # Errors
///
/// [`ErreurPropositions::TropVolumineuse`] au-delà de [`MAX_CASSETTE_BYTES`],
/// [`ErreurPropositions::Lecture`] si le fichier est absent ou illisible,
/// [`ErreurPropositions::Invalides`] si son contenu ne respecte pas le contrat.
pub async fn depuis_cassette(chemin: &Path) -> Result<PropositionsRecherche, ErreurPropositions> {
    let octets = tokio::fs::read(chemin)
        .await
        .map_err(ErreurPropositions::Lecture)?;
    if octets.len() > MAX_CASSETTE_BYTES {
        return Err(ErreurPropositions::TropVolumineuse);
    }
    let texte = std::str::from_utf8(&octets).map_err(ErreurPropositions::Utf8)?;
    extraire_propositions(texte)
}
