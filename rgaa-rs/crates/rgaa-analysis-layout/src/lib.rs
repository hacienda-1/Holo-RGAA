//! P-07 — native `layout` analysis plugin.
//!
//! It compares the rendered page (DOM boxes + computed styles) with what is
//! exposed to assistive technology (AX tree). It returns [`rgaa_analysis::Preuve`]s
//! only: no status, no verdict (R-P1). It makes no LLM call; `avis_modele`
//! fields are left `None` as an extension point for a future second opinion.

pub mod actions;
#[cfg(feature = "plugin-layout")]
mod budget;
pub mod headings;
pub mod landmarks;
pub mod mesures;
pub mod order;
pub mod schema;
pub mod sensory;
pub mod snapshot;
pub mod status;
pub mod tables;
pub mod widgets;

pub use actions::{DEFAULT_MAX_ACTIONS, FORBIDDEN_ACTION_WORDS};
pub use mesures::{Measurement, Mesures};
pub use snapshot::{Action, AxInfo, Node, Snapshot, Table, TableCell};

use async_trait::async_trait;
use rgaa_analysis::{
    analysis_error, sha256_hex, AnalysisPlugin, PageCapture, PluginOptions, Preuve, QualifiedId,
    Result, Subject,
};

/// RGAA test identifiers served by this plugin (catalogue `rgaa-core`).
pub const LAYOUT_TESTS: &[&str] = &[
    "5.3.1", "5.6.1", "5.6.2", "7.1.1", "7.1.2", "7.1.3", "7.5.1", "7.5.2", "9.1.1", "9.1.3",
    "9.2.1", "10.3.1", "10.9.1", "10.10.1",
];
pub const LAYOUT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The P-07 plugin. Stateless apart from its configurable action bound.
#[cfg(feature = "plugin-layout")]
pub struct LayoutPlugin {
    max_actions: usize,
}

#[cfg(feature = "plugin-layout")]
impl Default for LayoutPlugin {
    fn default() -> Self {
        Self {
            max_actions: DEFAULT_MAX_ACTIONS,
        }
    }
}

#[cfg(feature = "plugin-layout")]
impl LayoutPlugin {
    /// Builds a plugin with a custom bound on simulated actions (spec §6.3).
    #[must_use]
    pub fn with_max_actions(max_actions: usize) -> Self {
        Self { max_actions }
    }
}

fn to_proof(measurement: Measurement, page: &PageCapture<'_>) -> Result<Preuve> {
    let input = serde_json::to_string(&measurement.mesures)
        .map_err(|error| analysis_error("layout", format!("mesures sérialisables : {error}")))?;
    let mesures = serde_json::from_str(&input)
        .map_err(|error| analysis_error("layout", format!("mesures sérialisables : {error}")))?;
    let fingerprint = format!(
        "layout\0{}\0{}\0{}",
        page.url,
        // Identifiants nus, comme avant la qualification (#609) : l'empreinte
        // des preuves persistées ne change pas.
        measurement
            .tests
            .iter()
            .map(|test| test.id())
            .collect::<Vec<_>>()
            .join(","),
        input
    );
    Ok(Preuve {
        plugin: "layout".to_owned(),
        version_plugin: LAYOUT_VERSION.to_owned(),
        version_modele: None,
        tests: measurement.tests,
        sujet: Subject::Page,
        portee: measurement.portee,
        mesures,
        indice: measurement.indice,
        artefacts: measurement.artefacts,
        empreinte_entree: sha256_hex(fingerprint.as_bytes()),
    })
}

#[cfg(feature = "plugin-layout")]
#[async_trait]
impl AnalysisPlugin for LayoutPlugin {
    fn id(&self) -> &'static str {
        "layout"
    }

    fn version(&self) -> &'static str {
        LAYOUT_VERSION
    }

    fn tests(&self) -> Vec<QualifiedId> {
        QualifiedId::rgaa_tests(LAYOUT_TESTS)
    }

    async fn analyze(
        &self,
        page: &PageCapture<'_>,
        _options: &PluginOptions,
    ) -> Result<Vec<Preuve>> {
        budget::check_input(page)?;
        let snapshot: Snapshot =
            serde_json::from_str(&page.dom_snapshot.json).map_err(|error| {
                analysis_error("layout", format!("DOM snapshot illisible : {error}"))
            })?;
        let lang = page
            .lang_declared
            .or(snapshot.lang.as_deref())
            .unwrap_or("fr");
        budget::check_work(&snapshot, page, lang, self.max_actions)?;
        let rtl = snapshot.dir.as_deref() == Some("rtl");

        let mut proofs = Vec::with_capacity(8);
        proofs.push(to_proof(
            headings::analyze(&snapshot, page.ax_tree, lang),
            page,
        )?);
        proofs.push(to_proof(landmarks::analyze(&snapshot, page.ax_tree), page)?);
        proofs.push(to_proof(order::reading_measurement(&snapshot, rtl)?, page)?);
        for mesure in tables::header_measurements(&snapshot) {
            proofs.push(to_proof(mesure, page)?);
        }
        for mesure in tables::linearisation_measurements(&snapshot, rtl)? {
            proofs.push(to_proof(mesure, page)?);
        }
        proofs.push(to_proof(sensory::analyze(&snapshot, lang), page)?);
        let widget = widgets::analyze(&snapshot, self.max_actions);
        if matches!(&widget.mesures, Mesures::Widget { observes, .. } if !observes.is_empty()) {
            proofs.push(to_proof(widget, page)?);
        }
        let status = status::analyze(&snapshot, self.max_actions);
        if matches!(
            &status.mesures,
            Mesures::Status { messages, actions_ignorees }
                if !messages.is_empty() || *actions_ignorees > 0 || status.portee == rgaa_analysis::Portee::Estimee
        ) {
            proofs.push(to_proof(status, page)?);
        }
        Ok(proofs)
    }
}

#[cfg(all(test, feature = "plugin-layout"))]
mod tests {
    use super::*;

    #[test]
    fn plugin_metadata_is_stable() {
        let plugin = LayoutPlugin::default();
        assert_eq!(plugin.id(), "layout");
        assert_eq!(plugin.tests(), QualifiedId::rgaa_tests(LAYOUT_TESTS));
        assert_eq!(plugin.version(), LAYOUT_VERSION);
    }

    async fn analyze_snapshot(snapshot: &Snapshot) -> Result<Vec<Preuve>> {
        let dom = rgaa_analysis::DomSnapshot::new(serde_json::to_string(snapshot).unwrap());
        let page = PageCapture {
            url: "https://example.test",
            dom_snapshot: &dom,
            ax_tree: None,
            screenshot: None,
            dpr: 1.0,
            resources: &rgaa_analysis::NoopResourceFetcher,
            lang_declared: None,
            timed_images: &[],
        };
        LayoutPlugin::default()
            .analyze(&page, &PluginOptions::default())
            .await
    }

    #[tokio::test]
    async fn nested_records_count_towards_the_capture_limit() {
        let snapshot = Snapshot {
            tables: vec![Table {
                rows: vec![vec![TableCell::default(); 25_000]; 2],
                ..Table::default()
            }],
            ..Snapshot::default()
        };
        let error = analyze_snapshot(&snapshot)
            .await
            .expect_err("too many records");
        assert!(error.to_string().contains("enregistrements"), "{error}");
    }

    #[tokio::test]
    async fn geometry_budget_is_shared_by_headings_and_landmarks() {
        let mut snapshot = Snapshot {
            nodes: (0..3_000)
                .map(|i| Node {
                    tag: "div".into(),
                    text: "Section".into(),
                    font_size: Some("28px".into()),
                    font_weight: Some("700".into()),
                    role: Some("navigation".into()),
                    repeat_count: 2,
                    bbox: Some(rgaa_analysis::Rect {
                        x: 0.0,
                        y: f64::from(i) * 20.0,
                        width: 10.0,
                        height: 10.0,
                    }),
                    ..Node::default()
                })
                .collect(),
            ..Snapshot::default()
        };
        // One body text node sets the normal-weight median.
        snapshot.nodes.push(Node {
            text: "Body".into(),
            font_size: Some("16px".into()),
            ..Node::default()
        });
        let start = std::time::Instant::now();
        assert!(!analyze_snapshot(&snapshot).await.unwrap().is_empty());
        let elapsed = start.elapsed();
        eprintln!("3000-node layout measurement: {elapsed:?}");
        // P-07 §6.2 : budget par défaut de 500 ms pour 3 000 nœuds, vérifié en
        // `--release` seulement ; la fenêtre inclut sérialisation + parsing + analyse.
        // La CI le lance par nom dans « Budgets de temps des plugins d'analyse (release) ».
        #[cfg(not(debug_assertions))]
        {
            let budget_ms = std::env::var("RGAA_LAYOUT_BUDGET_MS")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(500);
            assert!(
                elapsed < std::time::Duration::from_millis(budget_ms),
                "{elapsed:?} dépasse {budget_ms} ms"
            );
        }
        snapshot.nodes.push(snapshot.nodes[0].clone());
        let error = analyze_snapshot(&snapshot)
            .await
            .expect_err("shared comparison budget");
        assert!(
            error.to_string().contains("comparaisons géométriques"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn presentation_tables_use_each_visual_cell_once() {
        let snapshot = Snapshot {
            nodes: (0..2)
                .map(|i| Node {
                    selecteur: format!("cell-{i}"),
                    text: "cell".into(),
                    bbox: Some(rgaa_analysis::Rect {
                        x: 0.0,
                        y: f64::from(1 - i) * 20.0,
                        width: 10.0,
                        height: 10.0,
                    }),
                    ..Node::default()
                })
                .collect(),
            tables: vec![Table {
                presentation: true,
                rows: vec![vec![0, 0, 1, 100]
                    .into_iter()
                    .map(|node| TableCell {
                        node,
                        ..TableCell::default()
                    })
                    .collect()],
                ..Table::default()
            }],
            ..Snapshot::default()
        };
        let proofs = analyze_snapshot(&snapshot).await.unwrap();
        let proof = proofs
            .iter()
            .find(|proof| proof.tests == ["5.3.1".parse().unwrap()])
            .unwrap();
        assert_eq!(
            proof.mesures["ordre_dom"],
            serde_json::json!(["cell-0", "cell-1"])
        );
        assert_eq!(
            proof.mesures["ordre_visuel"],
            serde_json::json!(["cell-1", "cell-0"])
        );
        assert_eq!(proof.mesures["inversions"], 1);
    }

    #[test]
    fn an_unreadable_snapshot_is_a_domain_error_not_a_panic() {
        let dom = rgaa_analysis::DomSnapshot::new("not json");
        let resources = rgaa_analysis::NoopResourceFetcher;
        let page = PageCapture {
            url: "https://example.test",
            dom_snapshot: &dom,
            ax_tree: None,
            screenshot: None,
            dpr: 1.0,
            resources: &resources,
            lang_declared: None,
            timed_images: &[],
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let error = runtime
            .block_on(LayoutPlugin::default().analyze(&page, &PluginOptions::default()))
            .expect_err("invalid snapshot");
        assert!(error.to_string().contains("DOM snapshot illisible"));
    }
}
