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

/// Binding resolved from trusted global-run state, never copied from a tool request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeoRunBinding {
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
    binding: SeoRunBinding,
    imports: Vec<SeoImport>,
) -> Result<Value, McpFailure> {
    if input.source.trim().is_empty() || input.period.trim().is_empty() {
        return Err(McpFailure::invalid("source et period sont obligatoires"));
    }
    validate_seo_site(&input.snapshot)?;
    let mut snapshot_value = input.snapshot;
    let mut imports = imports;
    imports.sort_by(|a, b| {
        (
            &a.provider,
            &a.period,
            &a.scope,
            &a.external_identifier,
            &a.evidence_hash,
            a.data.to_string(),
            &a.collected_at,
            &a.authorization_reference,
        )
            .cmp(&(
                &b.provider,
                &b.period,
                &b.scope,
                &b.external_identifier,
                &b.evidence_hash,
                b.data.to_string(),
                &b.collected_at,
                &b.authorization_reference,
            ))
    });
    let mut sections_seen = std::collections::BTreeSet::new();
    for import in &mut imports {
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
        // Les mesures figées se calculent sur les requêtes en clair : la copie stockée est hachée,
        // celle qui rejoint l'instantané ne l'est qu'après ce calcul.
        let clair = import.data.clone();
        anonymize_search_queries(&mut import.data);
        let key = (section, import.scope.clone(), import.period.clone());
        if !sections_seen.insert(key) && !matches!(section, "psi" | "crux") {
            return Err(McpFailure::invalid(
                "imports SEO ambigus pour une même période et portée",
            ));
        }
        let object = snapshot_value
            .as_object_mut()
            .ok_or_else(|| McpFailure::invalid("instantané SEO attendu comme objet"))?;
        if matches!(section, "psi" | "crux") {
            let values = object
                .entry(section)
                .or_insert_with(|| Value::Array(Vec::new()));
            let existing = values.as_array_mut().ok_or_else(|| {
                McpFailure::invalid(format!("section {section} attendue comme tableau"))
            })?;
            let mut data = clair;
            let incoming = data.as_array_mut().ok_or_else(|| {
                McpFailure::invalid(format!("section {section} attendue comme tableau"))
            })?;
            existing.append(incoming);
            existing.sort_by_key(Value::to_string);
        } else if let Some(existing) = object.get(section) {
            let mut existing =
                serde_json::to_value(existing).map_err(|e| McpFailure::invalid(e.to_string()))?;
            anonymize_search_queries(&mut existing);
            if existing != import.data {
                return Err(McpFailure::invalid(format!(
                    "imports SEO {section} incompatibles"
                )));
            }
        } else {
            object.insert(section.into(), clair);
        }
    }
    freeze_query_measures(&mut snapshot_value)?;
    anonymize_search_queries(&mut snapshot_value);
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
        run_id: binding.run_id,
        organization_id: binding.organization_id,
        account_id: binding.account_id,
        asset_id: binding.asset_id,
        source: rgaa_core::AuditRunSource::Import,
        created_at: instantane.date.to_string(),
        updated_at: instantane.date.to_string(),
        lifecycle: rgaa_core::AuditRunLifecycle::Completed,
        captures: vec![],
        observations: vec![],
        evidence_bundles: vec![],
        review_decisions: vec![],
        remediation_references: vec![],
        provenance: vec![],
        report_fingerprint: None,
    };
    attach_imports(&mut run, imports, rapport.version_referentiel)?;
    let record = rgaa_core::AuditRunRecord {
        domain: "seo".into(),
        source: input.source.clone(),
        completeness: if ["gsc", "ga4", "psi", "crux"]
            .iter()
            .all(|section| sections.get(section) == Some(&"present"))
        {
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
    let missing: Vec<_> = ["gsc", "ga4", "psi", "crux"]
        .into_iter()
        .filter(|section| sections.get(section) != Some(&"present"))
        .collect();
    run.provenance
        .push(seo_provenance(&run, rapport.version_referentiel, &missing));
    run.report_fingerprint = Some(format!("sha256:{hash}"));
    let canonical_run = run.canonical_json();
    Ok(serde_json::json!({"run": run, "canonical_run": canonical_run}))
}

/// Provenance contract of the SEO snapshot observation (the last one pushed on `run`).
pub(crate) fn seo_provenance(
    run: &rgaa_core::AuditRun,
    version_referentiel: u32,
    missing_sections: &[&str],
) -> rgaa_core::ObservationProvenance {
    let record = run.observations.last().expect("snapshot observation");
    let provenance = rgaa_core::ObservationProvenance::for_record(
        run,
        record,
        "SEO",
        version_referentiel.to_string(),
        &run.asset_id,
    );
    if missing_sections.is_empty() {
        provenance
    } else {
        provenance.with_gap(
            rgaa_core::ObservationStatus::Incomplete,
            format!("sections absentes : {}", missing_sections.join(", ")),
        )
    }
}

pub(crate) fn validate_run_binding(
    input: &SeoSnapshotInput,
    binding: Option<SeoRunBinding>,
) -> Result<SeoRunBinding, McpFailure> {
    let binding =
        binding.ok_or_else(|| McpFailure::invalid("liaison de l'audit run non résolue"))?;
    if input.run_id != binding.run_id
        || input.organization_id != binding.organization_id
        || input.account_id != binding.account_id
        || input.asset_id != binding.asset_id
    {
        return Err(McpFailure::invalid("liaison de l'audit run non autorisée"));
    }
    Ok(binding)
}

/// Calcule, sur les requêtes encore en clair, les agrégats que lisent O24–O29, G10 et Q10 et les
/// ajoute à l'instantané : une fois les requêtes hachées, ces contrôles ne peuvent plus les mesurer.
fn freeze_query_measures(snapshot: &mut Value) -> Result<(), McpFailure> {
    let bytes = serde_json::to_vec(snapshot)
        .map_err(|e| McpFailure::invalid(format!("instantané : {e}")))?;
    let clear = rgaa_seo::lire(&bytes).map_err(|e| McpFailure::invalid(e.to_string()))?;
    if let (Some(mesures), Some(object)) =
        (rgaa_seo::figer_mesures(&clear), snapshot.as_object_mut())
    {
        object.insert(
            "mesures_figees".into(),
            serde_json::to_value(mesures).map_err(|e| McpFailure::execution(e.to_string()))?,
        );
    }
    Ok(())
}

fn anonymize_search_queries(value: &mut Value) {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                if key == "requete" {
                    if let Some(query) = value.as_str() {
                        *value = Value::String(rgaa_seo::empreinte_requete(query));
                    }
                } else {
                    anonymize_search_queries(value);
                }
            }
        }
        Value::Array(values) => values.iter_mut().for_each(anonymize_search_queries),
        _ => {}
    }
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

/// Kind of a registered client asset (`actifs.type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    Url,
    Domaine,
    Depot,
}

/// One row of `actifs`, as registered for an account (`valeur` and `hote` columns).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetRecord {
    pub kind: AssetKind,
    pub valeur: String,
    pub hote: Option<String>,
}

/// Read-only provider boundary, kept stub-able until agency connector wiring is available.
pub trait SeoImportProvider: Send + Sync {
    /// Resolves a run from trusted storage; returning `None` makes snapshot creation fail closed.
    fn resolve_binding<'a>(
        &'a self,
        run_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<SeoRunBinding>, String>> + Send + 'a>,
    >;

    fn import<'a>(
        &'a self,
        account_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<SeoImport>, String>> + Send + 'a>,
    >;

    /// Resolves an asset from trusted storage, scoped to the organization and the account:
    /// `SELECT type, valeur, hote FROM actifs WHERE id = $asset AND org_id = $org AND compte_id
    /// = $account`. An asset of another account must answer `None`, exactly like an unknown one,
    /// so that its existence is not revealed. The default knows no asset.
    fn resolve_asset<'a>(
        &'a self,
        _organization_id: &'a str,
        _account_id: &'a str,
        _asset_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<AssetRecord>, String>> + Send + 'a>,
    > {
        Box::pin(async { Ok(None) })
    }
}

impl SeoImportProvider for NoSeoImports {
    fn resolve_binding<'a>(
        &'a self,
        _run_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<SeoRunBinding>, String>> + Send + 'a>,
    > {
        Box::pin(async { Ok(None) })
    }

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
    version_referentiel: u32,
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
            || !valid_sha256(&import.evidence_hash)
        {
            return Err(McpFailure::invalid("provenance de l'import SEO invalide"));
        }
        let source = match import.provider.as_str() {
            "search-console" => "gsc",
            "ga4" | "matomo" => import.provider.as_str(),
            "psi" | "crux" => import.provider.as_str(),
            _ => return Err(McpFailure::invalid("fournisseur SEO inconnu")),
        };
        let record = rgaa_core::AuditRunRecord {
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
        };
        // Connecteur externe : consentement, portée et identifiant externe dans le contrat typé.
        let mut provenance = rgaa_core::ObservationProvenance::for_record(
            run,
            &record,
            "SEO",
            version_referentiel.to_string(),
            &run.asset_id,
        )
        .with_connector(rgaa_core::ConnectorProvenance {
            provider: import.provider.clone(),
            external_identifier: import.external_identifier.clone(),
            scope: import.scope.clone(),
            consent: rgaa_core::ConnectorConsent {
                authorization_reference: import.authorization_reference.clone(),
                access: rgaa_core::ConnectorAccess::ReadOnly,
                dry_run_reference: None,
                confirmed_by: None,
            },
        });
        provenance.observed_at = import.collected_at.clone();
        run.provenance.push(provenance);
        run.observations.push(record);
    }
    Ok(())
}

fn valid_sha256(value: &str) -> bool {
    value
        .strip_prefix("sha256:")
        .is_some_and(|digest| digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()))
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

#[cfg(test)]
mod tests {
    use super::{seo_snapshot, valid_sha256, SeoRunBinding, SeoSnapshotInput};
    use serde_json::{json, Value};

    /// Contrôles qui lisent le texte de la requête : sur un instantané stocké, ils lisent les
    /// mesures figées avant le hachage.
    const MESURES_DE_REQUETE: [&str; 8] = ["O24", "O25", "O26", "O27", "O28", "O29", "G10", "Q10"];

    fn resultats_de_requete(requetes: &[&str]) -> (Vec<Value>, String) {
        let lignes: Vec<Value> = requetes
            .iter()
            .map(|q| json!({"requete": q, "page": "/", "clics": 5.0, "impressions": 50.0, "position": 3.0}))
            .collect();
        let sortie = seo_snapshot(
            SeoSnapshotInput {
                snapshot: json!({"date":"2026-12-19","site":"https://example.test/","gsc":{"courant":lignes}}),
                source: "fixture".into(),
                period: "2026-12-19".into(),
                run_id: "run-1".into(),
                organization_id: "org-1".into(),
                account_id: "account-1".into(),
                asset_id: "asset-1".into(),
            },
            SeoRunBinding {
                run_id: "run-1".into(),
                organization_id: "org-1".into(),
                account_id: "account-1".into(),
                asset_id: "asset-1".into(),
            },
            vec![],
        )
        .expect("snapshot");
        let payload = &sortie["run"]["observations"][0]["payload"];
        let mesures = payload["report"]["resultats"]
            .as_array()
            .expect("résultats")
            .iter()
            .filter(|r| MESURES_DE_REQUETE.contains(&r["controle"].as_str().unwrap_or_default()))
            .cloned()
            .collect();
        (mesures, sortie.to_string())
    }

    /// `n` requêtes distinctes : des mots courts, dont `commerciales` questions d'achat de 6 mots.
    fn requetes(prefixe: &str, n: usize, commerciales: usize) -> Vec<String> {
        (0..n)
            .map(|i| {
                if i < commerciales {
                    format!("comment acheter le logiciel {prefixe}{i} pro")
                } else {
                    format!("{prefixe}{i}")
                }
            })
            .collect()
    }

    fn en_refs(v: &[String]) -> Vec<&str> {
        v.iter().map(String::as_str).collect()
    }

    #[test]
    fn stored_snapshot_evaluates_query_controls_from_frozen_measures() {
        let q = requetes("crm", 10, 5);
        let (mesures, stocke) = resultats_de_requete(&en_refs(&q));
        let mut ids: Vec<&str> = mesures
            .iter()
            .filter_map(|r| r["controle"].as_str())
            .collect();
        // L'ordre de sortie suit le registre des contrôles, pas cette liste.
        ids.sort_unstable();
        let mut attendus = MESURES_DE_REQUETE;
        attendus.sort_unstable();
        assert_eq!(ids, attendus);
        // Aucune page dans cet instantané : O24–O29 n'ont rien d'assez grand à figer.
        for r in mesures
            .iter()
            .filter(|r| r["controle"].as_str().is_some_and(|c| c.starts_with('O')))
        {
            assert_eq!(r["verdict"], "non_evalue", "{r}");
        }
        let g10 = mesures
            .iter()
            .find(|r| r["controle"] == "G10")
            .expect("G10");
        assert_eq!(g10["verdict"], "rien_a_signaler");
        assert_eq!(g10["valeurs"]["part"], 0.5);
        assert_eq!(g10["valeurs"]["mesure"], "mesure figée à la collecte");
        assert!(stocke.contains("\"mesures_figees\""));
    }

    #[test]
    fn stored_snapshot_below_k_anonymity_stays_not_evaluated() {
        let q = requetes("crm", 9, 3);
        let (mesures, stocke) = resultats_de_requete(&en_refs(&q));
        assert_eq!(mesures.len(), MESURES_DE_REQUETE.len());
        for r in &mesures {
            assert_eq!(r["verdict"], "non_evalue", "{r}");
            assert_eq!(
                r["valeurs"]["non_collecte"],
                "échantillon trop petit pour être anonymisé"
            );
        }
        assert!(!stocke.contains("\"conversationnelles\":3"));
    }

    #[test]
    fn stored_snapshot_reveals_no_query_text_through_derived_measures() {
        // Deux jeux de requêtes de textes opposés qui donnent les mêmes agrégats.
        let (qa, qb) = (requetes("zqx", 10, 4), requetes("wvk", 10, 4));
        let (a, stocke_a) = resultats_de_requete(&en_refs(&qa));
        let (b, stocke_b) = resultats_de_requete(&en_refs(&qb));
        assert_eq!(a, b);
        for texte in [&stocke_a, &stocke_b] {
            for fuite in ["zqx", "wvk", "acheter", "logiciel"] {
                assert!(!texte.contains(fuite), "texte de requête stocké : {fuite}");
            }
        }
        for r in &a {
            assert!(
                r["valeurs"].get("intention").is_none()
                    && r["valeurs"].get("densite_pct").is_none(),
                "mesure dérivée du texte de la requête : {r}"
            );
        }
    }

    #[test]
    fn accepts_only_complete_sha256_digests() {
        assert!(valid_sha256(&format!("sha256:{}", "a".repeat(64))));
        assert!(!valid_sha256("sha256:abc"));
        assert!(!valid_sha256(&format!("sha256:{}g", "a".repeat(63))));
    }
}
