//! Benchmark sur fixtures locales : aucun appel réseau, sortie rejouable (#831).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use rgaa_benchmark::{BenchmarkConfig, BenchmarkRunner, ObservationSite, SourceSite};

/// Rejoue les observations enregistrées, cassette GSC comprise.
struct SourceFixtures(BTreeMap<String, ObservationSite>);

impl SourceSite for SourceFixtures {
    async fn observer(&self, url: &str, _: &BenchmarkConfig, _: bool) -> ObservationSite {
        self.0.get(url).cloned().expect("fixture du site")
    }
}

fn runner() -> BenchmarkRunner<SourceFixtures> {
    let fixtures = serde_json::from_str(include_str!("fixtures/sites.json")).unwrap();
    let config = BenchmarkConfig {
        site_principal: "https://principal.test/".into(),
        concurrents: vec![
            "https://concurrent-a.test/".into(),
            "https://concurrent-b.test/".into(),
            "https://concurrent-c.test/".into(),
        ],
        inclure_gsc: true,
        ..Default::default()
    };
    BenchmarkRunner::avec_source(config, SourceFixtures(fixtures)).unwrap()
}

fn horodatage() -> DateTime<Utc> {
    "2026-12-01T09:00:00Z".parse().unwrap()
}

#[tokio::test]
async fn rapport_deterministe_et_rejouable() {
    let premier = serde_json::to_value(runner().run_le(horodatage()).await.unwrap()).unwrap();
    let second = serde_json::to_value(runner().run_le(horodatage()).await.unwrap()).unwrap();
    assert_eq!(premier, second);
    assert_eq!(premier["timestamp"], "2026-12-01T09:00:00+00:00");
    assert_eq!(
        premier["site_principal"]["gsc_stats"]["clics_total"], 310,
        "cassette GSC rejouée"
    );
}

#[tokio::test]
async fn comparaison_par_theme_sur_les_memes_metriques() {
    let rapport = runner().run_le(horodatage()).await.unwrap();
    let c = &rapport.comparaison;

    let positions: Vec<_> = c.positions.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    assert_eq!(
        positions,
        [
            ("performance", 3),
            ("securite", 1),
            ("seo", 1),
            ("structure", 1)
        ],
        "accessibilité non mesurée : pas de position ; C non mesuré : pas classé"
    );

    for theme in [
        "structure",
        "performance",
        "securite",
        "seo",
        "accessibilite",
    ] {
        let urls: Vec<_> = c.par_theme[theme].iter().map(|v| v.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://principal.test/",
                "https://concurrent-a.test/",
                "https://concurrent-b.test/",
                "https://concurrent-c.test/",
            ],
            "{theme} : chaque site sur la même métrique"
        );
    }
    let securite: Vec<_> = c.par_theme["securite"].iter().map(|v| v.valeur).collect();
    assert_eq!(securite, [Some(5.0), Some(5.0), Some(0.0), None]);
    let seo: Vec<_> = c.par_theme["seo"].iter().map(|v| v.valeur).collect();
    assert_eq!(seo, [Some(2.0), Some(0.5), Some(2.0), None]);

    assert_eq!(rapport.concurrents[2].erreurs, ["crawl: hôte injoignable"]);
}
