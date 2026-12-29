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
use crate::tools::seo::{AssetKind, AssetRecord, SeoImportProvider, SeoRunBinding};

#[derive(Debug, Clone, Deserialize, JsonSchema)]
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

/// What trusted storage says about the run a caller wants to attach evidence to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrustedRun {
    binding: SeoRunBinding,
    /// The registered asset of the run, looked up within the run's own organization and account.
    asset: Option<AssetRecord>,
}

/// Resolves, from trusted storage, the run (and its asset) the caller wants to attach evidence
/// to. The request's own identifiers are never believed: they are only compared with what
/// storage answers, and the asset is looked up under the *stored* organization and account.
pub(crate) async fn trusted_binding(
    input: &RgesnAuditInput,
    provider: &dyn SeoImportProvider,
) -> Result<Option<TrustedRun>, McpFailure> {
    let Some(run_id) = input
        .audit_run
        .as_ref()
        .and_then(|run| run["run_id"].as_str())
    else {
        return Ok(None);
    };
    let storage = |e: String| McpFailure::execution(format!("liaison audit run : {e}"));
    let Some(binding) = provider.resolve_binding(run_id).await.map_err(storage)? else {
        return Ok(None);
    };
    let asset = provider
        .resolve_asset(
            &binding.organization_id,
            &binding.account_id,
            &binding.asset_id,
        )
        .await
        .map_err(storage)?;
    Ok(Some(TrustedRun { binding, asset }))
}

/// Whether the registered `asset` covers the measured URL.
/// - `url`: same origin (scheme, host, port) and a path at or under the registered path, on a
///   segment boundary (`/blog` covers `/blog/a`, not `/blogger`);
/// - `domaine`: the host (`hote`, else `valeur`) or one of its subdomains (suffix after a dot);
/// - `depot`: never, a repository is not measured through a URL.
fn asset_covers(asset: &AssetRecord, measured: &reqwest::Url) -> bool {
    let Some(measured_host) = measured.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    match asset.kind {
        AssetKind::Url => {
            let Ok(registered) = reqwest::Url::parse(&asset.valeur) else {
                return false;
            };
            let base = registered.path().trim_end_matches('/');
            registered.scheme() == measured.scheme()
                && registered
                    .host_str()
                    .is_some_and(|host| host.eq_ignore_ascii_case(&measured_host))
                && registered.port_or_known_default() == measured.port_or_known_default()
                && (measured.path() == base
                    || measured
                        .path()
                        .strip_prefix(base)
                        .is_some_and(|rest| rest.starts_with('/')))
        }
        AssetKind::Domaine => {
            let host = asset
                .hote
                .as_deref()
                .unwrap_or(&asset.valeur)
                .trim_end_matches('.')
                .to_ascii_lowercase();
            !host.is_empty()
                && (measured_host == host
                    || measured_host
                        .strip_suffix(&host)
                        .is_some_and(|prefix| prefix.ends_with('.')))
        }
        AssetKind::Depot => false,
    }
}

/// The run a caller supplies is only attached when it is exactly the one `trusted` (resolved from
/// storage) names for this caller, and when the URL being measured belongs to the run's asset.
fn validated_run(
    input: &RgesnAuditInput,
    trusted: Option<&TrustedRun>,
) -> Result<Option<rgaa_core::AuditRun>, McpFailure> {
    let Some(run) = input.audit_run.clone() else {
        return Ok(None);
    };
    let run = serde_json::from_value::<rgaa_core::AuditRun>(run)
        .map_err(|error| McpFailure::invalid(format!("audit_run invalide : {error}")))?;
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
    let trusted =
        trusted.ok_or_else(|| McpFailure::invalid("liaison de l'audit run non résolue"))?;
    let binding = &trusted.binding;
    // validate_binding also refuses a provenance entry bound to another account (#1043).
    if run.run_id != binding.run_id
        || run
            .validate_binding(
                &binding.organization_id,
                &binding.account_id,
                &binding.asset_id,
            )
            .is_err()
    {
        return Err(McpFailure::invalid("liaison de l'audit run non autorisée"));
    }
    let measured = input
        .asset_url
        .as_deref()
        .map(reqwest::Url::parse)
        .transpose()
        .map_err(|error| McpFailure::invalid(format!("asset_url invalide : {error}")))?;
    match (&trusted.asset, measured) {
        (Some(asset), Some(measured)) => {
            if !asset_covers(asset, &measured) {
                return Err(McpFailure::invalid(if asset.kind == AssetKind::Depot {
                    "un actif de type dépôt ne se mesure pas par URL"
                } else {
                    "asset_url n'appartient pas à l'actif du run"
                }));
            }
        }
        (Some(_), None) => {}
        // Historical runs name their asset by its URL: nothing is registered, so only the host
        // of the measured URL is compared with it. Any other identifier must be a registered
        // asset of this account; an unknown or foreign one is refused without saying which.
        (None, measured) => {
            let Some(asset_url) = reqwest::Url::parse(&run.asset_id)
                .ok()
                .filter(|url| matches!(url.scheme(), "http" | "https"))
            else {
                return Err(McpFailure::invalid("liaison de l'audit run non autorisée"));
            };
            if let Some(measured) = measured {
                if !asset_url
                    .host_str()
                    .zip(measured.host_str())
                    .is_some_and(|(a, m)| a.eq_ignore_ascii_case(m))
                {
                    return Err(McpFailure::invalid(
                        "asset_url n'appartient pas à l'actif du run",
                    ));
                }
            }
        }
    }
    Ok(Some(run))
}

/// A capture is evidence only if nothing in it ended on a non-public address: the browser guards
/// its own destinations, and this is the second, browser-independent check on what it reports.
async fn guard_public_capture(
    capture: &mut NetworkCapture,
    page: Option<&rgaa_audit_rgesn::page::PageEvidence>,
) -> Result<(), McpFailure> {
    rgaa_orchestrator::egress::retain_public_requests(capture)
        .await
        .map_err(|error| McpFailure::policy(error.to_string()))?;
    if let Some(final_url) = page.and_then(|page| page.url.as_deref()) {
        if !rgaa_orchestrator::egress::final_url_is_public(final_url).await {
            return Err(McpFailure::policy("browser ended on a non-public page"));
        }
    }
    Ok(())
}

pub(crate) async fn rgesn_audit_run(
    input: RgesnAuditInput,
    bridge: &crate::server::LazyObscuraBridge,
    trusted: Option<TrustedRun>,
) -> Result<serde_json::Value, McpFailure> {
    // Before any browser starts: a run that is not the caller's costs nothing.
    let run = validated_run(&input, trusted.as_ref())?;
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
        rgaa_orchestrator::egress::validate_audit_url(url)
            .await
            .map_err(|error| McpFailure::policy(error.to_string()))?;
        let host_is_public = |host: &str| rgaa_spider::public_http_url(&format!("https://{host}/"));
        let (mut capture, page) = bridge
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
        guard_public_capture(&mut capture, page.as_ref()).await?;
        (capture, page)
    };
    rgesn_report(input, run, &capture, page.as_ref())
}

fn rgesn_report(
    input: RgesnAuditInput,
    run: Option<rgaa_core::AuditRun>,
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
    // What each control consumed, by the nature of its requirements: a control that only reads
    // the declaration must not change hash because the page did, and the other way round.
    let evidence = EvidenceInputs {
        capture: &json["empreinte_capture"],
        page,
        seuils_toml: input.seuils_toml.as_deref(),
        config: config.as_ref(),
        declaration: declaration.as_ref(),
        date: &date,
    };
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
                "evidence_hash": evidence.control_hash(criterion),
                "completeness": if json["empreinte_capture"].is_null() || matches!(status, "needs_review" | "not_tested") { "unavailable" } else { "measured" },
                "automation_level": automation,
                "review_state": if matches!(status, "needs_review" | "fail") { "to_review" } else { "recorded" },
                "statut": criterion["statut"],
            })
        })
        .collect::<Vec<_>>();
    let mut value =
        serde_json::json!({ "rapport": json, "markdown": markdown, "controls": control_states });
    if let Some(mut run) = run {
        // The measured asset is part of what is hashed: the same capture bytes attached to
        // another asset, account or run are not the same evidence.
        let binding = serde_json::json!({
            "run_id": run.run_id,
            "organization_id": run.organization_id,
            "account_id": run.account_id,
            "asset_id": run.asset_id,
            "asset_url": input.asset_url,
        });
        let capture_hash = format!(
            "sha256:{}",
            rgaa_core::domain_observation_detail_sha256(&serde_json::json!({
                "binding": binding,
                "capture": value["rapport"]["empreinte_capture"],
                "page": page,
            }))
        );
        let payload = serde_json::json!({
            "binding": binding,
            "rapport": value["rapport"],
            "controls": value["controls"],
        });
        let (source, provenance) = if input.capture_json.is_some() {
            // Supplied by the caller, never measured by this server.
            ("fixture_replay", "fixture")
        } else if page.is_some() {
            ("network_and_page_capture", "obscura")
        } else {
            ("network_capture", "obscura")
        };
        let completeness = if capture.requests.is_empty() {
            "incomplete"
        } else {
            "measured"
        };
        run.captures.push(rgaa_core::AuditRunRecord {
            domain: "rgesn".into(),
            source: source.into(),
            completeness: completeness.into(),
            provenance: provenance.into(),
            canonical_hash: capture_hash,
            payload: None,
        });
        run.observations.push(rgaa_core::AuditRunRecord {
            domain: "rgesn".into(),
            source: source.into(),
            completeness: completeness.into(),
            provenance: provenance.into(),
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

/// Everything an audit can consume; [`Self::control_hash`] keeps only what one criterion read.
struct EvidenceInputs<'a> {
    capture: &'a serde_json::Value,
    page: Option<&'a rgaa_audit_rgesn::page::PageEvidence>,
    seuils_toml: Option<&'a str>,
    config: Option<&'a rgaa_config_collector::ConfigEvidence>,
    declaration: Option<&'a Declaration>,
    date: &'a str,
}

impl EvidenceInputs<'_> {
    /// SHA-256 of the canonical payload one criterion consumed, by the nature of its requirements
    /// (`mesure`: capture, page, thresholds; `configuration`; `declaration`: declaration and the
    /// evaluation date its validity was compared with). Without any requirement it read the
    /// measurement.
    fn control_hash(&self, criterion: &serde_json::Value) -> String {
        let natures = criterion["exigences"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|exigence| exigence["nature"].as_str())
            .collect::<std::collections::BTreeSet<_>>();
        let reads =
            |nature: &str| natures.contains(nature) || natures.is_empty() && nature == "mesure";
        let mut payload = serde_json::Map::new();
        payload.insert("critere".into(), criterion["id"].clone());
        if reads("mesure") {
            payload.insert(
                "mesure".into(),
                serde_json::json!({
                    "capture": self.capture,
                    "page": self.page,
                    "seuils_toml": self.seuils_toml,
                }),
            );
        }
        if reads("configuration") {
            payload.insert("configuration".into(), serde_json::json!(self.config));
        }
        if reads("declaration") {
            payload.insert(
                "declaration".into(),
                serde_json::json!({ "declaration": self.declaration, "date": self.date }),
            );
        }
        rgaa_core::domain_observation_detail_sha256(&serde_json::Value::Object(payload))
    }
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
        rgesn_report(input, None, &capture, None)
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

    fn binding_fixture() -> SeoRunBinding {
        SeoRunBinding {
            run_id: "run-rgesn-fixture".into(),
            organization_id: "org-fixture".into(),
            account_id: "account-fixture".into(),
            asset_id: "asset-fixture".into(),
        }
    }

    fn asset(kind: AssetKind, valeur: &str, hote: Option<&str>) -> AssetRecord {
        AssetRecord {
            kind,
            valeur: valeur.into(),
            hote: hote.map(Into::into),
        }
    }

    fn trusted(asset: Option<AssetRecord>) -> TrustedRun {
        TrustedRun {
            binding: binding_fixture(),
            asset,
        }
    }

    /// The fixture run's asset as storage registers it for its own account.
    fn registered() -> TrustedRun {
        trusted(Some(asset(AssetKind::Domaine, "example.org", None)))
    }

    fn measure(asset: AssetRecord, url: &str) -> Result<Option<rgaa_core::AuditRun>, McpFailure> {
        let mut input = input_with_run(&run_fixture());
        input.capture_json = None;
        input.asset_url = Some(url.into());
        validated_run(&input, Some(&trusted(Some(asset))))
    }

    fn unreachable_bridge() -> crate::server::LazyObscuraBridge {
        crate::server::LazyObscuraBridge::new(rgaa_obscura::ObscuraBridge::with_binary_path(
            "/missing".into(),
        ))
    }

    fn input_with_run(run: &rgaa_core::AuditRun) -> RgesnAuditInput {
        let mut input = capture_vide();
        input.audit_run = Some(serde_json::to_value(run).unwrap());
        input
    }

    #[tokio::test]
    async fn a_run_without_a_trusted_binding_is_refused() {
        let input = input_with_run(&run_fixture());
        let error = rgesn_audit_run(input, &unreachable_bridge(), None)
            .await
            .expect_err("no binding resolved");
        assert!(format!("{error:?}").contains("non résolue"));
    }

    #[tokio::test]
    async fn a_run_of_another_caller_is_refused_for_each_identifier() {
        for tamper in [
            |run: &mut rgaa_core::AuditRun| run.run_id = "run-b".into(),
            |run: &mut rgaa_core::AuditRun| run.organization_id = "org-b".into(),
            |run: &mut rgaa_core::AuditRun| run.account_id = "account-b".into(),
            |run: &mut rgaa_core::AuditRun| run.asset_id = "asset-b".into(),
        ] {
            let mut run = run_fixture();
            tamper(&mut run);
            let error = rgesn_audit_run(
                input_with_run(&run),
                &unreachable_bridge(),
                Some(registered()),
            )
            .await
            .expect_err("binding mismatch");
            assert!(format!("{error:?}").contains("non autorisée"));
        }
    }

    #[tokio::test]
    async fn a_historical_url_asset_id_is_compared_by_host() {
        // No registered row: the run names its asset by URL, as runs did before `actifs`.
        let mut run = run_fixture();
        run.asset_id = "https://example.org/".into();
        let mut binding = binding_fixture();
        binding.asset_id = run.asset_id.clone();
        let historical = TrustedRun {
            binding,
            asset: None,
        };
        let mut input = input_with_run(&run);
        input.capture_json = None;
        input.asset_url = Some("https://1.1.1.1/".into());
        let error = rgesn_audit_run(
            input.clone(),
            &unreachable_bridge(),
            Some(historical.clone()),
        )
        .await
        .expect_err("foreign host");
        assert!(format!("{error:?}").contains("actif du run"));
        input.asset_url = Some("https://EXAMPLE.org/page".into());
        assert!(validated_run(&input, Some(&historical)).unwrap().is_some());
    }

    #[test]
    fn an_unregistered_opaque_asset_id_is_refused() {
        let input = input_with_run(&run_fixture());
        let error = validated_run(&input, Some(&trusted(None))).expect_err("unknown asset");
        assert!(format!("{error:?}").contains("non autorisée"));
    }

    #[test]
    fn a_url_asset_covers_its_origin_and_path_only() {
        let registered = || asset(AssetKind::Url, "https://example.org/blog/", None);
        for url in [
            "https://example.org/blog",
            "https://example.org/blog/",
            "https://example.org/blog/a/b?x=1",
            "https://EXAMPLE.org:443/blog/a",
        ] {
            assert!(measure(registered(), url).is_ok(), "{url}");
        }
        for url in [
            "http://example.org/blog/a",
            "https://example.org:8443/blog/a",
            "https://www.example.org/blog/a",
            "https://example.org/",
            "https://example.org/blogger",
        ] {
            assert!(measure(registered(), url).is_err(), "{url}");
        }
        // A registered root covers the whole origin.
        let root = asset(AssetKind::Url, "https://example.org", None);
        assert!(measure(root, "https://example.org/any/page").is_ok());
    }

    #[test]
    fn a_domain_asset_covers_the_host_and_its_subdomains_only() {
        let by_host = || asset(AssetKind::Domaine, "ignored.test", Some("Example.org"));
        for url in [
            "https://example.org/",
            "http://www.example.org/x",
            "https://a.b.example.org/",
        ] {
            assert!(measure(by_host(), url).is_ok(), "{url}");
        }
        for url in [
            "https://evilexample.org/",
            "https://example.org.evil.test/",
            "https://org/",
        ] {
            assert!(measure(by_host(), url).is_err(), "{url}");
        }
        // Without `hote`, `valeur` is the domain.
        let by_value = asset(AssetKind::Domaine, "example.org", None);
        assert!(measure(by_value, "https://www.example.org/").is_ok());
    }

    #[test]
    fn a_repository_asset_is_refused_for_a_url_capture() {
        let depot = asset(AssetKind::Depot, "https://git.example.org/team/repo", None);
        let error = measure(depot.clone(), "https://git.example.org/team/repo").expect_err("depot");
        assert!(format!("{error:?}").contains("dépôt"));
        // Replaying a fixture measures no URL: the registered asset is enough.
        let input = input_with_run(&run_fixture());
        assert!(validated_run(&input, Some(&trusted(Some(depot)))).is_ok());
    }

    /// Storage with one run and its registered assets, each owned by an account.
    struct Resolver {
        binding: Option<SeoRunBinding>,
        /// `(organization, account, asset id, row)`
        assets: Vec<(&'static str, &'static str, &'static str, AssetRecord)>,
    }

    impl SeoImportProvider for Resolver {
        fn resolve_binding<'a>(
            &'a self,
            run_id: &'a str,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<Option<SeoRunBinding>, String>> + Send + 'a,
            >,
        > {
            Box::pin(async move {
                Ok(self
                    .binding
                    .clone()
                    .filter(|binding| binding.run_id == run_id))
            })
        }

        fn resolve_asset<'a>(
            &'a self,
            organization_id: &'a str,
            account_id: &'a str,
            asset_id: &'a str,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<Option<AssetRecord>, String>> + Send + 'a>,
        > {
            Box::pin(async move {
                Ok(self
                    .assets
                    .iter()
                    .find(|(org, account, id, _)| {
                        *org == organization_id && *account == account_id && *id == asset_id
                    })
                    .map(|(_, _, _, row)| row.clone()))
            })
        }

        fn import<'a>(
            &'a self,
            _account_id: &'a str,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<Vec<crate::tools::seo::SeoImport>, String>>
                    + Send
                    + 'a,
            >,
        > {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    fn row() -> AssetRecord {
        asset(AssetKind::Domaine, "example.org", None)
    }

    #[tokio::test]
    async fn the_binding_and_asset_come_from_storage_scoped_to_the_account() {
        let input = input_with_run(&run_fixture());
        let known = Resolver {
            binding: Some(binding_fixture()),
            assets: vec![("org-fixture", "account-fixture", "asset-fixture", row())],
        };
        assert_eq!(
            trusted_binding(&input, &known).await.unwrap(),
            Some(registered())
        );
        let unknown = Resolver {
            binding: None,
            assets: vec![],
        };
        assert_eq!(trusted_binding(&input, &unknown).await.unwrap(), None);
        assert_eq!(
            trusted_binding(&capture_vide(), &known).await.unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn an_asset_of_another_account_is_refused_like_an_unknown_one() {
        let input = input_with_run(&run_fixture());
        let message = |provider: Resolver| {
            let input = input.clone();
            async move {
                let trusted = trusted_binding(&input, &provider).await.unwrap();
                format!("{:?}", validated_run(&input, trusted.as_ref()).unwrap_err())
            }
        };
        // The same asset id registered under another account (or another organization).
        let foreign_account = Resolver {
            binding: Some(binding_fixture()),
            assets: vec![("org-fixture", "account-other", "asset-fixture", row())],
        };
        let foreign_org = Resolver {
            binding: Some(binding_fixture()),
            assets: vec![("org-other", "account-fixture", "asset-fixture", row())],
        };
        let unknown = Resolver {
            binding: Some(binding_fixture()),
            assets: vec![],
        };
        let expected = message(unknown).await;
        assert!(expected.contains("non autorisée"));
        assert_eq!(message(foreign_account).await, expected);
        assert_eq!(message(foreign_org).await, expected);
    }

    #[test]
    fn each_control_hashes_only_the_evidence_it_consumed() {
        let hash = |value: &serde_json::Value, id: &str| {
            value["controls"]
                .as_array()
                .unwrap()
                .iter()
                .find(|control| control["id"] == id)
                .unwrap()["evidence_hash"]
                .clone()
        };
        let first = audit_fixture(capture_vide()).unwrap();
        let mut later = capture_vide();
        later.date = Some("2027-01-02".into());
        let later = audit_fixture(later).unwrap();
        // 1.3 is a declaration criterion: its validity was compared with the date.
        assert_ne!(hash(&first, "rgesn:1.3"), hash(&later, "rgesn:1.3"));
        // 6.3 is a measure: the date is not part of what it read.
        assert_eq!(hash(&first, "rgesn:6.3"), hash(&later, "rgesn:6.3"));
        assert_ne!(hash(&first, "rgesn:1.3"), hash(&first, "rgesn:6.3"));
    }

    #[tokio::test]
    async fn a_capture_that_ended_on_a_private_address_is_not_evidence() {
        let mut capture = NetworkCapture::default();
        let page = rgaa_audit_rgesn::page::PageEvidence {
            url: Some("http://169.254.169.254/latest/meta-data/".into()),
            ..Default::default()
        };
        assert!(guard_public_capture(&mut capture, Some(&page))
            .await
            .is_err());
        let public = rgaa_audit_rgesn::page::PageEvidence {
            url: Some("https://1.1.1.1/".into()),
            ..Default::default()
        };
        assert!(guard_public_capture(&mut capture, Some(&public))
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn fixture_replay_attaches_deterministic_rgesn_to_account_scoped_run() {
        let mut input = capture_vide();
        input.audit_run = Some(serde_json::to_value(run_fixture()).unwrap());
        let bridge = crate::server::LazyObscuraBridge::new(
            rgaa_obscura::ObscuraBridge::with_binary_path("/missing".into()),
        );
        let first = rgesn_audit_run(input, &bridge, Some(registered()))
            .await
            .expect("fixture audit");
        let mut input = capture_vide();
        input.audit_run = Some(serde_json::to_value(run_fixture()).unwrap());
        let second = rgesn_audit_run(input, &bridge, Some(registered()))
            .await
            .expect("fixture replay");
        assert_eq!(first, second);
        let mut foreign = first["audit_run"].clone();
        foreign["provenance"][0]["account_id"] = serde_json::json!("other-account");
        let mut replay = capture_vide();
        replay.audit_run = Some(foreign);
        let error = rgesn_audit_run(replay, &bridge, Some(registered()))
            .await
            .expect_err("foreign observation in a trusted run");
        assert!(format!("{error:?}").contains("non autorisée"));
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
        // A caller-supplied fixture is never recorded as something the browser measured.
        assert_eq!(
            first["audit_run"]["observations"][0]["provenance"],
            "fixture"
        );
        assert_eq!(
            first["audit_run"]["observations"][0]["payload"]["binding"]["account_id"],
            "account-fixture"
        );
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
        assert!(rgesn_audit_run(input, &bridge, None).await.is_err());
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
        assert!(rgesn_audit_run(input, &bridge, None).await.is_err());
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
