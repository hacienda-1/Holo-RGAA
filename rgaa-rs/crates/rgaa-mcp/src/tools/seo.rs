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
