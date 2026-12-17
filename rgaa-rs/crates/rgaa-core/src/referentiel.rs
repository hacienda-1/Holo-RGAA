//! Chargement d'un référentiel de contrôles depuis des données (ticket #612).
//!
//! Le RGESN est prévu comme second référentiel, structuré comme le RGAA
//! (thèmes → critères numérotés). Le moteur ne le connaît **pas** : les
//! données décrivent le référentiel, le moteur reste général. Conformément à
//! l'ADR 0008, **aucun identifiant `rgesn:X.Y` n'est écrit dans le dépôt tant
//! que l'ADR n'est pas accepté** — les tests de ce module utilisent un
//! référentiel synthétique (`refx:`), et le contenu réel n'arrivera qu'avec
//! l'acceptation (ticket #610).
//!
//! Invariants vérifiés au chargement : identifiants uniques, préfixe cohérent
//! avec le référentiel déclaré, syntaxe `QualifiedId` valide. Le contrôle
//! « le préfixe est-il un référentiel connu ? » reste un pas séparé
//! ([`ReferentielCharge::prefix_est_connu`]) : il porte une décision de
//! publication, pas une propriété de syntaxe.

use crate::qualified_id::KNOWN_REFERENTIALS;
use serde::Deserialize;
use std::collections::HashMap;

/// Schéma d'un fichier de référentiel (JSON), miroir de la forme du
/// `criteres.json` du RGAA : thèmes → critères numérotés.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct FichierReferentiel {
    #[serde(default = "schema_version_defaut")]
    pub schema_version: u32,
    /// Préfixe des identifiants (`rgesn`, `eaa`…) — tel que `QualifiedId`
    /// le lira. Doit être enregistré dans [`KNOWN_REFERENTIALS`] pour qu'un
    /// audit l'accepte ; le chargement seul ne l'exige pas.
    pub referentiel: String,
    pub version: String,
    /// Provenance des données : URL de la source officielle citée dans l'ADR,
    /// date de consultation. Rend le fichier auditable sans lecture de mémoire.
    #[serde(default)]
    pub source: Option<String>,
    pub themes: Vec<ThemeReferentiel>,
}

fn schema_version_defaut() -> u32 {
    1
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ThemeReferentiel {
    pub number: u8,
    pub topic: String,
    pub criteria: Vec<CritereReferentiel>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct CritereReferentiel {
    pub number: u8,
    pub title: String,
    /// Niveau de priorité propre au référentiel (RGESN : prioritaire /
    /// recommandé / modéré). Libre : chaque référentiel nomme les siens.
    #[serde(default)]
    pub priorite: Option<String>,
    /// Difficulté estimée (RGESN : faible / moyen / fort).
    #[serde(default)]
    pub difficulte: Option<String>,
    /// Cible et conditions de non-applicabilité (« N/A si… »).
    #[serde(default)]
    pub cible: Option<String>,
    /// Métiers responsables de la mise en œuvre.
    #[serde(default)]
    pub metiers: Vec<String>,
    /// Tests du critère, comme le catalogue RGAA : clé locale → formulations.
    #[serde(default)]
    pub tests: HashMap<String, Vec<String>>,
}

impl CritereReferentiel {
    /// Identifiant complet `referentiel:theme.numero` du critère.
    #[must_use]
    pub fn id(&self, referentiel: &str, theme: u8) -> String {
        format!("{referentiel}:{theme}.{}", self.number)
    }
}

/// Un référentiel chargé et validé.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferentielCharge {
    pub fichier: FichierReferentiel,
    /// Identifiants canoniques (`referentiel:theme.numero`) de tous les
    /// critères, dans l'ordre du fichier.
    pub ids: Vec<String>,
}

/// Erreurs de chargement d'un référentiel.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErreurReferentiel {
    #[error("JSON invalide : {0}")]
    Json(String),
    #[error("préfixe de référentiel invalide : {0}")]
    PrefixeInvalide(String),
    #[error("identifiant en double : {0}")]
    Doublon(String),
    #[error("identifiant {0} : {1}")]
    IdentifiantInvalide(String, String),
}

impl ReferentielCharge {
    /// Charge et valide un référentiel depuis son JSON.
    ///
    /// # Errors
    /// JSON malformé, préfixe de syntaxe invalide, identifiant en double ou
    /// syntaxe d'identifiant invalide (voir [`crate::qualified_id::est_syntaxiquement_valide`]).
    pub fn from_json(json: &str) -> Result<Self, ErreurReferentiel> {
        let fichier: FichierReferentiel =
            serde_json::from_str(json).map_err(|e| ErreurReferentiel::Json(e.to_string()))?;
        // Le préfixe doit être un préfixe QualifiedId valide : le refuser ici
        // évite de charger un référentiel dont aucun identifiant ne parsera.
        if fichier
            .referentiel
            .bytes()
            .any(|b| !b.is_ascii_alphanumeric())
            || fichier.referentiel.is_empty()
        {
            return Err(ErreurReferentiel::PrefixeInvalide(
                fichier.referentiel.clone(),
            ));
        }
        let mut ids = Vec::new();
        let mut vus = std::collections::HashSet::new();
        for theme in &fichier.themes {
            for critere in &theme.criteria {
                let id = critere.id(&fichier.referentiel, theme.number);
                let qualifies: Result<Vec<_>, _> = std::iter::once(id.clone())
                    .chain(
                        critere
                            .tests
                            .keys()
                            .map(|test_key| format!("{id}.{test_key}")),
                    )
                    .map(|candidat| {
                        // Syntaxe seule : la porte du référentiel connu est un
                        // pas séparé (voir `prefix_est_connu`).
                        crate::qualified_id::est_syntaxiquement_valide(&candidat)
                            .then_some(candidat.clone())
                            .ok_or_else(|| {
                                ErreurReferentiel::IdentifiantInvalide(
                                    candidat.clone(),
                                    "syntaxe attendue : referentiel:identifiant".to_owned(),
                                )
                            })
                    })
                    .collect();
                qualifies?;
                if !vus.insert(id.clone()) {
                    return Err(ErreurReferentiel::Doublon(id));
                }
                ids.push(id);
            }
        }
        Ok(Self { fichier, ids })
    }

    /// Le préfixe du référentiel est-il enregistré côté moteur ? Un chargement
    /// réussi ne suffit pas : `refx:` charge, mais aucun audit ne l'acceptera
    /// tant que le préfixe n'est pas dans [`KNOWN_REFERENTIALS`].
    #[must_use]
    pub fn prefix_est_connu(&self) -> bool {
        KNOWN_REFERENTIALS.contains(&self.fichier.referentiel.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYNTHETIQUE: &str = r#"{
        "schema_version": 1,
        "referentiel": "refx",
        "version": "0-test",
        "themes": [
            {
                "number": 1,
                "topic": "Theme de test",
                "criteria": [
                    {
                        "number": 1,
                        "title": "Critere de test",
                        "priorite": "prioritaire",
                        "difficulte": "faible",
                        "cible": "Applicable a tous",
                        "tests": { "1": ["Test 1"], "2": ["Test 2"] }
                    },
                    { "number": 2, "title": "Second critere" }
                ]
            }
        ]
    }"#;

    #[test]
    fn charge_un_referentiel_synhetique_et_valide_ses_invariants() {
        let charge = ReferentielCharge::from_json(SYNTHETIQUE).expect("referentiel valide");
        assert_eq!(charge.fichier.referentiel, "refx");
        assert_eq!(charge.ids, vec!["refx:1.1", "refx:1.2"]);
        assert!(charge
            .ids
            .iter()
            .all(|id| crate::qualified_id::est_syntaxiquement_valide(id)));
        // `refx` n'est pas un référentiel publié : le chargement passe, la
        // publication serait refusée.
        assert!(!charge.prefix_est_connu());
    }

    #[test]
    fn un_prefixe_invalide_est_refuse_explicitement() {
        let json = r#"{"referentiel":"ref-x","version":"0","themes":[]}"#;
        let erreur = ReferentielCharge::from_json(json).expect_err("préfixe invalide");
        assert!(matches!(erreur, ErreurReferentiel::PrefixeInvalide(_)));
    }

    #[test]
    fn un_identifiant_en_double_est_refuse() {
        let json = r#"{
            "referentiel": "refx",
            "version": "0",
            "themes": [
                { "number": 1, "topic": "A", "criteria": [ { "number": 1, "title": "x" } ] },
                { "number": 1, "topic": "B", "criteria": [ { "number": 1, "title": "y" } ] }
            ]
        }"#;
        let erreur = ReferentielCharge::from_json(json).expect_err("doublon");
        assert!(matches!(erreur, ErreurReferentiel::Doublon(id) if id == "refx:1.1"));
    }

    #[test]
    fn un_id_de_test_invalide_est_refuse_avec_sa_cause() {
        let json = r#"{
            "referentiel": "refx",
            "version": "0",
            "themes": [
                { "number": 1, "topic": "A", "criteria": [
                    { "number": 1, "title": "x", "tests": { "1/2": ["t"] } }
                ] }
            ]
        }"#;
        let erreur = ReferentielCharge::from_json(json).expect_err("identifiant invalide");
        assert!(
            matches!(erreur, ErreurReferentiel::IdentifiantInvalide(ref id, _) if id == "refx:1.1.1/2"),
            "{erreur:?}"
        );
    }

    #[test]
    fn un_json_malforme_est_refuse() {
        let erreur = ReferentielCharge::from_json("{ pas du json }").expect_err("json");
        assert!(matches!(erreur, ErreurReferentiel::Json(_)));
    }
}
