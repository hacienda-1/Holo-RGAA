//! Test environments in the report (ticket #430).
//!
//! The report names only what was really used: the browser that ran the audit
//! (added automatically) and each assistive technology a reviewer cited in a
//! review decision or revealed by a `screenreader-*` proof attached to the
//! bundle. With none it says so instead of inventing a reference environment.

use std::fmt::Write;

use rgaa_analysis::Preuve;
use rgaa_core::AuditBundle;

use crate::declaration::{
    echappe, environnements_en_texte, environnements_utilises_avec_preuves, TestEnvironment,
};

/// Environments really used by the audit held in `bundle`.
#[must_use]
pub fn environnements_du_bundle(bundle: &AuditBundle) -> Vec<TestEnvironment> {
    let cited: Vec<TestEnvironment> = bundle
        .pages
        .iter()
        .flat_map(|page| page.criteria.iter())
        .chain(bundle.site_criteria.iter())
        .flat_map(|criterion| criterion.review_events.iter())
        .filter_map(|event| event.qualification.as_ref()?.technologie_assistance.clone())
        .map(|technologie| TestEnvironment {
            technologie_assistance: Some(technologie),
            ..TestEnvironment::default()
        })
        .collect();
    let preuves: Vec<Preuve> = bundle
        .preuves_plugins
        .iter()
        .filter_map(|valeur| match serde_json::from_value(valeur.clone()) {
            Ok(preuve) => Some(preuve),
            Err(error) => {
                tracing::warn!(%error, "preuve de plugin illisible dans le bundle : ignorée");
                None
            }
        })
        .collect();
    environnements_utilises_avec_preuves(bundle.navigateur_audit.as_deref(), &cited, &preuves)
}

fn texte(bundle: &AuditBundle) -> String {
    environnements_en_texte(&environnements_du_bundle(bundle))
}

/// Markdown "Environnements de test" section.
pub fn write_markdown_environnements(out: &mut String, bundle: &AuditBundle) {
    let _ = writeln!(out, "## Environnements de test");
    let _ = writeln!(out);
    let _ = writeln!(out, "{}", texte(bundle));
    let _ = writeln!(out);
}

/// HTML "Environnements de test" section.
pub fn write_html_environnements(html: &mut String, bundle: &AuditBundle) {
    let _ = writeln!(html, "        <h2>Environnements de test</h2>");
    let _ = writeln!(html, "        <p>{}</p>", echappe(&texte(bundle)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::{
        AuditConfig, CriterionResult, CriterionStatus, ReviewEvent, ReviewQualification,
    };

    fn bundle(navigateur: Option<&str>, citations: &[Option<&str>]) -> AuditBundle {
        let mut bundle =
            AuditBundle::new("audit-1", "https://example.test", AuditConfig::default());
        bundle.navigateur_audit = navigateur.map(str::to_owned);
        let mut criterion: CriterionResult = serde_json::from_str(
            r#"{"criterion_id":"1.1","title":"images","classification":"Deterministe","status":"pass","violations":[],"confidence":1.0,"justification":"constat","source":"axe-core","citations":[],"considered_sources":[],"tests":[]}"#,
        )
        .expect("fixture criterion");
        criterion.status = CriterionStatus::Fail;
        for technologie in citations {
            criterion.review_events.push(ReviewEvent {
                status: CriterionStatus::Fail,
                author: "relectrice".into(),
                reviewed_at: "2026-12-22T10:00:00Z".into(),
                reason: "constat".into(),
                evidence: Vec::new(),
                qualification: technologie.map(|name| ReviewQualification {
                    technologie_assistance: Some(name.to_owned()),
                    ..ReviewQualification::default()
                }),
            });
        }
        bundle.pages.push(rgaa_core::PageAudit {
            page_id: "page-0".into(),
            url: "https://example.test".into(),
            title: None,
            criteria: vec![criterion],
            findings: Vec::new(),
            errors: Vec::new(),
            completed: true,
            duration_ms: 0,
        });
        bundle
    }

    #[test]
    fn without_a_cited_technology_the_report_says_none_was_used() {
        let markdown = {
            let mut out = String::new();
            write_markdown_environnements(&mut out, &bundle(Some("Obscura 0.2.4"), &[None]));
            out
        };
        assert!(markdown.contains("Navigateur : Obscura 0.2.4"));
        assert!(markdown.contains("aucune technologie d'assistance utilisée"));
    }

    #[test]
    fn a_technology_cited_by_a_reviewer_is_declared_once() {
        let environnements = environnements_du_bundle(&bundle(
            Some("Obscura 0.2.4"),
            &[Some("NVDA 2026.3"), Some("NVDA 2026.3")],
        ));
        let nvda: Vec<_> = environnements
            .iter()
            .filter(|e| e.technologie_assistance.is_some())
            .collect();
        assert_eq!(nvda.len(), 1);
        let mut html = String::new();
        write_html_environnements(&mut html, &bundle(Some("Obscura"), &[Some("NVDA 2026.3")]));
        assert!(html.contains("Technologie d'assistance : NVDA 2026.3"));
        assert!(!html.contains("aucune technologie d"));
    }

    fn preuve_lecteur(environnement: &str) -> serde_json::Value {
        serde_json::json!({
            "plugin": "screenreader-nvda",
            "version_plugin": "0.1.0",
            "version_modele": null,
            "tests": ["7.1.1"],
            "sujet": "Page",
            "portee": "Mesuree",
            "mesures": {"environnement": environnement},
            "indice": null,
            "artefacts": [],
            "empreinte_entree": "sha256:0"
        })
    }

    #[test]
    fn a_screen_reader_proof_attached_to_the_bundle_declares_its_technology() {
        let mut audit = bundle(Some("Obscura 0.2.4"), &[None]);
        audit
            .preuves_plugins
            .push(preuve_lecteur("NVDA 2026.3.1 + Firefox 141.0"));
        audit
            .preuves_plugins
            .push(serde_json::json!({"illisible": true}));
        let mut out = String::new();
        write_markdown_environnements(&mut out, &audit);
        assert!(
            out.contains("Technologie d'assistance : NVDA 2026.3.1"),
            "{out}"
        );
        assert!(!out.contains("aucune technologie d"), "{out}");
    }
}
