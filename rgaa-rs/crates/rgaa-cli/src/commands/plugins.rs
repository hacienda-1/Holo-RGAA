//! `rgaa plugins list` — the compiled plugin catalog (P-00 §7).
//! `rgaa plugins attach` — stores plugin proofs in an audit bundle (#430).

use std::path::{Path, PathBuf};

use crate::CliError;
use clap::Subcommand;
use indexmap::IndexMap;

#[derive(Debug, clap::Args)]
pub struct PluginsArgs {
    #[command(subcommand)]
    pub command: PluginsCommand,
}

#[derive(Debug, Subcommand)]
pub enum PluginsCommand {
    /// List compiled analysis plugins, their tests and required models.
    List,
    /// Attach the proofs of a plugin run (`a11y.run_analysis_plugin` output)
    /// to an audit, so the report declares the screen reader that really ran.
    Attach {
        /// Audit bundle, or `audit analyze` JSON (written back as a bundle).
        #[arg(long, value_name = "AUDIT")]
        input: PathBuf,
        /// JSON file: `{"preuves": [...]}` or a bare array of proofs.
        #[arg(long, value_name = "PREUVES")]
        preuves: PathBuf,
        /// Where to write the bundle (default: `--input`).
        #[arg(long, value_name = "BUNDLE")]
        output: Option<PathBuf>,
    },
}

pub async fn run(args: PluginsArgs) -> Result<i32, CliError> {
    match args.command {
        PluginsCommand::List => list(),
        PluginsCommand::Attach {
            input,
            preuves,
            output,
        } => attach(&input, &preuves, output.as_deref().unwrap_or(&input)),
    }
}

/// Parses proofs as `rgaa-analysis` emits them; one invalid proof refuses the whole file.
fn parse_preuves(raw: &str) -> Result<Vec<rgaa_analysis::Preuve>, CliError> {
    let value: serde_json::Value = serde_json::from_str(raw)
        .map_err(|error| CliError::invalid_input(format!("invalid proofs JSON: {error}")))?;
    let list = match value {
        serde_json::Value::Object(mut object) => object
            .remove("preuves")
            .ok_or_else(|| CliError::invalid_input("proofs JSON has no `preuves` field"))?,
        other => other,
    };
    serde_json::from_value(list)
        .map_err(|error| CliError::invalid_input(format!("invalid proof: {error}")))
}

fn attach(input: &Path, preuves: &Path, output: &Path) -> Result<i32, CliError> {
    let mut bundle = crate::commands::report::load_bundle_from_path(input)?;
    let raw = std::fs::read_to_string(preuves)
        .map_err(|error| CliError::execution(format!("failed to read proofs: {error}")))?;
    let parsed = parse_preuves(&raw)?;
    let count = parsed.len();
    for preuve in parsed {
        let value =
            serde_json::to_value(preuve).map_err(|error| CliError::execution(error.to_string()))?;
        if !bundle.preuves_plugins.contains(&value) {
            bundle.preuves_plugins.push(value);
        }
    }
    bundle.actualiser_empreinte();
    let bytes = serde_json::to_vec_pretty(&bundle)
        .map_err(|error| CliError::execution(error.to_string()))?;
    crate::commands::review::write_atomically(output, &bytes)
        .map_err(|error| CliError::execution(format!("failed to write bundle: {error}")))?;
    println!("{count} preuve(s) attachée(s) à {}", output.display());
    Ok(0)
}

/// Prints one line per plugin, then flags every RGAA test served twice.
fn list() -> Result<i32, CliError> {
    let registry =
        rgaa_plugins::default_registry().map_err(|error| CliError::execution(error.to_string()))?;
    for plugin in registry.iter() {
        let info = plugin.info();
        println!("{} {}", info.id, info.version);
        println!("  tests: {}", info.tests.join(", "));
        if info.models.is_empty() {
            println!("  models: aucun");
        } else {
            for model in &info.models {
                println!(
                    "  model: {} ({}) — {}",
                    model.nom,
                    model.licence,
                    if model.present { "présent" } else { "absent" }
                );
            }
        }
        if let Some(command) = &info.commande {
            println!("  commande: {command}");
            if let Some(hash) = &info.sha256_executable {
                println!("  sha256: {hash}");
            }
        }
    }

    let duplicates = registry.duplicate_tests();
    if !duplicates.is_empty() {
        println!("tests servis par plusieurs plugins :");
        print_duplicates(&duplicates);
    }
    Ok(0)
}

fn print_duplicates(duplicates: &IndexMap<String, Vec<String>>) {
    for (test, providers) in duplicates {
        println!("  {test}: {}", providers.join(", "));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_reporting_keeps_the_registry_order() {
        let mut duplicates = IndexMap::new();
        duplicates.insert(
            "1.1.1".to_owned(),
            vec!["echo".to_owned(), "other".to_owned()],
        );
        assert_eq!(duplicates.keys().next(), Some(&"1.1.1".to_owned()));
    }

    fn preuve() -> serde_json::Value {
        serde_json::json!({
            "plugin": "screenreader-nvda", "version_plugin": "0.1.0", "version_modele": null,
            "tests": ["7.1.1"], "sujet": "Page", "portee": "Mesuree",
            "mesures": {"environnement": "NVDA 2026.3.1 + Firefox 141.0"},
            "indice": null, "artefacts": [], "empreinte_entree": "sha256:0"
        })
    }

    #[test]
    fn proofs_attach_to_a_bundle_once_and_reach_the_report() {
        let dir = tempfile::tempdir().expect("tempdir");
        let audit = dir.path().join("audit.json");
        let bundle = rgaa_core::AuditBundle::new("a", "https://example.test", Default::default());
        std::fs::write(&audit, serde_json::to_vec(&bundle).expect("json")).expect("write");
        let proofs = dir.path().join("preuves.json");
        std::fs::write(
            &proofs,
            serde_json::json!({"preuves": [preuve()]}).to_string(),
        )
        .expect("write");

        attach(&audit, &proofs, &audit).expect("attach");
        attach(&audit, &proofs, &audit).expect("attach twice");

        let stored = crate::commands::report::load_bundle_from_path(&audit).expect("bundle");
        assert_eq!(stored.preuves_plugins.len(), 1);
        let texte =
            rgaa_report::environnements_en_texte(&rgaa_report::environnements_du_bundle(&stored));
        assert!(texte.contains("NVDA 2026.3.1"), "{texte}");
    }

    #[test]
    fn a_malformed_proof_refuses_the_whole_file() {
        let mut broken = preuve();
        broken["portee"] = serde_json::json!("certaine");
        let raw = serde_json::json!([preuve(), broken]).to_string();
        assert!(parse_preuves(&raw).is_err());
        assert_eq!(
            parse_preuves(&serde_json::json!([preuve()]).to_string())
                .expect("ok")
                .len(),
            1
        );
    }
}
