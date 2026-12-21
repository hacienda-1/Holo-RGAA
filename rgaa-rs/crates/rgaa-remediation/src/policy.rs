use crate::{Framework, RemediationError, RemediationIssue};
use rgaa_core::FindingFingerprint;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemediationPolicy {
    pub allow_remote_ai: bool,
    pub use_remote_ai: bool,
    pub allowed_frameworks: Vec<Framework>,
    pub max_batch_size: usize,
    pub require_approval: bool,
}

impl Default for RemediationPolicy {
    fn default() -> Self {
        Self {
            allow_remote_ai: false,
            use_remote_ai: false,
            allowed_frameworks: vec![
                Framework::Html,
                Framework::React,
                Framework::Next,
                Framework::Vue,
                Framework::Angular,
            ],
            max_batch_size: 25,
            require_approval: true,
        }
    }
}

impl RemediationPolicy {
    pub fn check(&self, issue: &RemediationIssue) -> Result<(), RemediationError> {
        if self.use_remote_ai && !self.allow_remote_ai {
            return Err(RemediationError::PolicyDenied {
                issue_id: issue.id.clone(),
                reason: "remote remediation is disabled by policy".into(),
            });
        }
        if issue.id.trim().is_empty()
            || issue.rule.trim().is_empty()
            || issue.page_url.trim().is_empty()
        {
            return Err(RemediationError::InvalidIssue {
                issue_id: issue.id.clone(),
                message: "id, rule, and page_url are required".into(),
            });
        }
        if issue.source_locations.is_empty() {
            return Err(RemediationError::MissingSourceLocation {
                issue_id: issue.id.clone(),
            });
        }
        if let Some(framework) = issue.framework {
            if !self.allowed_frameworks.contains(&framework) {
                return Err(RemediationError::PolicyDenied {
                    issue_id: issue.id.clone(),
                    reason: "framework is not allowed".into(),
                });
            }
        }
        Ok(())
    }
}

/// Result of evaluating a policy against audit bundles.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct PolicyResult {
    pub passed: bool,
    pub failures: Vec<PolicyFailure>,
    pub warnings: Vec<PolicyWarning>,
    pub counts: PolicyCounts,
}

/// Individual policy failure with context.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PolicyFailure {
    pub rule: String,
    pub message: String,
    pub finding_ids: Vec<String>,
}

/// Policy warning (does not fail the build but is reported).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PolicyWarning {
    pub rule: String,
    pub message: String,
    pub finding_ids: Vec<String>,
}

/// Aggregate counts for reporting.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct PolicyCounts {
    pub total_findings: usize,
    pub new_failures: usize,
    pub resolved: usize,
    pub unchanged: usize,
    pub regressions: usize,
    /// Reserved for authorized waivers. Evaluation currently has no waiver source.
    pub suppressed: usize,
    /// Reserved for authorized waivers. Evaluation currently has no waiver source.
    pub expired_suppressions: usize,
}

impl RemediationPolicy {
    /// Evaluate the policy against a current audit bundle and optional baseline.
    /// Returns PolicyResult with pass/fail determination.
    pub fn evaluate(
        &self,
        current: &rgaa_core::AuditBundle,
        baseline: Option<&rgaa_core::AuditBundle>,
    ) -> PolicyResult {
        let mut result = PolicyResult::default();
        result.counts.total_findings = current.findings.len()
            + current
                .pages
                .iter()
                .map(|p| p.findings.len())
                .sum::<usize>();

        // If no baseline, treat all findings as new
        let previous_findings = baseline.map(Self::collect_findings).unwrap_or_default();
        let current_findings = Self::collect_findings(current);

        // Build lookup maps
        let prev_map: std::collections::HashMap<_, _> = previous_findings
            .iter()
            .map(|f| (FindingFingerprint::from_finding(f), f))
            .collect();
        let curr_map: std::collections::HashMap<_, _> = current_findings
            .iter()
            .map(|f| (FindingFingerprint::from_finding(f), f))
            .collect();

        // Check each current finding by iterating over curr_map
        for (fp, finding) in &curr_map {
            match prev_map.get(fp) {
                Some(prev_f) => {
                    if prev_f.status == rgaa_core::CriterionStatus::Fail
                        && finding.status == rgaa_core::CriterionStatus::Pass
                    {
                        result.counts.resolved += 1;
                    } else if prev_f.status == finding.status {
                        result.counts.unchanged += 1;
                        if finding.status == rgaa_core::CriterionStatus::Fail {
                            // Finding details are scanner diagnostics and cannot authorize waivers.
                            result.failures.push(PolicyFailure {
                                rule: "unchanged_failure".into(),
                                message: format!(
                                    "Unresolved failure: {} ({})",
                                    finding.rule, finding.target
                                ),
                                finding_ids: vec![finding.id.clone()],
                            });
                        }
                    } else if prev_f.status == rgaa_core::CriterionStatus::Pass
                        && finding.status == rgaa_core::CriterionStatus::Fail
                    {
                        // Regression
                        result.counts.regressions += 1;
                        result.failures.push(PolicyFailure {
                            rule: "regression".into(),
                            message: format!("Finding {} regressed from pass to fail", finding.id),
                            finding_ids: vec![finding.id.clone()],
                        });
                    }
                }
                None => {
                    // New finding
                    if finding.status == rgaa_core::CriterionStatus::Fail {
                        result.counts.new_failures += 1;
                        result.failures.push(PolicyFailure {
                            rule: "new_failure".into(),
                            message: format!("New failure: {} ({})", finding.rule, finding.target),
                            finding_ids: vec![finding.id.clone()],
                        });
                    }
                }
            }
        }

        // Determine overall pass/fail
        result.passed = result.failures.is_empty();

        result
    }

    fn collect_findings(bundle: &rgaa_core::AuditBundle) -> Vec<&rgaa_core::Finding> {
        bundle
            .findings
            .iter()
            .chain(bundle.pages.iter().flat_map(|p| p.findings.iter()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SourceLocation;
    use rgaa_core::{AuditBundle, AuditConfig, CriterionStatus, EvidenceRef, Finding};

    fn make_bundle(findings: Vec<Finding>) -> AuditBundle {
        let mut bundle =
            AuditBundle::new("test-audit", "https://example.test", AuditConfig::default());
        bundle.findings = findings;
        bundle
    }

    /// `element` is what makes two findings distinct: the fingerprint is the
    /// finding's identity (rule, criterion, url, target, component path) and
    /// deliberately excludes evidence, which scanners attach per scan rather
    /// than per finding. The shared `screenshot` hash below mirrors that —
    /// every finding of one scan carries the same evidence.
    fn finding(id: &str, status: CriterionStatus, element: &str) -> Finding {
        let mut f = Finding::new(id);
        f.rule = "rgaa-1.1".into();
        f.url = "https://example.test".into();
        f.target = format!("#{element}");
        f.status = status;
        f.evidence = vec![EvidenceRef::new("screenshot", "sha256:scan")];
        f
    }

    #[test]
    fn new_failure_fails_policy() {
        let policy = RemediationPolicy::default();
        let current = make_bundle(vec![finding("f1", CriterionStatus::Fail, "a")]);
        let result = policy.evaluate(&current, None);
        assert!(!result.passed);
        assert_eq!(result.counts.new_failures, 1);
    }

    #[test]
    fn no_baseline_treats_all_as_new() {
        let policy = RemediationPolicy::default();
        let current = make_bundle(vec![
            finding("f1", CriterionStatus::Fail, "a"),
            finding("f2", CriterionStatus::Pass, "b"),
        ]);
        let result = policy.evaluate(&current, None);
        assert!(!result.passed);
        assert_eq!(result.counts.new_failures, 1);
    }

    #[test]
    fn resolved_finding_is_counted() {
        let policy = RemediationPolicy::default();
        let baseline = make_bundle(vec![finding("f1", CriterionStatus::Fail, "a")]);
        let current = make_bundle(vec![finding("f1", CriterionStatus::Pass, "a")]);
        let result = policy.evaluate(&current, Some(&baseline));
        assert!(result.passed);
        assert_eq!(result.counts.resolved, 1);
    }

    #[test]
    fn regression_is_failure() {
        let policy = RemediationPolicy::default();
        let baseline = make_bundle(vec![finding("f1", CriterionStatus::Pass, "a")]);
        let current = make_bundle(vec![finding("f1", CriterionStatus::Fail, "a")]);
        let result = policy.evaluate(&current, Some(&baseline));
        assert!(!result.passed);
        assert_eq!(result.counts.regressions, 1);
    }

    #[test]
    fn unchanged_findings_are_tracked() {
        let policy = RemediationPolicy::default();
        let baseline = make_bundle(vec![finding("f1", CriterionStatus::Fail, "a")]);
        let current = make_bundle(vec![finding("f1", CriterionStatus::Fail, "a")]);
        let result = policy.evaluate(&current, Some(&baseline));
        assert!(!result.passed);
        assert_eq!(result.counts.unchanged, 1);
    }

    #[test]
    fn diagnostic_details_do_not_exempt_an_unchanged_failure() {
        let policy = RemediationPolicy::default();
        let baseline = make_bundle(vec![finding("prior", CriterionStatus::Fail, "a")]);
        let mut current_finding = finding("current", CriterionStatus::Fail, "a");
        current_finding.details = Some("Scanner diagnostic mentioning suppressed:".into());
        let current = make_bundle(vec![current_finding]);

        let result = policy.evaluate(&current, Some(&baseline));
        assert!(!result.passed);
        assert_eq!(result.counts.unchanged, 1);
        assert_eq!(result.counts.suppressed, 0);
        assert_eq!(result.failures.len(), 1);
        assert_eq!(result.failures[0].rule, "unchanged_failure");
        assert_eq!(result.failures[0].finding_ids, ["current"]);
    }

    #[test]
    fn default_policy_allows_plain_html_remediation() {
        let policy = RemediationPolicy::default();
        let issue = RemediationIssue {
            id: "html-1".into(),
            rule: "button-name".into(),
            element_html: "<button></button>".into(),
            page_url: "https://example.test".into(),
            source_locations: vec![SourceLocation {
                file: "index.html".into(),
                line: 1,
                column: None,
            }],
            summary: "button has no accessible name".into(),
            remediation: "add an accessible name".into(),
            criteria: vec!["7.1".into()],
            framework: Some(Framework::Html),
        };
        assert!(policy.check(&issue).is_ok());
    }
}
