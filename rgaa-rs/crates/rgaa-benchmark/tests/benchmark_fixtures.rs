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

#[tokio::test]
async fn rapport_html_rend_la_comparaison_et_echappe_les_urls() {
    let mut rapport = runner().run_le(horodatage()).await.unwrap();
    rapport.comparaison.par_theme.insert(
        "seo".into(),
        vec![rgaa_benchmark::ValeurTheme {
            url: "https://example.test/?a=1&b=<2>".into(),
            valeur: Some(2.0),
        }],
    );

    let html = rapport.render_html();

    assert!(html.contains("Benchmark multi-sites"));
    assert!(html.contains("<th>seo</th>"));
    assert!(html.contains("https://example.test/?a=1&amp;b=&lt;2&gt;"));
    assert!(html.contains("<td>2</td>"));
}

struct SourceHttpLocale;

impl SourceSite for SourceHttpLocale {
    async fn observer(&self, url: &str, _: &BenchmarkConfig, _: bool) -> ObservationSite {
        reqwest::get(url)
            .await
            .expect("réponse du serveur local")
            .json()
            .await
            .expect("observation JSON locale")
    }
}

#[tokio::test]
async fn runner_consomme_trois_sites_depuis_un_serveur_http_local() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 2048];
            let read = socket.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..read]);
            let title = if request.starts_with("GET /client ") {
                "Client"
            } else if request.starts_with("GET /competitor ") {
                "Concurrent"
            } else {
                panic!("chemin inattendu: {request}");
            };
            let body = serde_json::to_vec(&ObservationSite {
                pages: vec![rgaa_benchmark::PageObservee {
                    statut: 200,
                    html: format!("<html><head><title>{title}</title></head><body></body></html>"),
                }],
                ..Default::default()
            })
            .unwrap();
            let headers = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            socket.write_all(headers.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
        }
    });
    let config = BenchmarkConfig {
        site_principal: format!("http://{addr}/client"),
        concurrents: vec![
            format!("http://{addr}/competitor"),
            format!("http://{addr}/competitor"),
        ],
        ..Default::default()
    };
    let rapport = BenchmarkRunner::avec_source(config, SourceHttpLocale)
        .unwrap()
        .run_le(horodatage())
        .await
        .unwrap();

    server.await.unwrap();
    assert_eq!(rapport.site_principal.crawl_stats.pages_valides, 1);
    assert_eq!(rapport.concurrents.len(), 2);
    assert!(rapport
        .concurrents
        .iter()
        .all(|site| site.crawl_stats.pages_valides == 1));
}

#[tokio::test]
async fn gsc_reserve_au_principal_et_domaine_lu_sans_page_valide() {
    let mut fixtures: BTreeMap<String, ObservationSite> =
        serde_json::from_str(include_str!("fixtures/sites.json")).unwrap();
    let principal = fixtures["https://principal.test/"].clone();
    // Un concurrent sans page valide, mais dont la collecte domaine et GSC ont répondu.
    fixtures.insert(
        "https://concurrent-c.test/".into(),
        ObservationSite {
            pages: Vec::new(),
            ..principal
        },
    );
    let config = BenchmarkConfig {
        site_principal: "https://principal.test/".into(),
        concurrents: vec!["https://concurrent-c.test/".into()],
        ..Default::default()
    };
    let rapport = BenchmarkRunner::avec_source(config, SourceFixtures(fixtures))
        .unwrap()
        .run_le(horodatage())
        .await
        .unwrap();
    assert!(
        rapport.site_principal.gsc_stats.is_none(),
        "inclure_gsc absent"
    );
    let c = &rapport.concurrents[0];
    assert!(c.gsc_stats.is_none(), "GSC jamais chez un concurrent");
    assert!(c.metriques.securite_mesuree);
    assert_eq!(c.metriques.robots_txt_present, Some(true));
}
