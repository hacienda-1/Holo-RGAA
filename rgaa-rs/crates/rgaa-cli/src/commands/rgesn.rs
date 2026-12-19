//! Commande `rgaa rgesn` : audit éco-conception complet (navigateur) ou rejeu
//! d'une capture locale (ticket #612, ADR 0008 accepté).
//!
//! L'audit RGESN reste une démarche volontaire (ADR 0008) : la commande ne
//! calcule aucun score et n'affirme que ce qui est mesuré ou déclaré puis
//! confirmé par une personne. `audit --url` ouvre la page avec Obscura, garde
//! le jeu de preuves, l'évaluation et le rapport dans un dossier de résultats ;
//! `replay --set <jeu>` rejoue un jeu existant sans navigateur ni réseau.

use clap::{Args, Subcommand};
use rgaa_audit_rgesn::declaration::{date_valide, Declaration};
use rgaa_audit_rgesn::page::PageEvidence;
use rgaa_audit_rgesn::preuve::empreinte_contenu;
use rgaa_audit_rgesn::rapport_markdown::rendre;
use rgaa_audit_rgesn::{controles, RapportRgesn};
use rgaa_core::CriterionStatus;
use rgaa_obscura::{NetworkCapture, ObscuraBridge};
use rgaa_rgesn_agent::{appliquer_propositions, AgentConfig, PropositionIa, RgesnAgent};
use std::path::{Path, PathBuf};

use crate::CliError;

#[derive(Debug, Args)]
pub struct RgesnArgs {
    #[command(subcommand)]
    pub command: RgesnCommand,
}

/// Options partagées entre un audit et un rejeu : la déclaration, les seuils
/// de l'agence, la clé de signature, la date d'évaluation et la config.
#[derive(Debug, clap::Args)]
pub struct AuditOptions {
    /// Déclaration d'équipe YAML (`reponses` / `confirmations`).
    #[arg(long, value_name = "FICHIER")]
    declaration: Option<PathBuf>,
    /// Fichier TOML de seuils du contrôle de performance (sinon « à revoir »).
    #[arg(long, value_name = "FICHIER")]
    seuils: Option<PathBuf>,
    /// Fichier JSON d'évidence de configuration (infra, CI/CD, DB) pour critères configuration.
    #[arg(long, value_name = "FICHIER")]
    config: Option<PathBuf>,
    /// Fichier contenant la clé hexadécimale de signature des confirmations.
    /// Sans clé, les confirmations ne peuvent établir aucun verdict.
    #[arg(long, value_name = "FICHIER")]
    cle_signature: Option<PathBuf>,
    /// Date d'évaluation `AAAA-MM-JJ` (défaut : date du système).
    #[arg(long, value_name = "AAAA-MM-JJ")]
    date: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum RgesnCommand {
    /// Audit complet : ouvre la page dans le navigateur, ou rejoue une capture.
    #[command(
        name = "audit",
        about = "Audit RGESN : --url <adresse> ou --capture <fichier>"
    )]
    Audit {
        /// Adresse http(s) de la page à auditer (ouvre un navigateur).
        #[arg(long, value_name = "URL", conflicts_with = "capture")]
        url: Option<String>,
        /// Fichier JSON d'une `NetworkCapture` déjà collectée (sans navigateur).
        #[arg(long, value_name = "FICHIER", required_unless_present = "url")]
        capture: Option<PathBuf>,
        #[command(flatten)]
        options: AuditOptions,
        /// Lance l'évaluateur agentique (Rig) pour proposer des verdicts sur les
        /// exigences sans preuve. Les propositions ne sont jamais établies.
        /// Alias : `--ia`.
        #[arg(long, visible_alias = "ia", default_value_t = false)]
        agentique: bool,
        /// Nombre maximal de propositions agentiques (budget, défaut 20).
        #[arg(long, value_name = "N", default_value_t = 20)]
        agentique_max: usize,
        /// Format de sortie en mode `--capture` : `md` (défaut) ou `json`.
        #[arg(
            long,
            default_value = "md",
            value_parser = ["md", "json"],
            conflicts_with = "url"
        )]
        format: String,
        /// Écrire la sortie dans un fichier au lieu de stdout (mode `--capture`).
        #[arg(long, value_name = "FICHIER", conflicts_with = "url")]
        out: Option<PathBuf>,
        /// Dossier des résultats en mode `--url` (jeu, évaluation, rapport).
        #[arg(long, value_name = "DOSSIER", default_value = ".rgesn-audit")]
        out_dir: PathBuf,
    },
    /// Rejoue un jeu de preuves écrit par `audit --url`, sans navigateur.
    #[command(name = "replay", about = "Rejoue un jeu de preuves hors ligne")]
    Replay {
        /// Dossier du jeu (contient `capture.json`).
        #[arg(long, value_name = "DOSSIER")]
        set: PathBuf,
        #[command(flatten)]
        options: AuditOptions,
        /// Dossier où écrire l'évaluation et le rapport (défaut : le jeu).
        #[arg(long, value_name = "DOSSIER")]
        out_dir: Option<PathBuf>,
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

fn charge_declaration(path: Option<&Path>) -> Result<Option<Declaration>, CliError> {
    path.map(|path| {
        let yaml = std::fs::read_to_string(path).map_err(|error| {
            CliError::InvalidInput(format!("déclaration illisible {}: {error}", path.display()))
        })?;
        Declaration::from_yaml(&yaml).map_err(|error| CliError::InvalidInput(error.to_string()))
    })
    .transpose()
}

fn charge_seuils(path: Option<&Path>) -> Result<Option<rgaa_audit_performance::Seuils>, CliError> {
    path.map(|path| {
        let contenu = std::fs::read_to_string(path).map_err(|error| {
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
    .transpose()
}

fn charge_config(
    path: Option<&Path>,
) -> Result<Option<rgaa_config_collector::ConfigEvidence>, CliError> {
    path.map(|path| {
        let contenu = std::fs::read_to_string(path).map_err(|error| {
            CliError::invalid_input(format!(
                "fichier de config illisible {}: {error}",
                path.display()
            ))
        })?;
        serde_json::from_str(&contenu).map_err(|error| {
            CliError::invalid_input(format!(
                "fichier de config JSON invalide {}: {error}",
                path.display()
            ))
        })
    })
    .transpose()
}

fn charge_cle(path: Option<&Path>) -> Result<Option<rgaa_core::ReviewSigningKey>, CliError> {
    path.map(|path| {
        let contenu = std::fs::read_to_string(path).map_err(|error| {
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
    .transpose()
}

fn date_evaluation(date: Option<String>) -> Result<String, CliError> {
    let date = date.unwrap_or_else(|| chrono::Utc::now().format("%Y-%m-%d").to_string());
    if !date_valide(&date) {
        return Err(CliError::invalid_input(format!(
            "date d'évaluation invalide {date:?} : attendu AAAA-MM-JJ (date du calendrier)"
        )));
    }
    Ok(date)
}

/// Un audit sans document chargé (2xx) n'a rien mesuré : aucun artefact ne
/// doit être écrit et aucun verdict ne doit être présenté comme établi.
fn exiger_etape_critique(capture: &NetworkCapture) -> Result<(), CliError> {
    if capture.requests.iter().any(|r| {
        r.resource_type.as_deref() == Some("Document")
            && r.status.is_some_and(|status| (200..300).contains(&status))
    }) {
        Ok(())
    } else {
        Err(CliError::execution(
            "aucune étape critique mesurée : l'audit n'a pas eu lieu",
        ))
    }
}

/// Évalue un nombre borné d'exigences sans verdict établi avec l'agent Rig.
/// Sans configuration LLM active, l'option est refusée explicitement.
async fn proposer_agentique(
    rapport: &rgaa_audit_rgesn::RapportRgesn,
    capture: &NetworkCapture,
    page_evidence: Option<&rgaa_audit_rgesn::page::PageEvidence>,
    maximum: usize,
) -> Result<Vec<PropositionIa>, CliError> {
    let config = AgentConfig::from_env()
        .map_err(|error| CliError::execution(format!("configuration agent : {error}")))?;
    let agent = RgesnAgent::new(&config, capture.clone(), page_evidence.cloned())
        .await
        .map_err(|error| CliError::execution(error.to_string()))?;
    let mut propositions = Vec::new();
    for critere in &rapport.criteres {
        let cid = critere.id.strip_prefix("rgesn:").unwrap_or(&critere.id);
        let exigences = rgaa_core::MappingRgesn::pour_criterion(cid);
        for statut in &critere.exigences {
            if propositions.len() >= maximum {
                return Ok(propositions);
            }
            if statut.etabli || statut.proposition.is_some() {
                continue;
            }
            let Some(exigence) = exigences.iter().find(|ex| ex.id == statut.id) else {
                continue;
            };
            match agent.evaluer(cid, exigence).await {
                Ok(proposition) => propositions.push(proposition),
                Err(error) => {
                    tracing::warn!(exigence = %exigence.id, %error, "proposition agentique ignorée");
                }
            }
        }
    }
    Ok(propositions)
}

fn etat(statut: &CriterionStatus) -> &'static str {
    match statut {
        CriterionStatus::Pass => "conforme",
        CriterionStatus::Fail => "non conforme",
        CriterionStatus::NotApplicable => "sans objet (N/A)",
        CriterionStatus::NeedsReview => "à revoir",
        CriterionStatus::NotTested => "non évalué",
        CriterionStatus::Error => "erreur de collecte",
    }
}

fn lignes_criteres(rapport: &RapportRgesn) -> Vec<String> {
    rapport
        .criteres
        .iter()
        .filter(|critere| critere.controle.is_some() || !critere.exigences.is_empty())
        .map(|critere| {
            let provenance = critere
                .exigences
                .iter()
                .find_map(|exigence| exigence.provenance.as_deref())
                .or_else(|| critere.controle.as_deref().map(|_| "mesure"));
            match provenance {
                Some(provenance) => {
                    format!("{}  {} ({provenance})", critere.id, etat(&critere.statut))
                }
                None => format!("{}  {}", critere.id, etat(&critere.statut)),
            }
        })
        .collect()
}

/// Écrit le jeu de preuves, l'évaluation JSON et le rapport Markdown.
/// L'identifiant est l'empreinte canonique de la capture — deux audits d'une
/// même page produisent le même dossier, ce qui permet de rejouer le jeu.
fn ecrire_resultats(
    dossier: &Path,
    capture: &NetworkCapture,
    page_evidence: Option<&PageEvidence>,
    rapport: &RapportRgesn,
    date: &str,
) -> Result<(PathBuf, PathBuf, PathBuf), CliError> {
    let valeur = serde_json::to_value(capture)
        .map_err(|error| CliError::execution(format!("capture non sérialisable : {error}")))?;
    let empreinte_valeur = match page_evidence {
        Some(page) => serde_json::json!({"capture": &valeur, "page_evidence": page}),
        None => valeur,
    };
    let empreinte = empreinte_contenu(&empreinte_valeur)
        .trim_start_matches("sha256:")
        .to_owned();
    let jeu = dossier.join("jeux").join(&empreinte);
    let evaluations = dossier.join("evaluations");
    let rapports = dossier.join("rapports");
    for dir in [&jeu, &evaluations, &rapports] {
        std::fs::create_dir_all(dir).map_err(|error| {
            CliError::execution(format!("dossier {} non créé : {error}", dir.display()))
        })?;
    }
    let capture_path = jeu.join("capture.json");
    let evaluation_path = evaluations.join(format!("{date}-{empreinte}.json"));
    let rapport_path = rapports.join(format!("{date}-{empreinte}.md"));
    let capture_json = serde_json::to_string_pretty(capture)
        .map_err(|error| CliError::execution(format!("jeu non sérialisable : {error}")))?;
    let evaluation_json = serde_json::to_string_pretty(rapport)
        .map_err(|error| CliError::execution(format!("évaluation non sérialisable : {error}")))?;
    std::fs::write(&capture_path, capture_json).map_err(|error| {
        CliError::execution(format!("jeu non écrit {}: {error}", capture_path.display()))
    })?;
    if let Some(page_evidence) = page_evidence {
        let page_path = jeu.join("page_evidence.json");
        let page_json = serde_json::to_string_pretty(page_evidence).map_err(|error| {
            CliError::execution(format!("preuve de page non sérialisable : {error}"))
        })?;
        std::fs::write(&page_path, page_json).map_err(|error| {
            CliError::execution(format!(
                "preuve de page non écrite {}: {error}",
                page_path.display()
            ))
        })?;
    }
    std::fs::write(&evaluation_path, evaluation_json).map_err(|error| {
        CliError::execution(format!(
            "évaluation non écrite {}: {error}",
            evaluation_path.display()
        ))
    })?;
    std::fs::write(&rapport_path, rendre(rapport)).map_err(|error| {
        CliError::execution(format!(
            "rapport non écrit {}: {error}",
            rapport_path.display()
        ))
    })?;
    Ok((capture_path, evaluation_path, rapport_path))
}

fn charge_preuve_page(dossier: &Path) -> Result<Option<PageEvidence>, CliError> {
    let chemin = dossier.join("page_evidence.json");
    if !chemin.exists() {
        return Ok(None);
    }
    let contenu = std::fs::read_to_string(&chemin).map_err(|error| {
        CliError::invalid_input(format!(
            "preuve de page illisible {}: {error}",
            chemin.display()
        ))
    })?;
    let valeur = serde_json::from_str(&contenu).map_err(|error| {
        CliError::invalid_input(format!(
            "preuve de page JSON invalide {}: {error}",
            chemin.display()
        ))
    })?;
    PageEvidence::depuis_json(&valeur)
        .map(Some)
        .map_err(|error| {
            CliError::invalid_input(format!(
                "preuve de page invalide {}: {error}",
                chemin.display()
            ))
        })
}

/// Ouvre la page avec Obscura et garde la capture réseau + preuve de page.
/// Le filtre d'hôtes est volontairement étroit : l'hôte de la page, ses
/// sous-domaines, et les hôtes explicitement contrôlés dans `controles.toml`.
async fn capture_depuis_url(url: &str) -> Result<(NetworkCapture, Option<PageEvidence>), CliError> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|error| CliError::invalid_input(format!("--url invalide : {error}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(CliError::invalid_input(
            "--url : attendu une adresse http ou https absolue",
        ));
    }
    let Some(hote) = parsed.host_str().map(str::to_owned) else {
        return Err(CliError::invalid_input("--url : hôte absent"));
    };
    let domaines: Vec<String> = controles()
        .map(|controles| controles.domaines_controles.clone())
        .unwrap_or_default();
    // Filtre au plus près de la page : l'hôte servi et ses sous-domaines
    // réels, plus la liste blanche explicite. L'approximation « deux derniers
    // labels » de `domaine_enregistrable` élargirait la collecte à des tiers
    // (`www.service.gouv.fr` → `gouv.fr`, pareil pour co.uk / com.au).
    let autoriser = move |candidat: &str| -> bool {
        candidat == hote
            || candidat.ends_with(&format!(".{hote}"))
            || domaines.iter().any(|d| d == candidat)
    };

    let mut bridge = ObscuraBridge::from_env()
        .with_ephemeral_port()
        .map_err(|error| {
            CliError::execution(format!("port CDP éphémère indisponible : {error}"))
        })?;
    bridge
        .start_server()
        .await
        .map_err(|error| CliError::execution(format!("navigateur indisponible : {error}")))?;

    // Script de preuve de page (une seule évaluation, lecture seule)
    let script_preuve = rgaa_audit_rgesn::page::SCRIPT_PREUVE_PAGE;

    let (capture, page_json) = bridge
        .capture_network_with_evidence(url, Some(&autoriser), script_preuve)
        .await
        .map_err(|error| CliError::execution(format!("capture réseau échouée : {error}")))?;

    let page_evidence = page_json
        .map(|json| {
            PageEvidence::depuis_json(&json)
                .map_err(|error| CliError::execution(format!("preuve de page invalide : {error}")))
        })
        .transpose()?;

    Ok((capture, page_evidence))
}

/// Exécute la commande. Retourne un code de sortie.
pub async fn run(args: RgesnArgs) -> Result<i32, CliError> {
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
            url,
            capture,
            options,
            agentique,
            agentique_max,
            format,
            out,
            out_dir,
        } => {
            // Les déclarations sont validées avant l'ouverture du navigateur.
            let declaration = charge_declaration(options.declaration.as_deref())?;
            let seuils = charge_seuils(options.seuils.as_deref())?;
            let config = charge_config(options.config.as_deref())?;
            let cle = charge_cle(options.cle_signature.as_deref())?;
            let date = date_evaluation(options.date)?;

            let url_mode = url.is_some();
            let (capture, page_evidence) = match url {
                Some(url) => capture_depuis_url(&url).await?,
                None => {
                    let path = capture.expect("--capture requis sans --url");
                    let capture: NetworkCapture =
                        serde_json::from_str(&std::fs::read_to_string(&path).map_err(|error| {
                            CliError::InvalidInput(format!(
                                "capture illisible {}: {error}",
                                path.display()
                            ))
                        })?)
                        .map_err(|error| {
                            CliError::InvalidInput(format!("capture JSON invalide : {error}"))
                        })?;
                    (capture, None)
                }
            };
            let mut rapport = RapportRgesn::auditer_avec_config(
                Some(&capture),
                page_evidence.as_ref(),
                config.as_ref(),
                declaration.as_ref(),
                &date,
                seuils.as_ref(),
                cle.as_ref(),
            );

            if agentique {
                let propositions =
                    proposer_agentique(&rapport, &capture, page_evidence.as_ref(), agentique_max)
                        .await?;
                let nombre = propositions.len();
                appliquer_propositions(&mut rapport, &propositions);
                eprintln!("propositions agentiques : {nombre} (à confirmer, non signées)");
            }

            if url_mode {
                // Vérifier avant toute écriture : sinon les artefacts
                // affirment des verdicts que l'erreur désavoue.
                exiger_etape_critique(&capture)?;
                let (jeu, evaluation, rapport_md) =
                    ecrire_resultats(&out_dir, &capture, page_evidence.as_ref(), &rapport, &date)?;
                for ligne in lignes_criteres(&rapport) {
                    println!("{ligne}");
                }
                println!("{}", jeu.display());
                println!("{}", evaluation.display());
                println!("{}", rapport_md.display());
                Ok(0)
            } else {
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
                Ok(0)
            }
        }
        RgesnCommand::Replay {
            set,
            options,
            out_dir,
        } => {
            let capture_path = set.join("capture.json");
            let capture: NetworkCapture =
                serde_json::from_str(&std::fs::read_to_string(&capture_path).map_err(|error| {
                    CliError::invalid_input(format!(
                        "jeu illisible {}: {error}",
                        capture_path.display()
                    ))
                })?)
                .map_err(|error| CliError::invalid_input(format!("jeu JSON invalide : {error}")))?;
            let date = date_evaluation(options.date)?;
            let declaration = charge_declaration(options.declaration.as_deref())?;
            let seuils = charge_seuils(options.seuils.as_deref())?;
            let config = charge_config(options.config.as_deref())?;
            let cle = charge_cle(options.cle_signature.as_deref())?;
            let page_evidence = charge_preuve_page(&set)?;
            let rapport = RapportRgesn::auditer_avec_config(
                Some(&capture),
                page_evidence.as_ref(),
                config.as_ref(),
                declaration.as_ref(),
                &date,
                seuils.as_ref(),
                cle.as_ref(),
            );
            exiger_etape_critique(&capture)?;
            let dossier = out_dir.unwrap_or_else(|| set.clone());
            let (jeu, evaluation, rapport_md) =
                ecrire_resultats(&dossier, &capture, page_evidence.as_ref(), &rapport, &date)?;
            for ligne in lignes_criteres(&rapport) {
                println!("{ligne}");
            }
            println!("{}", jeu.display());
            println!("{}", evaluation.display());
            println!("{}", rapport_md.display());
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
                assert_eq!(capture, Some(PathBuf::from("capture.json")));
                assert_eq!(format, "json");
            }
            _ => panic!("sous-commande inattendue"),
        }
    }

    #[test]
    fn audit_par_url_et_replay_sont_analysables() {
        let url = TestCli::try_parse_from(["rgesn", "audit", "--url", "https://exemple.test/"])
            .expect("--url seul suffit");
        assert!(matches!(
            url.command,
            RgesnCommand::Audit { url: Some(_), .. }
        ));
        let replay =
            TestCli::try_parse_from(["rgesn", "replay", "--set", "jeu"]).expect("replay valide");
        assert!(matches!(replay.command, RgesnCommand::Replay { .. }));
    }

    #[test]
    fn le_mode_agentique_est_analysable() {
        let parsed = TestCli::try_parse_from([
            "rgesn",
            "audit",
            "--url",
            "https://exemple.test/",
            "--agentique",
            "--agentique-max",
            "5",
        ])
        .expect("arguments valides");
        match parsed.command {
            RgesnCommand::Audit {
                agentique,
                agentique_max,
                ..
            } => {
                assert!(agentique);
                assert_eq!(agentique_max, 5);
            }
            _ => panic!("sous-commande inattendue"),
        }
    }

    #[test]
    fn l_alias_ia_active_le_mode_agentique() {
        let parsed =
            TestCli::try_parse_from(["rgesn", "audit", "--capture", "capture.json", "--ia"])
                .expect("alias --ia accepté");
        match parsed.command {
            RgesnCommand::Audit { agentique, .. } => assert!(agentique),
            _ => panic!("sous-commande inattendue"),
        }
    }

    #[test]
    fn url_et_capture_sont_incompatibles() {
        assert!(TestCli::try_parse_from([
            "rgesn",
            "audit",
            "--url",
            "https://exemple.test/",
            "--capture",
            "capture.json"
        ])
        .is_err());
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

    #[test]
    fn une_capture_sans_document_charge_est_refusee() {
        let capture = NetworkCapture::default();
        assert!(exiger_etape_critique(&capture).is_err());
        let mut capture = NetworkCapture::default();
        capture.requests.push(rgaa_obscura::NetworkRequest {
            id: "doc".to_owned(),
            url: "https://exemple.test/".to_owned(),
            status: Some(200),
            resource_type: Some("Document".to_owned()),
            transferred_bytes: None,
            decoded_bytes: None,
            third_party: false,
            response_headers: Default::default(),
            remote_ip: None,
            tls_protocol: None,
        });
        assert!(exiger_etape_critique(&capture).is_ok());
    }

    #[test]
    fn une_date_invalide_est_refusee_avant_tout_audit() {
        assert!(date_evaluation(Some("2026-99-99".to_owned())).is_err());
        assert_eq!(
            date_evaluation(Some("2026-12-18".to_owned())).expect("date valide"),
            "2026-12-18"
        );
    }

    #[test]
    fn les_lignes_criteres_ne_portent_pas_de_score() {
        let rapport = RapportRgesn::auditer(None, None);
        let lignes = lignes_criteres(&rapport);
        assert!(!lignes.is_empty());
        assert!(lignes.iter().all(|ligne| !ligne.contains("score")));
    }

    #[test]
    fn le_jeu_url_conserve_la_preuve_de_page_pour_le_replay() {
        let dossier = tempfile::tempdir().expect("dossier temporaire");
        let capture = NetworkCapture::default();
        let page = PageEvidence {
            url: Some("https://example.test:8443/page".into()),
            ..Default::default()
        };
        let rapport = RapportRgesn::auditer(None, None);

        ecrire_resultats(
            dossier.path(),
            &capture,
            Some(&page),
            &rapport,
            "2026-12-19",
        )
        .expect("écrire le jeu");
        let jeu = dossier
            .path()
            .join("jeux")
            .read_dir()
            .expect("jeux")
            .next()
            .expect("jeu")
            .expect("entrée de jeu")
            .path();
        let preuve = charge_preuve_page(&jeu)
            .expect("charger la preuve")
            .expect("preuve présente");

        assert_eq!(preuve.url, page.url);
    }

    #[test]
    fn une_preuve_de_page_malformee_est_refusee() {
        let dossier = tempfile::tempdir().expect("dossier temporaire");
        let chemin = dossier.path().join("page_evidence.json");
        std::fs::write(&chemin, "\"not-json-object\"").expect("écrire la preuve");

        assert!(charge_preuve_page(dossier.path()).is_err());
    }
}
