use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone)]
pub enum ExportFormat {
    Json,
    Html,
    Pdf,
}

impl ExportFormat {
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_lowercase().as_str() {
            "json" => Some(ExportFormat::Json),
            "html" | "htm" => Some(ExportFormat::Html),
            "pdf" => Some(ExportFormat::Pdf),
            _ => None,
        }
    }

    pub fn ext(&self) -> &'static str {
        match self {
            ExportFormat::Json => "json",
            ExportFormat::Html => "html",
            ExportFormat::Pdf => "pdf",
        }
    }
}

fn echappe(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn push_criterion_row(rows: &mut String, result: &rgaa_core::CriterionResult) {
    let status_str = match result.status {
        rgaa_core::CriterionStatus::Pass => "PASS",
        rgaa_core::CriterionStatus::Fail => "FAIL",
        rgaa_core::CriterionStatus::NotTested => "N/A",
        rgaa_core::CriterionStatus::NeedsReview => "REVIEW",
        rgaa_core::CriterionStatus::NotApplicable => "N/A",
        rgaa_core::CriterionStatus::Error => "ERROR",
    };
    let row_color = match result.status {
        rgaa_core::CriterionStatus::Pass => "#22c55e",
        rgaa_core::CriterionStatus::Fail | rgaa_core::CriterionStatus::Error => "#ef4444",
        rgaa_core::CriterionStatus::NeedsReview => "#eab308",
        _ => "transparent",
    };
    rows.push_str(&format!(
        r#"<tr style="background:{row_color}20"><td>{}</td><td>{}</td><td>{}</td></tr>"#,
        echappe(&result.criterion_id),
        status_str,
        echappe(&result.title)
    ));
}

pub fn export_json(audit: &rgaa_core::AuditResult, path: &Path) -> std::io::Result<()> {
    let json = serde_json::to_string_pretty(audit)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    std::fs::write(path, json)?;
    Ok(())
}

fn scope_html(audit_type: rgaa_core::AuditType) -> String {
    let mut out = format!(
        "<p>Type d’audit : {} ({} critères)</p>",
        audit_type.label(),
        audit_type.count()
    );
    if let Some(notice) = audit_type.partial_notice() {
        out.push_str(&format!("<p><strong>{}</strong></p>", echappe(notice)));
    }
    out
}

pub fn export_html(audit: &rgaa_core::AuditResult, path: &Path) -> std::io::Result<()> {
    let domain_only = audit.pages.is_empty()
        && audit.site_criteria.is_empty()
        && !audit.domain_observations.is_empty();
    // Labels follow the unified engine status, never local thresholds.
    let (label, color) = match audit.etat_conformite.as_str() {
        "totale" => ("Conforme", "#22c55e"),
        "partielle" => ("Partiellement conforme", "#eab308"),
        _ => ("Non conforme", "#ef4444"),
    };
    let taux = audit.taux_global;
    // A partial audit states no conformity level (it is not a declaration).
    let label = if audit.audit_type.partial_notice().is_some() {
        String::new()
    } else {
        format!(" — {label}")
    };
    let summary = if domain_only {
        "<p>Aucune métrique RGAA n’a été calculée pour cet audit de domaine.</p>".to_owned()
    } else {
        format!(
            "{}<p>Score: <span class=\"score\">{taux:.1}%</span>{label}</p><p>Passed: {} | Failed: {} | N/A: {}</p>",
            scope_html(audit.audit_type),
            audit.passed,
            audit.failed,
            audit.na
        )
    };

    let mut rows = String::new();
    for page in &audit.pages {
        rows.push_str(&format!(
            r#"<tr><td colspan="3"><strong>{}</strong></td></tr>"#,
            echappe(&page.url)
        ));
        for result in &page.criteria {
            push_criterion_row(&mut rows, result);
        }
    }
    if !audit.site_criteria.is_empty() {
        rows.push_str(r#"<tr><td colspan="3"><strong>Critères de niveau site</strong></td></tr>"#);
        for result in &audit.site_criteria {
            push_criterion_row(&mut rows, result);
        }
    }

    let mut observations = String::new();
    // Les résultats des contrôles SEO sont pour le rapport consultant, jamais pour cet export.
    let visibles: Vec<_> = audit
        .domain_observations
        .iter()
        .filter(|o| !o.est_controle_seo())
        .collect();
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
        let group: Vec<_> = visibles
            .iter()
            .copied()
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
        observations.push_str(&format!(
            "<section><h2>{title}</h2><p>observed : {} · issue : {} · needs_review : {} (non évalué) · unknown : {} (non évalué)</p><ul>",
            count(rgaa_core::DomainObservationState::Observed),
            count(rgaa_core::DomainObservationState::Issue),
            count(rgaa_core::DomainObservationState::NeedsReview),
            count(rgaa_core::DomainObservationState::Unknown),
        ));
        for observation in group {
            let state = match observation.state {
                rgaa_core::DomainObservationState::NeedsReview
                | rgaa_core::DomainObservationState::Unknown => "non évalué",
                _ => observation.state.as_str(),
            };
            let evidence = observation
                .evidence_sha256
                .as_deref()
                .map(|hash| format!("<br>Empreinte SHA-256 : {}", echappe(hash)))
                .unwrap_or_default();
            observations.push_str(&format!(
                "<li><strong>{state}</strong><br>URL : {}<br>Source : {}<br>Collectée : {}<br>Complète : {}<br>Preuve : {}{}</li>",
                echappe(&observation.subject_url),
                echappe(&observation.source),
                echappe(&observation.observed_at),
                observation.complete,
                echappe(&observation.detail.to_string()),
                evidence,
            ));
        }
        observations.push_str("</ul></section>");
    }

    let url = echappe(&audit.url);
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="fr">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>RGAA Audit — {}</title>
<style>
  body{{font-family:system-ui,sans-serif;margin:2rem;background:#0f172a;color:#e2e8f0}}
  h1{{color:#38bdf8}}
  .score{{font-size:3rem;font-weight:700;color:{color}}}
  table{{width:100%;border-collapse:collapse;margin-top:1rem}}
  th{{background:#1e293b;padding:.5rem;text-align:left}}
  td{{padding:.4rem;border-bottom:1px solid #334155}}
  tr:hover{{background:#1e293b}}
</style>
</head>
<body>
<h1>RGAA Audit Report</h1>
<p>URL: <strong>{}</strong></p>
{}
<table>
<thead><tr><th>ID</th><th>Status</th><th>Topic</th></tr></thead>
<tbody>{}</tbody>
</table>
{}
<p style="margin-top:2rem;color:#64748b">Generated by rgaa-cli</p>
</body>
</html>"#,
        url, url, summary, rows, observations
    );

    std::fs::write(path, html)?;
    Ok(())
}

pub fn export_pdf(audit: &rgaa_core::AuditResult, path: &Path) -> Result<(), String> {
    let html_path = path.with_extension("html");
    export_html(audit, &html_path).map_err(|e| e.to_string())?;

    let wkhtmltopdf =
        std::env::var("RGAA_WKHTMLTOPDF").unwrap_or_else(|_| "wkhtmltopdf".to_string());

    let output = Command::new(&wkhtmltopdf)
        .args([
            "--enable-local-file-access",
            html_path.to_str().unwrap(),
            path.to_str().unwrap(),
        ])
        .output()
        .map_err(|e| format!("failed to run {}: {e}", wkhtmltopdf))?;

    if !output.status.success() {
        return Err(format!(
            "wkhtmltopdf failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    let _ = std::fs::remove_file(&html_path);
    Ok(())
}

pub fn export(audit: &rgaa_core::AuditResult, path: &Path) -> Result<ExportFormat, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("json");
    let format = ExportFormat::from_extension(ext)
        .ok_or_else(|| format!("unsupported export format: {ext}"))?;

    match &format {
        ExportFormat::Json => export_json(audit, path).map_err(|e| e.to_string())?,
        ExportFormat::Html => export_html(audit, path).map_err(|e| e.to_string())?,
        ExportFormat::Pdf => export_pdf(audit, path)?,
    }

    Ok(format)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::{AuditType, Classification, CriterionResult, CriterionStatus};

    #[test]
    fn scope_html_flags_partial_audits_only() {
        let rapide = scope_html(AuditType::Rapide);
        assert!(rapide.contains("25 critères") && rapide.contains("audit partiel"));
        assert!(!scope_html(AuditType::Complet).contains("audit partiel"));
    }

    #[test]
    fn html_export_includes_site_level_criteria() {
        let path = std::env::temp_dir().join(format!("rgaa-export-{}.html", std::process::id()));
        let audit = rgaa_core::AuditResult {
            echantillon_propose: Vec::new(),
            cost: None,
            audit_run: None,
            audit_id: "test".into(),
            navigateur_audit: None,
            url: "https://example.test".into(),
            pages: vec![],
            site_criteria: vec![CriterionResult {
                criterion_id: "12.2".into(),
                title: "Plan du site".into(),
                classification: Classification::Deterministe,
                status: CriterionStatus::Fail,
                violations: vec![],
                raw_confidence: None,
                confidence: None,
                justification: None,
                source: "site-comparison".into(),
                citations: vec![],
                considered_sources: vec![],
                tests: vec![],
                automated_verdict: None,
                verdict_basis: vec![],
                evidence: vec![],
                confidence_calibration_version: None,
                review_required: false,
                review_reason: None,
                verified_status: None,
                review_events: vec![],
            }],
            total_criteria: 1,
            passed: 0,
            failed: 1,
            na: 0,
            overall_compliance: 0.0,
            taux_global: 0.0,
            coverage_percent: 0.0,
            automatic_verdict_coverage_percent: 0.0,
            test_evidence_coverage_percent: 0.0,
            verified_compliance_percent: 0.0,
            etat_conformite: "non conforme".into(),
            duration_ms: 0,
            audit_complete: false,
            audit_type: AuditType::Complet,
            domain_observations: vec![
                rgaa_core::DomainObservation {
                    domain: rgaa_core::AuditDomain::Seo,
                    subject_url: "https://example.test/page".into(),
                    source: "spider HTTP response".into(),
                    state: rgaa_core::DomainObservationState::Issue,
                    detail: serde_json::json!({"http_status": 404}),
                    observed_at: "2026-12-13T00:00:00Z".into(),
                    complete: true,
                    evidence_sha256: Some("c".repeat(64)),
                },
                rgaa_core::DomainObservation {
                    domain: rgaa_core::AuditDomain::Securite,
                    subject_url: "https://example.test/secure".into(),
                    source: "header scan".into(),
                    state: rgaa_core::DomainObservationState::NeedsReview,
                    detail: serde_json::json!({"missing": "evidence"}),
                    observed_at: "2026-12-13T00:00:00Z".into(),
                    complete: false,
                    evidence_sha256: None,
                },
            ],
            preuves_plugins: Vec::new(),
        };

        export_html(&audit, &path).expect("HTML export");
        let html = std::fs::read_to_string(&path).expect("exported HTML");
        let _ = std::fs::remove_file(path);
        assert!(html.contains("Critères de niveau site"));
        assert!(html.contains("12.2</td><td>FAIL</td><td>Plan du site"));
        assert!(html.contains("<h2>SEO / AEO</h2>"));
        assert!(html.contains("<h2>Sécurité</h2>"));
        assert!(html.contains("needs_review : 1 (non évalué)"));
        assert!(html.contains("<li><strong>non évalué</strong>"));
        assert!(html.contains("spider HTTP response"));
        assert!(html.contains("http_status&quot;:404"));

        let mut domain_only = audit;
        domain_only.site_criteria.clear();
        let domain_path =
            std::env::temp_dir().join(format!("rgaa-domain-export-{}.html", std::process::id()));
        export_html(&domain_only, &domain_path).expect("domain-only HTML export");
        let domain_html = std::fs::read_to_string(&domain_path).expect("domain-only HTML");
        let _ = std::fs::remove_file(domain_path);
        assert!(domain_html.contains("Aucune métrique RGAA n’a été calculée"));
        assert!(!domain_html.contains("Score:"));
        assert!(domain_html.contains("spider HTTP response"));
    }
}
