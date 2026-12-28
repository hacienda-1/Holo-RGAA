//! Auto Research analysis plugin (F-AR) — clusters GSC queries, detects SEO opportunities,
//! integrates content audit obsolescence/doublons, and produces opportunities for rgaa_opportunites.

use rgaa_analysis::{
    analysis_error, types::Portee, PageCapture, PluginOptions, Preuve, QualifiedId, Result,
};
use rgaa_audit_contenu::Page;
use rgaa_audit_lisibilite_ia::{Acces, LisibiliteIaAuditor, Verdict};
use rgaa_collecteur_domaine::CollecteRobots;
use rgaa_opportunites::Constat;
use rgaa_research::{ReglesClustering, Seuils};
use serde_json::json;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ResearchError {
    #[error("GSC data parsing error: {0}")]
    GscParse(String),
    #[error("Clustering failed: {0}")]
    Clustering(String),
    #[error("Content audit error: {0}")]
    ContentAudit(#[from] rgaa_audit_contenu::AuditError),
    #[error("Opportunities evaluation error: {0}")]
    Opportunities(String),
    #[error("Lisibilite IA error: {0}")]
    Lisibilite(#[from] rgaa_audit_lisibilite_ia::AuditError),
}

/// SEO evidence measures no RGAA test: claiming one would feed its review queue.
const RESEARCH_TESTS: &[&str] = &[];

/// Research analysis plugin implementing the AnalysisPlugin trait.
pub struct ResearchPlugin;

#[async_trait::async_trait]
impl rgaa_analysis::AnalysisPlugin for ResearchPlugin {
    fn id(&self) -> &'static str {
        "research"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    fn tests(&self) -> Vec<QualifiedId> {
        QualifiedId::rgaa_tests(RESEARCH_TESTS)
    }

    fn models(&self) -> &'static [rgaa_analysis::types::ModelSpec] {
        // No local models for the research plugin - it operates on GSC data and rules
        &[]
    }

    fn models_optional(&self) -> bool {
        true // Research can run without local models
    }

    fn kind(&self) -> rgaa_analysis::types::PluginKind {
        rgaa_analysis::types::PluginKind::Natif
    }

    fn commande(&self) -> Option<String> {
        Some("rgaa-mcp".to_owned())
    }

    async fn analyze(
        &self,
        page: &PageCapture<'_>,
        options: &PluginOptions,
    ) -> Result<Vec<Preuve>> {
        // Parse options for research configuration. `extra` is optional, so
        // every lookup has to go through `as_ref()` first.
        let extra = options.extra.as_ref();
        // `gsc_data` is the versioned Search Console export: the importer of
        // `rgaa_research` validates it and pseudonymises the queries.
        let export_gsc = extra
            .and_then(|e| e.get("gsc_data"))
            .map(|v| rgaa_research::importer_json(v.to_string().as_bytes()))
            .transpose()
            .map_err(|e| analysis_error("research", e.to_string()))?;
        let recherche_config: Option<ResearchConfig> = option_typee(options, "recherche_config")?;
        let robots_data: Option<CollecteRobots> = option_typee(options, "robots_data")?;

        let mut toutes_preuves = Vec::new();

        // 1. Process GSC data if provided
        if let Some(export) = export_gsc {
            let empreinte_export = format!(
                "sha256:{}",
                export.empreinte_sha256().trim_start_matches("sha256:")
            );
            let seuils = recherche_config
                .as_ref()
                .map(|c| c.seuils)
                .unwrap_or_default();
            let regles_clustering = recherche_config
                .as_ref()
                .map(|c| c.regles_clustering)
                .unwrap_or_default();

            // Both are `None` for a truncated export: no partial conclusion.
            for constat in export.constats(&seuils).unwrap_or_default() {
                toutes_preuves.push(convert_constat_to_preuve(constat, page.url)?);
            }
            for cluster in export.clusters(&regles_clustering).unwrap_or_default() {
                toutes_preuves.push(cluster_to_preuve(&cluster, &empreinte_export)?);
            }
        }

        // 2. Content audit (obsolescence, doublons) on the page's visible text.
        {
            let page_obj = Page {
                url: page.url.to_owned(),
                texte: texte_visible(&page.dom_snapshot.json),
            };
            let annee_reference = 2026; // Could be configurable
            let constats_contenu = rgaa_research::constats_contenu(&[page_obj], annee_reference)
                .map_err(|e| analysis_error("research", e.to_string()))?;
            for constat in constats_contenu {
                toutes_preuves.push(convert_constat_to_preuve(constat, page.url)?);
            }
        }

        // 3. Lisibilité IA (robots.txt for AI bots) if URL provided
        if let Some(robots_data) = robots_data {
            let rapport_lisibilite = LisibiliteIaAuditor::auditer(&robots_data)
                .map_err(|e| analysis_error("research", e.to_string()))?;
            for verdict in rapport_lisibilite.verdicts.values() {
                let preuve = verdict_to_preuve(verdict, page.url)?;
                toutes_preuves.push(preuve);
            }
        }

        Ok(toutes_preuves)
    }
}

/// An absent option is fine; a present but undecodable one is an error.
fn option_typee<T: serde::de::DeserializeOwned>(
    options: &PluginOptions,
    nom: &str,
) -> Result<Option<T>> {
    options
        .extra
        .as_ref()
        .and_then(|e| e.get(nom))
        .filter(|v| !v.is_null())
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|e| analysis_error("research", format!("option `{nom}` invalide : {e}")))
}

/// `innerText` of the captured `body`, so attributes and scripts are not audited.
/// A snapshot that is not the Obscura JSON envelope is taken as plain text.
// shortcut: the probe caps node text at 5000 characters, raise it there if a
// longer page needs auditing.
fn texte_visible(snapshot: &str) -> String {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(snapshot) else {
        return snapshot.to_owned();
    };
    json["nodes"]
        .as_array()
        .and_then(|nodes| nodes.iter().find(|n| n["tag"] == "body"))
        .and_then(|body| body["text"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// Configuration for research plugin options
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ResearchConfig {
    pub seuils: Seuils,
    pub regles_clustering: ReglesClustering,
    pub seuils_lisibilite: Option<SeuilsLisibilite>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct SeuilsLisibilite {
    pub flesch_min: Option<f64>,
    pub mots_min: Option<usize>,
}

/// Convert a SEO constat to Preuve
fn convert_constat_to_preuve(constat: Constat, page_url: &str) -> Result<Preuve> {
    let empreinte = format!(
        "sha256:{}",
        constat
            .empreinte_preuve
            .strip_prefix("sha256:")
            .unwrap_or(&constat.empreinte_preuve)
    );

    let (portee, mesures) = match constat.mecanisme.as_deref() {
        Some("seo:striking-distance") => (
            Portee::Mesuree,
            json!({
                "mecanisme": "seo:striking-distance",
                "actif": constat.actif,
                "page_url": page_url,
            }),
        ),
        Some("seo:cannibalisation") => (
            Portee::Mesuree,
            json!({
                "mecanisme": "seo:cannibalisation",
                "actif": constat.actif,
                "page_url": page_url,
            }),
        ),
        Some("seo:gap-couverture") => (
            Portee::Mesuree,
            json!({
                "mecanisme": "seo:gap-couverture",
                "actif": constat.actif,
                "requete": constat.actif,
            }),
        ),
        Some(m) if m.starts_with("contenu:") => (
            Portee::Mesuree,
            json!({
                "mecanisme": m,
                "actif": constat.actif,
                "page_url": page_url,
            }),
        ),
        _ => (
            Portee::Mesuree,
            json!({
                "mecanisme": constat.mecanisme,
                "actif": constat.actif,
            }),
        ),
    };

    // L'identifiant vient de données (`Constat::controle_rgaa`) : un préfixe
    // inconnu est une erreur explicite, pas un id ignoré (#609).
    let test_id: Option<QualifiedId> = constat
        .controle_rgaa
        .as_deref()
        .map(str::parse)
        .transpose()
        .map_err(|error| {
            analysis_error(
                "research",
                format!("identifiant de test invalide : {error:?}"),
            )
        })?;

    Ok(rgaa_analysis::Preuve {
        plugin: "research".to_owned(),
        version_plugin: "0.1.0".to_owned(),
        version_modele: None,
        tests: test_id.into_iter().collect(),
        sujet: rgaa_analysis::types::Subject::Page,
        portee,
        mesures,
        indice: None,
        artefacts: vec![],
        empreinte_entree: empreinte,
    })
}

/// Convert a cluster to Preuve
fn cluster_to_preuve(cluster: &rgaa_research::Cluster, empreinte: &str) -> Result<Preuve> {
    let cible_str = match cluster.cible {
        rgaa_research::Cible::MajPage => "maj_page",
        rgaa_research::Cible::NouvellePage => "nouvelle_page",
        rgaa_research::Cible::Consolidation => "consolidation",
    };

    Ok(rgaa_analysis::Preuve {
        plugin: "research".to_owned(),
        version_plugin: "0.1.0".to_owned(),
        version_modele: None,
        tests: vec![],
        sujet: rgaa_analysis::types::Subject::Page,
        portee: Portee::Mesuree,
        mesures: json!({
            "type": "cluster",
            "requete_principale": cluster.requete_principale,
            "requetes": cluster.requetes,
            "pages_communes": cluster.pages_communes,
            "impressions": cluster.impressions,
            "cible": cible_str,
        }),
        indice: None,
        artefacts: vec![],
        empreinte_entree: empreinte.to_owned(),
    })
}

/// Convert lisibilite verdict to Preuve
fn verdict_to_preuve(verdict: &Verdict, page_url: &str) -> Result<Preuve> {
    // `verdict.controle` is a control id; the access decision is per page.
    let decision = verdict.pages.iter().find(|p| p.url == page_url);
    let acces = match decision.map(|p| p.acces) {
        Some(Acces::Autorise) => "autorise",
        Some(Acces::Bloque) => "bloque",
        Some(Acces::Inconnu) | None => "inconnu",
    };
    let motif = decision.map_or("page absente de la collecte robots.txt", |p| &p.motif);

    Ok(rgaa_analysis::Preuve {
        plugin: "research".to_owned(),
        version_plugin: "0.1.0".to_owned(),
        version_modele: None,
        tests: vec![],
        sujet: rgaa_analysis::types::Subject::Page,
        portee: Portee::Mesuree,
        mesures: json!({
            "type": "robots_ia",
            "robot": verdict.robot,
            "editeur": verdict.editeur,
            "usage": format!("{:?}", verdict.usage),
            "acces": acces,
            "motif": motif,
            "page_url": page_url,
        }),
        indice: None,
        artefacts: vec![],
        empreinte_entree: format!(
            "sha256:{}",
            verdict.empreinte_collecte.trim_start_matches("sha256:")
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_analysis::AnalysisPlugin;

    #[test]
    fn research_plugin_id_and_version() {
        let plugin = ResearchPlugin;
        assert_eq!(plugin.id(), "research");
        assert_eq!(plugin.version(), "0.1.0");
    }

    #[test]
    fn research_claims_no_rgaa_test() {
        assert!(ResearchPlugin.tests().is_empty());
    }

    #[test]
    fn only_visible_text_is_audited() {
        let snapshot =
            r#"{"nodes":[{"tag":"body","text":"Bienvenue","attrs":{"data-note":"flash"}}]}"#;
        assert_eq!(texte_visible(snapshot), "Bienvenue");
    }

    #[test]
    fn an_invalid_option_is_an_error_and_an_absent_one_is_not() {
        let options = PluginOptions {
            extra: Some(serde_json::json!({"recherche_config": {"seuils": "x"}})),
            ..Default::default()
        };
        assert!(option_typee::<ResearchConfig>(&options, "recherche_config").is_err());
        assert!(matches!(
            option_typee::<ResearchConfig>(&options, "robots_data"),
            Ok(None)
        ));
    }

    #[test]
    fn models_optional() {
        let plugin = ResearchPlugin;
        assert!(plugin.models_optional());
        assert!(plugin.models().is_empty());
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use rgaa_analysis::capture::{DomSnapshot, NoopResourceFetcher};
    use rgaa_analysis::{AnalysisPlugin, PageCapture, PluginOptions};

    #[tokio::test]
    async fn research_plugin_analyzes_empty_page() {
        let plugin = ResearchPlugin;
        let page = PageCapture {
            url: "https://example.test",
            dom_snapshot: &DomSnapshot {
                json: "<html><body></body></html>".to_owned(),
            },
            ax_tree: None,
            screenshot: None,
            dpr: 1.0,
            resources: &NoopResourceFetcher,
            lang_declared: None,
            timed_images: &[],
        };
        let options = PluginOptions {
            extra: None,
            ..Default::default()
        };

        let result = plugin.analyze(&page, &options).await;
        assert!(result.is_ok());
        let preuves = result.unwrap();
        assert!(preuves.is_empty());
    }

    #[tokio::test]
    async fn une_requete_sur_deux_pages_donne_une_seule_cible_sans_requete_brute() {
        let ligne = |page: &str| {
            serde_json::json!({"cles": ["requete privee", page], "clicks": 0.0,
                "impressions": 120.0, "ctr": 0.0, "position": 8.0})
        };
        let options = PluginOptions {
            extra: Some(serde_json::json!({"gsc_data": {
                "version": 1,
                "dimensions": ["query", "page"],
                "rapport": {
                    "lignes": [ligne("/a"), ligne("/b")],
                    "preuve_sha256": "abc", "nombre_lignes": 2,
                    "nombre_appels": 1, "tronque": false
                }
            }})),
            ..Default::default()
        };
        let page = PageCapture {
            url: "https://example.test",
            dom_snapshot: &DomSnapshot {
                json: "<html><body></body></html>".to_owned(),
            },
            ax_tree: None,
            screenshot: None,
            dpr: 1.0,
            resources: &NoopResourceFetcher,
            lang_declared: None,
            timed_images: &[],
        };

        let preuves = ResearchPlugin
            .analyze(&page, &options)
            .await
            .expect("analyse");

        let clusters: Vec<_> = preuves
            .iter()
            .filter(|p| p.mesures["type"] == "cluster")
            .collect();
        assert_eq!(clusters.len(), 1);
        assert_eq!(clusters[0].mesures["cible"], "consolidation");
        assert!(preuves
            .iter()
            .all(|p| !p.mesures.to_string().contains("requete privee")));
    }
}
