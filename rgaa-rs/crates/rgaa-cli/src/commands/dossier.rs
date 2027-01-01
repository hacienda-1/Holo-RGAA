//! `rgaa audit dossier` (#562) : le dossier de mission du stockage Local, par la
//! même opération que les outils MCP `dossier.*` (`rgaa_mcp::tools::dossier`), donc
//! avec le même contrat.
//!
//! `--declared-actor` est un texte libre déclaré : il n'est pas authentifié.

use rgaa_local_store::{Storage, StorageError};
use rgaa_mcp::tools::dossier;
use serde_json::Value;

use crate::commands::{write_output, CommonArgs};
use crate::CliError;

/// Arguments de `rgaa audit dossier`. `--output` reçoit la réponse JSON.
#[derive(Debug, clap::Args)]
pub struct DossierArgs {
    #[clap(flatten)]
    pub common: CommonArgs,
    #[command(subcommand)]
    pub command: DossierCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum DossierCommand {
    /// Crée un dossier (étape `cadrage`) et affiche son identifiant.
    Creer {
        #[clap(long)]
        client: String,
        #[clap(long)]
        site: String,
        /// Périmètre que le client a autorisé.
        #[clap(long)]
        perimetre: String,
        /// Défaut : RGAA 4.1.2.
        #[clap(long)]
        referentiel_version: Option<String>,
        /// Défaut : la version de rgaa-cli.
        #[clap(long)]
        moteur_version: Option<String>,
        #[clap(long)]
        declared_actor: Option<String>,
    },
    /// Liste les dossiers, le plus récemment modifié d'abord.
    Lister {
        #[clap(long, default_value_t = 50)]
        limit: u32,
    },
    /// Rattache un audit déjà stocké au dossier.
    Rattacher {
        #[clap(long)]
        dossier: String,
        #[clap(long)]
        audit: String,
        /// D'où vient l'audit. Défaut : cli.
        #[clap(long)]
        source: Option<String>,
    },
    /// Change explicitement l'étape courante et l'ajoute au journal.
    Etape {
        #[clap(long)]
        dossier: String,
        #[clap(long)]
        etape: String,
        #[clap(long)]
        declared_actor: Option<String>,
        #[clap(long)]
        reason: Option<String>,
    },
    /// Consigne une décision humaine : acteur, justification et preuve sont obligatoires.
    Decider {
        #[clap(long)]
        dossier: String,
        #[clap(long)]
        declared_actor: String,
        #[clap(long)]
        reason: String,
        /// Référence de la preuve, par exemple `audit-1#contraste`.
        #[clap(long)]
        evidence_ref: String,
        /// Détail JSON ; une clé qui nomme un cookie ou un secret de session est refusée.
        #[clap(long, value_name = "JSON")]
        detail: Option<String>,
    },
    /// Affiche le dossier, ses snapshots et son journal complet (pour le reprendre).
    Journal {
        #[clap(long)]
        dossier: String,
    },
}

fn refus(error: StorageError) -> CliError {
    match error {
        StorageError::InvalidDossier(_) | StorageError::NotFound(_) => {
            CliError::invalid_input(error.to_string())
        }
        other => CliError::execution(other.to_string()),
    }
}

/// Exécute la commande sur `store` et renvoie la réponse JSON.
pub fn executer(store: &Storage, command: DossierCommand) -> Result<Value, CliError> {
    let operation = match command {
        DossierCommand::Creer {
            client,
            site,
            perimetre,
            referentiel_version,
            moteur_version,
            declared_actor,
        } => dossier::creer(dossier::DossierCreerInput {
            client,
            site,
            perimetre,
            referentiel_version,
            moteur_version: Some(
                moteur_version.unwrap_or_else(|| format!("rgaa-cli {}", env!("CARGO_PKG_VERSION"))),
            ),
            declared_actor,
        }),
        DossierCommand::Lister { limit } => dossier::lister(dossier::DossierListerInput { limit }),
        DossierCommand::Rattacher {
            dossier: dossier_id,
            audit,
            source,
        } => dossier::rattacher_audit(dossier::DossierRattacherInput {
            dossier_id,
            audit_id: audit,
            source: Some(source.unwrap_or_else(|| "cli".to_owned())),
        }),
        DossierCommand::Etape {
            dossier: dossier_id,
            etape,
            declared_actor,
            reason,
        } => dossier::changer_etape(dossier::DossierEtapeInput {
            dossier_id,
            etape,
            declared_actor,
            reason,
        }),
        DossierCommand::Decider {
            dossier: dossier_id,
            declared_actor,
            reason,
            evidence_ref,
            detail,
        } => {
            let detail = detail
                .map(|raw| serde_json::from_str(&raw))
                .transpose()
                .map_err(|error| CliError::invalid_input(format!("--detail invalide : {error}")))?;
            dossier::noter_arbitrage(dossier::DossierDecisionInput {
                dossier_id,
                declared_actor,
                reason,
                evidence_ref,
                detail,
            })
        }
        DossierCommand::Journal {
            dossier: dossier_id,
        } => dossier::journal(dossier::DossierRefInput { dossier_id }),
    };
    operation(store).map_err(refus)
}

pub fn run(args: DossierArgs) -> Result<i32, CliError> {
    let path = rgaa_local_store::default_db_path()
        .map_err(|e| CliError::execution(format!("chemin de la base locale : {e}")))?;
    let store = Storage::new(&path)
        .map_err(|e| CliError::execution(format!("ouverture de la base locale : {e}")))?;
    let value = executer(&store, args.command)?;
    let json = serde_json::to_string_pretty(&value)
        .map_err(|e| CliError::execution(format!("sérialisation de la réponse : {e}")))?;
    write_output(&args.common.output, &json)?;
    Ok(0)
}
