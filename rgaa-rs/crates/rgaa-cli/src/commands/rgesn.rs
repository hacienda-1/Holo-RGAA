//! Commande `rgaa rgesn` : audit éco-conception à partir d'une capture réseau
//! locale, sans navigateur ni réseau (ticket #612).
//!
//! L'audit RGESN reste une démarche volontaire (ADR 0008) : la commande ne
//! calcule aucun score et n'affirme que ce qui est mesuré ou déclaré puis
//! confirmé par une personne.

use clap::{Args, Subcommand};
use rgaa_audit_rgesn::declaration::{date_valide, Declaration};
use rgaa_audit_rgesn::rapport_markdown::rendre;
use rgaa_audit_rgesn::RapportRgesn;
use rgaa_obscura::NetworkCapture;
use std::path::PathBuf;

use crate::CliError;

#[derive(Debug, Args)]
pub struct RgesnArgs {
    #[command(subcommand)]
    pub command: RgesnCommand,
}

#[derive(Debug, Subcommand)]
pub enum RgesnCommand {
    /// Audit les 78 critères à partir d'une capture réseau JSON.
    #[command(name = "audit", about = "Audit RGESN depuis une capture réseau locale")]
    Audit {
        /// Fichier JSON d'une `NetworkCapture` (sortie de `rgaa-obscura`).
        #[arg(long, value_name = "FICHIER")]
        capture: PathBuf,
        /// Déclaration d'équipe YAML (`reponses` / `confirmations`).
        #[arg(long, value_name = "FICHIER")]
        declaration: Option<PathBuf>,
        /// Fichier TOML de seuils du contrôle de performance (sinon « à revoir »).
        #[arg(long, value_name = "FICHIER")]
        seuils: Option<PathBuf>,
        /// Fichier contenant la clé hexadécimale de signature des confirmations.
        /// Sans clé, les confirmations ne peuvent établir aucun verdict.
        #[arg(long, value_name = "FICHIER")]
        cle_signature: Option<PathBuf>,
        /// Date d'évaluation `AAAA-MM-JJ` (défaut : date du système).
        #[arg(long, value_name = "AAAA-MM-JJ")]
        date: Option<String>,
        /// Format de sortie : `md` (défaut) ou `json`.
        #[arg(long, default_value = "md", value_parser = ["md", "json"])]
        format: String,
        /// Écrire le rapport dans un fichier au lieu de stdout.
        #[arg(long, value_name = "FICHIER")]
        out: Option<PathBuf>,
    },
    /// Affiche le référentiel chargé (78 critères, provenance) sans auditer.
    #[command(name = "referentiel", about = "Affiche le référentiel RGESN chargé")]
    Referentiel,
}

fn hex_decode(texte: &str) -> Option<Vec<u8>> {
    let nettoye: String = texte.chars().filter(|c| !c.is_whitespace()).collect();
    if nettoye.is_empty() || !nettoye.len().is_multiple_of(2) {
        return None;
    }
    (0..nettoye.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&nettoye[i..i + 2], 16).ok())
        .collect()
}

/// Exécute la commande. Retourne un code de sortie.
pub fn run(args: RgesnArgs) -> Result<i32, CliError> {
    match args.command {
        RgesnCommand::Referentiel => {
            println!(
                "RGESN {} — {} critères\nSource : {}",
                rgaa_core::RgesnCatalog::version(),
                rgaa_core::RgesnCatalog::count(),
                rgaa_core::RgesnCatalog::source().unwrap_or("non renseignée")
            );
            Ok(0)
        }
        RgesnCommand::Audit {
            capture,
            declaration,
            seuils,
            cle_signature,
            date,
            format,
            out,
        } => {
            let capture: NetworkCapture =
                serde_json::from_str(&std::fs::read_to_string(&capture).map_err(|error| {
                    CliError::InvalidInput(format!(
                        "capture illisible {}: {error}",
                        capture.display()
                    ))
                })?)
                .map_err(|error| {
                    CliError::InvalidInput(format!("capture JSON invalide : {error}"))
                })?;
            let declaration = declaration
                .map(|path| {
                    let yaml = std::fs::read_to_string(&path).map_err(|error| {
                        CliError::InvalidInput(format!(
                            "déclaration illisible {}: {error}",
                            path.display()
                        ))
                    })?;
                    Declaration::from_yaml(&yaml)
                        .map_err(|error| CliError::InvalidInput(error.to_string()))
                })
                .transpose()?;
            let seuils = seuils
                .map(|path| {
                    let contenu = std::fs::read_to_string(&path).map_err(|error| {
                        CliError::invalid_input(format!(
                            "fichier de seuils illisible {}: {error}",
                            path.display()
                        ))
                    })?;
                    rgaa_audit_performance::Seuils::from_toml(&contenu).map_err(|error| {
                        CliError::invalid_input(format!(
                            "fichier de seuils invalide {}: {error}",
                            path.display()
                        ))
                    })
                })
                .transpose()?;
            let cle_signature = cle_signature
                .map(|path| {
                    let contenu = std::fs::read_to_string(&path).map_err(|error| {
                        CliError::invalid_input(format!(
                            "clé de signature illisible {}: {error}",
                            path.display()
                        ))
                    })?;
                    let octets = hex_decode(contenu.trim()).ok_or_else(|| {
                        CliError::invalid_input(format!(
                            "clé de signature {} : hexadécimal invalide",
                            path.display()
                        ))
                    })?;
                    if octets.is_empty() {
                        return Err(CliError::invalid_input(format!(
                            "clé de signature {} vide",
                            path.display()
                        )));
                    }
                    Ok(rgaa_core::ReviewSigningKey::new(octets))
                })
                .transpose()?;
            let date = match date {
                Some(date) => date,
                None => chrono::Utc::now().format("%Y-%m-%d").to_string(),
            };
            if !date_valide(&date) {
                return Err(CliError::invalid_input(format!(
                    "date d'évaluation invalide {date:?} : attendu AAAA-MM-JJ (date du calendrier)"
                )));
            }
            let rapport = RapportRgesn::auditer_avec(
                Some(&capture),
                declaration.as_ref(),
                &date,
                seuils.as_ref(),
                cle_signature.as_ref(),
            );
            let sortie = if format == "json" {
                serde_json::to_string_pretty(&rapport)
                    .map_err(|error| CliError::InvalidInput(error.to_string()))?
            } else {
                rendre(&rapport)
            };
            match out {
                Some(path) => {
                    std::fs::write(&path, sortie).map_err(|error| {
                        CliError::InvalidInput(format!(
                            "rapport non écrit {}: {error}",
                            path.display()
                        ))
                    })?;
                    println!("{}", path.display());
                }
                None => println!("{sortie}"),
            }
            // Un audit RGESN n'est pas un score : aucun code d'erreur basé sur
            // un taux. Seule une sortie invalide échoue (ci-dessus).
            Ok(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct TestCli {
        #[command(subcommand)]
        command: RgesnCommand,
    }

    #[test]
    fn la_commande_rgesn_est_analysable() {
        let parsed = TestCli::try_parse_from([
            "rgesn",
            "audit",
            "--capture",
            "capture.json",
            "--format",
            "json",
        ])
        .expect("arguments valides");
        match parsed.command {
            RgesnCommand::Audit {
                capture, format, ..
            } => {
                assert_eq!(capture, PathBuf::from("capture.json"));
                assert_eq!(format, "json");
            }
            _ => panic!("sous-commande inattendue"),
        }
    }

    #[test]
    fn un_format_inconnu_est_refuse() {
        assert!(TestCli::try_parse_from([
            "rgesn",
            "audit",
            "--capture",
            "capture.json",
            "--format",
            "pdf"
        ])
        .is_err());
    }
}
