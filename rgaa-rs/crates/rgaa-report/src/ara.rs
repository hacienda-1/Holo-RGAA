//! Payloads for Ara (DINUM): audit creation and results update (#433).
//!
//! Ara has no public API contract, so the shapes below are pinned to the
//! upstream commit [`ARA_PINNED_COMMIT`] (`DISIC/Ara`,
//! `confiture-rest-api/src/audits/dto/requests/{create-audit,update-results}.dto.ts`).
//!
//! Only human decisions are exported (R2/R3): a criterion without a reviewed
//! status — whatever the machine concluded — is left out and stays `NOT_TESTED`
//! in Ara, exactly like the `NT` cells of the CSV grid. A human decision our
//! report does not count (no evidence, [`crate::verified_status_for`]) also
//! stays `NOT_TESTED`, so Ara's rate equals our `verified_compliance_percent`.

use rgaa_core::{
    AuditResult, AuditType, CriterionResult, CriterionStatus, PageResult, ReviewEvent, UserImpact,
    TRANSVERSE_PAGE_URL,
};
use serde_json::{json, Value};

/// Upstream Ara commit whose DTOs these payloads were written against.
pub const ARA_PINNED_COMMIT: &str = "1b0a2c2c72488bdfb74cbedd6ace81101323aa27";

/// Ara audit type for an audit scope (`AuditType` Prisma enum).
#[must_use]
pub fn ara_audit_type(audit_type: AuditType) -> &'static str {
    match audit_type {
        AuditType::Rapide => "FAST",
        AuditType::Complementaire => "COMPLEMENTARY",
        AuditType::Complet => "FULL",
    }
}

/// Pages sent to Ara as audited pages: every page but the transverse one,
/// which Ara creates itself ("Éléments transverses").
#[must_use]
pub fn ara_pages(audit: &AuditResult) -> Vec<&PageResult> {
    audit
        .pages
        .iter()
        .filter(|page| page.url != TRANSVERSE_PAGE_URL)
        .collect()
}

/// Whether the audit holds at least one human decision Ara can receive.
#[must_use]
pub fn has_exportable_decisions(audit: &AuditResult) -> bool {
    audit
        .pages
        .iter()
        .flat_map(|page| &page.criteria)
        .chain(&audit.site_criteria)
        .any(|criterion| ara_status(criterion).is_some())
}

/// Body of `POST /audits`.
///
/// All four page elements are declared present: Ara otherwise pre-fills the
/// matching topics as `NOT_APPLICABLE`, which would be a decision nobody took.
#[must_use]
pub fn ara_create_audit_body(
    audit: &AuditResult,
    procedure_name: &str,
    auditor_name: &str,
    auditor_email: &str,
) -> Value {
    let pages: Vec<Value> = ara_pages(audit)
        .iter()
        .map(|page| {
            let name = page
                .title
                .as_deref()
                .filter(|title| !title.trim().is_empty())
                .unwrap_or(&page.url);
            json!({ "name": name, "url": page.url })
        })
        .collect();
    json!({
        "auditType": ara_audit_type(audit.audit_type),
        "procedureName": procedure_name,
        "auditorName": auditor_name,
        "auditorEmail": auditor_email,
        "pageElements": { "multimedia": true, "form": true, "table": true, "frame": true },
        "pages": pages,
    })
}

/// Body of `PATCH /audits/:editUniqueId/results`.
///
/// `page_ids` are the ids Ara gave the pages of [`ara_pages`], in the same
/// order; `transverse_page_id` is its `transverseElementsPageId`. Site-level
/// criteria (12.1 to 12.5) go to that transverse page: Ara has no site level.
///
/// # Errors
///
/// Returns a message when `page_ids` does not match the audited pages, or when a
/// criterion id is not of the form `topic.criterium`.
pub fn ara_results_body(
    audit: &AuditResult,
    transverse_page_id: i64,
    page_ids: &[i64],
) -> Result<Value, String> {
    let pages = ara_pages(audit);
    if pages.len() != page_ids.len() {
        return Err(format!(
            "Ara returned {} pages for {} audited pages",
            page_ids.len(),
            pages.len()
        ));
    }
    let mut data = Vec::new();
    let transverse = audit.pages.iter().find(|p| p.url == TRANSVERSE_PAGE_URL);
    let targets = transverse
        .map(|page| (page, transverse_page_id))
        .into_iter()
        .chain(pages.into_iter().zip(page_ids.iter().copied()));
    for (page, page_id) in targets {
        for criterion in &page.criteria {
            if let Some(item) = result_item(criterion, page_id)? {
                data.push(item);
            }
        }
    }
    // Ara keeps one result per page and criterion: the transverse page wins.
    let on_transverse =
        |id: &str| transverse.is_some_and(|p| p.criteria.iter().any(|c| c.criterion_id == id));
    for criterion in &audit.site_criteria {
        if !on_transverse(&criterion.criterion_id) {
            if let Some(item) = result_item(criterion, transverse_page_id)? {
                data.push(item);
            }
        }
    }
    Ok(json!({ "data": data }))
}

/// Ara status of a human decision; `None` for anything that is not one.
///
/// A decision our report does not count (no evidence, see
/// [`crate::verified_status_for`]) is left out too, so Ara computes the same
/// rate as our report.
fn ara_status(criterion: &CriterionResult) -> Option<&'static str> {
    let verified = criterion.verified_status.as_ref()?;
    if crate::verified_status_for(criterion).as_ref() != Some(verified) {
        return None;
    }
    match verified {
        CriterionStatus::Pass => Some("COMPLIANT"),
        CriterionStatus::Fail => Some("NOT_COMPLIANT"),
        CriterionStatus::NotApplicable => Some("NOT_APPLICABLE"),
        _ => None,
    }
}

fn result_item(criterion: &CriterionResult, page_id: i64) -> Result<Option<Value>, String> {
    let Some(status) = ara_status(criterion) else {
        return Ok(None);
    };
    let (topic, number) = criterion
        .criterion_id
        .split_once('.')
        .and_then(|(t, c)| Some((t.parse::<u32>().ok()?, c.parse::<u32>().ok()?)))
        .ok_or_else(|| format!("invalid criterion id '{}'", criterion.criterion_id))?;
    // The last event that carries the status now in force is the reviewer's word.
    let event = criterion
        .review_events
        .iter()
        .rev()
        .find(|event| Some(&event.status) == criterion.verified_status.as_ref());
    let comment = event
        .map(|event| event.reason.trim())
        .filter(|reason| !reason.is_empty());
    let (compliant, not_applicable, items) = match status {
        "COMPLIANT" => (comment, None, Vec::new()),
        "NOT_APPLICABLE" => (None, comment, Vec::new()),
        _ => (None, None, vec![not_compliant_item(event, comment)]),
    };
    Ok(Some(json!({
        "pageId": page_id,
        "topic": topic,
        "criterium": number,
        "status": status,
        "compliantComment": compliant,
        "notApplicableComment": not_applicable,
        "notCompliantItems": items,
    })))
}

fn not_compliant_item(event: Option<&ReviewEvent>, comment: Option<&str>) -> Value {
    let qualification = event.and_then(|event| event.qualification.as_ref());
    let impact = qualification
        .and_then(|q| q.impact)
        .map(|impact| match impact {
            UserImpact::Mineur => "MINOR",
            UserImpact::Majeur => "MAJOR",
            UserImpact::Bloquant => "BLOCKING",
        });
    json!({
        "title": null,
        "comment": comment,
        "userImpact": impact,
        "quickWin": qualification.is_some_and(|q| q.quick_win),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::{Classification, ReviewQualification};

    fn criterion(id: &str, verified: Option<CriterionStatus>, reason: &str) -> CriterionResult {
        let review_events = verified
            .clone()
            .map(|status| ReviewEvent {
                status,
                author: "relecteur".into(),
                reviewed_at: "2026-12-24T10:00:00Z".into(),
                reason: reason.into(),
                evidence: vec![rgaa_core::EvidenceRef::new("dom", "sha256:abc")],
                qualification: Some(ReviewQualification {
                    impact: Some(UserImpact::Bloquant),
                    quick_win: true,
                    technologie_assistance: None,
                }),
            })
            .into_iter()
            .collect();
        CriterionResult {
            criterion_id: id.into(),
            title: "titre".into(),
            classification: Classification::Deterministe,
            // A machine verdict that must never leak into the export.
            status: CriterionStatus::Pass,
            violations: Vec::new(),
            confidence: None,
            raw_confidence: None,
            justification: None,
            source: "axe-core".into(),
            citations: Vec::new(),
            considered_sources: Vec::new(),
            tests: Vec::new(),
            automated_verdict: None,
            verdict_basis: Vec::new(),
            evidence: Vec::new(),
            confidence_calibration_version: None,
            review_required: false,
            review_reason: None,
            verified_status: verified,
            review_events,
        }
    }

    fn page(url: &str, title: Option<&str>, criteria: Vec<CriterionResult>) -> PageResult {
        PageResult {
            url: url.into(),
            title: title.map(str::to_string),
            criteria,
            compliance_rate: 0.0,
            crawl_depth: 0,
        }
    }

    fn audit() -> AuditResult {
        let pages = vec![
            page(
                "https://example.test/",
                Some("Accueil"),
                vec![
                    criterion("1.1", Some(CriterionStatus::Fail), "alt manquant"),
                    criterion("1.2", None, ""),
                    criterion("13.9", Some(CriterionStatus::Pass), "ok"),
                ],
            ),
            page(
                "https://example.test/contact",
                None,
                vec![criterion(
                    "2.1",
                    Some(CriterionStatus::NotApplicable),
                    "pas de cadre",
                )],
            ),
            page(
                TRANSVERSE_PAGE_URL,
                None,
                vec![criterion("12.6", Some(CriterionStatus::Pass), "vu")],
            ),
        ];
        let mut audit: AuditResult = serde_json::from_value(json!({
            "audit_id": "a", "url": "https://example.test", "pages": [],
            "total_criteria": 106, "passed": 0, "failed": 0, "na": 0,
            "overall_compliance": 0.0, "taux_global": 0.0, "coverage_percent": 0.0,
            "automatic_verdict_coverage_percent": 0.0, "test_evidence_coverage_percent": 0.0,
            "verified_compliance_percent": 0.0, "etat_conformite": "non conforme",
            "duration_ms": 0
        }))
        .expect("minimal audit");
        audit.pages = pages;
        audit.audit_type = AuditType::Rapide;
        audit
    }

    #[test]
    fn create_body_lists_normal_pages_and_maps_the_audit_type() {
        let body = ara_create_audit_body(&audit(), "Ma procédure", "Alice", "alice@example.test");
        assert_eq!(body["auditType"], "FAST");
        assert_eq!(body["pageElements"]["form"], true);
        assert_eq!(body["pages"].as_array().map(Vec::len), Some(2));
        assert_eq!(body["pages"][0]["name"], "Accueil");
        assert_eq!(body["pages"][1]["name"], "https://example.test/contact");
    }

    #[test]
    fn results_carry_only_human_decisions_on_the_right_pages() {
        let body = ara_results_body(&audit(), 7, &[11, 12]).expect("body");
        let data = body["data"].as_array().expect("data");
        // 1.2 is a machine-only verdict and stays out.
        assert_eq!(data.len(), 4);
        let by = |page: i64, topic: u32, crit: u32| {
            data.iter()
                .find(|d| d["pageId"] == page && d["topic"] == topic && d["criterium"] == crit)
                .unwrap_or_else(|| panic!("missing {page}/{topic}.{crit}"))
        };
        assert_eq!(by(11, 1, 1)["status"], "NOT_COMPLIANT");
        assert_eq!(
            by(11, 1, 1)["notCompliantItems"][0]["userImpact"],
            "BLOCKING"
        );
        assert_eq!(by(11, 1, 1)["notCompliantItems"][0]["quickWin"], true);
        assert_eq!(
            by(11, 1, 1)["notCompliantItems"][0]["comment"],
            "alt manquant"
        );
        assert_eq!(by(11, 13, 9)["compliantComment"], "ok");
        assert_eq!(by(12, 2, 1)["notApplicableComment"], "pas de cadre");
        assert_eq!(by(7, 12, 6)["status"], "COMPLIANT");
        assert_eq!(by(7, 12, 6)["compliantComment"], "vu");
    }

    #[test]
    fn a_machine_verdict_alone_is_never_exported() {
        let mut audit = audit();
        audit.pages = vec![page(
            "https://example.test/",
            None,
            vec![criterion("1.1", None, "")],
        )];
        assert!(!has_exportable_decisions(&audit));
        let body = ara_results_body(&audit, 1, &[2]).expect("body");
        assert_eq!(body["data"].as_array().map(Vec::len), Some(0));
    }

    #[test]
    fn site_criteria_decisions_go_to_the_transverse_page() {
        let mut audit = audit();
        audit.pages = vec![page("https://example.test/", None, Vec::new())];
        audit.site_criteria = vec![criterion(
            "12.1",
            Some(CriterionStatus::Fail),
            "pas de plan",
        )];
        assert!(has_exportable_decisions(&audit));
        let body = ara_results_body(&audit, 7, &[11]).expect("body");
        assert_eq!(body["data"][0]["pageId"], 7);
        assert_eq!(body["data"][0]["topic"], 12);
        assert_eq!(body["data"][0]["criterium"], 1);
        assert_eq!(body["data"][0]["status"], "NOT_COMPLIANT");
    }

    /// Rapid audit exported to a local Ara at [`ARA_PINNED_COMMIT`] (#433
    /// acceptance): Ara reported `accessibilityRate` 60, statuses per page and
    /// on "Éléments transverses" as below. Our rate must stay equal.
    #[test]
    fn acceptance_audit_rate_matches_the_rate_ara_computed() {
        use CriterionStatus::{Fail, NotApplicable as Na, Pass};
        let reference = |id: &str| CriterionResult {
            source: rgaa_core::TRANSVERSE_REFERENCE_SOURCE.into(),
            ..criterion(id, None, "")
        };
        let mut audit = audit();
        audit.pages = vec![
            page(
                "https://example.test/",
                Some("Accueil"),
                vec![
                    criterion("1.1", Some(Fail), "c"),
                    criterion("3.1", Some(Pass), "c"),
                    criterion("4.1", Some(Na), "c"),
                    criterion("11.1", Some(Pass), "c"),
                    criterion("5.3", None, ""),
                    reference("8.3"),
                    reference("12.8"),
                ],
            ),
            page(
                "https://example.test/contact",
                Some("Contact"),
                vec![
                    criterion("1.1", Some(Pass), "c"),
                    criterion("3.1", Some(Pass), "c"),
                    criterion("4.1", Some(Na), "c"),
                    criterion("11.1", Some(Na), "c"),
                    reference("8.3"),
                    reference("12.8"),
                ],
            ),
            page(
                TRANSVERSE_PAGE_URL,
                None,
                vec![
                    criterion("8.3", Some(Pass), "c"),
                    criterion("12.8", Some(Fail), "c"),
                ],
            ),
        ];
        let body = ara_results_body(&audit, 7, &[11, 12]).expect("body");
        assert_eq!(body["data"].as_array().map(Vec::len), Some(10));
        let rate = crate::compute_audit_metrics(&audit.pages).verified_compliance_percent;
        assert_eq!(rate.round(), 60.0);
    }

    #[test]
    fn a_decision_without_evidence_is_not_exported() {
        let mut audit = audit();
        let mut bare = criterion("1.1", Some(CriterionStatus::Pass), "ok");
        bare.review_events[0].evidence.clear();
        audit.pages = vec![page("https://example.test/", None, vec![bare])];
        // Our report does not count it, so Ara must not either.
        assert!(!has_exportable_decisions(&audit));
    }

    #[test]
    fn page_id_count_must_match_the_audited_pages() {
        assert!(ara_results_body(&audit(), 7, &[11]).is_err());
    }
}
