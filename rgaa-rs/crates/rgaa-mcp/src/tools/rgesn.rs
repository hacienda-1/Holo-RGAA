//! Audit RGESN depuis une capture réseau fournie par l'appelant.
//!
//! Outil en lecture seule : aucune requête réseau, aucun navigateur, aucun
//! score (ADR 0008). La déclaration d'équipe, si elle est fournie, ne fait que
//! proposer un verdict ; une confirmation explicite est requise pour l'établir.

use rgaa_audit_rgesn::declaration::Declaration;
use rgaa_audit_rgesn::rapport_markdown::rendre;
use rgaa_audit_rgesn::RapportRgesn;
use rgaa_config_collector::ConfigEvidence;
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
    /// Évidence de configuration JSON (infra, CI/CD, DB) pour critères configuration.
    #[serde(default)]
    pub config_json: Option<String>,
    /// Date d'évaluation `AAAA-MM-JJ` (défaut : date du système).
    #[serde(default)]
    pub date: Option<String>,
    /// TOML de seuils du contrôle de performance (voir `seuils.toml`). Absent : « à revoir ».
    #[serde(default)]
    pub seuils_toml: Option<String>,
    /// Clé hexadécimale de signature des confirmations. Sans clé, aucune
    /// confirmation n'établit de verdict.
    #[serde(default)]
    pub cle_signature_hex: Option<String>,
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
    let seuils = input
        .seuils_toml
        .as_deref()
        .map(rgaa_audit_performance::Seuils::from_toml)
        .transpose()
        .map_err(|e| McpFailure::invalid(format!("seuils invalides : {e}")))?;
    let cle_signature = input
        .cle_signature_hex
        .as_deref()
        .map(|hex| {
            let octets = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(hex.get(i..i + 2).unwrap_or(""), 16))
                .collect::<Result<Vec<u8>, _>>()
                .map_err(|_| McpFailure::invalid("cle_signature_hex : hexadécimal invalide"))?;
            if octets.is_empty() {
                return Err(McpFailure::invalid("cle_signature_hex vide"));
            }
            Ok(rgaa_core::ReviewSigningKey::new(octets))
        })
        .transpose()?;
    let date = input
        .date
        .unwrap_or_else(|| chrono::Utc::now().format("%Y-%m-%d").to_string());
    if !rgaa_audit_rgesn::declaration::date_valide(&date) {
        return Err(McpFailure::invalid(format!(
            "date invalide {date:?} : attendu AAAA-MM-JJ (date du calendrier)"
        )));
    }
    let config = input
        .config_json
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|error| McpFailure::invalid(format!("config JSON invalide : {error}")))?;
    let rapport = RapportRgesn::auditer_avec(
        Some(&capture),
        None, // MCP: pas de preuve de page fournie
        config.as_ref(),
        declaration.as_ref(),
        &date,
        seuils.as_ref(),
        cle_signature.as_ref(),
    );
    let markdown = rendre(&rapport);
    let json = serde_json::to_value(&rapport)
        .map_err(|error| McpFailure::execution(format!("sérialisation du rapport : {error}")))?;
    Ok(serde_json::json!({ "rapport": json, "markdown": markdown }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture_vide() -> RgesnAuditInput {
        RgesnAuditInput {
            capture_json: r#"{"requests":[],"cookies":null}"#.to_owned(),
            declaration_yaml: None,
            date: Some("2026-12-17".to_owned()),
            seuils_toml: None,
            cle_signature_hex: None,
        }
    }

    #[test]
    fn une_capture_vide_donne_78_statuts_sans_score() {
        let value = rgesn_audit(capture_vide()).expect("audit valide");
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
    fn une_cle_hexadecimale_invalide_est_refusee() {
        let mut input = capture_vide();
        input.cle_signature_hex = Some("zz".to_owned());
        let erreur = rgesn_audit(input).expect_err("clé invalide");
        assert!(format!("{erreur:?}").contains("hexadécimal"));
    }

    #[test]
    fn des_seuils_toml_invalides_sont_refuses() {
        let mut input = capture_vide();
        input.seuils_toml = Some("ceci n'est pas du toml [[[".to_owned());
        let erreur = rgesn_audit(input).expect_err("seuils invalides");
        assert!(format!("{erreur:?}").contains("seuils"));
    }

    #[test]
    fn une_declaration_invalide_est_refusee() {
        let mut input = capture_vide();
        input.declaration_yaml =
            Some("version: 1\nreponses:\n  - exigence: '9.9/inventee'\n".to_owned());
        let erreur = rgesn_audit(input).expect_err("exigence inconnue");
        assert!(format!("{erreur:?}").contains("déclaration invalide"));
    }
}
