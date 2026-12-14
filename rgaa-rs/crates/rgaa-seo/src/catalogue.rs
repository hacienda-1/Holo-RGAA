//! Le catalogue versionné des règles (`regles.toml`).

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const SOURCE: &str = include_str!("../regles.toml");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Nature {
    /// Seuil publié par Google ou le W3C.
    Norme,
    /// Seuil éditorial, réglable par organisation ; un écart vaut `needs_review`.
    Heuristique,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moteur {
    /// Évaluée par cette crate.
    Seo,
    /// Déjà produite ailleurs dans Holo (domaine `seo` de l'orchestrateur, `rgaa-research`…).
    Existant,
    /// Portée par le moteur RGAA ; la même preuve sert aux deux lectures.
    Rgaa,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Regle {
    pub id: String,
    pub famille: String,
    pub intitule: String,
    pub source: String,
    pub nature: Nature,
    pub moteur: Moteur,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    pub version: u32,
    #[serde(rename = "regle")]
    pub regles: Vec<Regle>,
}

/// Le catalogue embarqué, lu une seule fois.
///
/// # Panics
/// Si `regles.toml` est invalide : un test de la crate l'empêche d'être livré.
#[must_use]
pub fn catalogue() -> &'static Catalogue {
    static CATALOGUE: OnceLock<Catalogue> = OnceLock::new();
    CATALOGUE.get_or_init(|| toml::from_str(SOURCE).expect("regles.toml valide"))
}
