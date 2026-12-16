//! Le référentiel SEO : la liste versionnée des contrôles (`controles.toml`).

use crate::explication::Explication;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const SOURCE: &str = include_str!("../controles.toml");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Nature {
    /// La source impose, ou dit que le contenu sera sinon ignoré, bloqué ou non éligible.
    /// Seule nature qui peut rendre `non_conforme`.
    Exigence,
    /// La source conseille : un écart vaut `a_revoir`.
    Recommandation,
    /// Aucune source, ou une source qui ne fonde pas le seuil : jamais `conforme`.
    Repere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moteur {
    /// Évalué par cette crate.
    Seo,
    /// Déjà produit ailleurs dans Holo (domaine `seo` de l'orchestrateur, `rgaa-research`…).
    Existant,
    /// Porté par le moteur RGAA ; la même preuve sert aux deux lectures.
    Rgaa,
}

const fn version_initiale() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Controle {
    pub id: String,
    /// Incrémentée quand la mesure ou le seuil du contrôle change : elle entre dans l'empreinte
    /// de chaque résultat.
    #[serde(default = "version_initiale")]
    pub version: u32,
    pub famille: String,
    pub intitule: String,
    pub source: String,
    pub nature: Nature,
    pub moteur: Moteur,
    /// Texte explicatif, jamais sérialisé : il ne sort que par `affichage`, une fois relu.
    #[serde(default, skip_serializing)]
    pub explication: Option<Explication>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Referentiel {
    pub version: u32,
    #[serde(rename = "controle")]
    pub controles: Vec<Controle>,
}

/// Le référentiel embarqué, lu une seule fois.
///
/// # Panics
/// Si `controles.toml` est invalide : un test de la crate l'empêche d'être livré.
#[must_use]
pub fn referentiel() -> &'static Referentiel {
    static REFERENTIEL: OnceLock<Referentiel> = OnceLock::new();
    REFERENTIEL.get_or_init(|| toml::from_str(SOURCE).expect("controles.toml valide"))
}
