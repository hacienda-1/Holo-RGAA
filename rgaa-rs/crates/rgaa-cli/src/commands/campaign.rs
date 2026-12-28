use serde_json::Value;

use crate::{commands::write_output, CliError};

#[derive(Debug, clap::Args)]
pub struct CampaignArgs {
    #[command(subcommand)]
    pub command: CampaignCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum CampaignCommand {
    /// Render campaign result JSON returned by the API or MCP.
    Report(CampaignReportArgs),
}

#[derive(Debug, clap::Args)]
pub struct CampaignReportArgs {
    /// Campaign result JSON file.
    #[arg(long)]
    pub input: std::path::PathBuf,
    /// Write HTML to a file instead of stdout.
    #[arg(long)]
    pub output: Option<std::path::PathBuf>,
}

pub fn run(args: CampaignArgs) -> Result<i32, CliError> {
    match args.command {
        CampaignCommand::Report(args) => report(args),
    }
}

fn report(args: CampaignReportArgs) -> Result<i32, CliError> {
    let source = std::fs::read_to_string(&args.input)
        .map_err(|error| CliError::execution(format!("failed to read campaign result: {error}")))?;
    let value: Value = serde_json::from_str(&source).map_err(|error| {
        CliError::invalid_input(format!("invalid campaign result JSON: {error}"))
    })?;
    let required = |key: &str| {
        value[key]
            .as_str()
            .ok_or_else(|| CliError::invalid_input(format!("campaign result is missing {key}")))
    };
    let campaign_id = required("campaign_id")?;
    let completion = match required("completion_status")? {
        "complete" => "complète",
        "incomplete" => "incomplète",
        other => other,
    };
    let declaration_allowed = value["declaration_allowed"]
        .as_bool()
        .ok_or_else(|| CliError::invalid_input("campaign result is missing declaration_allowed"))?;
    let coverage = value["coverage_percent"]
        .as_f64()
        .ok_or_else(|| CliError::invalid_input("campaign result is missing coverage_percent"))?;
    let executive_score = value["score_executif"]["score"].as_f64();
    let evaluated_weight = value["score_executif"]["evaluated_weight_percent"]
        .as_f64()
        .ok_or_else(|| CliError::invalid_input("campaign result is missing evaluated weight"))?;
    let urls = value["urls"]
        .as_array()
        .ok_or_else(|| CliError::invalid_input("campaign result is missing urls"))?;
    let pages: Vec<_> = urls
        .iter()
        .map(|page| -> Result<_, CliError> {
            let url = page["url"]
                .as_str()
                .ok_or_else(|| CliError::invalid_input("campaign page is missing url"))?;
            let state = page["state"]
                .as_str()
                .ok_or_else(|| CliError::invalid_input("campaign page is missing state"))?;
            let state = match state {
                "completed" => "Audit terminé",
                "failed" => "Échec",
                "pending" => "Non testée",
                "excluded" => "Exclue",
                other => other,
            };
            Ok((
                url.to_owned(),
                state.to_owned(),
                page["error"]
                    .as_str()
                    .or_else(|| page["exclusion_reason"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
            ))
        })
        .collect::<Result<_, _>>()?;
    let html = rgaa_report::report::html::generate_campaign_html(
        campaign_id,
        completion,
        declaration_allowed,
        coverage,
        executive_score,
        evaluated_weight,
        pages
            .iter()
            .map(|(url, state, reason)| (url.as_str(), state.as_str(), reason.as_str())),
    );
    write_output(&args.output, &html)?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn campaign_report_renders_the_executive_score_contract() {
        let input = tempfile::NamedTempFile::new().expect("temp input");
        std::fs::write(
            input.path(),
            r#"{"campaign_id":"c1","completion_status":"incomplete","declaration_allowed":false,"coverage_percent":100.0,"score_executif":{"score":null,"evaluated_weight_percent":40.0},"urls":[{"url":"https://example.test","state":"completed"}]}"#,
        )
        .expect("write campaign result");
        let output = tempfile::NamedTempFile::new().expect("temp output");
        assert_eq!(
            report(CampaignReportArgs {
                input: input.path().to_path_buf(),
                output: Some(output.path().to_path_buf()),
            })
            .expect("render campaign"),
            0
        );
        let html = std::fs::read_to_string(output.path()).expect("read report");
        assert!(html.contains("Score exécutif : score partiel"));
        assert!(html.contains("Poids évalué — 40 %"));
    }
}
