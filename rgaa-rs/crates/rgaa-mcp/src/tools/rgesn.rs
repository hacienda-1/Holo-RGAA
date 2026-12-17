//! Audit RGESN depuis une capture réseau fournie par l'appelant.
//!
//! Outil en lecture seule : aucune requête réseau, aucun navigateur, aucun
//! score (ADR 0008). La déclaration d'équipe, si elle est fournie, ne fait que
//! proposer un verdict ; une confirmation explicite est requise pour l'établir.

use rgaa_audit_rgesn::declaration::Declaration;
use rgaa_audit_rgesn::rapport_markdown::rendre;
use rgaa_audit_rgesn::RapportRgesn;
use rgaa_obscura::NetworkCapture;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::server::McpFailure;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RgesnAuditInput {
    /// Capture réseau au format JSON (`NetworkCapture` de `rgaa-obscura`).
    pub capture_json: String,
    /// Déclaration d'équipe YAML (`reponses` / `confirmations`), facultative.
    #[serde(default)]
    pub declaration_yaml: Option<String>,
    /// Date d'évaluation `AAAA-MM-JJ` (défaut : date du système).
    #[serde(default)]
    pub date: Option<String>,
}

pub(crate) fn rgesn_audit(input: RgesnAuditInput) -> Result<serde_json::Value, McpFailure> {
    let capture: NetworkCapture = serde_json::from_str(&input.capture_json)
        .map_err(|error| McpFailure::invalid(format!("capture JSON invalide : {error}")))?;
    let declaration = input
        .declaration_yaml
        .as_deref()
        .map(Declaration::from_yaml)
        .transpose()
        .map_err(|error| McpFailure::invalid(format!("déclaration invalide : {error}")))?;
    let date = input
        .date
        .unwrap_or_else(|| chrono::Utc::now().format("%Y-%m-%d").to_string());
    let rapport = RapportRgesn::auditer_avec(Some(&capture), declaration.as_ref(), &date);
    let markdown = rendre(&rapport);
    let json = serde_json::to_value(&rapport)
        .map_err(|error| McpFailure::execution(format!("sérialisation du rapport : {error}")))?;
    Ok(serde_json::json!({ "rapport": json, "markdown": markdown }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_capture_vide_donne_78_statuts_sans_score() {
        let value = rgesn_audit(RgesnAuditInput {
            capture_json: r#"{"requests":[],"cookies":null}"#.to_owned(),
            declaration_yaml: None,
            date: Some("2026-12-17".to_owned()),
        })
        .expect("audit valide");
        assert_eq!(
            value["rapport"]["criteres"].as_array().map(Vec::len),
            Some(78)
        );
        assert!(value["markdown"]
            .as_str()
            .is_some_and(|md| md.contains("Aucun score")));
        assert!(value["rapport"].get("score").is_none());
    }

    #[test]
    fn une_declaration_invalide_est_refusee() {
        let erreur = rgesn_audit(RgesnAuditInput {
            capture_json: r#"{"requests":[],"cookies":null}"#.to_owned(),
            declaration_yaml: Some(
                "version: 1\nreponses:\n  - exigence: '9.9/inventee'\n".to_owned(),
            ),
            date: None,
        })
        .expect_err("exigence inconnue");
        assert!(format!("{erreur:?}").contains("déclaration invalide"));
    }
}
