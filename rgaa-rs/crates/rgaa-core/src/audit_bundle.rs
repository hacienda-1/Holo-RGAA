use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::propose_impact_for_criterion;
use crate::{
    AuditResult, AuditType, CheckpointResult, CrawlConfig, CriterionResult, CriterionStatus,
    DomainObservation, Finding, NonConformity, PageError, RgaaError, UserImpact, Violation,
};

pub const CURRENT_SCHEMA_VERSION: &str = "1.0";

/// Adds the audited page URL to each plugin proof before page proofs are flattened into a bundle.
#[must_use]
pub fn preuves_plugins_pour_page(
    preuves: Vec<serde_json::Value>,
    page_url: &str,
) -> Vec<serde_json::Value> {
    preuves
        .into_iter()
        .map(|mut preuve| {
            if let Some(fields) = preuve.as_object_mut() {
                fields.insert("page_url".into(), page_url.into());
            }
            preuve
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AuditConfig {
    pub max_pages: usize,
    pub max_depth: u32,
    pub respect_robots: bool,
    pub sample_mode: bool,
    /// Scope carried into reports; absent on older bundles means full audit.
    #[serde(default)]
    pub audit_type: AuditType,
}

impl Default for AuditConfig {
    fn default() -> Self {
        Self {
            max_pages: 50,
            max_depth: 5,
            respect_robots: true,
            sample_mode: false,
            audit_type: AuditType::Complet,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PageAudit {
    pub page_id: String,
    pub url: String,
    pub title: Option<String>,
    pub criteria: Vec<CriterionResult>,
    pub findings: Vec<Finding>,
    pub errors: Vec<PageError>,
    pub completed: bool,
    pub duration_ms: u64,
}

/// Verdict déterministe d'un contrôle métier qualifié (par ex. `deliv.spf`).
/// Le champ est optionnel dans les bundles afin de conserver la compatibilité
/// avec les passages produits avant l'introduction des contrôles.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ControlResult {
    pub id: String,
    pub status: CriterionStatus,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub details: Option<String>,
    /// Evidence citations carried with the deterministic control verdict.
    /// Defaults to empty for bundles written before F-REF-1.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub citations: Vec<crate::Citation>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct AuditSummary {
    pub total_pages: usize,
    pub completed_pages: usize,
    pub total_findings: usize,
    pub passed: usize,
    pub failed: usize,
    pub needs_review: usize,
    /// Defaults to 0 on deserialize so bundles persisted before this field
    /// existed (still schema version 1.0) load without a missing-field error.
    #[serde(default)]
    pub na: usize,
    pub errors: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AuditBundle {
    pub schema_version: String,
    pub audit_id: String,
    pub url: String,
    /// SHA-256 de la représentation canonique du bundle, calculée à sa création.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empreinte_bundle: Option<String>,
    /// Whether automatic verdict coverage passed its completion gate.
    /// `None` means the source bundle predates this field or did not report it.
    #[serde(default)]
    pub audit_complete: Option<bool>,
    /// Browser that actually ran the audit (e.g. `Obscura`, `Chrome via Claude
    /// for Chrome`). The declaration uses it to name the audit environment
    /// without a human having to declare it. `None` on bundles that predate
    /// this field.
    #[serde(default)]
    pub navigateur_audit: Option<String>,
    pub config: AuditConfig,
    pub pages: Vec<PageAudit>,
    /// Site-level criteria (RGAA 12.1-12.5), decided once for the whole site (#269).
    /// Defaults to empty so bundles persisted before this field existed still load.
    #[serde(default)]
    pub site_criteria: Vec<CriterionResult>,
    /// SEO/AEO evidence, kept separate from RGAA criteria and summary counts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub domain_observations: Vec<DomainObservation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<ControlResult>,
    /// Cross-domain provenance of the observations, kept so every export carries the evidence id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provenance: Vec<crate::ObservationProvenance>,
    pub findings: Vec<Finding>,
    /// Non-conformités, several per criterion and per page (Ara
    /// `NotCompliantItem`). Empty on bundles that predate the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub non_conformities: Vec<NonConformity>,
    /// P-00 analysis-plugin proofs attached to the audit (`rgaa plugins
    /// attach`), kept as raw JSON because `rgaa-analysis::Preuve` depends on
    /// this crate. The report reads the `screenreader-*` ones to declare the
    /// assistive technology that really ran (#430).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preuves_plugins: Vec<serde_json::Value>,
    pub checkpoints: Vec<CheckpointResult>,
    pub summary: AuditSummary,
}

// JSONB développe les exposants et perd le signe de zéro. Conserver les entiers
// exacts, y compris au-delà de la précision d'un f64.
fn normaliser_nombres_jsonb(valeur: &mut serde_json::Value) {
    use serde_json::{Number, Value};
    match valeur {
        Value::Object(objet) => objet.values_mut().for_each(normaliser_nombres_jsonb),
        Value::Array(liste) => liste.iter_mut().for_each(normaliser_nombres_jsonb),
        Value::Number(nombre) if nombre.is_f64() => {
            if let Some(entier) = nombre
                .as_f64()
                .filter(|n| n.fract() == 0.0)
                .and_then(|n| n.to_string().parse().ok())
                .and_then(Number::from_i128)
            {
                *nombre = entier;
            }
        }
        _ => {}
    }
}

impl AuditBundle {
    /// Calcule l'empreinte SHA-256 du contenu du bundle, sans inclure l'empreinte elle-même.
    #[must_use]
    pub fn calculer_empreinte(&self) -> String {
        let mut valeur = serde_json::to_value(self).expect("AuditBundle is serializable");
        if let Some(objet) = valeur.as_object_mut() {
            objet.remove("empreinte_bundle");
        }
        normaliser_nombres_jsonb(&mut valeur);
        format!(
            "sha256:{}",
            crate::domain_observation::detail_sha256(&valeur)
        )
    }

    /// Enregistre l'empreinte du contenu courant avant sa sérialisation ou sa publication.
    pub fn actualiser_empreinte(&mut self) {
        self.empreinte_bundle = Some(self.calculer_empreinte());
    }

    /// Returns whether this bundle contains every requested evidence hash.
    pub fn contains_evidence_hashes(&self, hashes: &[String]) -> bool {
        let known: HashSet<&str> = self
            .findings
            .iter()
            .flat_map(|finding| finding.evidence.iter())
            .chain(
                self.checkpoints
                    .iter()
                    .flat_map(|checkpoint| checkpoint.evidence.iter()),
            )
            .chain(self.pages.iter().flat_map(|page| {
                page.findings
                    .iter()
                    .flat_map(|finding| finding.evidence.iter())
                    .chain(page.criteria.iter().flat_map(|criterion| {
                        criterion.evidence.iter().chain(
                            criterion
                                .review_events
                                .iter()
                                .flat_map(|event| event.evidence.iter()),
                        )
                    }))
            }))
            .chain(self.site_criteria.iter().flat_map(|criterion| {
                criterion.evidence.iter().chain(
                    criterion
                        .review_events
                        .iter()
                        .flat_map(|event| event.evidence.iter()),
                )
            }))
            .map(|evidence| evidence.hash.as_str())
            .collect();
        hashes.iter().all(|hash| known.contains(hash.as_str()))
    }

    pub fn new(audit_id: impl Into<String>, url: impl Into<String>, config: AuditConfig) -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION.to_owned(),
            audit_id: audit_id.into(),
            url: url.into(),
            empreinte_bundle: None,
            audit_complete: None,
            navigateur_audit: None,
            config,
            pages: Vec::new(),
            site_criteria: Vec::new(),
            domain_observations: Vec::new(),
            controls: Vec::new(),
            provenance: Vec::new(),
            findings: Vec::new(),
            non_conformities: Vec::new(),
            preuves_plugins: Vec::new(),
            checkpoints: Vec::new(),
            summary: AuditSummary::default(),
        }
    }

    /// Looks up a non-conformity by its stable identifier.
    #[must_use]
    pub fn non_conformity(&self, id: &str) -> Option<&NonConformity> {
        self.non_conformities.iter().find(|item| item.id == id)
    }

    /// Records a machine impact proposal on a non-conformity. The value stays
    /// a proposition and never becomes an authoritative impact (R3).
    ///
    /// # Errors
    /// Returns [`RgaaError::NonConformityNotFound`] when `id` is unknown.
    pub fn propose_impact(&mut self, id: &str, impact: UserImpact) -> Result<(), RgaaError> {
        let item = self
            .non_conformities
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or_else(|| RgaaError::NonConformityNotFound(id.to_owned()))?;
        item.set_proposed_impact(impact);
        self.actualiser_empreinte();
        Ok(())
    }

    /// Records a human decision setting the impact and quick-win flag of one
    /// non-conformity (R5). Only a caller holding a reviewer identity can do
    /// this; no machine tool writes these fields.
    ///
    /// # Errors
    /// Returns [`RgaaError::NonConformityNotFound`] when `id` is unknown, or
    /// [`RgaaError::MissingField`] when the author or timestamp is empty.
    pub fn record_impact_review(
        &mut self,
        id: &str,
        impact: UserImpact,
        quick_win: bool,
        author: &str,
        reviewed_at: &str,
    ) -> Result<(), RgaaError> {
        let item = self
            .non_conformities
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or_else(|| RgaaError::NonConformityNotFound(id.to_owned()))?;
        item.record_review(impact, quick_win, author, reviewed_at)?;
        self.actualiser_empreinte();
        Ok(())
    }

    /// Records the browser that ran the audit, so the declaration can name
    /// the audit environment automatically.
    #[must_use]
    pub fn avec_navigateur_audit(mut self, navigateur: impl Into<String>) -> Self {
        self.navigateur_audit = Some(navigateur.into());
        self.actualiser_empreinte();
        self
    }

    /// Validates identifiers, statuses, finding uniqueness, and evidence completeness.
    pub fn validate(&self) -> Result<(), RgaaError> {
        if self.audit_id.trim().is_empty() {
            return Err(RgaaError::MissingId("audit_id".into()));
        }
        if self.url.trim().is_empty() {
            return Err(RgaaError::MissingId("url".into()));
        }
        if self.schema_version.trim().is_empty() {
            return Err(RgaaError::MissingId("schema_version".into()));
        }
        if self.schema_version != CURRENT_SCHEMA_VERSION {
            return Err(RgaaError::UnsupportedSchemaVersion(
                self.schema_version.clone(),
            ));
        }
        if self
            .empreinte_bundle
            .as_ref()
            .is_some_and(|empreinte| empreinte != &self.calculer_empreinte())
        {
            return Err(RgaaError::InvalidBundleFingerprint);
        }

        for page in &self.pages {
            if page.page_id.trim().is_empty() {
                return Err(RgaaError::MissingId("page_id".into()));
            }
            if page.url.trim().is_empty() {
                return Err(RgaaError::MissingId("page.url".into()));
            }
            for criterion in &page.criteria {
                if criterion.criterion_id.trim().is_empty() {
                    return Err(RgaaError::MissingId("criterion_id".into()));
                }
                validate_status(&criterion.status)?;
            }
        }

        let mut finding_ids: HashSet<String> = HashSet::with_capacity(
            self.findings.len()
                + self
                    .pages
                    .iter()
                    .map(|page| page.findings.len())
                    .sum::<usize>(),
        );
        for finding in &self.findings {
            validate_finding(finding, &mut finding_ids)?;
        }
        for page in &self.pages {
            for finding in &page.findings {
                validate_finding(finding, &mut finding_ids)?;
            }
        }

        for checkpoint in &self.checkpoints {
            if checkpoint.checkpoint_id.trim().is_empty() {
                return Err(RgaaError::MissingId("checkpoint_id".into()));
            }
            if checkpoint.criterion_id.trim().is_empty() {
                return Err(RgaaError::MissingId("criterion_id".into()));
            }
            validate_status(&checkpoint.status)?;
            if checkpoint.status == CriterionStatus::Pass
                && (checkpoint.evidence.is_empty()
                    || checkpoint.evidence.iter().any(|evidence| {
                        evidence.kind.trim().is_empty() || evidence.hash.trim().is_empty()
                    }))
            {
                return Err(RgaaError::IncompleteEvidence(
                    checkpoint.checkpoint_id.clone(),
                ));
            }
        }

        Ok(())
    }
}

fn validate_status(status: &CriterionStatus) -> Result<(), RgaaError> {
    match status {
        CriterionStatus::Pass
        | CriterionStatus::Fail
        | CriterionStatus::NotApplicable
        | CriterionStatus::Error
        | CriterionStatus::NeedsReview
        | CriterionStatus::NotTested => Ok(()),
    }
}

fn validate_finding(finding: &Finding, finding_ids: &mut HashSet<String>) -> Result<(), RgaaError> {
    if finding.id.trim().is_empty() {
        return Err(RgaaError::MissingId("finding.id".into()));
    }
    if !finding_ids.insert(finding.id.clone()) {
        return Err(RgaaError::DuplicateFindingId(finding.id.clone()));
    }
    for field in [
        ("finding.rule", finding.rule.as_str()),
        ("finding.url", finding.url.as_str()),
        ("finding.target", finding.target.as_str()),
    ] {
        if field.1.trim().is_empty() {
            return Err(RgaaError::MissingField(field.0.into()));
        }
    }
    validate_status(&finding.status)
}

impl From<&CrawlConfig> for AuditConfig {
    fn from(crawl: &CrawlConfig) -> Self {
        Self {
            max_pages: crawl.max_pages,
            max_depth: crawl.max_depth,
            respect_robots: crawl.respect_robots,
            sample_mode: crawl.sample_mode,
            audit_type: crawl.audit_type,
        }
    }
}

impl TryFrom<AuditResult> for AuditBundle {
    type Error = RgaaError;

    // A legacy multi-page result cannot safely infer which page owns an untagged proof.
    fn try_from(result: AuditResult) -> Result<Self, Self::Error> {
        let single_page_url = match result.pages.as_slice() {
            [page] => Some(page.url.clone()),
            _ => None,
        };
        let mut findings = Vec::new();
        let mut non_conformities = Vec::new();
        let mut page_audits = Vec::with_capacity(result.pages.len());

        for (page_idx, page) in result.pages.into_iter().enumerate() {
            let page_id = format!("page-{page_idx}");
            let mut page_findings = Vec::new();

            for criterion in &page.criteria {
                non_conformities.extend(non_conformities_of(&page_id, &page.url, criterion)?);
                for violation in &criterion.violations {
                    let finding = finding_from_violation(
                        violation,
                        criterion,
                        &page.url,
                        &page_id,
                        findings.len() + page_findings.len(),
                    )?;
                    page_findings.push(finding);
                }
            }

            // One copy only: readers chain `bundle.findings` with every
            // `page.findings`, and `validate` rejects the duplicate ids a
            // second copy produced, so `audit report` refused every real audit.
            findings.append(&mut page_findings);

            page_audits.push(PageAudit {
                page_id,
                url: page.url,
                title: page.title,
                criteria: page.criteria,
                findings: Vec::new(),
                errors: Vec::new(),
                completed: true,
                duration_ms: 0,
            });
        }

        // The orchestrator moves site-level criteria out of the pages: without this
        // loop their violations never become findings.
        for criterion in &result.site_criteria {
            let also_on_a_page = page_audits.iter().any(|page| {
                page.criteria
                    .iter()
                    .any(|c| c.criterion_id == criterion.criterion_id)
            });
            if also_on_a_page {
                continue;
            }
            for violation in &criterion.violations {
                let finding = finding_from_violation(
                    violation,
                    criterion,
                    crate::types::TRANSVERSE_PAGE_URL,
                    "site",
                    findings.len(),
                )?;
                findings.push(finding);
            }
        }

        let page_count = page_audits.len();
        let total_findings = findings.len();

        let all_criteria: Vec<_> = page_audits
            .iter()
            .flat_map(|p| &p.criteria)
            .filter(|criterion| {
                !result
                    .site_criteria
                    .iter()
                    .any(|site| site.criterion_id == criterion.criterion_id)
            })
            .chain(result.site_criteria.iter())
            .collect();
        let needs_review = all_criteria
            .iter()
            .filter(|c| c.status == CriterionStatus::NeedsReview)
            .count();
        let na = all_criteria
            .iter()
            .filter(|c| c.status == CriterionStatus::NotApplicable)
            .count();
        let errors = all_criteria
            .iter()
            .filter(|c| c.status == CriterionStatus::Error)
            .count();

        let mut bundle = Self {
            schema_version: CURRENT_SCHEMA_VERSION.to_owned(),
            audit_id: result.audit_id,
            url: result.url,
            empreinte_bundle: None,
            audit_complete: Some(result.audit_complete),
            navigateur_audit: result.navigateur_audit,
            config: AuditConfig {
                audit_type: result.audit_type,
                ..AuditConfig::default()
            },
            pages: page_audits,
            site_criteria: result.site_criteria,
            domain_observations: result.domain_observations,
            controls: Vec::new(),
            provenance: result
                .audit_run
                .map(|run| run.provenance)
                .unwrap_or_default(),
            findings,
            non_conformities,
            preuves_plugins: match single_page_url {
                Some(page_url) => preuves_plugins_pour_page(result.preuves_plugins, &page_url),
                None => result.preuves_plugins,
            },
            checkpoints: Vec::new(),
            summary: AuditSummary {
                total_pages: page_count,
                completed_pages: page_count,
                total_findings,
                passed: result.passed,
                failed: result.failed,
                needs_review,
                na,
                errors,
            },
        };
        bundle.actualiser_empreinte();
        Ok(bundle)
    }
}

/// Non-conformities of one failed criterion on one page: one per violation
/// (several per criterion and page, like Ara's `NotCompliantItem`), or a single
/// one when a reviewer failed the criterion without any violation. The machine
/// only proposes an impact (R3); the impact and quick-win flag come from the
/// latest review event that states them (R5).
fn non_conformities_of(
    page_id: &str,
    page_url: &str,
    criterion: &CriterionResult,
) -> Result<Vec<NonConformity>, RgaaError> {
    if criterion.status != CriterionStatus::Fail {
        return Ok(Vec::new());
    }
    let descriptions: Vec<String> = if criterion.violations.is_empty() {
        vec![criterion
            .justification
            .clone()
            .unwrap_or_else(|| criterion.title.clone())]
    } else {
        criterion
            .violations
            .iter()
            .map(|violation| violation.description.clone())
            .collect()
    };
    let decision = criterion.review_events.iter().rev().find_map(|event| {
        let qualification = event.qualification.as_ref()?;
        Some((qualification.impact?, qualification.quick_win, event))
    });
    descriptions
        .into_iter()
        .enumerate()
        .map(|(index, description)| {
            let mut item = NonConformity::new(
                format!("nc-{page_id}-{}-{index}", criterion.criterion_id),
                criterion.criterion_id.clone(),
                page_url,
                description,
            );
            if let Some(impact) = propose_impact_for_criterion(&criterion.criterion_id) {
                item.set_proposed_impact(impact);
            }
            if let Some((impact, quick_win, event)) = decision {
                item.record_review(impact, quick_win, &event.author, &event.reviewed_at)?;
            }
            Ok(item)
        })
        .collect()
}

fn finding_from_violation(
    violation: &Violation,
    criterion: &CriterionResult,
    page_url: &str,
    page_id: &str,
    index: usize,
) -> Result<Finding, RgaaError> {
    let id = format!("{page_id}-{}-{}", criterion.criterion_id, index);
    let mut finding = Finding::new(id);
    finding.rule = violation.rule_id.clone();
    finding.criterion_id = Some(criterion.criterion_id.parse().map_err(|error| {
        RgaaError::InvalidCriterion(format!("{}: {error}", criterion.criterion_id))
    })?);
    finding.url = page_url.to_string();
    finding.target = format!("[data-rgaa-criterion=\"{}\"]", criterion.criterion_id);
    finding.status = criterion.status.clone();
    finding.severity = Some(violation.impact.clone());
    finding.description = Some(violation.description.clone());
    finding.source = criterion.source.clone();
    // Un finding par violation, quel que soit le nombre de nœuds : les sélecteurs
    // ne servent qu'au réaudit (appariement par pHash).
    for cible in violation.targets.iter().flatten() {
        let selecteur = cible.selector.trim();
        if !selecteur.is_empty() && !finding.cibles_noeuds.iter().any(|s| s == selecteur) {
            finding.cibles_noeuds.push(selecteur.to_owned());
        }
    }
    // L'extrait HTML ne désigne un nœud que si la violation n'en couvre qu'un : avec
    // plusieurs nœuds, le finding unique ne dit pas lequel corriger (#1055).
    if let [Some(cible)] = violation.targets.as_slice() {
        finding.html = cible.html.clone();
    }
    Ok(finding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_round_trips_and_defaults_to_schema_one() {
        let mut bundle =
            AuditBundle::new("audit-1", "https://example.test", AuditConfig::default());
        let mut finding = Finding::new("finding-1");
        finding.criterion_id = Some("1.1.1".parse().unwrap());
        bundle.findings.push(finding);
        let json = serde_json::to_string(&bundle).unwrap();
        let mut legacy_json: serde_json::Value = serde_json::from_str(&json).unwrap();
        legacy_json["findings"][0]["criterion_id"] = serde_json::json!("1.1.1");
        let decoded: AuditBundle = serde_json::from_value(legacy_json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&decoded).unwrap(), legacy_json);

        let mut bundle_without_criterion: serde_json::Value = legacy_json.clone();
        bundle_without_criterion["findings"][0]
            .as_object_mut()
            .unwrap()
            .remove("criterion_id");
        let legacy_bundle: AuditBundle = serde_json::from_value(bundle_without_criterion).unwrap();
        assert_eq!(legacy_bundle.findings[0].criterion_id, None);

        assert_eq!(decoded.schema_version, "1.0");
        assert_eq!(decoded.audit_id, "audit-1");
        assert_eq!(decoded.audit_complete, None);

        legacy_json
            .as_object_mut()
            .unwrap()
            .remove("audit_complete");
        let legacy: AuditBundle = serde_json::from_value(legacy_json).unwrap();
        assert_eq!(legacy.audit_complete, None);
    }

    #[test]
    fn bundle_enregistre_le_navigateur_utilise_et_reste_lisible_sans_lui() {
        let bundle = AuditBundle::new("audit-1", "https://example.test", AuditConfig::default());
        assert_eq!(bundle.navigateur_audit, None);

        let bundle = bundle.avec_navigateur_audit("Obscura");
        assert_eq!(bundle.empreinte_bundle, Some(bundle.calculer_empreinte()));
        assert!(bundle.validate().is_ok());
        let json = serde_json::to_string(&bundle).unwrap();
        let decoded: AuditBundle = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.navigateur_audit.as_deref(), Some("Obscura"));

        let mut legacy: serde_json::Value = serde_json::from_str(&json).unwrap();
        legacy.as_object_mut().unwrap().remove("navigateur_audit");
        let legacy: AuditBundle = serde_json::from_value(legacy).unwrap();
        assert_eq!(legacy.navigateur_audit, None);
    }

    #[test]
    fn unsupported_schema_versions_are_rejected() {
        let mut bundle =
            AuditBundle::new("audit-1", "https://example.test", AuditConfig::default());
        bundle.schema_version = "2.0".into();

        assert!(matches!(
            bundle.validate(),
            Err(RgaaError::UnsupportedSchemaVersion(_))
        ));
    }

    #[test]
    fn duplicate_finding_ids_are_rejected() {
        let mut bundle =
            AuditBundle::new("audit-1", "https://example.test", AuditConfig::default());
        bundle.findings = vec![valid_finding("finding-1"), valid_finding("finding-1")];

        assert!(matches!(
            bundle.validate(),
            Err(RgaaError::DuplicateFindingId(_))
        ));
    }

    #[test]
    fn missing_ids_are_rejected() {
        let bundle = AuditBundle::new("", "https://example.test", AuditConfig::default());

        assert!(matches!(bundle.validate(), Err(RgaaError::MissingId(_))));
    }

    #[test]
    fn duplicate_ids_are_rejected_across_page_and_top_level_findings() {
        let mut bundle =
            AuditBundle::new("audit-1", "https://example.test", AuditConfig::default());
        bundle.findings.push(valid_finding("finding-1"));
        bundle.pages.push(PageAudit {
            page_id: "page-1".into(),
            url: "https://example.test/page".into(),
            title: None,
            criteria: Vec::new(),
            findings: vec![valid_finding("finding-1")],
            errors: Vec::new(),
            completed: true,
            duration_ms: 1,
        });

        assert!(matches!(
            bundle.validate(),
            Err(RgaaError::DuplicateFindingId(_))
        ));
    }

    #[test]
    fn duplicate_ids_are_rejected_between_pages() {
        let mut bundle =
            AuditBundle::new("audit-1", "https://example.test", AuditConfig::default());
        for page_id in ["page-1", "page-2"] {
            bundle.pages.push(PageAudit {
                page_id: page_id.into(),
                url: format!("https://example.test/{page_id}"),
                title: None,
                criteria: Vec::new(),
                findings: vec![valid_finding("finding-1")],
                errors: Vec::new(),
                completed: true,
                duration_ms: 1,
            });
        }

        assert!(matches!(
            bundle.validate(),
            Err(RgaaError::DuplicateFindingId(_))
        ));
    }

    #[test]
    fn findings_require_rule_url_and_target() {
        let mut bundle =
            AuditBundle::new("audit-1", "https://example.test", AuditConfig::default());
        bundle.findings.push(Finding::new("finding-1"));

        assert!(matches!(bundle.validate(), Err(RgaaError::MissingField(_))));
    }

    fn valid_finding(id: &str) -> Finding {
        let mut finding = Finding::new(id);
        finding.rule = "rgaa-1.1".into();
        finding.url = "https://example.test".into();
        finding.target = "#main".into();
        finding
    }

    fn sample_audit_result() -> crate::AuditResult {
        crate::AuditResult {
            echantillon_propose: Vec::new(),
            cost: None,
            audit_run: None,
            audit_id: "audit-1".into(),
            url: "https://example.test".into(),
            navigateur_audit: None,
            pages: vec![crate::PageResult {
                url: "https://example.test".into(),
                title: Some("Home".into()),
                criteria: vec![crate::CriterionResult {
                    criterion_id: "1.1".into(),
                    title: "Test".into(),
                    classification: crate::Classification::Deterministe,
                    status: CriterionStatus::Fail,
                    violations: vec![crate::Violation {
                        rule_id: "image-alt".into(),
                        impact: "critical".into(),
                        description: "Missing alt".into(),
                        nodes_affected: 2,
                        nodes: vec![],
                        targets: vec![],
                    }],
                    confidence: None,
                    raw_confidence: None,
                    justification: None,
                    source: "axe".into(),
                    citations: vec![],
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: Vec::new(),
                    evidence: Vec::new(),
                    confidence_calibration_version: None,
                    review_required: false,
                    review_reason: None,
                    verified_status: None,
                    review_events: Vec::new(),
                }],
                compliance_rate: 0.0,
                crawl_depth: 0,
            }],
            site_criteria: Vec::new(),
            total_criteria: 106,
            passed: 100,
            failed: 5,
            na: 1,
            overall_compliance: 95.0,
            taux_global: 95.0,
            coverage_percent: 100.0,
            automatic_verdict_coverage_percent: 0.0,
            test_evidence_coverage_percent: 0.0,
            verified_compliance_percent: 0.0,
            etat_conformite: "partielle".into(),
            duration_ms: 1000,
            audit_complete: false,
            audit_type: AuditType::Complet,
            domain_observations: Vec::new(),
            preuves_plugins: Vec::new(),
        }
    }

    #[test]
    fn plugin_proofs_of_the_audit_reach_the_bundle() {
        let mut result = sample_audit_result();
        result.pages[0].url = "https://example.test/page".into();
        let preuve = serde_json::json!({"plugin": "echo", "empreinte_entree": "abc"});
        result.preuves_plugins = vec![preuve.clone()];
        let bundle = AuditBundle::try_from(result).unwrap();
        assert_eq!(
            bundle.preuves_plugins,
            vec![serde_json::json!({
                "plugin": "echo", "empreinte_entree": "abc", "page_url": "https://example.test/page"
            })]
        );
        assert_eq!(preuve.get("page_url"), None);
    }

    #[test]
    fn legacy_plugin_proofs_without_page_url_still_deserialize() {
        let mut bundle = AuditBundle::new(
            "audit-legacy",
            "https://example.com",
            AuditConfig::default(),
        );
        bundle.preuves_plugins = vec![serde_json::json!({"plugin": "echo"})];
        let json = serde_json::to_value(&bundle).unwrap();
        bundle = serde_json::from_value(json).unwrap();
        assert_eq!(
            bundle.preuves_plugins,
            vec![serde_json::json!({"plugin": "echo"})]
        );
    }

    #[test]
    fn legacy_multi_page_plugin_proofs_are_not_assigned_to_the_audit_url() {
        let mut result = sample_audit_result();
        let page = result.pages[0].clone();
        result.pages.push(page);
        result.preuves_plugins = vec![serde_json::json!({"plugin": "echo"})];

        let bundle = AuditBundle::try_from(result).unwrap();

        assert_eq!(
            bundle.preuves_plugins,
            vec![serde_json::json!({"plugin": "echo"})]
        );
    }

    #[test]
    fn plugin_proofs_keep_their_page_when_flattened() {
        let proofs = [
            (
                "https://example.com/a",
                serde_json::json!({"plugin": "contrast"}),
            ),
            (
                "https://example.com/b",
                serde_json::json!({"plugin": "images"}),
            ),
        ]
        .into_iter()
        .flat_map(|(url, proof)| preuves_plugins_pour_page(vec![proof], url))
        .collect::<Vec<_>>();
        assert_eq!(proofs[0]["page_url"], "https://example.com/a");
        assert_eq!(proofs[1]["page_url"], "https://example.com/b");
    }

    #[test]
    fn plugin_proof_page_url_is_authoritative() {
        let proofs = preuves_plugins_pour_page(
            vec![serde_json::json!({
                "plugin": "echo",
                "page_url": "https://example.com/other"
            })],
            "https://example.com/current",
        );

        assert_eq!(proofs[0]["page_url"], "https://example.com/current");
    }

    #[test]
    fn an_audit_requests_no_plugin_unless_asked() {
        let config = crate::CrawlConfig::default();
        assert!(config.plugins.is_empty());
        let json = serde_json::to_value(&config).unwrap();
        assert!(json.get("plugins").is_none(), "{json}");
        let legacy: crate::CrawlConfig = serde_json::from_value(serde_json::json!({
            "max_pages": 1, "max_depth": 0, "respect_robots": true, "sample_mode": false
        }))
        .unwrap();
        assert!(legacy.plugins.is_empty());
        let result = serde_json::to_value(sample_audit_result()).unwrap();
        assert!(result.get("preuves_plugins").is_none(), "{result}");
    }

    #[test]
    fn from_audit_result_populates_bundle() {
        let mut result = sample_audit_result();
        result.navigateur_audit = Some("obscura 0.2.4".into());
        let bundle = AuditBundle::try_from(result).unwrap();

        assert_eq!(bundle.schema_version, CURRENT_SCHEMA_VERSION);
        let empreinte = bundle.calculer_empreinte();
        assert_eq!(bundle.empreinte_bundle.as_deref(), Some(empreinte.as_str()));
        assert_eq!(bundle.navigateur_audit.as_deref(), Some("obscura 0.2.4"));
        assert_eq!(bundle.audit_id, "audit-1");
        assert_eq!(bundle.pages.len(), 1);
        assert_eq!(bundle.pages[0].criteria.len(), 1);
        assert_eq!(bundle.findings.len(), 1);
        assert_eq!(bundle.findings[0].rule, "image-alt");
        assert_eq!(
            bundle.findings[0].criterion_id.as_ref().map(|id| id.id()),
            Some("1.1")
        );
        assert_eq!(bundle.summary.passed, 100);
        assert_eq!(bundle.summary.failed, 5);
        assert_eq!(bundle.summary.needs_review, 0);
        assert_eq!(bundle.audit_complete, Some(false));
        assert!(bundle.domain_observations.is_empty());
        // Existing page-processing semantics remain independent from verdict coverage.
        assert!(bundle.pages[0].completed);
        assert_eq!(bundle.summary.completed_pages, 1);
    }

    #[test]
    fn empreinte_stable_apres_relecture_json_et_developpement_des_exposants_jsonb() {
        let mut bundle = AuditBundle::new("a", "https://example.test", Default::default());
        bundle.preuves_plugins.push(serde_json::json!({
            "ratio": 20.144005124323062_f64, "mesures": [1e16, -0.0]
        }));
        bundle.actualiser_empreinte();
        let mut relu: AuditBundle =
            serde_json::from_slice(&serde_json::to_vec(&bundle).unwrap()).unwrap();
        relu.validate().unwrap();
        relu.preuves_plugins[0]["mesures"] = serde_json::json!([10000000000000000_u64, 0]);
        relu.validate().unwrap();
        relu.preuves_plugins[0]["mesures"][0] = serde_json::json!(10000000000000001_u64);
        assert!(matches!(
            relu.validate(),
            Err(RgaaError::InvalidBundleFingerprint)
        ));
    }

    #[test]
    fn une_modification_encapsulee_rafraichit_l_empreinte_et_une_modification_directe_est_refusee()
    {
        let mut result = sample_audit_result();
        result.pages[0].criteria[0].criterion_id = "12.9".into();
        let mut bundle = AuditBundle::try_from(result).unwrap();
        let id = bundle.non_conformities[0].id.clone();
        let ancienne = bundle.empreinte_bundle.clone();

        bundle
            .record_impact_review(
                &id,
                UserImpact::Majeur,
                true,
                "relectrice",
                "2026-12-30T10:00:00Z",
            )
            .unwrap();
        assert_ne!(bundle.empreinte_bundle, ancienne);
        assert_eq!(bundle.empreinte_bundle, Some(bundle.calculer_empreinte()));
        assert!(bundle.validate().is_ok());

        bundle.url.push_str("/modifie");
        assert!(matches!(
            bundle.validate(),
            Err(RgaaError::InvalidBundleFingerprint)
        ));
    }

    fn reviewed(impact: Option<UserImpact>, quick_win: bool) -> crate::ReviewEvent {
        crate::ReviewEvent {
            status: CriterionStatus::Fail,
            author: "relectrice".into(),
            reviewed_at: "2026-12-22T10:00:00Z".into(),
            reason: "constat confirmé".into(),
            evidence: Vec::new(),
            qualification: Some(crate::ReviewQualification {
                impact,
                quick_win,
                technologie_assistance: None,
            }),
        }
    }

    #[test]
    fn a_failed_criterion_becomes_one_non_conformity_per_violation_without_impact() {
        let mut result = sample_audit_result();
        let mut second = result.pages[0].criteria[0].violations[0].clone();
        second.description = "Second image without alt".into();
        result.pages[0].criteria[0].violations.push(second);
        let bundle = AuditBundle::try_from(result).unwrap();

        assert_eq!(bundle.non_conformities.len(), 2);
        assert_ne!(bundle.non_conformities[0].id, bundle.non_conformities[1].id);
        let first = &bundle.non_conformities[0];
        assert_eq!(first.criterion_id, "1.1");
        assert_eq!(first.page_url, "https://example.test");
        assert_eq!(first.description, "Missing alt");
        // Nobody reviewed it: no impact, and the machine proposes none for 1.1.
        assert_eq!(first.authoritative_impact(), None);
        assert_eq!(first.proposed_user_impact, None);
        assert!(!first.quick_win);
    }

    #[test]
    fn the_reviewer_sets_impact_and_quick_win_the_machine_only_proposes() {
        let mut result = sample_audit_result();
        result.pages[0].criteria[0].criterion_id = "12.9".into();
        result.pages[0].criteria[0]
            .review_events
            .push(reviewed(Some(UserImpact::Majeur), true));
        let bundle = AuditBundle::try_from(result).unwrap();

        let item = &bundle.non_conformities[0];
        assert_eq!(item.authoritative_impact(), Some(UserImpact::Majeur));
        assert!(item.quick_win);
        assert_eq!(item.impact_review.as_ref().unwrap().author, "relectrice");
        // The 12.9 proposal stays a proposal beside the reviewed impact (R3).
        assert_eq!(item.proposed_user_impact, Some(UserImpact::Bloquant));
    }

    #[test]
    fn a_proposal_alone_never_becomes_the_impact() {
        let mut result = sample_audit_result();
        result.pages[0].criteria[0].criterion_id = "12.9".into();
        let bundle = AuditBundle::try_from(result).unwrap();

        let item = &bundle.non_conformities[0];
        assert_eq!(item.proposed_user_impact, Some(UserImpact::Bloquant));
        assert_eq!(item.authoritative_impact(), None);
    }

    #[test]
    fn passing_or_unqualified_review_creates_no_impact_and_a_pass_no_non_conformity() {
        let mut result = sample_audit_result();
        result.pages[0].criteria[0].status = CriterionStatus::Pass;
        assert!(AuditBundle::try_from(result)
            .unwrap()
            .non_conformities
            .is_empty());

        let mut result = sample_audit_result();
        let mut event = reviewed(None, false);
        event.qualification = None;
        result.pages[0].criteria[0].review_events.push(event);
        let bundle = AuditBundle::try_from(result).unwrap();
        assert_eq!(bundle.non_conformities[0].authoritative_impact(), None);
    }

    #[test]
    fn a_reviewer_fail_without_violation_still_yields_one_non_conformity() {
        let mut result = sample_audit_result();
        result.pages[0].criteria[0].violations.clear();
        result.pages[0].criteria[0].justification = Some("Piège clavier constaté".into());
        let bundle = AuditBundle::try_from(result).unwrap();
        assert_eq!(bundle.non_conformities.len(), 1);
        assert_eq!(
            bundle.non_conformities[0].description,
            "Piège clavier constaté"
        );
    }

    #[test]
    fn domain_observations_survive_conversion_and_old_bundles_default_empty() {
        let mut result = sample_audit_result();
        result.domain_observations.push(crate::DomainObservation {
            domain: crate::AuditDomain::Seo,
            subject_url: "https://example.test/page".into(),
            source: "spider HTTP response".into(),
            state: crate::DomainObservationState::Observed,
            detail: serde_json::json!({"http_status": 200}),
            observed_at: "2026-12-13T00:00:00Z".into(),
            complete: true,
            evidence_sha256: Some("a".repeat(64)),
        });
        let bundle = AuditBundle::try_from(result).unwrap();
        assert_eq!(bundle.domain_observations.len(), 1);
        assert_eq!(bundle.summary.passed, 100);
        assert_eq!(bundle.summary.failed, 5);

        let mut legacy = serde_json::to_value(bundle).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("domain_observations");
        let decoded: AuditBundle = serde_json::from_value(legacy).unwrap();
        assert!(decoded.domain_observations.is_empty());
    }

    #[test]
    fn invalid_criterion_id_returns_an_error_without_panicking() {
        let mut result = sample_audit_result();
        result.pages[0].criteria[0].criterion_id = "invalid/id".into();

        let error = AuditBundle::try_from(result).unwrap_err();

        assert!(error.to_string().contains("invalid/id"));
    }

    #[test]
    fn from_audit_result_keeps_each_finding_once_and_validates() {
        let mut result = sample_audit_result();
        result.pages.push(result.pages[0].clone());
        let bundle = AuditBundle::try_from(result).unwrap();

        let page_copies: usize = bundle.pages.iter().map(|p| p.findings.len()).sum();
        assert_eq!(page_copies, 0);
        assert_eq!(bundle.findings.len(), 2);
        assert_eq!(bundle.summary.total_findings, 2);
        bundle
            .validate()
            .expect("a converted audit must pass validation");
    }

    #[test]
    fn from_complete_audit_result_preserves_complete_state() {
        let mut result = sample_audit_result();
        result.audit_complete = true;

        let bundle = AuditBundle::try_from(result).unwrap();

        assert_eq!(bundle.audit_complete, Some(true));
        assert!(bundle.pages[0].completed);
        assert_eq!(bundle.summary.completed_pages, 1);
    }

    #[test]
    fn site_criteria_are_counted_once_in_bundle_status_totals() {
        let mut result = sample_audit_result();
        let mut site = result.pages[0].criteria[0].clone();
        site.criterion_id = "12.2".into();
        site.status = CriterionStatus::NeedsReview;
        result.site_criteria.push(site);

        let bundle = AuditBundle::try_from(result).unwrap();

        assert_eq!(bundle.summary.needs_review, 1);
        assert_eq!(bundle.summary.na, 0);
        assert_eq!(bundle.summary.errors, 0);
    }

    #[test]
    fn site_criterion_violations_become_transverse_findings_once() {
        let mut result = sample_audit_result();
        let page_findings = AuditBundle::try_from(result.clone())
            .unwrap()
            .findings
            .len();
        let mut site = result.pages[0].criteria[0].clone();
        assert!(!site.violations.is_empty(), "fixture has a violation");
        site.criterion_id = "12.2".into();
        result.site_criteria.push(site.clone());
        // A site criterion still listed on a page is already counted there.
        result
            .site_criteria
            .push(result.pages[0].criteria[0].clone());

        let bundle = AuditBundle::try_from(result).unwrap();

        let site_findings: Vec<_> = bundle
            .findings
            .iter()
            .filter(|f| f.url == crate::types::TRANSVERSE_PAGE_URL)
            .collect();
        assert_eq!(site_findings.len(), site.violations.len());
        assert_eq!(bundle.findings.len(), page_findings + site.violations.len());
        assert_eq!(bundle.summary.total_findings, bundle.findings.len());
        bundle.validate().expect("ids stay unique");
    }

    #[test]
    fn from_crawl_config_converts_to_audit_config() {
        let crawl = crate::CrawlConfig {
            max_pages: 25,
            max_depth: 3,
            respect_robots: false,
            sample_mode: true,
            audit_type: AuditType::Rapide,
            domains: vec![crate::AuditDomain::A11y],
            plugins: Vec::new(),
            pre_scan_actions: Vec::new(),
        };
        let config = AuditConfig::from(&crawl);
        assert_eq!(config.max_pages, 25);
        assert_eq!(config.max_depth, 3);
        assert!(!config.respect_robots);
        assert!(config.sample_mode);
        assert_eq!(config.audit_type, AuditType::Rapide);
    }
    #[test]
    fn un_finding_par_violation_porte_les_selecteurs_de_ses_noeuds() {
        let mut result = sample_audit_result();
        let selecteur = |s: &str| {
            Some(crate::ViolationTarget {
                page_url: None,
                selector: s.into(),
                html: None,
            })
        };
        result.pages[0].criteria[0].violations[0].targets =
            vec![selecteur("#a"), selecteur("#b"), selecteur("#a"), None];
        let findings = AuditBundle::try_from(result).unwrap().findings;
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].target, "[data-rgaa-criterion=\"1.1\"]");
        assert_eq!(findings[0].cibles_noeuds, ["#a", "#b"]);
        let json = serde_json::to_value(&findings[0]).unwrap();
        assert_eq!(json["cibles_noeuds"], serde_json::json!(["#a", "#b"]));
        // Un ancien bundle sans le champ reste lisible, et n'en écrit pas.
        let mut ancien = json;
        ancien.as_object_mut().unwrap().remove("cibles_noeuds");
        let relu: Finding = serde_json::from_value(ancien).unwrap();
        assert!(relu.cibles_noeuds.is_empty());
        assert!(serde_json::to_value(&relu)
            .unwrap()
            .get("cibles_noeuds")
            .is_none());
    }

    #[test]
    fn le_finding_d_un_seul_noeud_garde_son_extrait_html() {
        let cible = |html: Option<&str>| {
            Some(crate::ViolationTarget {
                page_url: None,
                selector: "#a".into(),
                html: html.map(Into::into),
            })
        };
        let mut result = sample_audit_result();
        result.pages[0].criteria[0].violations[0].targets = vec![cible(Some("<img src=a>"))];
        let findings = AuditBundle::try_from(result.clone()).unwrap().findings;
        assert_eq!(findings[0].html.as_deref(), Some("<img src=a>"));
        // Plusieurs nœuds : le finding ne dit pas lequel, il ne porte aucun extrait.
        result.pages[0].criteria[0].violations[0].targets =
            vec![cible(Some("<img src=a>")), cible(Some("<img src=b>"))];
        let findings = AuditBundle::try_from(result).unwrap().findings;
        assert_eq!(findings[0].html, None);
        // Un ancien bundle sans `html` reste lisible, et n'en écrit pas.
        let ancien: crate::ViolationTarget =
            serde_json::from_value(serde_json::json!({"selector": "#a"})).unwrap();
        assert_eq!(ancien.html, None);
        assert!(serde_json::to_value(&ancien).unwrap().get("html").is_none());
    }
}
