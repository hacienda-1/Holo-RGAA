use clap::{Parser, Subcommand};
#[cfg(feature = "dev-explore")]
use rgaa_cli::commands::explore::ExploreArgs;
use rgaa_cli::commands::metrics::ReouvertureArgs;
use rgaa_cli::commands::{AuditCommand, ExportCommand};
use rgaa_cli::CliError;
use std::path::PathBuf;

const SMTP_ENV_VARS: [&str; 6] = [
    "RGAA_SMTP_CONFIG",
    "RGAA_SMTP_HOST",
    "RGAA_SMTP_PORT",
    "RGAA_SMTP_USER",
    "RGAA_SMTP_PASSWORD",
    "RGAA_SMTP_FROM",
];

#[derive(Debug, Parser)]
#[command(name = "rgaa", version, about = "RGAA accessibility audit CLI")]
struct Cli {
    #[command(subcommand)]
    command: TopCommand,
}

#[derive(Debug, Subcommand)]
enum TopCommand {
    /// Dev-only exploration hints. Never an audit result or evidence.
    #[cfg(feature = "dev-explore")]
    #[command(
        name = "explore",
        about = "Explore a URL with pinned Obscura (dev only, not audit evidence)",
        hide = true
    )]
    Explore(ExploreArgs),
    /// Print the active offer (Souverain / Confort) and LLM route.
    #[command(about = "Show the active offer and LLM route")]
    Status,
    #[command(about = "Audit commands")]
    Audit(AuditArgs),
    /// Render campaign reports from API or MCP result JSON.
    Campaign(rgaa_cli::commands::campaign::CampaignArgs),
    /// Indicateurs internes au pilote, jamais inclus dans le rapport client.
    Metrics(MetricsArgs),
    #[command(about = "Export commands")]
    Export(ExportArgs),
    /// Review the lever proposals and publish the approved ones (the human step).
    Leviers(rgaa_cli::commands::leviers::LeviersArgs),
    /// Deterministic SEO, AEO, GEO and structured-data rules; Google API key and onboarding check.
    Seo(rgaa_cli::commands::seo::SeoArgs),
    /// Hand off a deliverable only after its signed approval is verified.
    Deliver(rgaa_cli::commands::deliver::DeliverArgs),
    /// Serve the RGAA tools over MCP (HTTP + SSE, or stdio).
    ///
    /// The flags live in `rgaa_mcp_http::McpServerArgs` rather than here so
    /// that `rgaa mcp-server` and the standalone `rgaa-mcp-http` binary
    /// cannot disagree about what `--cors-origin` means (issue #93).
    #[command(name = "mcp-server", about = "Run the MCP tool server")]
    McpServer(rgaa_mcp_http::McpServerArgs),
    /// Audit RGESN from a local network capture (no browser, no score).
    #[command(
        name = "rgesn",
        about = "Eco-design audit (RGESN) from a local capture"
    )]
    Rgesn(rgaa_cli::commands::rgesn::RgesnArgs),
    /// Inspect analysis plugins and their local models.
    #[command(name = "plugins", about = "List analysis plugins")]
    Plugins(rgaa_cli::commands::plugins::PluginsArgs),
    /// Manage the local model cache used by analysis plugins.
    #[command(name = "models", about = "Manage analysis models")]
    Models(rgaa_cli::commands::models::ModelsArgs),
}

#[derive(Debug, clap::Args)]
struct AuditArgs {
    #[command(subcommand)]
    command: AuditCommand,
}

#[derive(Debug, clap::Args)]
struct MetricsArgs {
    #[command(subcommand)]
    command: MetricsCommand,
}

#[derive(Debug, Subcommand)]
enum MetricsCommand {
    /// Taux de non-conformités posées là où l'outil n'avait rien signalé (#438).
    Reouverture(ReouvertureArgs),
}

#[derive(Debug, clap::Args)]
struct ExportArgs {
    #[command(subcommand)]
    command: ExportCommand,
}

/// A dispatchable command, with the audit and export groups sharing setup.
enum Action {
    Audit(AuditCommand),
    Export(ExportCommand),
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    rgaa_analysis::sidecar::capture_startup_plugin_roots();
    let smtp_environment: Vec<_> = SMTP_ENV_VARS
        .into_iter()
        .map(|name| (name, std::env::var_os(name)))
        .collect();
    // A project `.env` is not trusted to select the reviewer's signing key.
    let delivery_key_file = trusted_delivery_key_file(
        std::env::var_os("RGAA_APPROVAL_KEY_FILE"),
        rgaa_license::LicenseCache::default_dir().map(|dir| dir.join("approval.key")),
    );
    // Explore has no preceding global options. Keep dotenv values out of
    // this command: both executable lookup and child processes use the environment.
    let is_explore = cfg!(feature = "dev-explore")
        && std::env::args_os()
            .nth(1)
            .is_some_and(|arg| arg == "explore");
    let is_mcp_server = !is_explore && std::env::args_os().any(|argument| argument == "mcp-server");
    let is_help = std::env::args_os().any(|argument| {
        matches!(
            argument.to_str(),
            Some("--help" | "-h" | "--version" | "-V")
        )
    });
    if is_mcp_server && !is_help {
        // SAFETY: this runs synchronously before Tokio creates worker threads.
        unsafe { rgaa_mcp_http::load_mcp_secrets()? };
    }
    // Dotenv and secret loading mutate process environment, so finish before Tokio creates workers.
    if !is_mcp_server && !is_explore {
        // Decide from the launch environment before reading any dotenv file.
        if std::env::var("RGAA_TRUST_PROJECT_ENV").as_deref() == Ok("1") {
            let _ = dotenvy::dotenv();
        }
        // Then load the user-wide file for runs started outside a project.
        // Neither loader overrides variables already set in the environment.
        if let Some(dir) = rgaa_license::LicenseCache::default_dir() {
            let _ = dotenvy::from_path(dir.join(".env"));
        }
    }
    // SMTP secrets are accepted from the actual process environment or a
    // separately permission-checked config file, never from a dotenv file.
    for (name, value) in smtp_environment {
        match value {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }

    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run(delivery_key_file));
    Ok(())
}

async fn run(delivery_key_file: Option<PathBuf>) {
    let cli = Cli::parse();
    let log_file = match &cli.command {
        #[cfg(feature = "dev-explore")]
        TopCommand::Explore(_) => None,
        TopCommand::Status => None,
        TopCommand::Audit(args) => args.command.common().log_file.clone(),
        TopCommand::Campaign(_) => None,
        TopCommand::Export(args) => args.command.common().log_file.clone(),
        TopCommand::Deliver(_) => None,
        TopCommand::Leviers(_) => None,
        TopCommand::Seo(_) => None,
        // Internal pilot metrics do not open an audit monitoring log.
        TopCommand::Metrics(_) => None,
        TopCommand::McpServer(_) => None,
        // RGESN reads a local capture: no audit monitoring log.
        TopCommand::Rgesn(_) => None,
        // Plugin/model inspection does not audit a page either.
        TopCommand::Plugins(_) | TopCommand::Models(_) => None,
    };
    let action = match cli.command {
        // Exploration is not an audit: it skips the licence gate, the audit
        // header and the monitoring log, and can never produce a finding.
        #[cfg(feature = "dev-explore")]
        TopCommand::Explore(args) => {
            exit_with(rgaa_cli::commands::explore::run(args).await);
        }
        TopCommand::Status => match rgaa_cli::commands::status::run() {
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(error.exit_code());
            }
        },
        TopCommand::Audit(args) => Action::Audit(args.command),
        TopCommand::Campaign(args) => exit_with(rgaa_cli::commands::campaign::run(args)),
        TopCommand::Export(args) => Action::Export(args.command),
        TopCommand::Leviers(args) => {
            exit_with(rgaa_cli::commands::leviers::run(args, delivery_key_file));
        }
        TopCommand::Seo(args) => {
            use rgaa_cli::commands::seo::SeoCommand;
            // Le référentiel, l'évaluation, la clé et le diagnostic restent
            // libres ; seule la collecte de performance relève de `seo`.
            if matches!(args.command, SeoCommand::CollecterPerf { .. }) {
                let gate = rgaa_cli::license::gate_from_env();
                match rgaa_cli::license::admit(
                    &gate,
                    rgaa_license::Feature::Seo,
                    chrono::Utc::now(),
                ) {
                    Ok(Some(warning)) => eprintln!("{warning}"),
                    Ok(None) => {}
                    Err(error) => exit_with(Err(error)),
                }
            }
            exit_with(rgaa_cli::commands::seo::run(args, delivery_key_file).await);
        }
        TopCommand::Deliver(args) => {
            // No audit log here, but key-loading warnings must still be seen.
            tracing_subscriber::fmt()
                .with_max_level(tracing::Level::WARN)
                .with_writer(std::io::stderr)
                .init();
            let gate = rgaa_cli::license::gate_from_env();
            let result = rgaa_cli::license::admit(
                &gate,
                rgaa_license::Feature::Remediation,
                chrono::Utc::now(),
            )
            .and_then(|warning| {
                if let Some(warning) = warning {
                    eprintln!("{warning}");
                }
                rgaa_cli::commands::deliver::run(args, delivery_key_file)
            });
            exit_with(result);
        }
        TopCommand::Rgesn(args) => {
            exit_with(rgaa_cli::commands::rgesn::run(args).await);
        }
        TopCommand::Metrics(args) => {
            let result = match args.command {
                MetricsCommand::Reouverture(reouverture) => {
                    rgaa_cli::commands::metrics::run(reouverture)
                }
            };
            match result {
                Ok(code) => std::process::exit(code),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(error.exit_code());
                }
            }
        }
        // Served before the audit monitoring is initialised: the MCP server
        // logs to stderr for its supervisor, and opening the audit JSON-lines
        // file for a long-lived server would leave a log nothing ever writes.
        TopCommand::McpServer(args) => {
            tracing_subscriber::fmt()
                .with_writer(std::io::stderr)
                .init();
            if let Err(error) = rgaa_mcp_http::run(args).await {
                eprintln!("{error}");
                std::process::exit(1);
            }
            return;
        }
        TopCommand::Plugins(args) => {
            exit_with(rgaa_cli::commands::plugins::run(args).await);
        }
        TopCommand::Models(args) => {
            exit_with(rgaa_cli::commands::models::run(args).await);
        }
    };

    // Ticket #440: the active offer is visible before any audit work starts.
    // Both the mode and the LLM route come from the existing configuration.
    rgaa_cli::commands::status::print_audit_header();

    let (log_path, monitoring_guard) = match rgaa_cli::monitoring::init(log_file.as_deref()) {
        Ok(initialized) => initialized,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(exit_code(&error));
        }
    };
    eprintln!("Monitoring log: {}", log_path.display());

    let result = match action {
        Action::Audit(command) => {
            rgaa_cli::commands::dispatch_licensed(command, &rgaa_cli::license::gate_from_env())
                .await
        }
        Action::Export(command) => rgaa_cli::commands::export::dispatch(command).await,
    };
    let code = match &result {
        Ok(code) => *code,
        Err(error) => {
            eprintln!("{error}");
            exit_code(error)
        }
    };

    // `std::process::exit` skips destructors, so the monitoring guard's
    // flush-on-drop (which pushes buffered JSON-lines to disk) must run
    // explicitly first — otherwise a fast-failing run can exit before the
    // async writer ever gets scheduled, silently losing every log line.
    drop(monitoring_guard);
    std::process::exit(code);
}

fn exit_with(result: Result<i32, CliError>) -> ! {
    match result {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(exit_code(&error));
        }
    }
}

fn exit_code(error: &CliError) -> i32 {
    error.exit_code()
}

fn trusted_delivery_key_file(
    process_value: Option<std::ffi::OsString>,
    default_path: Option<PathBuf>,
) -> Option<PathBuf> {
    process_value
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or(default_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[cfg(feature = "dev-explore")]
    #[test]
    fn explore_is_a_top_level_dev_command() {
        let cli = Cli::try_parse_from([
            "rgaa",
            "explore",
            "https://example.com",
            "--executable-path",
            "/tmp/obscura",
            "--json",
            "--keep-open",
        ])
        .expect("explore command parses");
        match cli.command {
            TopCommand::Explore(args) => {
                assert_eq!(args.url, "https://example.com");
                assert!(args.json);
                assert!(args.keep_open);
            }
            other => panic!("expected explore, got {other:?}"),
        }
    }

    #[test]
    fn metrics_reouverture_est_une_commande_de_premier_niveau() {
        let cli = Cli::try_parse_from([
            "rgaa",
            "metrics",
            "reouverture",
            "bundle.json",
            "--output",
            "export.json",
        ])
        .expect("metrics reouverture est reconnue");
        match cli.command {
            TopCommand::Metrics(MetricsArgs {
                command: MetricsCommand::Reouverture(args),
            }) => {
                assert_eq!(args.audit, Some(PathBuf::from("bundle.json")));
                assert_eq!(args.output, Some(PathBuf::from("export.json")));
                assert!(!args.all);
            }
            _ => panic!("attendu : rgaa metrics reouverture"),
        }
    }

    #[test]
    fn metrics_reouverture_all_accepte_un_dossier_et_la_recursion() {
        let cli = Cli::try_parse_from([
            "rgaa",
            "metrics",
            "reouverture",
            "--all",
            "--input",
            "bundles",
            "--recursive",
        ])
        .expect("--all, --input et --recursive sont reconnus");
        match cli.command {
            TopCommand::Metrics(MetricsArgs {
                command: MetricsCommand::Reouverture(args),
            }) => {
                assert!(args.all);
                assert!(args.recursive);
                assert_eq!(args.input, Some(PathBuf::from("bundles")));
            }
            _ => panic!("attendu : rgaa metrics reouverture"),
        }
    }

    #[test]
    fn export_grille_is_a_top_level_command() {
        let cli =
            Cli::try_parse_from(["rgaa", "export", "grille", "audit.json", "--format", "csv"])
                .expect("rgaa export grille <audit> --format csv must parse");
        match cli.command {
            TopCommand::Export(args) => match args.command {
                rgaa_cli::commands::ExportCommand::Grille(args) => {
                    assert_eq!(args.audit, PathBuf::from("audit.json"));
                    assert_eq!(args.common.format.as_deref(), Some("csv"));
                }
                other => panic!("expected export grille, got {other:?}"),
            },
            other => panic!("expected export grille, got {other:?}"),
        }
    }

    #[test]
    fn export_paquet_needs_bundle_pack_and_target_directory() {
        let cli = Cli::try_parse_from([
            "rgaa",
            "export",
            "paquet",
            "--input",
            "b.json",
            "--pack",
            "p.json",
            "--dossier",
            "out",
            "--service",
            "S",
            "--organisme",
            "O",
        ])
        .expect("rgaa export paquet must parse");
        match cli.command {
            TopCommand::Export(args) => match args.command {
                rgaa_cli::commands::ExportCommand::Paquet(args) => {
                    assert_eq!(args.dossier, PathBuf::from("out"));
                }
                other => panic!("expected export paquet, got {other:?}"),
            },
            other => panic!("expected export paquet, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["rgaa", "export", "paquet", "--input", "b.json"]).is_err());
    }

    #[test]
    fn export_ara_needs_an_instance_and_auditor_details() {
        let cli = Cli::try_parse_from([
            "rgaa",
            "export",
            "ara",
            "audit.json",
            "--instance",
            "http://localhost:3000",
            "--procedure",
            "Procédure",
            "--auditor-name",
            "Alice",
            "--auditor-email",
            "alice@example.test",
        ])
        .expect("rgaa export ara must parse");
        match cli.command {
            TopCommand::Export(args) => match args.command {
                rgaa_cli::commands::ExportCommand::Ara(args) => {
                    assert_eq!(args.instance, "http://localhost:3000");
                }
                other => panic!("expected export ara, got {other:?}"),
            },
            other => panic!("expected export ara, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["rgaa", "export", "ara", "audit.json"]).is_err());
    }

    #[test]
    fn deliver_is_a_top_level_command() {
        let cli = Cli::try_parse_from([
            "rgaa",
            "deliver",
            "--file",
            "rapport.html",
            "--approval",
            "approval.json",
        ])
        .expect("rgaa deliver --file --approval must parse");
        match cli.command {
            TopCommand::Deliver(args) => {
                assert_eq!(args.file, PathBuf::from("rapport.html"));
                assert_eq!(args.approval, PathBuf::from("approval.json"));
            }
            other => panic!("expected deliver, got {other:?}"),
        }
    }

    #[test]
    fn delivery_key_uses_process_value_or_the_trusted_default() {
        assert_eq!(
            trusted_delivery_key_file(Some("trusted.key".into()), Some("default.key".into())),
            Some(PathBuf::from("trusted.key"))
        );
        assert_eq!(
            trusted_delivery_key_file(None, Some("default.key".into())),
            Some(PathBuf::from("default.key"))
        );
        assert_eq!(trusted_delivery_key_file(None, None), None);
    }
}
