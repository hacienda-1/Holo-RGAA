//! Issue #738: every sidecar of a catalogued agency plugin follows the
//! existing P-00 §7 bis contract (#417): the real loader discovers it and the
//! real protocol gets a valid proof from it. Nothing is skipped silently.

use rgaa_analysis::{run_plugin, sidecar};
use std::path::PathBuf;

#[tokio::test]
async fn catalogued_agency_sidecars_follow_the_sidecar_contract() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let text = std::fs::read_to_string(repo.join("agency-plugins/catalogue.json"))
        .expect("agency-plugins/catalogue.json");
    let catalogue: serde_json::Value = serde_json::from_str(&text).expect("catalogue JSON");
    let entries = catalogue["plugins"].as_array().expect("plugins array");
    let mut checked = 0;
    for entry in entries {
        let sidecars = repo
            .join(entry["chemin"].as_str().expect("chemin"))
            .join("sidecars");
        let declared = std::fs::read_dir(&sidecars)
            .map(|dirs| {
                dirs.filter_map(|dir| dir.ok())
                    .filter(|dir| dir.path().join("sidecar.toml").is_file())
                    .count()
            })
            .unwrap_or(0);
        let plugins = sidecar::discover(&sidecars);
        assert_eq!(
            plugins.len(),
            declared,
            "{}: a sidecar.toml was rejected by the loader",
            sidecars.display()
        );
        for plugin in &plugins {
            let proofs = run_plugin(plugin, "https://example.test", &serde_json::json!({}))
                .await
                .unwrap_or_else(|error| panic!("{}: {error}", plugin.manifest().id));
            assert!(!proofs.is_empty(), "{}: no proof", plugin.manifest().id);
            checked += 1;
        }
    }
    assert!(
        checked > 0,
        "the catalogue must exercise at least one sidecar"
    );
}
