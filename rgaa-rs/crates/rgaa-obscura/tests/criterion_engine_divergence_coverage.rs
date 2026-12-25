//! Harnais comparatif Obscura/Chrome des trois écarts de #371 (#502).
//!
//! Chaque sonde mesure, sous le binaire Obscura épinglé, une capacité que Chrome
//! implémente selon la spécification ; la valeur attendue est celle que Chrome rend.
//! Le test confronte le résultat au statut déclaré dans `mechanisms.toml`
//! (`[[obscura_gap]]`) : un écart déclaré non corrigé doit encore diverger, un écart
//! `fixed_upstream` ne doit plus diverger. Quand une montée de version d'Obscura
//! corrige un écart, ce test échoue et force la mise à jour du statut.
//!
//! Câblé dans le job CI `E2E (navigateur)` (`RUN_E2E=1`), comme les autres
//! `criterion_*_coverage`.

use rgaa_core::{GapStatus, MechanismRegistry};
use rgaa_obscura::ObscuraBridge;
use serde_json::{json, Value};

/// (id de l'écart, expression évaluée dans `about:blank`, valeur de référence Chrome).
fn probes() -> [(&'static str, &'static str, Value); 3] {
    [
        (
            "cssom-background-initial",
            "(() => { const d = document.createElement('div'); \
             (document.body || document.documentElement).appendChild(d); \
             return getComputedStyle(d).backgroundImage; })()",
            json!("none"),
        ),
        (
            "canvas-text",
            // Chrome mesure une police proportionnelle : « iiii » est plus étroit que
            // « MMMM ». Obscura rend 6 × taille × nombre de caractères pour les deux.
            "(() => { const c = document.createElement('canvas').getContext('2d'); \
             c.font = '16px sans-serif'; \
             return c.measureText('iiii').width < c.measureText('MMMM').width; })()",
            json!(true),
        ),
        (
            "table-dom",
            "(() => { const t = document.createElement('table'); \
             t.innerHTML = '<tr><td>a</td></tr><tr><td>b</td></tr>'; \
             return t.rows ? t.rows.length : null; })()",
            json!(2),
        ),
    ]
}

#[tokio::test]
async fn obscura_gaps_match_their_declared_status() {
    if !rgaa_test_corpus::e2e::enabled("criterion_engine_divergence_coverage") {
        return;
    }
    let mut server = ObscuraBridge::new()
        .with_ephemeral_port()
        .expect("port CDP libre");
    server
        .start_server()
        .await
        .expect("démarrage du serveur CDP d'Obscura");

    let registry = MechanismRegistry::builtin();
    for (id, expression, chrome) in probes() {
        let gap = registry
            .obscura_gaps()
            .iter()
            .find(|g| g.id == id)
            .unwrap_or_else(|| panic!("écart {id} absent de mechanisms.toml"));
        let raw = server.eval_js(expression).await.expect("Runtime.evaluate");
        // Une exception de la sonde est elle-même une divergence (capacité absente).
        let obscura = raw
            .pointer("/result/value")
            .cloned()
            .filter(|_| raw.get("exceptionDetails").is_none())
            .unwrap_or(Value::Null);
        let diverges = obscura != chrome;
        eprintln!(
            "{id}: obscura -> {obscura}, chrome -> {chrome}, statut {:?}",
            gap.status
        );
        if gap.status == GapStatus::FixedUpstream {
            assert!(
                !diverges,
                "{id} est déclaré fixed_upstream mais diverge encore"
            );
        } else {
            assert!(
                diverges,
                "{id} ne diverge plus de Chrome sous l'Obscura épinglé : passer son statut \
                 à fixed_upstream dans mechanisms.toml"
            );
        }
    }
}
