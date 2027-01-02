use rgaa_core::CriterionStatus;
use rgaa_core::Finding;
use std::collections::HashMap;

/// Baseline comparison between previous and current audit bundles.
#[derive(Debug, Clone, Default)]
pub struct BaselineDiff {
    pub new_findings: Vec<Finding>,
    pub resolved_findings: Vec<Finding>,
    pub unresolved_findings: Vec<Finding>,
    pub regressions: Vec<Finding>,
    pub unchanged: Vec<Finding>,
    /// Reserved for authorized waivers. Comparison currently has no waiver source.
    pub suppressed: Vec<Finding>,
    /// Reserved for authorized waivers. Comparison currently has no waiver source.
    pub expired_suppressions: Vec<ExpiredSuppression>,
    pub new_controls: Vec<rgaa_core::ControlResult>,
    pub resolved_controls: Vec<rgaa_core::ControlResult>,
    pub unchanged_controls: Vec<rgaa_core::ControlResult>,
    pub control_regressions: Vec<rgaa_core::ControlResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpiredSuppression {
    pub finding_id: String,
    pub fingerprint: String,
    pub reason: String,
    pub expires_at: Option<String>,
}

/// Compare a baseline audit bundle against a current one.
pub fn compare(
    previous: &rgaa_core::AuditBundle,
    current: &rgaa_core::AuditBundle,
) -> BaselineDiff {
    let prev_findings = collect_findings(previous);
    let curr_findings = collect_findings(current);

    // Build maps with owned Findings to avoid lifetime issues
    let prev_map: HashMap<_, _> = prev_findings
        .iter()
        .map(|f| (fingerprint(f), f.to_owned()))
        .collect();
    let curr_map: HashMap<_, _> = curr_findings
        .iter()
        .map(|f| (fingerprint(f), f.to_owned()))
        .collect();

    let mut diff = BaselineDiff::default();

    // Collect owned current findings for iteration
    let curr_owned: Vec<Finding> = curr_findings.into_iter().cloned().collect();

    // Check current findings against baseline
    for curr in curr_owned {
        let fp = fingerprint(&curr);
        match prev_map.get(&fp) {
            Some(prev) => {
                // Ouvert = en échec ou à relire : ni l'un ni l'autre n'est conforme.
                let ouvert = |s: &CriterionStatus| {
                    matches!(s, CriterionStatus::Fail | CriterionStatus::NeedsReview)
                };
                if prev.status == curr.status {
                    diff.unchanged.push(curr);
                } else if ouvert(&prev.status) && curr.status == CriterionStatus::Pass {
                    diff.resolved_findings.push(curr);
                } else if prev.status == CriterionStatus::Pass && ouvert(&curr.status) {
                    diff.regressions.push(curr);
                } else if ouvert(&prev.status) && ouvert(&curr.status) {
                    // Fail <-> NeedsReview : toujours ouvert, mais plus au même statut.
                    diff.unresolved_findings.push(curr);
                }
            }
            None => {
                diff.new_findings.push(curr);
            }
        }
    }

    // A baseline finding with no counterpart in the current bundle.
    //
    // This is the ordinary shape of a successful fix: the scanners report
    // violations, so a corrected page stops reporting the finding rather than
    // re-reporting it as `Pass`. The loop above only ever sees current
    // findings, so without this pass a fixed finding fell into no category at
    // all and `resolved_findings` stayed empty for every real remediation.
    for prev in prev_findings {
        let fp = fingerprint(prev);
        if curr_map.contains_key(&fp) {
            continue;
        }
        // A disappeared `Pass` says nothing was fixed — the criterion simply
        // is not reported any more — so only previously-open findings count.
        if matches!(
            prev.status,
            CriterionStatus::Fail | CriterionStatus::NeedsReview
        ) {
            diff.resolved_findings.push(prev.clone());
        }
    }

    compare_controls(&previous.controls, &current.controls, &mut diff);

    diff
}

fn compare_controls(
    previous: &[rgaa_core::ControlResult],
    current: &[rgaa_core::ControlResult],
    diff: &mut BaselineDiff,
) {
    let previous_by_id: HashMap<(&str, &str), &rgaa_core::ControlResult> = previous
        .iter()
        .map(|control| ((control.id.as_str(), control.target.as_str()), control))
        .collect();
    let mut current_keys = std::collections::HashSet::with_capacity(current.len());

    for control in current {
        let key = (control.id.as_str(), control.target.as_str());
        current_keys.insert(key);
        match previous_by_id.get(&key) {
            Some(previous) if previous.status == control.status => {
                diff.unchanged_controls.push(control.clone())
            }
            Some(previous)
                if previous.status == CriterionStatus::Fail
                    && control.status == CriterionStatus::Pass =>
            {
                diff.resolved_controls.push(control.clone())
            }
            // Any move to `Fail` from a non-failing status (equal statuses are
            // handled above) is a regression, not only `Pass` -> `Fail`.
            Some(_) if control.status == CriterionStatus::Fail => {
                diff.control_regressions.push(control.clone())
            }
            Some(_) => diff.unchanged_controls.push(control.clone()),
            None => diff.new_controls.push(control.clone()),
        }
    }

    for control in previous {
        let key = (control.id.as_str(), control.target.as_str());
        if !current_keys.contains(&key)
            && matches!(
                control.status,
                CriterionStatus::Fail | CriterionStatus::NeedsReview
            )
        {
            diff.resolved_controls.push(control.clone());
        }
    }
}

/// Fingerprint a finding, delegating to the single canonical implementation.
///
/// This used to be a hand-copied duplicate of
/// [`rgaa_core::FindingFingerprint::from_finding`] that dropped every
/// `hash_field` return value, so the "hash" never moved off its seed and
/// every finding fingerprinted identically. Both maps below then collapsed
/// to one entry and the diff was meaningless. Calling the original removes
/// the copy that drifted rather than re-fixing it here.
fn fingerprint(finding: &Finding) -> String {
    rgaa_core::FindingFingerprint::from_finding(finding)
}

fn collect_findings(bundle: &rgaa_core::AuditBundle) -> Vec<&Finding> {
    bundle
        .findings
        .iter()
        .chain(bundle.pages.iter().flat_map(|p| p.findings.iter()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::{CriterionStatus, Finding};

    fn make_finding(id: &str, status: CriterionStatus, fp_suffix: &str) -> Finding {
        let mut f = Finding::new(id);
        f.rule = "rgaa-1.1".into();
        f.url = "https://example.test".into();
        f.target = "#main".into();
        f.status = status;
        f.details = Some(format!("fp-{}", fp_suffix));
        f
    }

    /// The shape `verify_fix` actually hands `compare`: a reference bundle and
    /// a re-scan of the same page after one of two findings was fixed.
    ///
    /// Scanners attach evidence per scan, not per finding — `rgaa-obscura`
    /// hashes the page once and clones that `EvidenceRef` onto every finding —
    /// so the two bundles never share an evidence hash, and `OnFailure` may
    /// drop the screenshot once the page is clean. While the fingerprint
    /// hashed any of that, this diff came back with everything in
    /// `resolved_findings`, everything in `new_findings` and nothing
    /// `unchanged`, whatever had really been fixed.
    #[test]
    fn rescan_after_a_fix_reports_only_the_fixed_finding() {
        let scan_evidence = |hash: &str, with_screenshot: bool| {
            let mut evidence = vec![rgaa_core::EvidenceRef {
                kind: "dom_snapshot".into(),
                hash: hash.into(),
                location: Some(format!("{hash}.json")),
                provenance: None,
            }];
            if with_screenshot {
                evidence.push(rgaa_core::EvidenceRef::new("screenshot", "sha256:shot"));
            }
            evidence
        };
        let finding = |id: &str, criterion: &str, target: &str, evidence: Vec<_>| {
            let mut f = Finding::new(id);
            f.rule = "image-alt".into();
            f.criterion_id = Some(criterion.parse().unwrap());
            f.url = "https://example.test".into();
            f.target = target.into();
            f.status = CriterionStatus::Fail;
            f.evidence = evidence;
            f
        };

        let mut prev = rgaa_core::AuditBundle::new("p", "u", Default::default());
        prev.findings.push(finding(
            "rgaa-1.1-image-alt-0",
            "1.1",
            "#kept",
            scan_evidence("sha256:before", true),
        ));
        prev.findings.push(finding(
            "rgaa-1.1-image-alt-1",
            "1.1",
            "#fixed",
            scan_evidence("sha256:before", true),
        ));

        // Re-scan: `#fixed` is gone, `#kept` is reported again, and the page
        // hash moved because the page changed.
        let mut curr = rgaa_core::AuditBundle::new("c", "u", Default::default());
        curr.findings.push(finding(
            "rgaa-1.1-image-alt-0",
            "1.1",
            "#kept",
            scan_evidence("sha256:after", false),
        ));

        let diff = compare(&prev, &curr);

        assert_eq!(
            diff.resolved_findings
                .iter()
                .map(|f| f.target.as_str())
                .collect::<Vec<_>>(),
            vec!["#fixed"]
        );
        assert_eq!(
            diff.unchanged
                .iter()
                .map(|f| f.target.as_str())
                .collect::<Vec<_>>(),
            vec!["#kept"]
        );
        assert!(diff.new_findings.is_empty(), "{:?}", diff.new_findings);
        assert!(diff.regressions.is_empty());
    }

    /// One axe rule decides several RGAA criteria, so the same element yields
    /// one finding per criterion. They are distinct findings and must survive
    /// the fingerprint-keyed maps rather than overwriting each other.
    #[test]
    fn findings_differing_only_by_criterion_are_not_merged() {
        let on_same_element = |criterion: &str| {
            let mut f = Finding::new(format!("rgaa-{criterion}-image-alt-0"));
            f.rule = "image-alt".into();
            f.criterion_id = Some(criterion.parse().unwrap());
            f.url = "https://example.test".into();
            f.target = "#img".into();
            f.status = CriterionStatus::Fail;
            f
        };

        // Both criteria open in the baseline, only 1.2 still reported after
        // the fix. An empty baseline would not test anything: every current
        // finding takes the `new_findings` branch whether or not the two
        // fingerprints collide.
        let mut prev = rgaa_core::AuditBundle::new("p", "u", Default::default());
        prev.findings.push(on_same_element("1.1"));
        prev.findings.push(on_same_element("1.2"));
        let mut curr = rgaa_core::AuditBundle::new("c", "u", Default::default());
        curr.findings.push(on_same_element("1.2"));

        let diff = compare(&prev, &curr);

        // On a collision `prev_map` holds one entry instead of two, 1.2 covers
        // it, and 1.1 is never reported as resolved.
        assert_eq!(
            diff.resolved_findings
                .iter()
                .map(|f| f.criterion_id.as_ref().map(|id| id.id()))
                .collect::<Vec<_>>(),
            vec![Some("1.1")]
        );
        assert_eq!(
            diff.unchanged
                .iter()
                .map(|f| f.criterion_id.as_ref().map(|id| id.id()))
                .collect::<Vec<_>>(),
            vec![Some("1.2")]
        );
        assert!(diff.new_findings.is_empty(), "{:?}", diff.new_findings);
    }

    #[test]
    fn detects_new_findings() {
        let prev = rgaa_core::AuditBundle::new("p", "u", Default::default());
        let mut curr = rgaa_core::AuditBundle::new("c", "u", Default::default());
        curr.findings
            .push(make_finding("new", CriterionStatus::Fail, "a"));
        let diff = compare(&prev, &curr);
        assert_eq!(diff.new_findings.len(), 1);
        assert_eq!(diff.resolved_findings.len(), 0);
    }

    #[test]
    fn detects_resolved() {
        let mut prev = rgaa_core::AuditBundle::new("p", "u", Default::default());
        prev.findings
            .push(make_finding("f1", CriterionStatus::Fail, "a"));
        let mut curr = rgaa_core::AuditBundle::new("c", "u", Default::default());
        curr.findings
            .push(make_finding("f1", CriterionStatus::Pass, "a"));
        let diff = compare(&prev, &curr);
        assert_eq!(diff.resolved_findings.len(), 1);
        assert_eq!(diff.new_findings.len(), 0);
    }

    #[test]
    fn detects_regression() {
        let mut prev = rgaa_core::AuditBundle::new("p", "u", Default::default());
        prev.findings
            .push(make_finding("f1", CriterionStatus::Pass, "a"));
        let mut curr = rgaa_core::AuditBundle::new("c", "u", Default::default());
        curr.findings
            .push(make_finding("f1", CriterionStatus::Fail, "a"));
        let diff = compare(&prev, &curr);
        assert_eq!(diff.regressions.len(), 1);
    }

    #[test]
    fn tracks_unchanged() {
        let mut prev = rgaa_core::AuditBundle::new("p", "u", Default::default());
        prev.findings
            .push(make_finding("f1", CriterionStatus::Fail, "a"));
        let mut curr = rgaa_core::AuditBundle::new("c", "u", Default::default());
        curr.findings
            .push(make_finding("f1", CriterionStatus::Fail, "a"));
        let diff = compare(&prev, &curr);
        assert_eq!(diff.unchanged.len(), 1);
    }

    fn targeted(id: &str, status: CriterionStatus, target: &str) -> Finding {
        let mut f = make_finding(id, status, "t");
        f.target = target.into();
        f
    }

    #[test]
    fn a_finding_that_disappears_from_the_rescan_counts_as_resolved() {
        let mut prev = rgaa_core::AuditBundle::new("p", "u", Default::default());
        prev.findings
            .push(make_finding("f1", CriterionStatus::Fail, "a"));
        let curr = rgaa_core::AuditBundle::new("c", "u", Default::default());
        let diff = compare(&prev, &curr);
        assert_eq!(diff.resolved_findings.len(), 1, "{diff:?}");
        assert_eq!(diff.new_findings.len(), 0);
    }

    #[test]
    fn a_disappeared_passing_finding_is_not_claimed_as_a_fix() {
        let mut prev = rgaa_core::AuditBundle::new("p", "u", Default::default());
        prev.findings
            .push(make_finding("f1", CriterionStatus::Pass, "a"));
        let curr = rgaa_core::AuditBundle::new("c", "u", Default::default());
        assert!(compare(&prev, &curr).resolved_findings.is_empty());
    }

    #[test]
    fn findings_differing_only_by_target_are_told_apart() {
        let mut prev = rgaa_core::AuditBundle::new("p", "u", Default::default());
        prev.findings
            .push(targeted("f1", CriterionStatus::Fail, "#first"));
        let mut curr = rgaa_core::AuditBundle::new("c", "u", Default::default());
        curr.findings
            .push(targeted("f2", CriterionStatus::Fail, "#second"));
        let diff = compare(&prev, &curr);
        assert_eq!(diff.new_findings.len(), 1, "{diff:?}");
        assert_eq!(diff.resolved_findings.len(), 1, "{diff:?}");
        assert!(diff.unchanged.is_empty());
    }

    #[test]
    fn diagnostic_details_do_not_change_baseline_classification() {
        let mut prev = rgaa_core::AuditBundle::new("p", "u", Default::default());
        let mut f = Finding::new("finding");
        f.rule = "rgaa-1.1".into();
        f.url = "https://example.test".into();
        f.target = "#main".into();
        f.status = CriterionStatus::Fail;
        f.details = Some("Scanner diagnostic mentioning suppressed: and expires:".into());
        prev.findings.push(f);

        let unchanged = compare(&prev, &prev);
        assert_eq!(unchanged.unchanged.len(), 1);
        assert!(unchanged.suppressed.is_empty());

        let curr = rgaa_core::AuditBundle::new("c", "u", Default::default());
        let diff = compare(&prev, &curr);
        assert_eq!(diff.resolved_findings.len(), 1);
        assert_eq!(diff.resolved_findings[0].id, "finding");
        assert!(diff.expired_suppressions.is_empty());
    }

    #[test]
    fn control_turning_fail_from_needs_review_is_a_regression() {
        let control = |status| rgaa_core::ControlResult {
            id: "deliv.spf".into(),
            status,
            target: "example.test".into(),
            details: None,
            citations: Vec::new(),
        };
        let mut previous =
            rgaa_core::AuditBundle::new("p", "https://example.test", Default::default());
        previous
            .controls
            .push(control(CriterionStatus::NeedsReview));
        let mut current =
            rgaa_core::AuditBundle::new("c", "https://example.test", Default::default());
        current.controls.push(control(CriterionStatus::Fail));

        let diff = compare(&previous, &current);
        assert_eq!(diff.control_regressions.len(), 1);
        assert!(diff.unchanged_controls.is_empty());
    }

    #[test]
    fn compares_qualified_controls_without_breaking_legacy_bundles() {
        let mut previous =
            rgaa_core::AuditBundle::new("p", "https://example.test", Default::default());
        previous.controls.push(rgaa_core::ControlResult {
            id: "deliv.spf".into(),
            status: CriterionStatus::Fail,
            target: "example.test".into(),
            details: None,
            citations: Vec::new(),
        });
        let mut current =
            rgaa_core::AuditBundle::new("c", "https://example.test", Default::default());
        current.controls.push(rgaa_core::ControlResult {
            id: "deliv.spf".into(),
            status: CriterionStatus::Pass,
            target: "example.test".into(),
            details: Some("deterministic".into()),
            citations: Vec::new(),
        });

        let diff = compare(&previous, &current);
        assert_eq!(diff.resolved_controls.len(), 1);
        assert!(diff.new_controls.is_empty());

        let legacy = serde_json::to_value(rgaa_core::AuditBundle::new(
            "legacy",
            "https://example.test",
            Default::default(),
        ))
        .unwrap();
        assert!(!legacy.as_object().unwrap().contains_key("controls"));
        let _: rgaa_core::AuditBundle = serde_json::from_value(legacy).unwrap();
    }

    #[test]
    fn capture_verdict_bundle_diff_keeps_control_citation() {
        let preuve = rgaa_collecteur_domaine::Preuve {
            url: "https://example.test/".into(),
            domaine: Some("example.test".into()),
            resolveur: "fixture".into(),
            spf: rgaa_collecteur_domaine::Lecture::Lue(vec!["v=spf1 -all".into()]),
            dmarc: rgaa_collecteur_domaine::Lecture::Lue(vec![]),
            mx: rgaa_collecteur_domaine::Lecture::Lue(vec![]),
            certificat: rgaa_collecteur_domaine::Lecture::NonApplicable,
            http: rgaa_collecteur_domaine::Lecture::NonApplicable,
        };
        let hash = preuve.sha256().expect("fixture capture hash");
        let citation = rgaa_core::Citation::crawl(
            &preuve.url,
            "2026-12-09T00:00:00Z",
            format!("sha256:{hash}"),
        );
        let control = |status, citations| rgaa_core::ControlResult {
            id: "deliv.spf.present".into(),
            status,
            target: preuve.url.clone(),
            details: Some(hash.clone()),
            citations,
        };
        let mut previous = rgaa_core::AuditBundle::new("previous", &preuve.url, Default::default());
        previous
            .controls
            .push(control(CriterionStatus::Fail, vec![citation.clone()]));
        let mut current = rgaa_core::AuditBundle::new("current", &preuve.url, Default::default());
        current
            .controls
            .push(control(CriterionStatus::Pass, vec![citation]));
        let diff = compare(&previous, &current);
        assert_eq!(diff.resolved_controls.len(), 1);
        assert_eq!(diff.resolved_controls[0].id, "deliv.spf.present");
        assert_eq!(diff.resolved_controls[0].citations.len(), 1);
        assert!(
            matches!(&diff.resolved_controls[0].citations[0], rgaa_core::Citation::Crawl { evidence_hash, .. } if evidence_hash == &format!("sha256:{hash}"))
        );
    }
    #[test]
    fn les_transitions_entre_a_relire_et_echec_ne_sont_jamais_perdues() {
        use CriterionStatus::{Fail, NeedsReview, Pass};
        let bundle = |findings| {
            let mut b = rgaa_core::AuditBundle::new("b", "u", Default::default());
            b.findings = findings;
            b
        };
        let cas = [
            (NeedsReview, Fail, "unresolved"),
            (Fail, NeedsReview, "unresolved"),
            (NeedsReview, Pass, "resolved"),
            (Pass, NeedsReview, "regression"),
        ];
        for (avant, apres, attendu) in cas {
            let diff = compare(
                &bundle(vec![make_finding("a", avant.clone(), "x")]),
                &bundle(vec![make_finding("a", apres.clone(), "x")]),
            );
            let range = (
                diff.unresolved_findings.len(),
                diff.resolved_findings.len(),
                diff.regressions.len(),
                diff.unchanged.len() + diff.new_findings.len(),
            );
            let voulu = match attendu {
                "unresolved" => (1, 0, 0, 0),
                "resolved" => (0, 1, 0, 0),
                _ => (0, 0, 1, 0),
            };
            assert_eq!(range, voulu, "{avant:?} -> {apres:?}");
        }
    }
}
