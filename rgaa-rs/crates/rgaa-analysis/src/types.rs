//! Data model shared by every analysis plugin (P-00 §5).
//!
//! A [`Preuve`] carries measurements and artefacts, never a status: the
//! orchestrator alone turns it into a verdict (R-P1).

use rgaa_core::QualifiedId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A bounding box in CSS pixels, origin at the top-left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// What the proof is about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum Subject {
    /// A DOM element, with both a CSS selector and an XPath.
    Element {
        selecteur: String,
        xpath: String,
        bbox: Rect,
    },
    /// A media resource downloaded from the page.
    Media { url: String },
    /// The whole page.
    Page,
}

/// Whether the proof is an exact calculation or an estimate (R-P2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Portee {
    /// Exact calculation on a reliable input; may feed an Automatique test.
    Mesuree,
    /// Sampling or model output; always ends in review.
    Estimee,
}

/// Review-queue hint. Never a status, never a verdict (R3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Indice {
    Suspect { raison: String },
    Neutre,
    Rassurant { raison: String },
}

/// A file written into the audit bundle under `analysis/<plugin>/<sha256>.<ext>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Artefact {
    pub nom: String,
    pub media_type: String,
    pub chemin_bundle: String,
    pub sha256: String,
    /// Optional payload for storage callers; base64 keeps binary artefacts JSON-safe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contenu_base64: Option<String>,
}

/// One measurement produced by a plugin for one or more RGAA tests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Preuve {
    /// Stable plugin identifier, kebab-case.
    pub plugin: String,
    pub version_plugin: String,
    pub version_modele: Option<String>,
    /// RGAA test identifiers served by this proof, e.g. `["3.2.1"]`.
    /// Qualifiés par référentiel (#609) : un identifiant nu se lit `rgaa:` et
    /// reste nu sur le wire ; un autre référentiel est qualifié ; un préfixe
    /// inconnu est refusé explicitement.
    #[serde(with = "rgaa_core::qualified_id::wire_vec")]
    #[schemars(with = "Vec<String>")]
    pub tests: Vec<QualifiedId>,
    pub sujet: Subject,
    pub portee: Portee,
    /// Plugin-specific measurements; their JSON Schema lives in `types/`.
    /// A plugin that documents a threshold declares it as
    /// `"seuil": {"valeur": <mesure>, "min": <limite>}` (or `"max"`): on a
    /// `Mesuree` proof for an Automatique test, the orchestrator turns a
    /// crossed threshold into `fail` (#1175).
    pub mesures: serde_json::Value,
    pub indice: Option<Indice>,
    pub artefacts: Vec<Artefact>,
    /// SHA-256 of the analysed input (R-P4).
    pub empreinte_entree: String,
}

/// A local model required by a plugin (P-00 §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModelSpec {
    pub nom: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub taille_octets: u64,
    pub licence: &'static str,
}

/// Model state as shown by `rgaa plugins list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModelInfo {
    pub nom: String,
    pub licence: String,
    pub present: bool,
}

/// Per-call options, serialised as JSON on the MCP and sidecar boundaries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Terms a plugin should ignore (P-06 uses it for proper nouns and
    /// loanwords). Absent means the plugin's own default list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclusions: Option<Vec<String>>,
    /// P-04: ignore media longer than this many seconds (`None` → 3600).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duree_max_s: Option<u64>,
    /// P-04: URL of the hand-written reference transcription standing in for
    /// ASR output until the model-backed plugin (PR 2) is enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcription_reference_url: Option<String>,
    /// P-04: run Silero VAD + Whisper from local models. `false` (default)
    /// keeps the model-free path driven by `transcription_reference_url`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_models: Option<bool>,
    /// P-05: how long the page is observed, in seconds (`None` → 10 s).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duree_s: Option<u64>,
    /// Extra plugin-specific options (free-form key-value pairs).
    /// Used by plugins like research to pass custom configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<serde_json::Value>,
}

/// Native or sidecar plugin (the orchestrator makes no distinction).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum PluginKind {
    Natif,
    Sidecar,
}

/// The part of a plugin's description that is displayable without running it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginInfo {
    pub id: String,
    pub version: String,
    pub tests: Vec<String>,
    pub models: Vec<ModelInfo>,
    pub kind: PluginKind,
    /// Exact command line for a sidecar, for the `rgaa plugins list` audit trail.
    pub commande: Option<String>,
    /// SHA-256 of the sidecar executable; a change between audits is warned about.
    pub sha256_executable: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proof(tests: Vec<QualifiedId>) -> Preuve {
        Preuve {
            plugin: "echo".into(),
            version_plugin: "0.1.0".into(),
            version_modele: None,
            tests,
            sujet: Subject::Page,
            portee: Portee::Mesuree,
            mesures: serde_json::json!({"echo": "ok"}),
            indice: Some(Indice::Neutre),
            artefacts: Vec::new(),
            empreinte_entree: "sha256:abc".into(),
        }
    }

    #[test]
    fn proof_round_trips_through_json() {
        let proof = proof(vec!["1.1.1".parse().unwrap()]);
        let json = serde_json::to_string(&proof).expect("serialize");
        let decoded: Preuve = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, proof);
    }

    /// Le wire format historique ne change pas : un identifiant RGAA reste nu
    /// (`"1.1.1"`), comme l'écrivent les sidecars et les bundles persistés
    /// (#609 AC c).
    #[test]
    fn rgaa_tests_stay_bare_on_the_wire() {
        let proof = proof(vec!["1.1.1".parse().unwrap(), "3.2.1".parse().unwrap()]);
        let json = serde_json::to_string(&proof).expect("serialize");
        assert!(json.contains(r#""tests":["1.1.1","3.2.1"]"#), "{json}");
        let decoded: Preuve = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, proof);
    }

    /// Un autre référentiel est qualifié sur le wire et se relit.
    #[test]
    fn other_referentials_are_qualified_on_the_wire() {
        let proof = proof(vec!["rgesn:2.1".parse().unwrap()]);
        let json = serde_json::to_string(&proof).expect("serialize");
        assert!(json.contains(r#""tests":["rgesn:2.1"]"#), "{json}");
        let decoded: Preuve = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, proof);
    }

    /// Un préfixe inconnu est refusé explicitement, pas ignoré (#609 AC b).
    #[test]
    fn unknown_referential_prefix_is_rejected() {
        let error = serde_json::from_str::<Preuve>(
            r#"{"plugin":"echo","version_plugin":"0.1.0","version_modele":null,
                "tests":["foo:1.1.1"],"sujet":"Page","portee":"mesuree",
                "mesures":{},"indice":null,"artefacts":[],
                "empreinte_entree":"sha256:abc"}"#,
        )
        .expect_err("unknown prefix must be rejected");
        assert!(error.to_string().contains("unknown referential prefix"));
    }
}
