//! Export commands: audit artefacts in interoperable formats.

use std::path::PathBuf;

use rgaa_core::AuditResult;

use crate::commands::{write_output, CommonArgs};
use crate::CliError;

/// Arguments for the `export` command group.
#[derive(Debug, clap::Args)]
pub struct ExportArgs {
    #[command(subcommand)]
    pub command: ExportCommand,
}

/// Available exports.
#[derive(Debug, clap::Subcommand)]
pub enum ExportCommand {
    /// Export the criteria × pages grid in the Ara CSV format.
    Grille(GrilleArgs),
    /// Push the human review decisions to a self-hosted Ara instance.
    Ara(AraArgs),
    /// Assemble the downloadable delivery package and its manual publication checklist.
    Paquet(PaquetArgs),
}

impl ExportCommand {
    /// Returns the [`CommonArgs`] flattened into the selected export.
    pub fn common(&self) -> &CommonArgs {
        match self {
            Self::Grille(args) => &args.common,
            Self::Ara(args) => &args.common,
            Self::Paquet(args) => &args.common,
        }
    }
}

/// Arguments for `rgaa export grille <audit> --format csv`.
#[derive(Debug, clap::Args)]
pub struct GrilleArgs {
    /// Shared CLI options, including `--format` and `--output`.
    #[clap(flatten)]
    pub common: CommonArgs,
    /// Path to the saved audit JSON (as written by `rgaa audit analyze --format json`).
    pub audit: PathBuf,
}

/// Dispatches an export subcommand.
pub async fn dispatch(command: ExportCommand) -> Result<i32, CliError> {
    match command {
        ExportCommand::Grille(args) => run(args),
        ExportCommand::Ara(args) => run_ara(args).await,
        ExportCommand::Paquet(args) => run_paquet(&args),
    }
}

/// Arguments for `rgaa export paquet` (#565): nothing is published, the package is only written.
#[derive(Debug, clap::Args)]
pub struct PaquetArgs {
    /// Shared CLI options.
    #[clap(flatten)]
    pub common: CommonArgs,
    /// Audit bundle JSON.
    #[clap(long, value_name = "BUNDLE")]
    pub input: PathBuf,
    /// Export pack JSON (sample pages, feedback contact, derogations).
    #[clap(long, value_name = "PACK")]
    pub pack: PathBuf,
    /// Directory the package is written to (empty or absent).
    #[clap(long, value_name = "DIR")]
    pub dossier: PathBuf,
    /// Name of the audited service, as shown in the declaration.
    #[clap(long)]
    pub service: String,
    /// Organisation making the declaration.
    #[clap(long)]
    pub organisme: String,
    /// Technology used by the service (repeatable).
    #[clap(long = "technologie")]
    pub technologies: Vec<String>,
    /// Public URL of the multi-year accessibility scheme.
    #[clap(long)]
    pub schema_pluriannuel_url: Option<String>,
    /// Public URL of the annual action plan.
    #[clap(long)]
    pub plan_action_url: Option<String>,
    /// Agency identity applied to the HTML files (default: `RGAA_COMPTE_MARQUE`).
    #[clap(long, value_name = "MARQUE_TOML")]
    pub marque: Option<PathBuf>,
}

/// Writes the package: reports, method, declaration when the guards allow it,
/// `checklist-publication.md` and `index.json`. State stays « à publier ».
///
/// # Errors
///
/// [`CliError::InvalidInput`] for an unreadable bundle, pack or brand, or a
/// directory already holding a package; [`CliError::Execution`] when a file cannot be written.
pub fn run_paquet(args: &PaquetArgs) -> Result<i32, CliError> {
    let bundle = crate::commands::report::load_bundle_from_path(&args.input)?;
    let raw = std::fs::read_to_string(&args.pack)
        .map_err(|error| CliError::invalid_input(format!("pack illisible : {error}")))?;
    let pack: rgaa_report::ExportPack = serde_json::from_str(&raw)
        .map_err(|error| CliError::invalid_input(format!("pack invalide : {error}")))?;
    let brand = args
        .marque
        .clone()
        .or_else(|| {
            std::env::var_os("RGAA_COMPTE_MARQUE")
                .filter(|path| !path.is_empty())
                .map(Into::into)
        })
        .map(|path| rgaa_report::CabinetBrand::charger(&path))
        .transpose()
        .map_err(|error| CliError::invalid_input(error.to_string()))?;
    // Un dossier non vide pourrait mêler les fichiers de deux paquets (déclaration périmée).
    if std::fs::read_dir(&args.dossier).is_ok_and(|mut entrees| entrees.next().is_some()) {
        return Err(CliError::invalid_input(format!(
            "{} n'est pas vide : choisir un dossier vide ou absent",
            args.dossier.display()
        )));
    }
    let genere_le = chrono::Utc::now().to_rfc3339();
    let entree = rgaa_report::EntreePaquet {
        bundle: &bundle,
        pack: &pack,
        service: &args.service,
        organisme: &args.organisme,
        technologies: &args.technologies,
        schema_pluriannuel_url: args.schema_pluriannuel_url.as_deref(),
        plan_action_url: args.plan_action_url.as_deref(),
        brand: brand.as_ref(),
        genere_le: &genere_le,
    };
    #[cfg(feature = "pdf-native")]
    let (paquet, rapport_pdf) = {
        let export = rgaa_report::assembler_paquet_avec_pdf(&entree)
            .map_err(|error| CliError::execution(error.to_string()))?;
        (export.paquet, Some(export.rapport_pdf))
    };
    #[cfg(not(feature = "pdf-native"))]
    let (paquet, rapport_pdf): (rgaa_report::Paquet, Option<Vec<u8>>) = (
        rgaa_report::assembler_paquet(&entree)
            .map_err(|error| CliError::execution(error.to_string()))?,
        None,
    );
    let ecrire =
        |error: std::io::Error| CliError::execution(format!("écriture du paquet : {error}"));
    std::fs::create_dir_all(&args.dossier).map_err(ecrire)?;
    for fichier in &paquet.fichiers {
        std::fs::write(args.dossier.join(&fichier.nom), &fichier.contenu).map_err(ecrire)?;
    }
    if let Some(pdf) = rapport_pdf {
        std::fs::write(args.dossier.join("rapport.pdf"), pdf).map_err(ecrire)?;
    }
    println!(
        "Paquet écrit dans {} (état : à publier ; déclaration : {})",
        args.dossier.display(),
        if paquet.fichier("declaration.html").is_some() {
            "produite"
        } else {
            "non produite, motif dans index.json"
        }
    );
    if !paquet.accessibilite_ok {
        eprintln!(
            "Contrôle d'accessibilité du HTML du paquet en échec : ne rien déposer \
             (détail dans index.json, `controle_accessibilite`)"
        );
        return Ok(1);
    }
    Ok(0)
}

/// Loads a saved audit and writes its grid as Ara-format CSV.
///
/// # Errors
///
/// Returns [`CliError::InvalidInput`] for an unsupported format or malformed
/// audit JSON, and [`CliError::Execution`] when the audit file cannot be read
/// or the output cannot be written.
pub fn run(args: GrilleArgs) -> Result<i32, CliError> {
    check_format(args.common.format.as_deref())?;

    let raw = std::fs::read_to_string(&args.audit).map_err(|error| {
        CliError::execution(format!(
            "failed to read audit '{}': {error}",
            args.audit.display()
        ))
    })?;
    let audit: AuditResult = serde_json::from_str(&raw)
        .map_err(|error| CliError::invalid_input(format!("invalid audit JSON: {error}")))?;

    let csv = rgaa_report::render_grille_csv(&audit);
    write_output(&args.common.output, &csv)?;
    Ok(0)
}

fn check_format(value: Option<&str>) -> Result<(), CliError> {
    match value {
        None => Ok(()),
        Some(format) if format.eq_ignore_ascii_case("csv") => Ok(()),
        Some(other) => Err(CliError::invalid_input(format!(
            "unsupported grid format '{other}'; only csv is available"
        ))),
    }
}

/// Arguments for `rgaa export ara <audit> --instance <url>`.
#[derive(Debug, clap::Args)]
pub struct AraArgs {
    /// Shared CLI options; `--output` receives the created audit's identifiers.
    #[clap(flatten)]
    pub common: CommonArgs,
    /// Path to the saved audit JSON.
    pub audit: PathBuf,
    /// Base URL of the self-hosted Ara REST API (`confiture-rest-api`). The
    /// public Ara instance is refused: it needs the written agreement of Ara's team.
    #[clap(long)]
    pub instance: String,
    /// Procedure name shown in Ara.
    #[clap(long)]
    pub procedure: String,
    /// Auditor name recorded in Ara.
    #[clap(long)]
    pub auditor_name: String,
    /// Auditor email recorded in Ara.
    #[clap(long)]
    pub auditor_email: String,
}

/// Hosts of the public Ara instance, which this command never calls.
const PUBLIC_ARA_DOMAINS: [&str; 2] = ["numerique.gouv.fr", "beta.gouv.fr"];

/// Validates `--instance`: an http(s) URL that is not the public Ara instance.
///
/// # Errors
///
/// Returns [`CliError::InvalidInput`] for a malformed URL, a non-http scheme or
/// a public Ara host.
pub fn check_ara_instance(instance: &str) -> Result<reqwest::Url, CliError> {
    let url = reqwest::Url::parse(instance)
        .map_err(|error| CliError::invalid_input(format!("invalid --instance: {error}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(CliError::invalid_input("--instance must be an http(s) URL"));
    }
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    if PUBLIC_ARA_DOMAINS
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
    {
        return Err(CliError::invalid_input(
            "refusing to call the public Ara instance without the written agreement of Ara's team; use a self-hosted instance",
        ));
    }
    Ok(url)
}

/// Loads a saved audit and pushes its human decisions to Ara.
///
/// # Errors
///
/// Returns [`CliError::InvalidInput`] for a bad instance, malformed audit or an
/// audit without human decisions, and [`CliError::Execution`] when the audit
/// cannot be read or Ara answers with an error.
pub async fn run_ara(args: AraArgs) -> Result<i32, CliError> {
    let instance = check_ara_instance(&args.instance)?;
    let raw = std::fs::read_to_string(&args.audit).map_err(|error| {
        CliError::execution(format!(
            "failed to read audit '{}': {error}",
            args.audit.display()
        ))
    })?;
    let audit: AuditResult = serde_json::from_str(&raw)
        .map_err(|error| CliError::invalid_input(format!("invalid audit JSON: {error}")))?;
    if !rgaa_report::ara::has_exportable_decisions(&audit) {
        return Err(CliError::invalid_input(
            "the audit holds no human review decision to export (machine verdicts stay NOT_TESTED)",
        ));
    }

    let created = push_to_ara(
        &instance,
        &audit,
        &args.procedure,
        &args.auditor_name,
        &args.auditor_email,
    )
    .await?;
    write_output(&args.common.output, &created.to_string())?;
    Ok(0)
}

/// Creates the audit in Ara, then sends the reviewed results. Returns the
/// `editUniqueId` and `consultUniqueId` Ara assigned.
///
/// # Errors
///
/// Returns [`CliError::Execution`] when a request fails, Ara answers with a
/// non-success status or its response does not have the expected shape.
pub async fn push_to_ara(
    instance: &reqwest::Url,
    audit: &AuditResult,
    procedure: &str,
    auditor_name: &str,
    auditor_email: &str,
) -> Result<serde_json::Value, CliError> {
    let base = instance.as_str().trim_end_matches('/');
    let client = reqwest::Client::new();
    let body =
        rgaa_report::ara::ara_create_audit_body(audit, procedure, auditor_name, auditor_email);
    let response = client
        .post(format!("{base}/audits"))
        .json(&body)
        .send()
        .await
        .map_err(|error| CliError::execution(format!("Ara unreachable: {error}")))?;
    let created = ara_json(response, "POST /audits").await?;

    let edit_id = created["editUniqueId"]
        .as_str()
        .ok_or_else(|| CliError::execution("Ara response lacks editUniqueId"))?;
    let transverse_id = created["transverseElementsPageId"]
        .as_i64()
        .ok_or_else(|| CliError::execution("Ara response lacks transverseElementsPageId"))?;
    let mut pages: Vec<&serde_json::Value> = created["pages"]
        .as_array()
        .ok_or_else(|| CliError::execution("Ara response lacks pages"))?
        .iter()
        .collect();
    pages.sort_by_key(|page| page["order"].as_i64().unwrap_or(i64::MAX));
    let page_ids = pages
        .iter()
        .map(|page| page["id"].as_i64())
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| CliError::execution("Ara page without id"))?;

    let results = rgaa_report::ara::ara_results_body(audit, transverse_id, &page_ids)
        .map_err(CliError::execution)?;
    let response = client
        .patch(format!("{base}/audits/{edit_id}/results"))
        .json(&results)
        .send()
        .await
        .map_err(|error| CliError::execution(format!("Ara unreachable: {error}")))?;
    ara_json(response, "PATCH /audits/:id/results").await?;

    Ok(serde_json::json!({
        "editUniqueId": edit_id,
        "consultUniqueId": created["consultUniqueId"],
    }))
}

/// Body of a successful Ara response (`null` when empty); an error otherwise.
async fn ara_json(response: reqwest::Response, call: &str) -> Result<serde_json::Value, CliError> {
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| CliError::execution(format!("{call}: unreadable response: {error}")))?;
    if !status.is_success() {
        return Err(CliError::execution(format!(
            "{call} failed: {status} {text}"
        )));
    }
    Ok(serde_json::from_str(&text).unwrap_or(serde_json::Value::Null))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_ara_hosts_are_refused() {
        for url in [
            "https://ara.numerique.gouv.fr",
            "https://ara-api.numerique.gouv.fr/api",
            "https://ARA.beta.gouv.fr",
        ] {
            assert!(check_ara_instance(url).is_err(), "{url} must be refused");
        }
    }

    #[test]
    fn self_hosted_instances_are_accepted() {
        assert!(check_ara_instance("http://localhost:3000/api").is_ok());
        assert!(check_ara_instance("https://ara.example.org").is_ok());
        assert!(check_ara_instance("ftp://localhost").is_err());
        assert!(check_ara_instance("pas une url").is_err());
    }
}
