use std::{fmt::Write as _, path::PathBuf};

pub async fn audit(
    url: Option<String>,
    output: Option<PathBuf>,
    domains: Vec<rgaa_core::AuditDomain>,
    audit_type: rgaa_core::AuditType,
) -> anyhow::Result<()> {
    // The installed `rgaa` binary lives in this crate, not in rgaa-cli, so the
    // CLI gate must be applied here too or the tier restriction is bypassed.
    let gate = rgaa_cli::license::gate_from_env();
    if let Some(warning) =
        rgaa_cli::license::admit(&gate, rgaa_license::Feature::FullAudit, chrono::Utc::now())
            .map_err(anyhow::Error::new)?
    {
        eprintln!("{warning}");
    }

    let url = url.ok_or_else(|| anyhow::anyhow!("URL required: rgaa audit <URL>"))?;

    println!("Starting RGAA audit for {}", url);
    println!("(Browser CDP + agentic evaluation — this may take a few minutes)\n");

    let config = rgaa_core::CrawlConfig {
        max_pages: 10,
        max_depth: 3,
        respect_robots: true,
        sample_mode: false,
        audit_type,
        domains,
        plugins: Vec::new(),
        pre_scan_actions: Vec::new(),
    };

    let orchestrator = rgaa_orchestrator::pipeline::Orchestrator::new();

    let result = orchestrator
        .run(&url, &config)
        .await
        .map_err(|e| anyhow::anyhow!(e))?;

    if let Some(path) = output {
        crate::tui::export::export(&result, &path)
            .map_err(|e| anyhow::anyhow!("export failed: {e}"))?;
        println!("Exported to {}", path.display());
    } else {
        print_result_summary(&result);
    }

    Ok(())
}

pub async fn config_show() -> anyhow::Result<()> {
    // The LLM route is whatever an audit would actually resolve from the
    // environment (and the `.env` loaded at startup), not the stored keyring
    // entry — printing the latter would describe a configuration no audit
    // uses.
    match rgaa_core::LlmSettings::from_env() {
        Ok(llm) => {
            println!("Provider: {}", llm.provider.name);
            println!("Base URL: {}", llm.base_url);
            println!(
                "API Key: {}",
                if llm.api_key.is_empty() {
                    "(none needed)"
                } else {
                    "*** (set)"
                }
            );
            println!("Model: {}", llm.model);
            if llm.model_tactical != llm.model {
                println!("  tactical:  {}", llm.model_tactical);
            }
            if llm.model_reasoning != llm.model {
                println!("  reasoning: {}", llm.model_reasoning);
            }
            println!("Timeout: {}s", llm.timeout.as_secs());
        }
        Err(e) => {
            println!("LLM: not configured ({e})");
            println!(
                "Set RGAA_LLM_* in your environment or user configuration (~/.config/rgaa/.env)."
            );
        }
    }

    let stored_key = crate::keyring::get_api_key().ok().flatten();
    if stored_key.is_some() {
        println!("Keyring: a MyIA key is stored (audits use MYIA_API_KEY from the environment)");
    } else if crate::keyring::get_legacy_holo3_api_key()
        .ok()
        .flatten()
        .is_some()
    {
        println!("Keyring: a legacy Holo3 key is stored; it is not used for MyIA");
    }
    println!("{}", crate::licence::config_row_from_env());
    println!("Storage: ~/.rgaa/audits.db");

    Ok(())
}

pub async fn config_set_api_key(key: String) -> anyhow::Result<()> {
    crate::keyring::store_api_key(&key)?;
    println!("API key stored securely.");
    Ok(())
}

pub async fn config_set_base_url(url: String) -> anyhow::Result<()> {
    crate::keyring::store_base_url(&url)?;
    println!("Base URL saved.");
    Ok(())
}

pub async fn install() -> anyhow::Result<()> {
    println!("`rgaa install` does not install anything itself.");
    println!("Installation is handled by install.sh, which sets up the binaries,");
    println!("the Obscura browser, the Claude Code plugin and the MCP config:");
    println!();
    println!(
        "  curl -sSL https://raw.githubusercontent.com/jamon8888/Holo-RGAA/master/install.sh | bash"
    );
    println!();
    println!("Add `-s -- --build` to build from source, or `-s -- --uninstall` to remove it.");
    Ok(())
}

pub async fn history(limit: usize) -> anyhow::Result<()> {
    let storage = crate::storage::storage()
        .await
        .map_err(|e| anyhow::anyhow!("failed to open database: {e}"))?;
    let audits = storage
        .list_audits(limit, 0)
        .map_err(|e| anyhow::anyhow!("failed to list audits: {e}"))?;

    if audits.is_empty() {
        println!("No audits found. Run `rgaa audit <URL>` first.");
        return Ok(());
    }

    println!("{:<38} {:>8}  Date", "URL", "Score");
    println!("{}", "-".repeat(60));
    for audit in audits {
        println!(
            "{:<38} {:>7.1}%  {}",
            &audit.url[..audit.url.len().min(38)],
            audit.taux_global,
            audit.id.split('-').next().unwrap_or(&audit.id)
        );
    }

    Ok(())
}

fn print_result_summary(result: &rgaa_core::AuditResult) {
    if is_domain_only(result) {
        println!();
        println!("  URL: {}", result.url);
        print!("{}", domain_observation_summary(result));
        return;
    }

    let taux = result.taux_global;
    let label = if taux >= 80.0 {
        "Conforme"
    } else if taux >= 50.0 {
        "Partiellement conforme"
    } else {
        "Non conforme"
    };
    let color = if taux >= 80.0 {
        "32"
    } else if taux >= 50.0 {
        "33"
    } else {
        "31"
    };

    println!();
    println!("  ╔══════════════════════════════════════╗");
    println!("  ║         RGAA AUDIT RESULTS           ║");
    println!("  ╚══════════════════════════════════════╝");
    println!();
    println!("  URL:     {}", result.url);
    print!("{}", audit_scope_lines(result.audit_type));
    if result.audit_type.partial_notice().is_some() {
        // A partial audit never states a conformity level.
        println!("  Score:   \x1b[{}m{:.1}%\x1b[0m", color, taux);
    } else {
        println!("  Score:   \x1b[{}m{:.1}%\x1b[0m ({})", color, taux, label);
    }
    println!(
        "  Passed:  {}  Failed: {}  N/A: {}",
        result.passed, result.failed, result.na
    );
    println!();

    let (det_count, ia_count, partial_count) = scope_breakdown(result.audit_type);
    println!("  {} deterministic criteria", det_count);
    println!("  {} IA-Assistee criteria (agentic)", ia_count);
    println!("  {} partially automatable criteria", partial_count);

    if let Some(page) = result.pages.first() {
        let fail_count = page
            .criteria
            .iter()
            .filter(|r| r.status == rgaa_core::CriterionStatus::Fail)
            .count();
        if fail_count > 0 {
            println!();
            println!("  Top failures:");
            for r in page
                .criteria
                .iter()
                .filter(|r| r.status == rgaa_core::CriterionStatus::Fail)
                .take(5)
            {
                println!("    [{}] {}", r.criterion_id, r.title);
            }
        }
    }

    println!();
    if !result.domain_observations.is_empty() {
        print!("{}", domain_observation_summary(result));
        println!();
    }
    println!("  Full report: use --export report.html");
}

/// Deterministic / IA-assisted / partially automatable counts inside the scope.
fn scope_breakdown(audit_type: rgaa_core::AuditType) -> (usize, usize, usize) {
    let in_scope =
        |list: &[rgaa_core::Criterion]| list.iter().filter(|c| audit_type.contains(c.id)).count();
    let ia = in_scope(rgaa_core::RgaaCriteria::ia_assiste());
    let partial = in_scope(rgaa_core::RgaaCriteria::partiellement_automatique());
    (audit_type.count().saturating_sub(ia + partial), ia, partial)
}

fn audit_scope_lines(audit_type: rgaa_core::AuditType) -> String {
    let mut out = format!(
        "  Type:    {} ({} criteria)\n",
        audit_type.label(),
        audit_type.count()
    );
    if let Some(notice) = audit_type.partial_notice() {
        let _ = writeln!(out, "  Notice:  {notice}");
    }
    out
}

fn is_domain_only(result: &rgaa_core::AuditResult) -> bool {
    result.pages.is_empty()
        && result.site_criteria.is_empty()
        && !result.domain_observations.is_empty()
}

fn domain_observation_summary(result: &rgaa_core::AuditResult) -> String {
    let mut output = String::new();
    for domain in [
        rgaa_core::AuditDomain::A11y,
        rgaa_core::AuditDomain::Seo,
        rgaa_core::AuditDomain::Securite,
        rgaa_core::AuditDomain::Delivrabilite,
        rgaa_core::AuditDomain::Obsolescence,
        rgaa_core::AuditDomain::Traceurs,
        rgaa_core::AuditDomain::AssistantsIa,
        rgaa_core::AuditDomain::Performance,
        rgaa_core::AuditDomain::Rgesn,
        rgaa_core::AuditDomain::Contenu,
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
            rgaa_core::AuditDomain::A11y => "Accessibilité",
            rgaa_core::AuditDomain::Seo => "SEO / AEO",
            rgaa_core::AuditDomain::Securite => "Sécurité",
            rgaa_core::AuditDomain::Delivrabilite => "Délivrabilité",
            rgaa_core::AuditDomain::Obsolescence => "Obsolescence",
            rgaa_core::AuditDomain::Traceurs => "Traceurs",
            rgaa_core::AuditDomain::AssistantsIa => "Assistants IA",
            rgaa_core::AuditDomain::Performance => "Performance",
            rgaa_core::AuditDomain::Rgesn => "RGESN",
            rgaa_core::AuditDomain::Contenu => "Contenu",
        };
        let count = |state| group.iter().filter(|o| o.state == state).count();
        let _ = writeln!(
            output,
            "  {} — observed: {}, issue: {}, needs_review: {} (non évalué), unknown: {} (non évalué)",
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
                output,
                "    {}: {} (source: {}, complete: {})",
                state, observation.subject_url, observation.source, observation.complete
            );
            let _ = writeln!(output, "      Evidence: {}", observation.detail);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breakdown_stays_inside_the_selected_scope() {
        let (_, ia_full, partial_full) = scope_breakdown(rgaa_core::AuditType::Complet);
        for audit_type in [
            rgaa_core::AuditType::Rapide,
            rgaa_core::AuditType::Complementaire,
        ] {
            let (det, ia, partial) = scope_breakdown(audit_type);
            assert!(det <= audit_type.count());
            assert!(ia <= audit_type.count() && ia <= ia_full);
            assert!(partial <= audit_type.count() && partial <= partial_full);
        }
    }

    #[test]
    fn scope_lines_name_the_type_and_flag_partial_audits_only() {
        let rapide = audit_scope_lines(rgaa_core::AuditType::Rapide);
        assert!(rapide.contains("25 criteria") && rapide.contains("Notice:"));
        let complet = audit_scope_lines(rgaa_core::AuditType::Complet);
        assert!(complet.contains("106 criteria") && !complet.contains("Notice:"));
    }

    #[test]
    fn domain_only_summary_shows_observations_without_an_rgaa_verdict() {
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
            audit_type: rgaa_core::AuditType::Complet,
            domain_observations: vec![
                rgaa_core::DomainObservation {
                    domain: rgaa_core::AuditDomain::Seo,
                    subject_url: "https://example.test/robots.txt".into(),
                    source: "robots".into(),
                    state: rgaa_core::DomainObservationState::Observed,
                    detail: serde_json::json!({"allowed": true}),
                    observed_at: "2026-12-13T00:00:00Z".into(),
                    complete: true,
                    evidence_sha256: None,
                },
                rgaa_core::DomainObservation {
                    domain: rgaa_core::AuditDomain::Securite,
                    subject_url: "https://example.test/security".into(),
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

        assert!(is_domain_only(&result));
        let summary = domain_observation_summary(&result);
        assert!(summary.contains("SEO / AEO — observed: 1"));
        assert!(summary.contains("Sécurité — observed: 0, issue: 0, needs_review: 1 (non évalué)"));
        assert!(summary.contains("non évalué: https://example.test/security"));
        assert!(summary.contains("https://example.test/robots.txt"));
        assert!(!summary.contains("Conforme"));
    }
}
