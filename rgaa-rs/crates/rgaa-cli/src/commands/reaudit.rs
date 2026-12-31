use rgaa_core::AuditBundle;
use rgaa_orchestrator::Orchestrator;

use crate::commands::{write_output, CommonArgs};
use crate::CliError;

/// Rejoue un audit enregistré sur les mêmes pages et compare les deux (#451).
#[derive(Debug, clap::Args)]
pub struct ReauditArgs {
    #[clap(flatten)]
    pub common: CommonArgs,
    /// Identifiant de l'audit initial, tel qu'enregistré dans l'historique local.
    #[clap(value_name = "AUDIT_ID")]
    pub audit_id: String,
    /// Sortie : `markdown` (défaut) ou `json`.
    #[clap(long, default_value = "markdown")]
    pub rendu: String,
}

pub async fn run(args: ReauditArgs) -> Result<i32, CliError> {
    let store = rgaa_local_store::storage()
        .await
        .map_err(|error| CliError::execution(error.to_string()))?;
    let previous = store
        .get_audit(&args.audit_id)
        .map_err(|error| CliError::execution(error.to_string()))?
        .ok_or_else(|| CliError::invalid_input(format!("audit inconnu : {}", args.audit_id)))?;
    let initial = AuditBundle::try_from(previous.clone())
        .map_err(|error| CliError::invalid_input(error.to_string()))?;

    // Mêmes pages, même portée que l'audit initial. Les parcours enregistrés ne
    // sont pas encore rejoués : seul le jeu de pages l'est.
    let pages: Vec<String> = initial.pages.iter().map(|page| page.url.clone()).collect();
    if pages.is_empty() {
        return Err(CliError::invalid_input(
            "l'audit initial ne contient aucune page",
        ));
    }
    let config = crate::config::Config::load(args.common.config.as_deref())
        .map_err(|error| CliError::invalid_input(error.to_string()))?;
    let mut crawl_config = crate::commands::analyze::crawl_config(
        &config,
        initial.config.audit_type,
        vec![rgaa_core::AuditDomain::A11y],
        None,
    )?;
    crawl_config.max_pages = crawl_config.max_pages.max(pages.len());
    let result = Orchestrator::new()
        .run_explicit_audit(&initial.url, pages, &crawl_config)
        .await
        .map_err(|error| CliError::execution(error.to_string()))?;
    rgaa_local_store::record_audit(&result).await;
    let courant =
        AuditBundle::try_from(result).map_err(|error| CliError::execution(error.to_string()))?;

    let comparaison = rgaa_remediation::reaudit::reaudit(&initial, &courant);
    let rendered = render(&comparaison, &args.rendu)?;
    write_output(&args.common.output, &rendered)?;
    Ok(0)
}

fn render(
    comparaison: &rgaa_remediation::reaudit::Reaudit,
    rendu: &str,
) -> Result<String, CliError> {
    match rendu {
        "markdown" => Ok(rgaa_remediation::reaudit::render_markdown(comparaison)),
        "json" => serde_json::to_string_pretty(comparaison)
            .map_err(|error| CliError::execution(error.to_string())),
        autre => Err(CliError::invalid_input(format!(
            "rendu non pris en charge : {autre}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendu_inconnu_est_refuse() {
        let vide = AuditBundle::new("a", "u", Default::default());
        let c = rgaa_remediation::reaudit::reaudit(&vide, &vide);
        assert!(render(&c, "json").unwrap().contains("\"apparies\": 0"));
        assert!(render(&c, "html").is_err());
    }
}
