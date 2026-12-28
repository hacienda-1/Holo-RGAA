//! P-01 §7.3 — budget de temps : moins de 300 ms pour une page de 500 nœuds
//! texte, capture exclue, en `--release`.
//!
//! Lancer avec `cargo test -p rgaa-analysis-contrast --release --test perf`.
//! En debug le test est ignoré : les profils non optimisés sont 10 à 100 fois
//! plus lents et ne disent rien du budget.

use std::time::{Duration, Instant};

use rgaa_analysis::{
    AnalysisPlugin, DomSnapshot, NoopResourceFetcher, PageCapture, PluginOptions, RgbaImage,
};
use rgaa_analysis_contrast::ContrastPlugin;

const NODES: usize = 500;
const BUDGET: Duration = Duration::from_millis(300);

/// 500 nœuds : 4 sur 5 mesurables en CSS (étape A), 1 sur 5 sur fond image (étape B).
fn snapshot() -> String {
    let nodes: Vec<String> = (0..NODES)
        .map(|i| {
            let (y, issues) = (
                i * 20,
                if i % 5 == 0 {
                    r#"["background-image"]"#
                } else {
                    "[]"
                },
            );
            format!(
                r##"{{"selecteur":"p:nth-of-type({i})","xpath":"/html/body/p[{i}]",
                "bbox":{{"x":0,"y":{y},"width":600,"height":18}},
                "color":"#767676","layers":["#ffffff"],"issues":{issues},
                "fontSize":"16px","fontWeight":"400"}}"##
            )
        })
        .collect();
    format!(r#"{{"texts":[{}]}}"#, nodes.join(","))
}

#[cfg_attr(debug_assertions, ignore = "le budget ne vaut qu'en --release")]
#[tokio::test]
async fn five_hundred_text_nodes_are_analysed_within_the_budget() {
    let (width, height) = (1280, (NODES * 20) as u32);
    let screenshot = RgbaImage {
        width,
        height,
        pixels: [200, 200, 200, 255].repeat((width * height) as usize),
    };
    let dom = DomSnapshot::new(snapshot());
    let resources = NoopResourceFetcher;
    let page = PageCapture {
        url: "https://example.test/page",
        dom_snapshot: &dom,
        ax_tree: None,
        screenshot: Some(&screenshot),
        dpr: 1.0,
        resources: &resources,
        lang_declared: Some("fr"),
        timed_images: &[],
    };

    // Meilleur de trois passes : une pause de l'ordonnanceur sur un runner
    // partagé ne doit pas faire échouer le budget.
    let mut elapsed = Duration::MAX;
    let mut proofs = Vec::new();
    for _ in 0..3 {
        let start = Instant::now();
        proofs = ContrastPlugin
            .analyze(&page, &PluginOptions::default())
            .await
            .expect("contrast proofs");
        elapsed = elapsed.min(start.elapsed());
    }

    assert_eq!(proofs.len(), NODES, "one proof per text node");
    assert!(
        elapsed < BUDGET,
        "{NODES} nœuds en {elapsed:?}, budget {BUDGET:?}"
    );
}
