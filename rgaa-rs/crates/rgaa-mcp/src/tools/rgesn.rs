//! Audit RGESN depuis une capture réseau ou une URL publique.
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
    /// Capture réseau au format JSON pour rejouer un fixture localement.
    #[serde(default)]
    pub capture_json: Option<String>,
    /// URL publique à capturer automatiquement lorsqu'aucun fixture n'est fourni.
    #[serde(default)]
    pub asset_url: Option<String>,
    /// Run global auquel rattacher la capture et les observations RGESN.
    #[serde(default)]
    pub audit_run: Option<serde_json::Value>,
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

pub(crate) async fn rgesn_audit_run(
    input: RgesnAuditInput,
    bridge: &crate::server::LazyObscuraBridge,
) -> Result<serde_json::Value, McpFailure> {
    let (capture, page) = if let Some(json) = input.capture_json.as_deref() {
        let capture = serde_json::from_str(json)
            .map_err(|error| McpFailure::invalid(format!("capture JSON invalide : {error}")))?;
        (capture, None)
    } else {
        let url = input
            .asset_url
            .as_deref()
            .ok_or_else(|| McpFailure::invalid("asset_url ou capture_json requis"))?;
        if !rgaa_spider::public_http_url(url) {
            return Err(McpFailure::invalid(
                "asset_url doit être une URL HTTP(S) publique",
            ));
        }
        let host_is_public = |host: &str| rgaa_spider::public_http_url(&format!("https://{host}/"));
        let (capture, page) = bridge
            .capture_network_with_evidence(
                url,
                &host_is_public,
                rgaa_audit_rgesn::page::SCRIPT_PREUVE_PAGE,
            )
            .await?;
        let page = page
            .map(|value| rgaa_audit_rgesn::page::PageEvidence::depuis_json(&value))
            .transpose()
            .map_err(|error| McpFailure::execution(format!("preuve de page invalide : {error}")))?;
        (capture, page)
    };
    rgesn_report(input, &capture, page.as_ref())
}

fn rgesn_report(
    input: RgesnAuditInput,
    capture: &NetworkCapture,
    page: Option<&rgaa_audit_rgesn::page::PageEvidence>,
) -> Result<serde_json::Value, McpFailure> {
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
    let rapport = RapportRgesn::auditer_avec_config(
        Some(capture),
        page,
        config.as_ref(),
        declaration.as_ref(),
        &date,
        seuils.as_ref(),
        cle_signature.as_ref(),
    );
    let markdown = rendre(&rapport);
    let json = serde_json::to_value(&rapport)
        .map_err(|error| McpFailure::execution(format!("sérialisation du rapport : {error}")))?;
    let hash = rgaa_core::domain_observation_detail_sha256(&serde_json::json!({
        "capture": json["empreinte_capture"],
        "page": page,
        "config": config,
        "declaration": declaration,
    }));
    let controls = rgaa_audit_rgesn::controles().ok();
    let control_states = json["criteres"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|criterion| {
            let id = criterion["id"].as_str().unwrap_or_default();
            let control = controls
                .and_then(|controls| controls.controles.iter().find(|c| c.critere.to_string() == id));
            let automation = control
                .map(|c| format!("{:?}", c.automatisation).to_lowercase())
                .unwrap_or_else(|| "irreductible".into());
            let status = criterion["statut"].as_str().unwrap_or("needs_review");
            serde_json::json!({
                "id": id,
                "source": control.map(|c| c.source.as_str()).unwrap_or("unavailable"),
                "evidence_hash": hash,
                "completeness": if json["empreinte_capture"].is_null() || matches!(status, "needs_review" | "not_tested") { "unavailable" } else { "measured" },
                "automation_level": automation,
                "review_state": if matches!(status, "needs_review" | "fail") { "to_review" } else { "recorded" },
                "statut": criterion["statut"],
            })
        })
        .collect::<Vec<_>>();
    let mut value =
        serde_json::json!({ "rapport": json, "markdown": markdown, "controls": control_states });
    let run = input
        .audit_run
        .map(serde_json::from_value::<rgaa_core::AuditRun>)
        .transpose()
        .map_err(|error| McpFailure::invalid(format!("audit_run invalide : {error}")))?;
    if let Some(mut run) = run {
        if run.schema_version != rgaa_core::AUDIT_RUN_SCHEMA_VERSION
            || [
                run.run_id.as_str(),
                run.organization_id.as_str(),
                run.account_id.as_str(),
                run.asset_id.as_str(),
            ]
            .iter()
            .any(|value| value.trim().is_empty())
        {
            return Err(McpFailure::invalid(
                "audit_run doit avoir une version reconnue et des identifiants non vides",
            ));
        }
        let hash = value["rapport"]["empreinte_capture"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let payload = serde_json::json!({
            "rapport": value["rapport"],
            "controls": value["controls"],
        });
        let source = if input.capture_json.is_some() {
            "fixture_replay"
        } else if page.is_some() {
            "network_and_page_capture"
        } else {
            "network_capture"
        };
        run.captures.push(rgaa_core::AuditRunRecord {
            domain: "rgesn".into(),
            source: source.into(),
            completeness: if capture.requests.is_empty() {
                "incomplete"
            } else {
                "measured"
            }
            .into(),
            provenance: "obscura".into(),
            canonical_hash: hash.clone(),
            payload: None,
        });
        run.observations.push(rgaa_core::AuditRunRecord {
            domain: "rgesn".into(),
            source: source.into(),
            completeness: if capture.requests.is_empty() {
                "incomplete"
            } else {
                "measured"
            }
            .into(),
            provenance: "obscura".into(),
            canonical_hash: format!(
                "sha256:{}",
                rgaa_core::domain_observation_detail_sha256(&payload)
            ),
            payload: Some(payload),
        });
        let url = input
            .asset_url
            .as_deref()
            .unwrap_or(&run.asset_id)
            .to_owned();
        let mut provenance = rgaa_core::ObservationProvenance::for_record(
            &run,
            run.observations.last().expect("observation pushed above"),
            "RGESN",
            rgaa_core::rgesn::RgesnCatalog::version(),
            &url,
        );
        if capture.requests.is_empty() {
            provenance = provenance.with_gap(
                rgaa_core::ObservationStatus::NoEvidence,
                "capture réseau vide : aucune requête observée",
            );
        }
        run.provenance.push(provenance);
        value["audit_run"] = serde_json::to_value(run)
            .map_err(|error| McpFailure::execution(format!("sérialisation du run : {error}")))?;
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture_vide() -> RgesnAuditInput {
        RgesnAuditInput {
            capture_json: Some(r#"{"requests":[],"cookies":null}"#.to_owned()),
            asset_url: None,
            audit_run: None,
            declaration_yaml: None,
            config_json: None,
            date: Some("2026-12-17".to_owned()),
            seuils_toml: None,
            cle_signature_hex: None,
        }
    }

    fn audit_fixture(input: RgesnAuditInput) -> Result<serde_json::Value, McpFailure> {
        let capture: NetworkCapture = serde_json::from_str(input.capture_json.as_deref().unwrap())
            .map_err(|error| McpFailure::invalid(format!("capture JSON invalide : {error}")))?;
        rgesn_report(input, &capture, None)
    }

    fn run_fixture() -> rgaa_core::AuditRun {
        rgaa_core::AuditRun {
            schema_version: rgaa_core::AUDIT_RUN_SCHEMA_VERSION,
            run_id: "run-rgesn-fixture".into(),
            organization_id: "org-fixture".into(),
            account_id: "account-fixture".into(),
            asset_id: "asset-fixture".into(),
            source: rgaa_core::AuditRunSource::Import,
            created_at: "2026-12-19T00:00:00Z".into(),
            updated_at: "2026-12-19T00:00:00Z".into(),
            lifecycle: rgaa_core::AuditRunLifecycle::Running,
            captures: vec![],
            observations: vec![],
            evidence_bundles: vec![],
            review_decisions: vec![],
            remediation_references: vec![],
            provenance: vec![],
            report_fingerprint: None,
        }
    }

    #[tokio::test]
    async fn fixture_replay_attaches_deterministic_rgesn_to_account_scoped_run() {
        let mut input = capture_vide();
        input.audit_run = Some(serde_json::to_value(run_fixture()).unwrap());
        let bridge = crate::server::LazyObscuraBridge::new(
            rgaa_obscura::ObscuraBridge::with_binary_path("/missing".into()),
        );
        let first = rgesn_audit_run(input, &bridge)
            .await
            .expect("fixture audit");
        let mut input = capture_vide();
        input.audit_run = Some(serde_json::to_value(run_fixture()).unwrap());
        let second = rgesn_audit_run(input, &bridge)
            .await
            .expect("fixture replay");
        assert_eq!(first, second);
        assert_eq!(first["audit_run"]["account_id"], "account-fixture");
        // Capture vide : absence de preuve (et non non-applicabilité), avec son motif.
        let provenance = &first["audit_run"]["provenance"][0];
        assert_eq!(provenance["domain"], "rgesn");
        assert_eq!(provenance["referential"], "RGESN");
        assert_eq!(provenance["referential_version"], "2024");
        assert_eq!(provenance["account_id"], "account-fixture");
        assert_eq!(provenance["status"], "no_evidence");
        assert!(provenance["incompleteness_reason"]
            .as_str()
            .unwrap()
            .contains("capture réseau vide"));
        assert!(provenance.get("evidence_ref").is_none());
        assert_eq!(first["audit_run"]["captures"].as_array().unwrap().len(), 1);
        assert_eq!(
            first["audit_run"]["observations"].as_array().unwrap().len(),
            1
        );
        assert_eq!(
            first["audit_run"]["observations"][0]["payload"]["controls"]
                .as_array()
                .unwrap()
                .len(),
            78
        );
        let observation = &first["audit_run"]["observations"][0];
        assert_eq!(
            observation["canonical_hash"],
            format!(
                "sha256:{}",
                rgaa_core::domain_observation_detail_sha256(&observation["payload"])
            )
        );
        assert_eq!(first["controls"].as_array().unwrap().len(), 78);
        assert!(first["rapport"].get("score").is_none());
    }

    #[tokio::test]
    async fn automatic_capture_rejects_private_asset_urls_before_browser_start() {
        let mut input = capture_vide();
        input.capture_json = None;
        input.asset_url = Some("http://127.0.0.1/secret".into());
        let bridge = crate::server::LazyObscuraBridge::new(
            rgaa_obscura::ObscuraBridge::with_binary_path("/missing".into()),
        );
        assert!(rgesn_audit_run(input, &bridge).await.is_err());
    }

    #[tokio::test]
    async fn rejects_unknown_audit_run_schema_versions() {
        let mut run = run_fixture();
        run.schema_version += 1;
        let mut input = capture_vide();
        input.audit_run = Some(serde_json::to_value(run).unwrap());
        let bridge = crate::server::LazyObscuraBridge::new(
            rgaa_obscura::ObscuraBridge::with_binary_path("/missing".into()),
        );
        assert!(rgesn_audit_run(input, &bridge).await.is_err());
    }

    #[test]
    fn une_capture_vide_donne_78_statuts_sans_score() {
        let value = audit_fixture(capture_vide()).expect("audit valide");
        assert_eq!(
            value["rapport"]["criteres"].as_array().map(Vec::len),
            Some(78)
        );
        assert!(value["markdown"]
            .as_str()
            .is_some_and(|md| md.contains("Aucun score")));
        assert!(value["rapport"].get("score").is_none());
        assert_eq!(value["controls"].as_array().expect("controls").len(), 78);
        assert!(value["controls"][0].get("evidence_hash").is_some());
    }

    #[test]
    fn une_cle_hexadecimale_invalide_est_refusee() {
        let mut input = capture_vide();
        input.cle_signature_hex = Some("zz".to_owned());
        let erreur = audit_fixture(input).expect_err("clé invalide");
        assert!(format!("{erreur:?}").contains("hexadécimal"));
    }

    #[test]
    fn des_seuils_toml_invalides_sont_refuses() {
        let mut input = capture_vide();
        input.seuils_toml = Some("ceci n'est pas du toml [[[".to_owned());
        let erreur = audit_fixture(input).expect_err("seuils invalides");
        assert!(format!("{erreur:?}").contains("seuils"));
    }

    #[test]
    fn une_declaration_invalide_est_refusee() {
        let mut input = capture_vide();
        input.declaration_yaml =
            Some("version: 1\nreponses:\n  - exigence: '9.9/inventee'\n".to_owned());
        let erreur = audit_fixture(input).expect_err("exigence inconnue");
        assert!(format!("{erreur:?}").contains("déclaration invalide"));
    }
}
