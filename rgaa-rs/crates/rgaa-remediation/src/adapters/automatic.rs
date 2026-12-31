//! Local dry-run for a single, exactly located HTML correction.
use super::*;
use crate::{from_finding, reaudit, ApprovalKey, RemediationPolicy};
use rgaa_core::{
    is_verifiable_hash, AuditBundle, CriterionStatus, EvidenceRef, Finding, FindingFingerprint,
};
/// A dry-run bound to a trusted audit and the exact contents of one file.
pub struct Correction<'a> {
    initial: &'a AuditBundle,
    finding: &'a Finding,
    proposal: PatchProposal,
}

fn evidenced(audit: &AuditBundle, f: &Finding) -> bool {
    let proof = |e: &EvidenceRef| is_verifiable_hash(&e.hash);
    !f.previously_incomplete
        && (f.evidence.iter().any(proof)
            // A bundle built from an audit keeps the scanner's evidence on the criterion.
            || audit
                .pages
                .iter()
                .filter(|p| p.url == f.url)
                .flat_map(|p| &p.criteria)
                .any(|c| {
                    f.criterion_id.as_ref().is_some_and(|id| id.id() == c.criterion_id)
                        && c.evidence.iter().any(proof)
                }))
}

fn language<'a>(audit: &'a AuditBundle, url: &str) -> Option<&'a str> {
    let mut proofs = audit
        .preuves_plugins
        .iter()
        .filter(|p| p["plugin"] == "lang" && p["sujet"] == "Page" && p["page_url"] == url);
    let proof = proofs.next()?;
    let m = &proof["mesures"];
    let confidence = m["confiance"].as_f64()?;
    let lang = m["detectee"].as_str()?;
    // P-06 emits ISO 639-1 codes and uses a strict page threshold.
    (proofs.next().is_none()
        && is_verifiable_hash(proof["empreinte_entree"].as_str()?)
        && m.get("declaree")?.is_null()
        && confidence > 0.8
        && confidence <= 1.0
        && lang.len() == 2
        && lang.bytes().all(|b| b.is_ascii_lowercase()))
    .then_some(lang)
}

impl<'a> Correction<'a> {
    /// Prepare a replacement without writing to disk.
    /// # Errors
    /// Declines missing evidence, non-allowlisted rules and uncertain source matches.
    pub fn preview(
        initial: &'a AuditBundle,
        id: &str,
        location: SourceLocation,
        source: &str,
    ) -> Result<Self, RemediationError> {
        let review = || RemediationError::NeedsReview {
            issue_id: id.into(),
            reason: "missing evidence or ambiguous HTML correction".into(),
        };
        let mut matches = reaudit::findings(initial).filter(|f| f.id == id);
        let finding = matches.next().ok_or_else(review)?;
        // axe keeps the whole outerHTML (<= 300 chars): only its opening tag is a source anchor.
        let html = finding.html.as_deref().ok_or_else(review)?;
        let tag = opening_tags(html)
            .first()
            .filter(|&&(start, _)| start == 0)
            .map(|&(_, end)| &html[..=end])
            .ok_or_else(review)?;
        if matches.next().is_some()
            // Without an explicit scanner success, an empty list of findings proves nothing.
            || initial.audit_complete != Some(true)
            || initial.audit_id.trim().is_empty()
            // 12.8 is review-capped (mechanisms.toml): a real audit never says Fail for tabindex.
            || !(finding.status == CriterionStatus::Fail
                || (finding.rule == "tabindex" && finding.status == CriterionStatus::NeedsReview))
            || !evidenced(initial, finding)
            || finding.target.trim().is_empty()
            || !finding
                .criterion_id
                .as_ref()
                .is_some_and(|c| c.referential() == "rgaa")
            || !location.file.ends_with(".html")
            || source.len() > 65536
            || !tag.starts_with('<')
            || !tag.ends_with('>')
            || tag[1..].contains(['<', '{', '}', '`'])
        {
            return Err(review());
        }
        let prefix = source.to_ascii_lowercase();
        if [
            "<textarea",
            "<template",
            "<title",
            "<noscript",
            "<iframe",
            "<xmp",
            "<plaintext",
            "<%",
            "{{",
        ]
        .iter()
        .any(|marker| prefix.contains(*marker))
        {
            return Err(review());
        }
        let mut spans = opening_tags(source)
            .into_iter()
            .filter(|&(start, end)| &source[start..=end] == tag);
        let (start, end) = spans.next().ok_or_else(review)?;
        if spans.next().is_some()
            || source.matches(tag).count() != 1
            || source[..start].bytes().filter(|&b| b == b'\n').count() + 1 != location.line as usize
            || location.column.is_some_and(|col| {
                source[..start]
                    .rsplit('\n')
                    .next()
                    .unwrap_or("")
                    .chars()
                    .count()
                    + 1
                    != col as usize
            })
        {
            return Err(review());
        }
        let mut issue = from_finding(finding);
        issue.source_locations.push(location);
        RemediationPolicy::default().check(&issue)?;
        let replacement = match finding.rule.as_str() {
            "tabindex" => replace_positive_tabindex(tag, id)?,
            "meta-viewport" => relax_viewport(tag, id)?,
            "html-has-lang"
                if tag.eq_ignore_ascii_case("<html>")
                    && (source[..start].trim().is_empty()
                        || source[..start]
                            .trim()
                            .eq_ignore_ascii_case("<!doctype html>")) =>
            {
                let lang = language(initial, &finding.url).ok_or_else(review)?;
                format!("{} lang=\"{lang}\">", &tag[..tag.len() - 1])
            }
            _ => return Err(review()),
        };
        let mut diff = source.to_owned();
        diff.replace_range(start..=end, &replacement);
        let mut proposal = anchored_proposal(Framework::Html, &issue, source, diff)?;
        proposal.proposal_id = format!("{}-{}", initial.audit_id, proposal.proposal_id);
        proposal.rationale = format!("{} : {tag} → {replacement}", finding.rule);
        proposal.proposal_hash = proposal.compute_hash();
        Ok(Self {
            initial,
            finding,
            proposal,
        })
    }

    /// Inspect the exact before/after pair before signing.
    pub fn proposal(&self) -> &PatchProposal {
        &self.proposal
    }

    /// Return the approved contents for an isolated working copy.
    /// # Errors
    /// Rejects a stale file or invalid review token.
    pub fn apply(
        &self,
        source: &str,
        reviewer: &str,
        token: &str,
        key: &ApprovalKey,
    ) -> Result<&str, RemediationError> {
        self.proposal.validate_source(source)?;
        self.proposal.clone().approve(reviewer, token, key)?;
        Ok(&self.proposal.diff)
    }

    /// Return the comparison only for an evidenced pass. Absence requires review.
    pub fn verify(&self, after: &AuditBundle) -> Option<reaudit::Reaudit> {
        if after.audit_complete != Some(true)
            || after.audit_id.trim().is_empty()
            || after.audit_id == self.initial.audit_id
            || after.url != self.initial.url
        {
            return None;
        }
        let fingerprint = FindingFingerprint::from_finding(self.finding);
        let mut results =
            reaudit::findings(after).filter(|f| FindingFingerprint::from_finding(f) == fingerprint);
        let result = results.next()?;
        (results.next().is_none()
            && result.status == CriterionStatus::Pass
            && evidenced(after, result))
        .then(|| reaudit::reaudit(self.initial, after))
    }

    /// Restore the original contents without overwriting subsequent edits.
    /// # Errors
    /// Rejects any difference from the approved replacement.
    pub fn rollback(&self, current: &str) -> Result<&str, RemediationError> {
        self.proposal
            .source_anchor
            .as_ref()
            .filter(|a| a.replacement == current)
            .map(|a| a.expected.as_str())
            .ok_or_else(|| RemediationError::SourceChanged {
                issue_id: self.finding.id.clone(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::EvidenceRef;

    fn audit(rule: &str, tag: &str) -> AuditBundle {
        let mut a = AuditBundle::new("before", "https://example.test", Default::default());
        a.audit_complete = Some(true);
        let mut f = Finding::new("id");
        f.rule = rule.into();
        f.url = a.url.clone();
        f.target = "html".into();
        f.criterion_id = Some("8.3".parse().unwrap());
        f.status = CriterionStatus::Fail;
        f.html = Some(tag.into());
        f.evidence.push(EvidenceRef::new("html", "a".repeat(64)));
        a.findings.push(f);
        a
    }

    fn plan<'a>(a: &'a AuditBundle, source: &str) -> Result<Correction<'a>, RemediationError> {
        Correction::preview(
            a,
            "id",
            SourceLocation {
                file: "index.html".into(),
                line: 1,
                column: None,
            },
            source,
        )
    }

    /// A bundle as the scanner produces it: evidence on the criterion, node HTML on the violation.
    fn scanned(rule: &str, html: &str, nodes: usize) -> AuditBundle {
        let target = |i: usize| serde_json::json!({"selector": format!("#n{i}"), "html": html});
        let result: rgaa_core::AuditResult = serde_json::from_value(serde_json::json!({
            "audit_id": "before", "url": "https://example.test", "echantillon_propose": [],
            "pages": [{
                "url": "https://example.test", "title": null, "compliance_rate": 0.0,
                "crawl_depth": 0,
                "criteria": [{
                    "criterion_id": "12.8", "title": "Ordre", "classification": "Deterministe",
                    "status": "fail", "justification": "axe", "source": "axe-core",
                    "citations": [], "considered_sources": [], "tests": [],
                    "evidence": [{"kind": "dom", "hash": "a".repeat(64), "location": null}],
                    "violations": [{
                        "rule_id": rule, "impact": "serious", "description": "d",
                        "nodes_affected": nodes,
                        "targets": (0..nodes).map(target).collect::<Vec<_>>()
                    }]
                }]
            }],
            "total_criteria": 106, "passed": 0, "failed": 1, "na": 0, "overall_compliance": 0.0,
            "taux_global": 0.0, "coverage_percent": 0.0, "etat_conformite": "partielle",
            "duration_ms": 1, "audit_complete": true
        }))
        .unwrap();
        AuditBundle::try_from(result).unwrap()
    }

    fn preview_scanned(a: &AuditBundle, source: &str) -> Result<Correction<'_>, RemediationError> {
        let location = SourceLocation {
            file: "index.html".into(),
            line: 1,
            column: None,
        };
        Correction::preview(a, &a.findings[0].id, location, source)
    }

    #[test]
    fn scanner_node_proof_turns_review_into_a_safe_proposal() {
        let html = "<a href=\"/x\" tabindex=\"2\">Lien</a>";
        let a = scanned("tabindex", html, 1);
        assert_eq!(
            preview_scanned(&a, html).unwrap().proposal().diff,
            "<a href=\"/x\" tabindex=\"0\">Lien</a>"
        );
        // Several nodes under one finding: nothing says which one to patch.
        assert!(preview_scanned(&scanned("tabindex", html, 2), html).is_err());
        // No explicit scanner success, or no scanner evidence: human review.
        let mut incomplete = a.clone();
        incomplete.audit_complete = None;
        assert!(preview_scanned(&incomplete, html).is_err());
        let mut unproven = a;
        unproven.pages[0].criteria[0].evidence.clear();
        assert!(preview_scanned(&unproven, html).is_err());
    }

    #[test]
    fn language_requires_unique_confident_page_proof() {
        let mut a = audit("html-has-lang", "<html>");
        assert!(plan(&a, "<html>").is_err());
        a.preuves_plugins.push(serde_json::json!({
            "plugin":"lang", "sujet":"Page", "page_url":a.url, "empreinte_entree":"a".repeat(64),
            "mesures":{"detectee":"fr","confiance":0.8,"declaree":null}
        }));
        assert!(plan(&a, "<html>").is_err());
        a.preuves_plugins[0]["mesures"]["confiance"] = 0.95.into();
        assert_eq!(
            plan(&a, "<html>").unwrap().proposal().diff,
            "<html lang=\"fr\">"
        );
        a.preuves_plugins.push(a.preuves_plugins[0].clone());
        assert!(plan(&a, "<html>").is_err());
    }

    #[test]
    fn anchors_on_the_opening_tag_of_a_full_element() {
        let html = "<a href=\"/x\" tabindex=\"2\">Lien</a>";
        let a = audit("tabindex", html);
        assert_eq!(
            plan(&a, html).unwrap().proposal().diff,
            "<a href=\"/x\" tabindex=\"0\">Lien</a>"
        );
        assert!(plan(&audit("tabindex", " <a tabindex=2>"), "<a tabindex=2>").is_err());
    }

    #[test]
    fn rejects_advice_and_ambiguous_or_stale_anchors() {
        for (rule, tag, source) in [
            ("button-name", "<button>", "<button>"),
            ("tabindex", "<a tabindex=1>", "<a tabindex=2>"),
            ("tabindex", "<a tabindex=1>", "<a tabindex=1><a tabindex=1>"),
        ] {
            assert!(plan(&audit(rule, tag), source).is_err());
        }
        let tag = "<meta name=viewport content='maximum-scale=1'>";
        assert_eq!(
            plan(&audit("meta-viewport", tag), tag)
                .unwrap()
                .proposal()
                .diff,
            "<meta name=viewport content=''>"
        );
    }

    #[test]
    fn review_capped_tabindex_is_accepted_but_not_other_rules() {
        let tag = "<a tabindex=2>";
        let mut a = audit("tabindex", tag);
        a.findings[0].status = CriterionStatus::NeedsReview;
        assert_eq!(plan(&a, tag).unwrap().proposal().diff, "<a tabindex=0>");
        let mut b = audit(
            "meta-viewport",
            "<meta name=viewport content='maximum-scale=1'>",
        );
        b.findings[0].status = CriterionStatus::NeedsReview;
        assert!(plan(&b, "<meta name=viewport content='maximum-scale=1'>").is_err());
    }

    #[test]
    fn approval_reaudit_and_guarded_rollback() {
        let tag = "<a tabindex=2>";
        let a = audit("tabindex", tag);
        let p = plan(&a, tag).unwrap();
        let key = ApprovalKey::new(vec![1; 32]);
        let token = p.proposal().approval_token(&key);
        assert!(p.apply(tag, "reviewer", "bad", &key).is_err());
        assert!(p.apply("changed", "reviewer", &token, &key).is_err());
        let patched = p.apply(tag, "reviewer", &token, &key).unwrap();
        assert_eq!(patched, "<a tabindex=0>");
        assert_eq!(p.rollback(patched).unwrap(), tag);
        assert!(p.rollback("changed").is_err());
        let mut after = a.clone();
        after.audit_id = "after".into();
        after.findings[0].status = CriterionStatus::Pass;
        assert!(p.verify(&after).is_some());
        after.findings.clear();
        assert!(p.verify(&after).is_none());
    }
}
