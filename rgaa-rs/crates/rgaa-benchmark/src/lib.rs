//! Benchmark passif multi-sites pour Auto Research (F-AR-6, #737).
//!
//! Compare jusqu'à 3 sites concurrents déclarés par l'agence sur les mêmes
//! métriques : crawl public (rgaa-spider), DNS/SSL/HTTP (rgaa-collecteur-domaine),
//! et optionnellement GSC si connecté. Pas de collecte active chez les concurrents (R12).
//! Résultats déterministes, rejouables (cassettes GSC-mockées).

mod competitor;
mod metrics;
mod runner;
pub use competitor::{
    charger_registre, sauvegarder_registre, CompetitorConfig, CompetitorRegistry, CompetitorSource,
};
pub use metrics::{ComparisonReport, MetriqueBenchmark, SiteMetrics, ValeurTheme};
pub use runner::{BenchmarkRunner, ObservationSite, PageObservee, SourcePublique, SourceSite};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

/// Erreurs du benchmark.
#[derive(Debug, Error)]
pub enum BenchmarkError {
    #[error("trop de concurrents: {0} (plafond {1})")]
    TropDeConcurrents(usize, usize),
    #[error("pas de site principal défini")]
    PasDeSitePrincipal,
    #[error("erreur spider: {0}")]
    Spider(String),
    #[error("erreur collecteur: {0}")]
    Collecteur(String),
    #[error("erreur recherche: {0}")]
    Recherche(#[from] rgaa_research::ErreurTransition),
    #[error("configuration invalide: {0}")]
    ConfigInvalide(String),
}

/// Configuration d'un benchmark passif.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BenchmarkConfig {
    /// Site principal (le client).
    pub site_principal: String,
    /// Concurrents déclarés, au plus `plafond_concurrents` (R12/D3).
    #[serde(default)]
    pub concurrents: Vec<String>,
    /// Plafond de concurrents (D3 : 3 au MVP) ; à relever seulement après mesure.
    #[serde(default = "default_plafond_concurrents")]
    pub plafond_concurrents: usize,
    /// Métriques à collecter.
    #[serde(default = "default_metrics")]
    pub metriques: Vec<MetriqueBenchmark>,
    /// Plafond d'URLs par site pour le crawl (configurable par agence, D3).
    #[serde(default = "default_plafond_urls")]
    pub plafond_urls_par_site: usize,
    /// Inclure GSC si connecté.
    #[serde(default)]
    pub inclure_gsc: bool,
    /// Période GSC au format RFC3339 (défaut: courante 28j).
    #[serde(default)]
    pub periode_gsc: Option<String>,
}

fn default_metrics() -> Vec<MetriqueBenchmark> {
    vec![
        MetriqueBenchmark::Structure,
        MetriqueBenchmark::Performance,
        MetriqueBenchmark::Securite,
        MetriqueBenchmark::Seo,
        MetriqueBenchmark::Accessibilite,
    ]
}

fn default_plafond_concurrents() -> usize {
    3
}

fn default_plafond_urls() -> usize {
    100
}

/// Résultat d'un benchmark pour un site.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SiteBenchmarkResult {
    pub url: String,
    pub est_principal: bool,
    pub metriques: SiteMetrics,
    pub crawl_stats: CrawlStats,
    pub domaine_stats: Option<DomaineStats>,
    pub gsc_stats: Option<GscStats>,
    pub erreurs: Vec<String>,
    /// Timestamp RFC3339.
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, Default)]
pub struct CrawlStats {
    pub urls_crawlées: usize,
    pub pages_valides: usize,
    pub pages_erreur: usize,
    pub temps_total_ms: u64,
    pub taille_totale_octets: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DomaineStats {
    pub dns_spf: bool,
    pub dns_dmarc: bool,
    pub dns_mx: bool,
    pub tls_valide: bool,
    /// Expiration du certificat TLS (RFC3339).
    pub tls_expiration: Option<String>,
    pub http_status: u16,
    pub redirections: Vec<String>,
    pub en_tetes_securite: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GscStats {
    pub requetes_total: u64,
    pub impressions_total: u64,
    pub clics_total: u64,
    pub position_moyenne: f64,
    pub pages_indexees: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_refuse_plus_de_3_concurrents() {
        let config = BenchmarkConfig {
            site_principal: "https://example.com".into(),
            concurrents: vec!["a".into(), "b".into(), "c".into(), "d".into()],
            ..Default::default()
        };
        assert!(BenchmarkRunner::new(config).is_err());
    }

    #[test]
    fn config_accepte_3_concurrents() {
        let config = BenchmarkConfig {
            site_principal: "https://example.com".into(),
            concurrents: vec!["a".into(), "b".into(), "c".into()],
            ..Default::default()
        };
        assert!(BenchmarkRunner::new(config).is_ok());
    }

    #[test]
    fn plafond_concurrents_configurable() {
        let config = BenchmarkConfig {
            site_principal: "https://example.com".into(),
            concurrents: vec!["a".into(), "b".into(), "c".into(), "d".into()],
            plafond_concurrents: 4,
            ..Default::default()
        };
        assert!(BenchmarkRunner::new(config).is_ok());
    }
}
