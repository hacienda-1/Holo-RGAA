use std::fmt::Write;

use rgaa_core::{AuditDomain, AuditType, CrawlConfig};
use rgaa_orchestrator::Orchestrator;

use crate::commands::{write_output, CommonArgs};
use crate::config::Config;
use crate::CliError;

/// Exit code for an audit that ran but did not satisfy the completion gate.
/// A caller (CI, orchestrator) must be able to tell a partial audit from a
/// successful one by status alone, without parsing the report.
pub const INCOMPLETE_AUDIT_EXIT_CODE: i32 = 1;

#[derive(Debug, clap::Args)]
pub struct AnalyzeArgs {
    #[clap(flatten)]
    pub common: CommonArgs,
    #[clap(long, conflicts_with = "profile", help = "URL to audit")]
    pub url: Option<String>,
    #[clap(
        long,
        help = "Audit exactly the URLs in this file (one HTTP(S) URL per line)"
    )]
    pub urls_file: Option<std::path::PathBuf>,
    #[clap(
        long,
        conflicts_with = "url",
        help = "Name of a configured URL profile"
    )]
    pub profile: Option<String>,
    #[clap(long, help = "Enable verbose output with detailed progress")]
    pub verbose: bool,
    #[clap(
        long,
        value_enum,
        default_value = "complet",
        help = "Audit scope: rapide (25 criteria), complementaire (50), complet (106); partial scopes always exit 1"
    )]
    pub audit_type: AuditTypeArg,
    #[clap(
        long,
        value_delimiter = ',',
        default_value = "a11y",
        help = "Domains to evaluate: a11y,seo,securite,delivrabilite,obsolescence,traceurs,assistants_ia,performance,rgesn,contenu. These network domains capture once per page, reusing a plugins capture when available"
    )]
    pub domains: Vec<AuditDomainArg>,
    #[clap(
        long = "plugin",
        value_delimiter = ',',
        help = "Analysis plugins to run on every page, e.g. contrast,images (see `rgaa plugins list`); their proofs go into the audit, never a verdict"
    )]
    pub plugins: Vec<String>,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum AuditDomainArg {
    A11y,
    Seo,
    Securite,
    Delivrabilite,
    Obsolescence,
    Traceurs,
    #[value(name = "assistants_ia", alias = "assistants-ia")]
    AssistantsIa,
    Performance,
    Rgesn,
    Contenu,
}

impl From<AuditDomainArg> for AuditDomain {
    fn from(value: AuditDomainArg) -> Self {
        match value {
            AuditDomainArg::A11y => Self::A11y,
            AuditDomainArg::Seo => Self::Seo,
            AuditDomainArg::Securite => Self::Securite,
            AuditDomainArg::Delivrabilite => Self::Delivrabilite,
            AuditDomainArg::Obsolescence => Self::Obsolescence,
            AuditDomainArg::Traceurs => Self::Traceurs,
            AuditDomainArg::AssistantsIa => Self::AssistantsIa,
            AuditDomainArg::Performance => Self::Performance,
            AuditDomainArg::Rgesn => Self::Rgesn,
            AuditDomainArg::Contenu => Self::Contenu,
        }
    }
}

/// CLI spelling of the three audit scopes. Kept separate from the domain enum
/// so `rgaa-core` does not have to depend on clap.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum AuditTypeArg {
    Rapide,
    Complementaire,
    Complet,
}

impl From<AuditTypeArg> for AuditType {
    fn from(value: AuditTypeArg) -> Self {
        match value {
            AuditTypeArg::Rapide => Self::Rapide,
            AuditTypeArg::Complementaire => Self::Complementaire,
            AuditTypeArg::Complet => Self::Complet,
        }
    }
}

pub async fn run(args: AnalyzeArgs) -> Result<i32, CliError> {
    let config = Config::load(args.common.config.as_deref())
        .map_err(|error| CliError::invalid_input(error.to_string()))?;
    let url = resolve_url(&config, args.url, args.profile)?;

    if args.verbose {
        eprintln!("Starting audit for: {}", url);
    }

    let mut crawl_config = crawl_config(
        &config,
        args.audit_type.into(),
        args.domains.into_iter().map(Into::into).collect(),
    )?;
    rgaa_orchestrator::analysis_plugins::verifier_demandes(&args.plugins)
        .map_err(CliError::invalid_input)?;
    crawl_config.plugins = args.plugins;
    let orchestrator = Orchestrator::new();

    if args.verbose {
        eprintln!("Running accessibility audit...");
    }

    let result = if let Some(path) = args.urls_file {
        let content = tokio::fs::read_to_string(&path)
            .await
            .map_err(|error| CliError::invalid_input(format!("cannot read {}: {error}", path.display())))?;
        let pages = parse_page_urls(&content)?;
        if pages.len() > crawl_config.max_pages {
            return Err(CliError::invalid_input(format!(
                "URL list has {} pages but RGAA_MAX_PAGES is {}; increase the limit to audit the entire list",
                pages.len(), crawl_config.max_pages
            )));
        }
        if args.verbose {
            eprintln!("Auditing {} explicit page(s): {}", pages.len(), pages.join(", "));
        }
        orchestrator.run_explicit_audit(&url, pages, &crawl_config).await
    } else {
        match std::env::var("RGAA_SITEMAP_URL")
        .ok()
        .filter(|s| !s.is_empty())
    {
        Some(sitemap_url) => {
            if args.verbose {
                eprintln!("Discovering pillar pages from sitemap: {sitemap_url}");
            }
            let pages =
                crate::sitemap::discover_pillar_pages(&sitemap_url, &url, crawl_config.max_pages)
                    .await?;
            if pages.is_empty() {
                return Err(CliError::execution(format!(
                    "sitemap {sitemap_url} yielded no top-level pages to audit"
                )));
            }
            if args.verbose {
                eprintln!("Auditing {} page(s): {}", pages.len(), pages.join(", "));
            }
            orchestrator
                .run_explicit_audit(&url, pages, &crawl_config)
                .await
        }
        None => orchestrator.run_crawl_and_audit(&url, &crawl_config).await,
        }
    }
    .map_err(|error| CliError::execution(error.to_string()))?;

    // Sans cette trace, `rgaa audit reaudit <audit-id>` n'aurait aucun audit à rejouer.
    rgaa_local_store::record_audit(&result).await;

    let format = args.common.format.as_deref().unwrap_or("json");

    if args.verbose {
        eprintln!("Audit finished. Generating {format} report...");
    }

    let rendered = render_output(&result, format)?;
    write_output(&args.common.output, &rendered)?;
    Ok(audit_exit_code(&result))
}

/// A result that did not pass the completion gate is still rendered (the
/// report explains what is missing), but the process must not claim success.
fn audit_exit_code(result: &rgaa_core::AuditResult) -> i32 {
    if result.audit_complete {
        0
    } else {
        eprintln!(
            "warning: audit is incomplete ({} of {} criteria decided); \
             not claiming a complete RGAA audit",
            result.passed + result.failed + result.na,
            result.total_criteria
        );
        INCOMPLETE_AUDIT_EXIT_CODE
    }
}

/// Validate and deduplicate an explicit page list, preserving input order.
fn parse_page_urls(content: &str) -> Result<Vec<String>, CliError> {
    let mut pages = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (index, line) in content.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parsed = reqwest::Url::parse(line).map_err(|error| {
            CliError::invalid_input(format!("invalid URL on line {}: {error}", index + 1))
        })?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(CliError::invalid_input(format!(
                "line {} must contain an HTTP(S) URL with a host",
                index + 1
            )));
        }
        let normalized = parsed.to_string();
        if seen.insert(normalized.clone()) {
            pages.push(normalized);
        }
    }
    if pages.is_empty() {
        return Err(CliError::invalid_input("URL list contains no pages"));
    }
    Ok(pages)
}

fn render_output(result: &rgaa_core::AuditResult, format: &str) -> Result<String, CliError> {
    match format.to_lowercase().as_str() {
        "json" => serde_json::to_string_pretty(result)
            .map_err(|error| CliError::execution(error.to_string())),
        "table" => Ok(render_table(result)),
        "html" => render_html(result),
        other => Err(CliError::invalid_input(format!(
            "unsupported format '{other}'"
        ))),
    }
}

fn render_table(result: &rgaa_core::AuditResult) -> String {
    let mut out = String::new();
    let domain_only = result.pages.is_empty()
        && result.site_criteria.is_empty()
        && !result.domain_observations.is_empty();
    let _ = writeln!(&mut out, "=== Audit Results ===");
    let _ = writeln!(&mut out);
    let _ = writeln!(&mut out, "Audit ID: {}", result.audit_id);
    let _ = writeln!(&mut out, "URL: {}", result.url);
    if domain_only {
        let _ = writeln!(&mut out, "No RGAA criteria were evaluated.");
    } else {
        let _ = writeln!(
            &mut out,
            "Audit Type: {} ({} criteria)",
            result.audit_type.label(),
            result.audit_type.count()
        );
        let _ = writeln!(&mut out, "Conformity: {}", result.etat_conformite);
        if let Some(notice) = result.audit_type.partial_notice() {
            let _ = writeln!(&mut out, "Notice: {notice}");
        }
        let _ = writeln!(&mut out, "Global Rate: {:.1}%", result.taux_global);
        let _ = writeln!(&mut out, "Coverage: {:.1}%", result.coverage_percent);
        let _ = writeln!(&mut out);
        let _ = writeln!(&mut out, "--- Results ---");
        let _ = writeln!(&mut out, "Passed:   {}", result.passed);
        let _ = writeln!(&mut out, "Failed:   {}", result.failed);
        let _ = writeln!(&mut out, "N/A:      {}", result.na);
        let _ = writeln!(&mut out, "Total:    {}", result.total_criteria);
        let _ = writeln!(&mut out);
        let _ = writeln!(&mut out, "--- Pages ---");
        for page in &result.pages {
            let _ = writeln!(&mut out, "{}", page.url);
            for criterion in &page.criteria {
                let status_symbol = match criterion.status {
                    rgaa_core::CriterionStatus::Pass => "[PASS]",
                    rgaa_core::CriterionStatus::Fail => "[FAIL]",
                    rgaa_core::CriterionStatus::NotApplicable => "[N/A]",
                    rgaa_core::CriterionStatus::NeedsReview => "[REVIEW]",
                    _ => "[??]",
                };
                let _ = writeln!(
                    &mut out,
                    "  {} {} - {}",
                    status_symbol, criterion.criterion_id, criterion.title
                );
            }
        }
    }
    if !result.domain_observations.is_empty() {
        for domain in [
            AuditDomain::A11y,
            AuditDomain::Seo,
            AuditDomain::Securite,
            AuditDomain::Delivrabilite,
            AuditDomain::Obsolescence,
            AuditDomain::Traceurs,
            AuditDomain::AssistantsIa,
            AuditDomain::Performance,
            AuditDomain::Rgesn,
            AuditDomain::Contenu,
        ] {
            let group: Vec<_> = result
                .domain_observations
                .iter()
                .filter(|observation| observation.domain == domain)
                .collect();
            if group.is_empty() {
                continue;
            }
            let title = match domain {
                AuditDomain::A11y => "Accessibilité",
                AuditDomain::Seo => "SEO / AEO",
                AuditDomain::Securite => "Sécurité",
                AuditDomain::Delivrabilite => "Délivrabilité",
                AuditDomain::Obsolescence => "Obsolescence",
                AuditDomain::Traceurs => "Traceurs",
                AuditDomain::AssistantsIa => "Assistants IA",
                AuditDomain::Performance => "Performance",
                AuditDomain::Rgesn => "RGESN",
                AuditDomain::Contenu => "Contenu",
            };
            let count = |state| group.iter().filter(|o| o.state == state).count();
            let _ = writeln!(
                &mut out,
                "\n--- {} ---\nobserved : {} | issue : {} | needs_review : {} (non évalué) | unknown : {} (non évalué)",
                title,
                count(rgaa_core::DomainObservationState::Observed),
                count(rgaa_core::DomainObservationState::Issue),
                count(rgaa_core::DomainObservationState::NeedsReview),
                count(rgaa_core::DomainObservationState::Unknown),
            );
            for observation in group {
                let state = match observation.state {
                    rgaa_core::DomainObservationState::NeedsReview
                    | rgaa_core::DomainObservationState::Unknown => "non évalué",
                    _ => observation.state.as_str(),
                };
                let _ = writeln!(
                    &mut out,
                    "{}: {} (source: {}, complete: {})\n  Evidence: {}",
                    state,
                    observation.subject_url,
                    observation.source,
                    observation.complete,
                    observation.detail
                );
            }
        }
    }
    out
}

fn render_html(result: &rgaa_core::AuditResult) -> Result<String, CliError> {
    let bundle = rgaa_core::AuditBundle::try_from(result.clone())
        .map_err(|error| CliError::execution(error.to_string()))?;
    Ok(rgaa_report::report::html::generate_html_report(&bundle))
}

fn resolve_url(
    config: &Config,
    url: Option<String>,
    profile: Option<String>,
) -> Result<String, CliError> {
    let resolved = match (url, profile) {
        (Some(url), None) => Ok(url),
        (None, Some(profile)) => config
            .url_profiles
            .get(&profile)
            .map(|entry| entry.url.clone())
            .ok_or_else(|| CliError::invalid_input(format!("unknown url profile '{profile}'"))),
        (None, None) => config
            .url_profiles
            .get("default")
            .map(|entry| entry.url.clone())
            .ok_or_else(|| CliError::invalid_input("provide --url or a configured url profile")),
        (Some(_), Some(_)) => unreachable!("clap enforces url/profile exclusivity"),
    }?;
    Ok(with_scheme(resolved))
}

/// Prepends `https://` when the URL has no scheme, so bare domains like
/// `example.com` work the same as they do when typed into a browser.
///
/// Checks for an actual leading scheme via `Url::parse` rather than a
/// substring search for `"://"` — the latter is fooled by a bare domain
/// whose query string happens to contain `"://"`, e.g.
/// `example.test/search?next=https://other.test/`, which `contains` sees as
/// "already has a scheme" and leaves the real host without one.
fn with_scheme(url: String) -> String {
    if reqwest::Url::parse(&url).is_ok() {
        url
    } else {
        format!("https://{url}")
    }
}

pub(crate) fn crawl_config(
    _config: &Config,
    audit_type: AuditType,
    domains: Vec<AuditDomain>,
) -> Result<CrawlConfig, CliError> {
    let mut crawl_config = CrawlConfig {
        audit_type,
        domains,
        ..CrawlConfig::default()
    };
    if let Some(max_pages) = std::env::var("RGAA_MAX_PAGES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
    {
        if max_pages == 0 {
            return Err(CliError::invalid_input(
                "RGAA_MAX_PAGES must be greater than 0",
            ));
        }
        crawl_config.max_pages = max_pages;
    }
    if let Some(max_depth) = std::env::var("RGAA_MAX_DEPTH")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        crawl_config.max_depth = max_depth;
    }
    if let Some(sample_mode) = std::env::var("RGAA_SAMPLE_MODE")
        .ok()
        .and_then(|v| v.parse::<bool>().ok())
    {
        crawl_config.sample_mode = sample_mode;
    }
    Ok(crawl_config)
}

#[cfg(test)]
mod tests {
    use clap::ValueEnum;

    use super::*;

    #[test]
    fn assistants_ia_domain_accepts_advertised_name_and_legacy_alias() {
        assert!(matches!(
            AuditDomainArg::from_str("assistants_ia", false),
            Ok(AuditDomainArg::AssistantsIa)
        ));
        assert!(matches!(
            AuditDomainArg::from_str("assistants-ia", false),
            Ok(AuditDomainArg::AssistantsIa)
        ));
    }

    /// Parity (#1218): `--domains` spells every domain exactly as the MCP and API JSON do.
    #[test]
    fn every_audit_domain_has_a_cli_spelling_equal_to_its_json_name() {
        // No wildcard: a new `AuditDomain` variant does not compile until the CLI exposes it.
        fn cli(domain: AuditDomain) -> AuditDomainArg {
            match domain {
                AuditDomain::A11y => AuditDomainArg::A11y,
                AuditDomain::Seo => AuditDomainArg::Seo,
                AuditDomain::Securite => AuditDomainArg::Securite,
                AuditDomain::Delivrabilite => AuditDomainArg::Delivrabilite,
                AuditDomain::Obsolescence => AuditDomainArg::Obsolescence,
                AuditDomain::Traceurs => AuditDomainArg::Traceurs,
                AuditDomain::AssistantsIa => AuditDomainArg::AssistantsIa,
                AuditDomain::Performance => AuditDomainArg::Performance,
                AuditDomain::Rgesn => AuditDomainArg::Rgesn,
                AuditDomain::Contenu => AuditDomainArg::Contenu,
            }
        }
        let name = |arg: AuditDomainArg| arg.to_possible_value().unwrap().get_name().to_owned();
        for arg in AuditDomainArg::value_variants() {
            let domain = AuditDomain::from(*arg);
            assert_eq!(serde_json::to_value(domain).unwrap(), name(*arg));
            assert_eq!(name(cli(domain)), name(*arg));
            let json = serde_json::json!(name(*arg));
            assert_eq!(serde_json::from_value::<AuditDomain>(json).unwrap(), domain);
        }
    }

    #[test]
    fn audit_type_argument_reaches_the_orchestrator_config() {
        let config = Config::default();
        for (arg, expected) in [
            (AuditTypeArg::Rapide, AuditType::Rapide),
            (AuditTypeArg::Complementaire, AuditType::Complementaire),
            (AuditTypeArg::Complet, AuditType::Complet),
        ] {
            let crawl = crawl_config(&config, arg.into(), vec![AuditDomain::A11y]).unwrap();
            assert_eq!(crawl.audit_type, expected);
        }
    }

    #[test]
    fn an_incomplete_audit_exits_nonzero_even_though_it_is_rendered() {
        let mut result = rgaa_core::AuditResult {
            echantillon_propose: Vec::new(),
            cost: None,
            audit_run: None,
            audit_id: "a".into(),
            navigateur_audit: None,
            url: "https://a.test".into(),
            pages: vec![],
            site_criteria: vec![],
            total_criteria: 106,
            passed: 10,
            failed: 0,
            na: 0,
            overall_compliance: 100.0,
            taux_global: 100.0,
            coverage_percent: 0.0,
            automatic_verdict_coverage_percent: 0.0,
            test_evidence_coverage_percent: 0.0,
            verified_compliance_percent: 0.0,
            etat_conformite: "partielle".into(),
            duration_ms: 0,
            audit_complete: false,
            audit_type: AuditType::Complet,
            domain_observations: vec![],
            preuves_plugins: Vec::new(),
        };
        assert_eq!(audit_exit_code(&result), INCOMPLETE_AUDIT_EXIT_CODE);
        assert_ne!(audit_exit_code(&result), 0);
        result.audit_complete = true;
        assert_eq!(audit_exit_code(&result), 0);
    }

    #[test]
    fn table_renders_domain_observations_without_an_rgaa_score() {
        let result = rgaa_core::AuditResult {
            echantillon_propose: Vec::new(),
            cost: None,
            audit_run: None,
            audit_id: "seo-audit".into(),
            navigateur_audit: None,
            url: "https://example.test".into(),
            pages: vec![],
            site_criteria: vec![],
            total_criteria: 0,
            passed: 0,
            failed: 0,
            na: 0,
            overall_compliance: 0.0,
            taux_global: 0.0,
            coverage_percent: 0.0,
            automatic_verdict_coverage_percent: 0.0,
            test_evidence_coverage_percent: 0.0,
            verified_compliance_percent: 0.0,
            etat_conformite: "non conforme".into(),
            duration_ms: 0,
            audit_complete: true,
            audit_type: AuditType::Complet,
            domain_observations: vec![
                rgaa_core::DomainObservation {
                    domain: AuditDomain::Seo,
                    subject_url: "https://example.test/robots.txt".into(),
                    source: "robots".into(),
                    state: rgaa_core::DomainObservationState::Observed,
                    detail: serde_json::json!({"allowed": true}),
                    observed_at: "2026-12-13T00:00:00Z".into(),
                    complete: true,
                    evidence_sha256: None,
                },
                rgaa_core::DomainObservation {
                    domain: AuditDomain::Securite,
                    subject_url: "https://example.test/secure".into(),
                    source: "headers".into(),
                    state: rgaa_core::DomainObservationState::NeedsReview,
                    detail: serde_json::json!({}),
                    observed_at: "2026-12-13T00:00:00Z".into(),
                    complete: false,
                    evidence_sha256: None,
                },
            ],
            preuves_plugins: Vec::new(),
        };

        let output = render_table(&result);
        assert!(output.contains("--- SEO / AEO ---"));
        assert!(output.contains("--- Sécurité ---"));
        assert!(output.contains("needs_review : 1 (non évalué)"));
        assert!(output.contains("non évalué: https://example.test/secure"));
        assert!(output.contains("https://example.test/robots.txt"));
        assert!(!output.contains("Global Rate:"));
        assert!(!output.contains("Conformity:"));
    }

    #[test]
    fn explicit_page_list_preserves_order_and_deduplicates() {
        assert_eq!(
            parse_page_urls(
                "# requested pages\nhttps://a.test/b\n\nhttps://a.test/\nhttps://a.test/b\n"
            )
            .unwrap(),
            vec!["https://a.test/b", "https://a.test/"]
        );
    }

    #[test]
    fn explicit_page_list_rejects_empty_and_non_http_urls() {
        for content in ["# empty\n", "file:///tmp/page.html", "not a URL"] {
            assert!(parse_page_urls(content).is_err());
        }
    }

    #[test]
    fn resolves_explicit_url_over_profiles() {
        let config = Config::default();
        assert_eq!(
            resolve_url(&config, Some("https://a.test".into()), None).unwrap(),
            "https://a.test"
        );
    }

    #[test]
    fn unknown_profile_is_rejected() {
        let config = Config::default();
        assert!(resolve_url(&config, None, Some("missing".into())).is_err());
    }

    #[test]
    fn default_profile_is_used_when_no_arguments() {
        let mut config = Config::default();
        config.url_profiles.insert(
            "default".into(),
            crate::config::UrlProfile {
                url: "https://default.test".into(),
                viewport: None,
            },
        );
        assert_eq!(
            resolve_url(&config, None, None).unwrap(),
            "https://default.test"
        );
    }

    #[test]
    fn adds_https_scheme_to_bare_domain() {
        let config = Config::default();
        assert_eq!(
            resolve_url(&config, Some("danijelagracner.com".into()), None).unwrap(),
            "https://danijelagracner.com"
        );
    }

    #[test]
    fn preserves_explicit_http_scheme() {
        let config = Config::default();
        assert_eq!(
            resolve_url(&config, Some("http://a.test".into()), None).unwrap(),
            "http://a.test"
        );
    }

    #[test]
    fn adds_scheme_even_when_query_string_contains_a_scheme_like_substring() {
        let config = Config::default();
        assert_eq!(
            resolve_url(
                &config,
                Some("example.test/search?next=https://other.test/".into()),
                None
            )
            .unwrap(),
            "https://example.test/search?next=https://other.test/"
        );
    }
}
