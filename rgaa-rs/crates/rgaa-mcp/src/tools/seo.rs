//! Outils MCP du domaine SEO, AEO, GEO et schéma (`rgaa-seo`).
//!
//! `seo.evaluate` est pur : le même instantané donne le même rapport.
//! `seo.collect_performance` est le seul appel réseau ; il lit PSI et CrUX avec
//! la clé d'API d'agence et rend une section d'instantané à fusionner.

use rgaa_connecteurs::{Catalogue, CibleCrux, CleApi, ClientCle, Strategie, CATALOGUE, CLE_ENV};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use url::Url;

use crate::server::McpFailure;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvaluateSeoInput {
    /// Instantané figé : `date`, `site`, `pages`, `robots_txt`, `sitemaps`, `gsc`,
    /// `ga4`, `crux`, `psi`, `trends`, `seuils`. Voir `docs/seo/instantane.md`.
    pub snapshot: Value,
    /// Ne garder que ces familles (`tech`, `onpage`, `schema`, `aeo`, `geo`, `gsc`…).
    #[serde(default)]
    pub familles: Vec<String>,
    /// Ne garder que les résultats `non_conforme`, `a_revoir` ou `non_evalue`.
    #[serde(default)]
    pub ecarts_seulement: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CollectPerformanceInput {
    /// URL publique http(s) mesurée par PageSpeed Insights et CrUX.
    pub url: String,
}

/// Versioned SEO snapshot attached to a global audit run.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SeoSnapshotInput {
    pub snapshot: Value,
    /// Collection provenance, such as `local_fixture`, `psi_crux` or `authorized_import`.
    pub source: String,
    /// Period represented by imported provider data; use an explicit value for each snapshot.
    pub period: String,
    /// Global run identifiers and binding from the shared audit-run contract.
    pub run_id: String,
    pub organization_id: String,
    pub account_id: String,
    pub asset_id: String,
}

pub(crate) fn seo_list_controls() -> Result<Value, McpFailure> {
    serde_json::to_value(rgaa_seo::referentiel())
        .map_err(|e| McpFailure::execution(format!("référentiel SEO illisible : {e}")))
}

pub(crate) fn seo_evaluate(input: EvaluateSeoInput) -> Result<Value, McpFailure> {
    let octets = serde_json::to_vec(&input.snapshot)
        .map_err(|e| McpFailure::invalid(format!("instantané : {e}")))?;
    let instantane = rgaa_seo::lire(&octets).map_err(|e| McpFailure::invalid(e.to_string()))?;
    let mut rapport = rgaa_seo::evaluer(&instantane);
    if !input.familles.is_empty() || input.ecarts_seulement {
        let familles: std::collections::BTreeMap<&str, &str> = rgaa_seo::referentiel()
            .controles
            .iter()
            .map(|c| (c.id.as_str(), c.famille.as_str()))
            .collect();
        rapport.resultats.retain(|c| {
            let famille_ok = input.familles.is_empty()
                || familles
                    .get(c.controle.as_str())
                    .is_some_and(|f| input.familles.iter().any(|x| x == f));
            famille_ok && (!input.ecarts_seulement || c.verdict.demande_attention())
        });
    }
    serde_json::to_value(rapport).map_err(|e| McpFailure::execution(format!("rapport SEO : {e}")))
}

pub(crate) fn seo_snapshot(
    input: SeoSnapshotInput,
    imports: Vec<SeoImport>,
) -> Result<Value, McpFailure> {
    if input.source.trim().is_empty() || input.period.trim().is_empty() {
        return Err(McpFailure::invalid("source et period sont obligatoires"));
    }
    validate_seo_site(&input.snapshot)?;
    let mut snapshot_value = input.snapshot;
    for import in &imports {
        let section = match import.provider.as_str() {
            "search-console" => "gsc",
            "ga4" => "ga4",
            // The current evaluator has no Matomo field; keep this import in the run
            // provenance record without presenting it as GA4 input.
            "matomo" => continue,
            "psi" => "psi",
            "crux" => "crux",
            _ => return Err(McpFailure::invalid("fournisseur SEO inconnu")),
        };
        let object = snapshot_value
            .as_object_mut()
            .ok_or_else(|| McpFailure::invalid("instantané SEO attendu comme objet"))?;
        object.insert(section.into(), import.data.clone());
    }
    let snapshot_bytes = serde_json::to_vec(&snapshot_value)
        .map_err(|e| McpFailure::invalid(format!("instantané : {e}")))?;
    let instantane =
        rgaa_seo::lire(&snapshot_bytes).map_err(|e| McpFailure::invalid(e.to_string()))?;
    let rapport = rgaa_seo::evaluer(&instantane);
    let hash = rapport.empreinte_instantane.clone();
    let sections = ["gsc", "ga4", "psi", "crux", "matomo"]
        .into_iter()
        .map(|section| {
            let present = match section {
                "gsc" => instantane.gsc.is_some(),
                "ga4" => instantane.ga4.is_some(),
                "matomo" => imports.iter().any(|item| item.provider == "matomo"),
                "psi" => !instantane.psi.is_empty(),
                "crux" => !instantane.crux.is_empty(),
                _ => false,
            };
            (section, if present { "present" } else { "absent" })
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut run = rgaa_core::AuditRun {
        schema_version: rgaa_core::AUDIT_RUN_SCHEMA_VERSION,
        run_id: input.run_id,
        organization_id: input.organization_id,
        account_id: input.account_id,
        asset_id: input.asset_id,
        source: rgaa_core::AuditRunSource::Import,
        created_at: instantane.date.to_string(),
        updated_at: instantane.date.to_string(),
        lifecycle: rgaa_core::AuditRunLifecycle::Completed,
        captures: vec![],
        observations: vec![],
        evidence_bundles: vec![],
        review_decisions: vec![],
        remediation_references: vec![],
        report_fingerprint: None,
    };
    attach_imports(&mut run, imports)?;
    let record = rgaa_core::AuditRunRecord {
        domain: "seo".into(),
        source: input.source.clone(),
        completeness: if sections.values().all(|state| *state == "present") {
            "complete".into()
        } else {
            "incomplete".into()
        },
        provenance: format!("period={}; source={}", input.period, input.source),
        canonical_hash: format!("sha256:{hash}"),
        payload: Some(serde_json::json!({
            "schema_version": 1,
            "snapshot": instantane,
            "sections": sections,
            "report": rapport,
        })),
    };
    run.observations.push(record);
    run.report_fingerprint = Some(format!("sha256:{hash}"));
    run.validate_binding(&run.organization_id, &run.account_id, &run.asset_id)
        .map_err(|e| McpFailure::invalid(e.to_string()))?;
    let canonical_run = run.canonical_json();
    Ok(serde_json::json!({"run": run, "canonical_run": canonical_run}))
}

pub(crate) fn validate_seo_site(snapshot: &Value) -> Result<(), McpFailure> {
    let site = snapshot
        .get("site")
        .and_then(Value::as_str)
        .ok_or_else(|| McpFailure::invalid("instantané SEO sans URL de site"))?;
    if !rgaa_spider::public_http_url(site) {
        return Err(McpFailure::invalid(
            "site : http(s) public, sans identifiants ni adresse privée",
        ));
    }
    Ok(())
}

/// A provenance-bearing provider import supplied by the account connector layer.
#[derive(Debug, Clone)]
pub struct SeoImport {
    pub account_id: String,
    pub provider: String,
    pub external_identifier: String,
    pub scope: String,
    pub period: String,
    pub collected_at: String,
    pub authorization_reference: String,
    pub evidence_hash: String,
    pub data: Value,
}

/// Read-only provider boundary, kept stub-able until agency connector wiring is available.
pub trait SeoImportProvider: Send + Sync {
    fn import<'a>(
        &'a self,
        account_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<SeoImport>, String>> + Send + 'a>,
    >;
}

impl SeoImportProvider for NoSeoImports {
    fn import<'a>(
        &'a self,
        _account_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<SeoImport>, String>> + Send + 'a>,
    > {
        Box::pin(async { Ok(Vec::new()) })
    }
}

#[derive(Debug, Default)]
pub struct NoSeoImports;

pub(crate) fn attach_imports(
    run: &mut rgaa_core::AuditRun,
    imports: Vec<SeoImport>,
) -> Result<(), McpFailure> {
    for import in imports {
        if import.account_id != run.account_id {
            return Err(McpFailure::invalid("import SEO d'un autre compte"));
        }
        if import.external_identifier.trim().is_empty()
            || import.scope.trim().is_empty()
            || import.period.trim().is_empty()
            || import.collected_at.trim().is_empty()
            || import.authorization_reference.trim().is_empty()
            || !import.evidence_hash.starts_with("sha256:")
        {
            return Err(McpFailure::invalid("provenance de l'import SEO invalide"));
        }
        let source = match import.provider.as_str() {
            "search-console" => "gsc",
            "ga4" | "matomo" => import.provider.as_str(),
            _ => return Err(McpFailure::invalid("fournisseur SEO inconnu")),
        };
        run.observations.push(rgaa_core::AuditRunRecord {
            domain: "seo".into(),
            source: source.into(),
            completeness: "complete".into(),
            provenance: format!(
                "external_id={}; scope={}; authorization={}; period={}; collected_at={}",
                import.external_identifier,
                import.scope,
                import.authorization_reference,
                import.period,
                import.collected_at
            ),
            canonical_hash: import.evidence_hash,
            payload: Some(import.data),
        });
    }
    Ok(())
}

pub(crate) async fn seo_collect_performance(
    input: CollectPerformanceInput,
) -> Result<Value, McpFailure> {
    let url = Url::parse(&input.url).map_err(|_| McpFailure::invalid("url illisible"))?;
    if !rgaa_spider::public_http_url(url.as_str()) {
        return Err(McpFailure::invalid(
            "url : http(s) publique, sans identifiants ni adresse privée",
        ));
    }
    let (cle, _) = CleApi::charger().ok_or_else(|| {
        McpFailure::policy(format!(
            "clé d'API Google absente : credential systemd `google_api_key`, variable `{CLE_ENV}` ou `rgaa seo cle`"
        ))
    })?;
    let catalogue =
        Catalogue::charger(CATALOGUE).map_err(|e| McpFailure::execution(e.to_string()))?;
    let client =
        ClientCle::new(&catalogue, cle).map_err(|e| McpFailure::execution(e.to_string()))?;
    collecter_performance(&client, &url)
        .await
        .map_err(|e| McpFailure::execution(format!("collecte PSI/CrUX : {e}")))
}

/// PSI mobile et desktop, CrUX par URL puis par origine.
pub async fn collecter_performance(
    client: &ClientCle,
    url: &Url,
) -> Result<Value, rgaa_connecteurs::Erreur> {
    // L'URL part chez Google : ni hôte privé ou réservé, ni identifiants, ni fragment.
    if !rgaa_spider::public_http_url(url.as_str()) {
        return Err(rgaa_connecteurs::Erreur::Demande(
            "url : http(s) publique, sans identifiants ni adresse privée",
        ));
    }
    let mut url = url.clone();
    url.set_fragment(None);
    let url = &url;
    let mut psi = Vec::new();
    for strategie in [Strategie::Mobile, Strategie::Desktop] {
        let brut = client.pagespeed(url, strategie).await?;
        psi.push(rgaa_seo::depuis_google::psi(
            url.as_str(),
            strategie.as_str(),
            &brut,
        ));
    }
    let mut crux = Vec::new();
    let mut absents = Vec::new();
    let origine = url.origin().ascii_serialization();
    for (cible, niveau, nom) in [
        (CibleCrux::Url(url.clone()), "url", url.to_string()),
        (CibleCrux::Origine(url.clone()), "origin", origine),
    ] {
        match client.crux(&cible).await? {
            Some(brut) => crux.push(rgaa_seo::depuis_google::crux(&nom, niveau, &brut)),
            None => absents.push(nom),
        }
    }
    Ok(json!({ "psi": psi, "crux": crux, "crux_absents": absents }))
}
