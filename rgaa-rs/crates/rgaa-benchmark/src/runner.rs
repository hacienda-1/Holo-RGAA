//! Runner de benchmark passif multi-sites (#737, #831).
//!
//! Une [`SourceSite`] observe chaque site ; le runner en tire les métriques et le rapport
//! comparatif, sans réseau. La source publique lit le crawl (rgaa-spider) et la collecte
//! domaine (rgaa-collecteur-domaine) ; un test lui substitue des fixtures locales.

use crate::metrics::ComparisonReport as MetricsComparisonReport;
use crate::{BenchmarkConfig, BenchmarkError, SiteBenchmarkResult};
use chrono::{DateTime, Utc};
use rig_core::tool::{Tool, ToolContext};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::future::Future;
use tracing::{info, warn};

/// Page observée lors du crawl.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageObservee {
    pub statut: u16,
    pub html: String,
}

/// Ce qu'une source a pu lire d'un site, sans verdict.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ObservationSite {
    #[serde(default)]
    pub pages: Vec<PageObservee>,
    /// Durée du crawl ; 0 quand la source ne la mesure pas (fixtures).
    #[serde(default)]
    pub crawl_duree_ms: u64,
    #[serde(default)]
    pub domaine: Option<crate::DomaineStats>,
    /// `None` : `robots.txt` non lu.
    #[serde(default)]
    pub robots_txt_present: Option<bool>,
    #[serde(default)]
    pub gsc: Option<crate::GscStats>,
    #[serde(default)]
    pub erreurs: Vec<String>,
}

/// Observation passive d'un site (R12 : aucune collecte active chez les concurrents).
pub trait SourceSite: Sync {
    fn observer(
        &self,
        url: &str,
        config: &BenchmarkConfig,
        est_principal: bool,
    ) -> impl Future<Output = ObservationSite> + Send;
}

/// Runner principal qui orchestre le benchmark multi-sites.
pub struct BenchmarkRunner<S = SourcePublique> {
    config: BenchmarkConfig,
    source: S,
}

impl BenchmarkRunner<SourcePublique> {
    /// Crée un runner qui observe les sites publics.
    pub fn new(config: BenchmarkConfig) -> Result<Self, BenchmarkError> {
        Self::avec_source(config, SourcePublique)
    }
}

impl<S: SourceSite> BenchmarkRunner<S> {
    /// Crée un runner sur une source donnée.
    pub fn avec_source(config: BenchmarkConfig, source: S) -> Result<Self, BenchmarkError> {
        if config.concurrents.len() > config.plafond_concurrents {
            return Err(BenchmarkError::TropDeConcurrents(
                config.concurrents.len(),
                config.plafond_concurrents,
            ));
        }
        if config.site_principal.trim().is_empty() {
            return Err(BenchmarkError::PasDeSitePrincipal);
        }
        Ok(Self { config, source })
    }

    /// Lance le benchmark complet (principal + concurrents), daté de maintenant.
    pub async fn run(&self) -> Result<MetricsComparisonReport, BenchmarkError> {
        self.run_le(Utc::now()).await
    }

    /// Lance le benchmark daté de `horodatage` : à sources égales, le rapport est identique.
    pub async fn run_le(
        &self,
        horodatage: DateTime<Utc>,
    ) -> Result<MetricsComparisonReport, BenchmarkError> {
        info!("Démarrage benchmark pour {}", self.config.site_principal);

        let mut all_sites = vec![self.config.site_principal.clone()];
        all_sites.extend(self.config.concurrents.clone());
        let total = all_sites.len();

        let mut results = Vec::with_capacity(total);
        // Séquentiel pour respecter les limites de taux.
        for (idx, site_url) in all_sites.into_iter().enumerate() {
            let est_principal = idx == 0;
            info!("Benchmark site {}/{}: {}", idx + 1, total, site_url);
            let observation = self
                .source
                .observer(&site_url, &self.config, est_principal)
                .await;
            for erreur in &observation.erreurs {
                warn!("Benchmark {}: {}", site_url, erreur);
            }
            // GSC ne vaut que pour le site du client, et seulement sur demande.
            let observation = ObservationSite {
                gsc: observation
                    .gsc
                    .filter(|_| est_principal && self.config.inclure_gsc),
                ..observation
            };
            results.push(resultat(site_url, est_principal, observation, horodatage));
        }

        let report = MetricsComparisonReport::from_results(&results, &self.config, horodatage);
        info!(
            "Benchmark terminé pour {} (score principal: {})",
            self.config.site_principal, report.site_principal.score_global
        );
        Ok(report)
    }
}

fn resultat(
    url: String,
    est_principal: bool,
    observation: ObservationSite,
    horodatage: DateTime<Utc>,
) -> SiteBenchmarkResult {
    let valides: Vec<&PageObservee> = observation
        .pages
        .iter()
        .filter(|p| p.statut == 200)
        .collect();
    let crawl_stats = crate::CrawlStats {
        urls_crawlées: observation.pages.len(),
        pages_valides: valides.len(),
        pages_erreur: observation.pages.len() - valides.len(),
        temps_total_ms: observation.crawl_duree_ms,
        taille_totale_octets: valides.iter().map(|p| p.html.len() as u64).sum(),
    };
    let metriques = calculer_metriques(
        &valides,
        &observation.domaine,
        observation.robots_txt_present,
    );
    SiteBenchmarkResult {
        url,
        est_principal,
        metriques,
        crawl_stats,
        domaine_stats: observation.domaine,
        gsc_stats: observation.gsc,
        erreurs: observation.erreurs,
        timestamp: horodatage.to_rfc3339(),
    }
}

fn calculer_metriques(
    pages: &[&PageObservee],
    domaine: &Option<crate::DomaineStats>,
    robots_txt_present: Option<bool>,
) -> crate::SiteMetrics {
    let mut metrics = crate::SiteMetrics::default();

    // Lectures domaine et robots.txt : indépendantes des pages crawlées.
    if let Some(d) = domaine {
        // 0: the certificate or HTTP read failed.
        metrics.securite_mesuree = d.http_status != 0;
        metrics.tls_valide = d.tls_valide;
        metrics.spf_present = d.dns_spf;
        metrics.dmarc_present = d.dns_dmarc;
        metrics.mx_present = d.dns_mx;
        metrics.hsts_present = d
            .en_tetes_securite
            .contains_key("strict-transport-security");
        metrics.csp_present = d.en_tetes_securite.contains_key("content-security-policy");
    }
    metrics.robots_txt_present = robots_txt_present;

    if pages.is_empty() {
        return metrics;
    }

    metrics.pages_total = pages.len();
    metrics.pages_avec_title = pages
        .iter()
        .filter(|p| extract_title(&p.html).is_some())
        .count();
    metrics.taille_moyenne_octets = pages.iter().map(|p| p.html.len()).sum::<usize>() / pages.len();
    metrics.pages_indexables = pages.iter().filter(|p| !noindex(&p.html)).count();
    metrics
}

/// Source réelle : crawl public, collecte domaine et `robots.txt`. GSC n'est pas encore
/// branché (rgaa-connecteurs) : elle n'en rend jamais.
pub struct SourcePublique;

impl SourceSite for SourcePublique {
    async fn observer(
        &self,
        url: &str,
        config: &BenchmarkConfig,
        _est_principal: bool,
    ) -> ObservationSite {
        let mut observation = ObservationSite::default();

        match crawl_site(url, config.plafond_urls_par_site).await {
            Ok((pages, duree)) => {
                observation.pages = pages;
                observation.crawl_duree_ms = duree;
            }
            Err(e) => observation.erreurs.push(format!("crawl: {}", e)),
        }

        if config.metriques.iter().any(|m| {
            matches!(
                m,
                crate::MetriqueBenchmark::Securite | crate::MetriqueBenchmark::Seo
            )
        }) {
            match collecte_domaine(url).await {
                Ok(d) => observation.domaine = Some(d),
                Err(e) => observation.erreurs.push(format!("domaine: {}", e)),
            }
        }

        if config.metriques.contains(&crate::MetriqueBenchmark::Seo) {
            match rgaa_collecteur_domaine::CollecteurDomaine::collecter_robots(&[url]).await {
                Ok(c) => {
                    observation.robots_txt_present =
                        c.preuve.fichiers.first().and_then(|f| match &f.reponse {
                            // RFC 9309 §2.3.1 : 4xx = absent ; 5xx ou autre = non établi.
                            rgaa_collecteur_domaine::Lecture::Lue(r) => match r.statut {
                                200..=299 => Some(true),
                                400..=499 => Some(false),
                                _ => None,
                            },
                            _ => None,
                        })
                }
                Err(e) => observation.erreurs.push(format!("robots: {}", e)),
            }
        }

        observation
    }
}

async fn crawl_site(
    url: &str,
    plafond_urls: usize,
) -> Result<(Vec<PageObservee>, u64), BenchmarkError> {
    let start = std::time::Instant::now();
    let args = rgaa_spider::types::CrawlSiteArgs {
        url: url.to_string(),
        max_pages: Some(plafond_urls as u32),
        max_depth: Some(3),
        respect_robots_txt: Some(true),
        concurrency_limit: Some(2),
        request_delay_ms: Some(100),
        request_timeout_ms: Some(30000),
        crawl_timeout_ms: Some(60000),
        retry_budget: Some(2),
        url_blacklist: None,
    };

    let result: rgaa_spider::types::CrawlSiteOutput = Tool::call(
        &rgaa_spider::SpiderTool::new(),
        &mut ToolContext::new(),
        args,
    )
    .await
    .map_err(|e| BenchmarkError::Spider(e.to_string()))?;

    let pages = result
        .pages
        .into_iter()
        .map(|p| PageObservee {
            statut: p.status_code,
            html: p.html,
        })
        .collect();
    Ok((pages, start.elapsed().as_millis() as u64))
}

async fn collecte_domaine(url: &str) -> Result<crate::DomaineStats, BenchmarkError> {
    use rgaa_collecteur_domaine::{CollecteurDomaine, ResolveurPublic};
    let resolveur =
        ResolveurPublic::cloudflare().map_err(|e| BenchmarkError::Collecteur(e.to_string()))?;
    let collecte = CollecteurDomaine::collecter(url, &resolveur)
        .await
        .map_err(|e| BenchmarkError::Collecteur(e.to_string()))?;

    // Extract data from Lecture enum using pattern matching
    let (tls_valide, tls_expiration, http_status, redirections, en_tetes_securite) =
        match (&collecte.preuve.certificat, &collecte.preuve.http) {
            (
                rgaa_collecteur_domaine::Lecture::Lue(cert),
                rgaa_collecteur_domaine::Lecture::Lue(http_val),
            ) => {
                let tls_valide = cert.pas_apres > collecte.collectee_le;
                let tls_expiration = Some(cert.pas_apres.to_rfc3339());
                let http_status = http_val.statut;
                let redirections: Vec<String> = Vec::new();
                let en_tetes_securite: BTreeMap<String, String> = http_val
                    .en_tetes
                    .iter()
                    .map(|(k, v)| (k.clone(), v.first().cloned().unwrap_or_default()))
                    .collect();
                (
                    tls_valide,
                    tls_expiration,
                    http_status,
                    redirections,
                    en_tetes_securite,
                )
            }
            _ => (false, None, 0, Vec::new(), BTreeMap::new()),
        };

    // Extract DNS info from Lecture enum
    let dns_spf = match &collecte.preuve.spf {
        rgaa_collecteur_domaine::Lecture::Lue(v) => !v.is_empty(),
        _ => false,
    };
    let dns_dmarc = match &collecte.preuve.dmarc {
        rgaa_collecteur_domaine::Lecture::Lue(v) => !v.is_empty(),
        _ => false,
    };
    let dns_mx = match &collecte.preuve.mx {
        rgaa_collecteur_domaine::Lecture::Lue(v) => !v.is_empty(),
        _ => false,
    };

    Ok(crate::DomaineStats {
        dns_spf,
        dns_dmarc,
        dns_mx,
        tls_valide,
        tls_expiration,
        http_status,
        redirections,
        en_tetes_securite,
    })
}

/// Extrait le title du HTML.
fn extract_title(html: &str) -> Option<String> {
    let start = html.find("<title>")?;
    let end = html[start..].find("</title>")?;
    let title = &html[start + 7..start + end];
    let title = title.trim();
    if title.is_empty() {
        None
    } else {
        Some(title.to_string())
    }
}

/// Une `<meta name="robots">` dont `content` porte la directive `noindex` (ou `none`).
fn noindex(html: &str) -> bool {
    scraper::Html::parse_document(html)
        .tree
        .values()
        .filter_map(scraper::Node::as_element)
        .filter(|e| e.name() == "meta")
        .filter(|e| {
            e.attr("name")
                .is_some_and(|n| n.eq_ignore_ascii_case("robots"))
        })
        .filter_map(|e| e.attr("content"))
        .flat_map(|c| c.split(','))
        .any(|d| {
            let d = d.trim();
            d.eq_ignore_ascii_case("noindex") || d.eq_ignore_ascii_case("none")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noindex_lu_dans_la_meta_robots() {
        assert!(noindex(
            r#"<head><META name="robots" content="noindex, follow"></head>"#
        ));
        assert!(!noindex(
            r#"<head><meta name="robots" content="index"><p>noindex</p></head>"#
        ));
        assert!(noindex("<meta name = 'Robots' content=none>"));
        assert!(!noindex(
            r#"<meta name="robots" content="index" data-x="noindex">"#
        ));
        assert!(!noindex("<head><title>t</title></head>"));
    }
}
