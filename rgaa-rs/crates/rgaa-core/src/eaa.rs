//! Embedded, typed data path for the draft EAA e-commerce profile.
//!
//! This module loads catalogue metadata only. It deliberately does not derive
//! legal applicability, conformity, exemptions, presumptions, or dossier output.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{QualifiedId, Result, RgaaError};

const PROFILE_TOML: &str = include_str!("../data/eaa-2019-882/profile.toml");
const SOURCES_TOML: &str = include_str!("../data/eaa-2019-882/sources.toml");
const BUSINESS_CONTROLS_TOML: &str = include_str!("../data/eaa-2019-882/business-controls.toml");
const TECHNICAL_CROSSWALK_TOML: &str = include_str!("../data/eaa-2019-882/crosswalk-v1.toml");

/// Draft EAA profile, requirements, and associated source catalogue.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EaaProfile {
    pub profile: EaaProfileMetadata,
    pub requirement: Vec<EaaRequirement>,
    #[serde(default)]
    pub business_controls: Vec<EaaBusinessControl>,
    #[serde(skip)]
    pub sources: Vec<EaaSource>,
    #[serde(default)]
    pub technical_crosswalk: Option<EaaTechnicalCrosswalk>,
}

/// Versioned EN 301 549 and RGAA crosswalk for the profile requirements.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EaaTechnicalCrosswalk {
    pub crosswalk: EaaTechnicalCrosswalkMetadata,
    #[serde(default)]
    pub source: Vec<EaaCrosswalkSource>,
    #[serde(default)]
    pub requirement: Vec<EaaCrosswalkRequirement>,
}

/// Version and release gates for one technical crosswalk.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EaaTechnicalCrosswalkMetadata {
    pub id: String,
    pub version: String,
    pub profile_id: String,
    pub profile_version: String,
    pub status: String,
    pub created_at: String,
    pub legal_effect: String,
    pub conformity_or_presumption_claimed: bool,
    pub completion_policy: String,
}

/// A primary source used by the crosswalk.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EaaCrosswalkSource {
    pub id: String,
    pub kind: String,
    pub version: String,
    pub url: String,
    pub role: String,
    #[serde(default)]
    pub pdf_pages: Option<String>,
    #[serde(default)]
    pub legal_effect: Option<String>,
}

/// One requirement row and its clauses, controls, and mapping limits.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EaaCrosswalkRequirement {
    pub id: QualifiedId,
    pub legal_source: String,
    pub legal_pinpoint: String,
    pub legal_pdf_pages: String,
    pub annex_zb_table: String,
    #[serde(default)]
    pub annex_zb_row: Option<String>,
    #[serde(default)]
    pub annex_zb_rows: Vec<String>,
    #[serde(default)]
    pub annex_zb_pdf_page: Option<u16>,
    #[serde(default)]
    pub annex_zb_pdf_pages: Option<String>,
    #[serde(default)]
    pub en_clauses: Vec<String>,
    #[serde(default)]
    pub en_clauses_by_row: Vec<EaaCrosswalkClausesByRow>,
    /// Requirement scope attached to the Annex ZB row's EN clause references.
    #[serde(default)]
    pub en_clause_scope: Option<String>,
    #[serde(default)]
    pub en_clause_scope_by_row: Vec<EaaCrosswalkClauseScope>,
    #[serde(default)]
    pub en_clause_emphasis: Vec<String>,
    pub mapping_status: String,
    pub mapping_limits: Vec<String>,
    pub eaa_control_ids: Vec<String>,
    pub rgaa_mapping_status: String,
    pub rgaa_links: Vec<String>,
    pub rgaa_mapping_limit: String,
}

/// Exact EN clause list printed for one Annex ZB subrow.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EaaCrosswalkClausesByRow {
    pub row: String,
    pub clauses: Vec<String>,
}

/// Additional applicability scope attached to one Annex ZB subrow.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EaaCrosswalkClauseScope {
    pub row: String,
    pub additional_scope: String,
}

/// A registered business control used for documented human or assisted review.
///
/// Registration defines an evidence procedure; a positive probe may record a
/// technical finding, but silence never establishes coverage or conformity.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EaaBusinessControl {
    pub id: String,
    pub requirement_id: String,
    pub kind: String,
    pub method: String,
    pub evidence_expected: Vec<String>,
    /// axe-core rule IDs whose positive detections support this control's review.
    #[serde(default)]
    pub axe_rule_ids: Vec<String>,
}

/// Descriptive and workflow metadata attached to an EAA profile.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EaaProfileMetadata {
    pub id: QualifiedId,
    pub name: String,
    pub version: String,
    pub status: String,
    pub created_at: String,
    pub service_type: String,
    pub service_scope: String,
    pub service_definition_source: String,
    pub service_definition_pinpoint: String,
    pub readiness: String,
    pub dossier_output_allowed: bool,
    pub mapping_completion_policy: String,
    pub conformity_or_presumption_status: String,
    pub selection: EaaSelection,
    pub conditional_mechanism: EaaConditionalMechanism,
    pub dossier_information: EaaDossierInformation,
    pub applicability: EaaApplicability,
}

/// Requirement identifiers selected by the profile.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EaaSelection {
    pub requirement_ids: Vec<QualifiedId>,
}

/// One EAA service requirement and its explicit technical mapping metadata.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EaaRequirement {
    pub id: QualifiedId,
    pub category: String,
    pub legal_source: String,
    pub legal_pinpoint: String,
    pub legal_paraphrase: String,
    pub technical_mapping_status: String,
    pub technical_mapping_references: Vec<String>,
    pub existing_controls: Vec<String>,
    pub classification: EaaRequirementClassification,
    pub method: String,
    #[serde(default)]
    pub applicability_note: Option<String>,
    #[serde(default)]
    pub evidence_expected: Vec<String>,
    pub limitations: Vec<String>,
}

/// How the profile handles technical evaluation of an EAA requirement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EaaRequirementClassification {
    /// Existing deterministic tools provide part of the evidence; review still applies.
    Assisted,
    /// An operator or auditor records the assessment outside automated probes.
    ManualReview,
    /// The engine does not assess this requirement; the dossier must say so.
    OutOfEngine,
    /// Draft profile entry without a decided method.
    Unclassified,
}

/// Human-documented status of a service or requirement's applicability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EaaApplicabilityStatus {
    Applicable,
    Exempted,
    OutOfScope,
    ToEstablish,
}

/// Technical observation on the mapped controls; never a legal conclusion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EaaTechnicalOutcome {
    NoFindingObserved,
    FindingObserved,
    RequiresReview,
}

/// Deterministic summary of technical coverage for a selected requirement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EaaCoverageStatus {
    NoFindingOnMappedControls,
    FindingObserved,
    ReviewRequired,
    OutsideEngine,
    NotApplicable,
}

impl EaaRequirementClassification {
    /// Stable TOML and JSON value for this classification.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Assisted => "assisted",
            Self::ManualReview => "manual_review",
            Self::OutOfEngine => "out_of_engine",
            Self::Unclassified => "unclassified",
        }
    }
}

/// Conditional functional-performance mechanism metadata.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EaaConditionalMechanism {
    pub id: QualifiedId,
    pub category: String,
    pub legal_source: String,
    pub legal_pinpoint: String,
    pub legal_paraphrase: String,
    pub activation_condition: String,
    pub replacement_condition: String,
    pub criteria: Vec<String>,
    pub technical_mapping_status: String,
    pub technical_mapping_references: Vec<String>,
    pub existing_controls: Vec<String>,
    pub classification: String,
    pub method: String,
    pub limitations: Vec<String>,
}

/// Dossier-information metadata kept separate from technical requirements.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EaaDossierInformation {
    pub annex_v: EaaDossierAnnex,
}

/// Annex V dossier-information entry.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EaaDossierAnnex {
    pub source: String,
    pub legal_pinpoint: String,
    pub status: String,
    pub required_content: Vec<String>,
    pub technical_requirement_mapping_status: String,
    pub limitations: Vec<String>,
}

/// Applicability review state and method recorded by the profile.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EaaApplicability {
    pub state: String,
    pub method: String,
}

/// A source entry declared by `sources.toml`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EaaSource {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub version: String,
    /// Jurisdiction whose legal source this version governs, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jurisdiction: Option<String>,
    /// First date on which this source version is effective in that jurisdiction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_from: Option<String>,
    #[serde(default)]
    pub source_date: Option<String>,
    #[serde(default)]
    pub publication_date: Option<String>,
    pub consulted_at: String,
    pub url: String,
    #[serde(default)]
    pub pinpoints: Vec<String>,
    pub legal_status: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub presumption_claimed: Option<bool>,
    #[serde(default)]
    pub mapping_status: Option<String>,
}

impl EaaSource {
    /// Whether this source version applies on a date in the requested jurisdiction.
    ///
    /// Sources without jurisdiction metadata are informational references and do not
    /// establish that a jurisdiction has an applicable legal source.
    #[must_use]
    pub fn applies_in(&self, jurisdiction: &str, date: chrono::NaiveDate) -> bool {
        self.jurisdiction.as_deref() == Some(jurisdiction)
            && self
                .effective_from
                .as_deref()
                .and_then(|value| chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok())
                .is_some_and(|effective_from| date >= effective_from)
    }
}

impl EaaProfile {
    /// Whether the catalogue contains a source in force for this jurisdiction/date.
    /// A false result means legal applicability is not evaluated by this profile.
    #[must_use]
    pub fn has_applicable_source(&self, jurisdiction: &str, date: chrono::NaiveDate) -> bool {
        self.sources
            .iter()
            .any(|source| source.applies_in(jurisdiction, date))
    }
}

#[derive(Deserialize)]
struct SourcesFile {
    source: Vec<EaaSource>,
}

#[derive(Debug, Deserialize)]
struct BusinessControlsFile {
    control: Vec<EaaBusinessControl>,
}

impl EaaProfile {
    /// Parse and validate all EAA data embedded in `rgaa-core`.
    ///
    /// # Errors
    ///
    /// Returns an error if any embedded TOML document cannot be parsed or if
    /// the combined profile, controls, sources, and crosswalk fail validation.
    pub fn embedded() -> Result<Self> {
        Self::from_toml(PROFILE_TOML, SOURCES_TOML)
    }

    /// Parse profile and source TOML strings with the embedded control catalogue and crosswalk.
    ///
    /// # Errors
    ///
    /// Returns an error if a TOML document cannot be parsed or if the combined
    /// profile, controls, sources, and crosswalk fail integrity validation.
    pub fn from_toml(profile_toml: &str, sources_toml: &str) -> Result<Self> {
        let mut profile: EaaProfile = toml::from_str(profile_toml)
            .map_err(|error| RgaaError::EaaProfile(format!("profile.toml: {error}")))?;
        let sources: SourcesFile = toml::from_str(sources_toml)
            .map_err(|error| RgaaError::EaaProfile(format!("sources.toml: {error}")))?;
        profile.sources = sources.source;
        let controls: BusinessControlsFile = toml::from_str(BUSINESS_CONTROLS_TOML)
            .map_err(|error| RgaaError::EaaProfile(format!("business-controls.toml: {error}")))?;
        profile.business_controls = controls.control;
        let crosswalk: EaaTechnicalCrosswalk = toml::from_str(TECHNICAL_CROSSWALK_TOML)
            .map_err(|error| RgaaError::EaaProfile(format!("crosswalk-v1.toml: {error}")))?;
        profile.technical_crosswalk = Some(crosswalk);
        profile.validate()?;
        Ok(profile)
    }

    /// Check ID uniqueness, selection completeness, and every declared source reference.
    ///
    /// # Errors
    ///
    /// Returns an error when identifiers are invalid or duplicated, selection
    /// does not represent each requirement exactly once, or a source reference
    /// does not resolve to a declared source.
    pub fn validate(&self) -> Result<()> {
        self.validate_profile_integrity()?;
        self.validate_crosswalk()
    }

    fn validate_crosswalk(&self) -> Result<()> {
        let Some(crosswalk) = &self.technical_crosswalk else {
            return Err(invalid("technical crosswalk is missing".into()));
        };
        let metadata = &crosswalk.crosswalk;
        if !metadata.id.starts_with("eaa:")
            || metadata.version.trim().is_empty()
            || metadata.created_at.trim().is_empty()
            || metadata.completion_policy.trim().is_empty()
            || metadata.legal_effect != "not_assessed"
            || metadata.conformity_or_presumption_claimed
        {
            return Err(invalid(
                "technical crosswalk metadata is incomplete or claims a legal effect".into(),
            ));
        }
        if metadata.profile_id != self.profile.id.to_string()
            || metadata.profile_version != self.profile.version
        {
            return Err(invalid(
                "technical crosswalk profile identity or version does not match".into(),
            ));
        }
        if !matches!(metadata.status.as_str(), "draft_incomplete" | "complete") {
            return Err(invalid(format!(
                "unknown technical crosswalk status {}",
                metadata.status
            )));
        }

        let source_ids: BTreeSet<_> = self
            .sources
            .iter()
            .map(|source| source.id.as_str())
            .collect();
        let mut crosswalk_source_ids = BTreeSet::new();
        for source in &crosswalk.source {
            if source.id.trim().is_empty()
                || source.kind.trim().is_empty()
                || source.version.trim().is_empty()
                || source.url.trim().is_empty()
                || source.role.trim().is_empty()
                || source
                    .pdf_pages
                    .as_ref()
                    .is_some_and(|pages| pages.trim().is_empty())
                || source
                    .legal_effect
                    .as_ref()
                    .is_some_and(|effect| effect.trim().is_empty())
            {
                return Err(invalid("technical crosswalk source is incomplete".into()));
            }
            if !crosswalk_source_ids.insert(source.id.as_str()) {
                return Err(invalid(format!(
                    "duplicate technical crosswalk source ID {}",
                    source.id
                )));
            }
            if !source_ids.contains(source.id.as_str()) {
                return Err(invalid(format!(
                    "technical crosswalk references undeclared source {}",
                    source.id
                )));
            }
            let declared = self
                .sources
                .iter()
                .find(|declared| declared.id == source.id)
                .ok_or_else(|| {
                    invalid(format!(
                        "technical crosswalk references undeclared source {}",
                        source.id
                    ))
                })?;
            if source.kind != declared.kind
                || source.version != declared.version
                || source.url != declared.url
            {
                return Err(invalid(format!(
                    "technical crosswalk source {} does not match its pinned catalogue entry",
                    source.id
                )));
            }
            if source.kind == "technical_reference"
                && source.legal_effect.as_deref() != Some("not_assessed")
            {
                return Err(invalid(format!(
                    "technical crosswalk source {} does not declare an unassessed legal effect",
                    source.id
                )));
            }
        }
        for required_source in ["eu-eaa-2019-882", "en-301-549-v4-1-1"] {
            if !crosswalk_source_ids.contains(required_source) {
                return Err(invalid(format!(
                    "technical crosswalk does not pin required source {required_source}"
                )));
            }
        }

        let mut crosswalk_requirement_ids = BTreeSet::new();
        let mut all_mappings_complete = true;
        for mapping in &crosswalk.requirement {
            let id = mapping.id.to_string();
            if mapping.id.referential() != "eaa" || !crosswalk_requirement_ids.insert(id.clone()) {
                return Err(invalid(format!(
                    "technical crosswalk has an invalid or duplicate requirement ID {id}"
                )));
            }
            let Some(requirement) = self
                .requirement
                .iter()
                .find(|requirement| requirement.id == mapping.id)
            else {
                return Err(invalid(format!(
                    "technical crosswalk contains unknown requirement {id}"
                )));
            };
            if mapping.legal_source != requirement.legal_source
                || mapping.annex_zb_table.trim().is_empty()
                || !matches!(mapping.annex_zb_table.as_str(), "ZB.4" | "ZB.5")
                || mapping.legal_pinpoint.trim().is_empty()
                || mapping.legal_pdf_pages.trim().is_empty()
                || mapping.mapping_limits.is_empty()
                || mapping
                    .mapping_limits
                    .iter()
                    .any(|limit| limit.trim().is_empty())
                || mapping.rgaa_mapping_limit.trim().is_empty()
                || mapping
                    .annex_zb_row
                    .as_ref()
                    .is_some_and(|row| row.trim().is_empty())
                || mapping
                    .annex_zb_rows
                    .iter()
                    .any(|row| row.trim().is_empty())
                || (mapping.annex_zb_rows.is_empty() && mapping.annex_zb_row.is_none())
                || mapping.annex_zb_pdf_page.is_some_and(|page| page == 0)
                || mapping
                    .annex_zb_pdf_pages
                    .as_ref()
                    .is_some_and(|pages| pages.trim().is_empty())
                || mapping
                    .en_clauses
                    .iter()
                    .any(|clause| clause.trim().is_empty())
                || mapping
                    .en_clause_scope
                    .as_ref()
                    .is_some_and(|scope| scope.trim().is_empty())
                || mapping.en_clauses_by_row.iter().any(|row| {
                    row.row.trim().is_empty()
                        || row.clauses.is_empty()
                        || row.clauses.iter().any(|clause| clause.trim().is_empty())
                })
                || mapping.en_clause_scope_by_row.iter().any(|scope| {
                    scope.row.trim().is_empty() || scope.additional_scope.trim().is_empty()
                })
                || mapping
                    .en_clause_emphasis
                    .iter()
                    .any(|clause| clause.trim().is_empty())
                || mapping.rgaa_links.iter().any(|link| link.trim().is_empty())
            {
                return Err(invalid(format!(
                    "technical crosswalk entry {id} is missing traceability or limits"
                )));
            }
            let table_matches_pinpoint = match mapping.annex_zb_table.as_str() {
                "ZB.4" => mapping.legal_pinpoint.contains("Section III"),
                "ZB.5" => mapping.legal_pinpoint.contains("Section IV(g)"),
                _ => false,
            };
            if !table_matches_pinpoint || !mapping.legal_pdf_pages.starts_with("OJ L 151") {
                return Err(invalid(format!(
                    "technical crosswalk entry {id} has an inconsistent legal pinpoint or OJ pages"
                )));
            }
            let expected_legal_pages = match id.as_str() {
                "eaa:annex-i-iii-a" => "OJ L 151, p. 102",
                "eaa:annex-i-iii-b" => "OJ L 151, pp. 102-103",
                "eaa:annex-i-iii-c" | "eaa:annex-i-iii-d" => "OJ L 151, p. 103",
                "eaa:annex-i-iv-g-i" | "eaa:annex-i-iv-g-ii" | "eaa:annex-i-iv-g-iii" => {
                    "OJ L 151, p. 104"
                }
                _ => {
                    return Err(invalid(format!(
                        "technical crosswalk entry {id} has no verified legal OJ page pinpoint"
                    )))
                }
            };
            if mapping.legal_pdf_pages != expected_legal_pages {
                return Err(invalid(format!(
                    "technical crosswalk entry {id} has an inconsistent legal OJ page pinpoint"
                )));
            }
            let page_in_table = |table: &str, page: u16| match table {
                "ZB.4" => (267..=269).contains(&page),
                "ZB.5" => (270..=273).contains(&page),
                _ => false,
            };
            let page_range_in_table = |table: &str, pages: &str| -> bool {
                let mut parts = pages.split('-');
                match (parts.next(), parts.next(), parts.next()) {
                    (Some(first), Some(last), None) => first
                        .parse::<u16>()
                        .ok()
                        .zip(last.parse::<u16>().ok())
                        .is_some_and(|(start, end)| {
                            start <= end && (start..=end).all(|page| page_in_table(table, page))
                        }),
                    (Some(single), None, None) => single
                        .parse::<u16>()
                        .ok()
                        .is_some_and(|page| page_in_table(table, page)),
                    _ => false,
                }
            };
            let page_within_pages = |page: u16, pages: &str| -> bool {
                match pages.split_once('-') {
                    Some((first, last)) => first
                        .parse::<u16>()
                        .ok()
                        .zip(last.parse::<u16>().ok())
                        .is_some_and(|(start, end)| start <= page && page <= end),
                    None => pages.parse::<u16>().ok() == Some(page),
                }
            };
            if mapping.annex_zb_pdf_page.is_some_and(|page| {
                !page_in_table(mapping.annex_zb_table.as_str(), page)
                    || mapping
                        .annex_zb_pdf_pages
                        .as_deref()
                        .is_some_and(|pages| !page_within_pages(page, pages))
            }) || mapping
                .annex_zb_pdf_pages
                .as_deref()
                .is_some_and(|pages| !page_range_in_table(mapping.annex_zb_table.as_str(), pages))
            {
                return Err(invalid(format!(
                    "technical crosswalk entry {id} has Annex ZB pages outside its pinned standard"
                )));
            }
            let single_row = mapping.annex_zb_row.is_some() && mapping.annex_zb_rows.is_empty();
            let multi_row = mapping.annex_zb_row.is_none() && !mapping.annex_zb_rows.is_empty();
            if single_row == multi_row
                || (mapping.en_clause_scope.is_none() && mapping.en_clause_scope_by_row.is_empty())
            {
                return Err(invalid(format!(
                    "technical crosswalk entry {id} has ambiguous Annex ZB rows or no conditional EN clause scope"
                )));
            }
            if !crosswalk_source_ids.contains(mapping.legal_source.as_str()) {
                return Err(invalid(format!(
                    "technical crosswalk entry {id} references an undeclared legal source"
                )));
            }
            let annex_rows: BTreeSet<_> = mapping
                .annex_zb_row
                .iter()
                .chain(mapping.annex_zb_rows.iter())
                .map(String::as_str)
                .collect();
            if annex_rows.len()
                != mapping.annex_zb_rows.len() + if mapping.annex_zb_row.is_some() { 1 } else { 0 }
            {
                return Err(invalid(format!(
                    "technical crosswalk entry {id} repeats an Annex ZB row"
                )));
            }
            let mut clause_rows = BTreeSet::new();
            if mapping.en_clauses_by_row.iter().any(|row| {
                !annex_rows.contains(row.row.as_str()) || !clause_rows.insert(row.row.as_str())
            }) {
                return Err(invalid(format!(
                    "technical crosswalk entry {id} has clause rows outside its Annex ZB rows or duplicate clause rows"
                )));
            }
            let mut scoped_rows = BTreeSet::new();
            if mapping.en_clause_scope_by_row.iter().any(|scope| {
                !annex_rows.contains(scope.row.as_str())
                    || !clause_rows.contains(scope.row.as_str())
                    || !scoped_rows.insert(scope.row.as_str())
            }) || (!mapping.en_clause_scope_by_row.is_empty() && scoped_rows != clause_rows)
            {
                return Err(invalid(format!(
                    "technical crosswalk entry {id} has scope rows without one matching clause row"
                )));
            }
            if annex_rows.len() > 1 && clause_rows.iter().any(|row| !scoped_rows.contains(row)) {
                return Err(invalid(format!(
                    "technical crosswalk entry {id} is missing conditional scope for an Annex ZB row"
                )));
            }
            let clause_is_referenced = |emphasis: &str| {
                mapping
                    .en_clauses
                    .iter()
                    .chain(
                        mapping
                            .en_clauses_by_row
                            .iter()
                            .flat_map(|row| row.clauses.iter()),
                    )
                    .any(|reference| {
                        emphasis == reference
                            || emphasis
                                .strip_prefix(reference.as_str())
                                .is_some_and(|suffix| suffix.starts_with('.'))
                    })
            };
            if let Some(clause) = mapping
                .en_clause_emphasis
                .iter()
                .find(|clause| !clause_is_referenced(clause))
            {
                return Err(invalid(format!(
                    "technical crosswalk emphasis {clause} for {id} is not covered by a referenced EN clause"
                )));
            }
            let mut emphasis = BTreeSet::new();
            if mapping
                .en_clause_emphasis
                .iter()
                .any(|clause| !emphasis.insert(clause.as_str()))
            {
                return Err(invalid(format!(
                    "technical crosswalk entry {id} repeats an emphasized EN clause"
                )));
            }
            if mapping.mapping_status != requirement.technical_mapping_status {
                return Err(invalid(format!(
                    "technical crosswalk status for {id} does not match the profile"
                )));
            }
            if !matches!(mapping.mapping_status.as_str(), "incomplete" | "complete") {
                return Err(invalid(format!(
                    "unknown crosswalk mapping status for {id}"
                )));
            }
            if !matches!(
                mapping.rgaa_mapping_status.as_str(),
                "unproved" | "proven" | "not_applicable"
            ) {
                return Err(invalid(format!("unknown RGAA mapping status for {id}")));
            }
            if (mapping.rgaa_mapping_status != "proven" && !mapping.rgaa_links.is_empty())
                || (mapping.rgaa_mapping_status == "proven" && mapping.rgaa_links.is_empty())
            {
                return Err(invalid(format!(
                    "technical crosswalk entry {id} has RGAA links inconsistent with its RGAA mapping status"
                )));
            }
            let justified_engine_exclusion = mapping.rgaa_mapping_status == "not_applicable"
                && requirement.classification == EaaRequirementClassification::OutOfEngine;
            if mapping.mapping_status == "complete"
                && (mapping.rgaa_mapping_status == "unproved"
                    || (mapping.rgaa_mapping_status == "proven" && mapping.rgaa_links.is_empty())
                    || (mapping.rgaa_mapping_status == "not_applicable"
                        && !justified_engine_exclusion))
            {
                return Err(invalid(format!(
                    "crosswalk entry {id} claims completion without proven RGAA links or justified engine exclusion"
                )));
            }
            if mapping.mapping_status == "complete"
                && !justified_engine_exclusion
                && annex_rows.iter().any(|row| {
                    !mapping
                        .en_clauses_by_row
                        .iter()
                        .any(|entry| entry.row == *row)
                        && !(annex_rows.len() == 1 && !mapping.en_clauses.is_empty())
                })
            {
                return Err(invalid(format!(
                    "complete technical mapping for {id} omits an Annex ZB row"
                )));
            }
            if mapping.mapping_status != "complete"
                || mapping.rgaa_mapping_status == "unproved"
                || (mapping.en_clauses.is_empty()
                    && mapping.en_clauses_by_row.is_empty()
                    && !justified_engine_exclusion)
            {
                all_mappings_complete = false;
            }
            let expected_controls: BTreeSet<_> = requirement
                .existing_controls
                .iter()
                .map(String::as_str)
                .collect();
            let mapped_controls: BTreeSet<_> =
                mapping.eaa_control_ids.iter().map(String::as_str).collect();
            if mapped_controls.len() != mapping.eaa_control_ids.len()
                || mapped_controls != expected_controls
            {
                return Err(invalid(format!(
                    "technical crosswalk control links for {id} do not match the profile"
                )));
            }
        }
        if crosswalk_requirement_ids.len() != self.requirement.len()
            || crosswalk_requirement_ids.iter().any(|id| {
                !self
                    .requirement
                    .iter()
                    .any(|requirement| requirement.id.to_string() == *id)
            })
        {
            return Err(invalid(
                "technical crosswalk does not cover every selected profile requirement".into(),
            ));
        }
        if (metadata.status == "complete") != all_mappings_complete {
            return Err(invalid(
                "technical crosswalk status does not match its requirement mappings".into(),
            ));
        }
        if self.profile.dossier_output_allowed && !all_mappings_complete {
            return Err(invalid(
                "profile allows dossier output while the technical crosswalk is incomplete".into(),
            ));
        }
        Ok(())
    }

    fn validate_profile_integrity(&self) -> Result<()> {
        for (field, id) in std::iter::once(("profile.id", &self.profile.id))
            .chain(
                self.requirement
                    .iter()
                    .map(|requirement| ("requirement.id", &requirement.id)),
            )
            .chain(std::iter::once((
                "profile.conditional_mechanism.id",
                &self.profile.conditional_mechanism.id,
            )))
            .chain(
                self.profile
                    .selection
                    .requirement_ids
                    .iter()
                    .map(|id| ("profile.selection.requirement_ids", id)),
            )
        {
            if id.referential() != "eaa" {
                return Err(invalid(format!(
                    "{field} must use the eaa referential, got {id}"
                )));
            }
        }

        let mut qualified_ids = BTreeSet::new();
        for id in std::iter::once(&self.profile.id)
            .chain(self.requirement.iter().map(|requirement| &requirement.id))
            .chain(std::iter::once(&self.profile.conditional_mechanism.id))
        {
            if !qualified_ids.insert(id) {
                return Err(invalid(format!("duplicate qualified ID {id}")));
            }
        }

        let requirement_ids: BTreeSet<_> = self
            .requirement
            .iter()
            .map(|requirement| &requirement.id)
            .collect();
        let mut selected_ids = BTreeSet::new();
        for id in &self.profile.selection.requirement_ids {
            if !selected_ids.insert(id) {
                return Err(invalid(format!("duplicate selected requirement ID {id}")));
            }
            if !requirement_ids.contains(id) {
                return Err(invalid(format!(
                    "selected requirement {id} is not declared"
                )));
            }
        }
        if selected_ids != requirement_ids {
            let missing: Vec<_> = requirement_ids
                .difference(&selected_ids)
                .map(ToString::to_string)
                .collect();
            return Err(invalid(format!(
                "requirements missing from profile selection: {}",
                missing.join(", ")
            )));
        }

        let mut source_ids = BTreeSet::new();
        for source in &self.sources {
            if !source_ids.insert(source.id.as_str()) {
                return Err(invalid(format!("duplicate source ID {}", source.id)));
            }
        }
        let mut references = vec![
            (
                "profile.service_definition_source",
                self.profile.service_definition_source.as_str(),
            ),
            (
                "profile.conditional_mechanism.legal_source",
                self.profile.conditional_mechanism.legal_source.as_str(),
            ),
            (
                "profile.dossier_information.annex_v.source",
                self.profile.dossier_information.annex_v.source.as_str(),
            ),
        ];
        references.extend(self.requirement.iter().map(|requirement| {
            (
                "requirement.legal_source",
                requirement.legal_source.as_str(),
            )
        }));
        references.extend(self.requirement.iter().flat_map(|requirement| {
            requirement
                .technical_mapping_references
                .iter()
                .map(|source_id| {
                    (
                        "requirement.technical_mapping_references",
                        source_id.as_str(),
                    )
                })
        }));
        references.extend(
            self.profile
                .conditional_mechanism
                .technical_mapping_references
                .iter()
                .map(|source_id| {
                    (
                        "profile.conditional_mechanism.technical_mapping_references",
                        source_id.as_str(),
                    )
                }),
        );
        for (field, source_id) in references {
            if !source_ids.contains(source_id) {
                return Err(invalid(format!(
                    "{field} references undeclared source {source_id}"
                )));
            }
        }

        let mut controls_by_id = std::collections::BTreeMap::new();
        for control in &self.business_controls {
            if control.id.trim().is_empty()
                || control.requirement_id.trim().is_empty()
                || control.kind.trim().is_empty()
                || control.method.trim().is_empty()
                || control.evidence_expected.is_empty()
                || control
                    .evidence_expected
                    .iter()
                    .any(|item| item.trim().is_empty())
            {
                return Err(invalid(format!(
                    "business control {} is incomplete",
                    control.id
                )));
            }
            if !matches!(
                control.kind.as_str(),
                "manual_review" | "assisted_review" | "conditional_manual_review"
            ) {
                return Err(invalid(format!(
                    "business control {} has unknown kind {}",
                    control.id, control.kind
                )));
            }
            if controls_by_id
                .insert(control.id.as_str(), control)
                .is_some()
            {
                return Err(invalid(format!(
                    "duplicate business control ID {}",
                    control.id
                )));
            }
        }
        for requirement in &self.requirement {
            validate_control_references(
                &requirement.id.to_string(),
                &requirement.existing_controls,
                &controls_by_id,
            )?;
        }
        validate_control_references(
            &self.profile.conditional_mechanism.id.to_string(),
            &self.profile.conditional_mechanism.existing_controls,
            &controls_by_id,
        )?;
        for control in controls_by_id.values() {
            let linked = self.requirement.iter().any(|requirement| {
                requirement.id.to_string() == control.requirement_id
                    && requirement.existing_controls.contains(&control.id)
            }) || (self.profile.conditional_mechanism.id.to_string()
                == control.requirement_id
                && self
                    .profile
                    .conditional_mechanism
                    .existing_controls
                    .contains(&control.id));
            if !linked {
                return Err(invalid(format!(
                    "business control {} has no matching profile link",
                    control.id
                )));
            }
        }
        Ok(())
    }

    /// Validate that this profile has an explicitly classified technical method for dossier output.
    /// This does not establish applicability, compliance, or a legal presumption.
    ///
    /// `validate()` may accept a valid draft whose incomplete mappings still block output.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid catalogue data or when a valid profile is not eligible
    /// for technical dossier output.
    pub fn validate_for_technical_dossier(&self) -> Result<()> {
        self.validate()?;
        if !self.profile.dossier_output_allowed {
            return Err(invalid(
                "profile does not allow technical dossier output".into(),
            ));
        }
        for requirement in &self.requirement {
            if requirement.technical_mapping_status != "complete"
                || requirement.classification == EaaRequirementClassification::Unclassified
                || requirement.technical_mapping_references.is_empty()
                || requirement.existing_controls.is_empty()
                || requirement.method.trim().is_empty()
            {
                return Err(invalid(format!(
                    "requirement {} has no complete technical method",
                    requirement.id
                )));
            }
            if requirement.classification == EaaRequirementClassification::OutOfEngine
                && requirement
                    .limitations
                    .iter()
                    .all(|value| value.trim().is_empty())
            {
                return Err(invalid(format!(
                    "out-of-engine requirement {} must state its limit",
                    requirement.id
                )));
            }
        }
        if self.profile.dossier_information.annex_v.status != "complete"
            || self
                .profile
                .dossier_information
                .annex_v
                .required_content
                .is_empty()
        {
            return Err(invalid("Annex V dossier template is incomplete".into()));
        }
        if self.profile.conditional_mechanism.technical_mapping_status != "complete"
            || self
                .profile
                .conditional_mechanism
                .existing_controls
                .is_empty()
            || self.profile.conditional_mechanism.method.trim().is_empty()
        {
            return Err(invalid(
                "conditional functional-performance method is incomplete".into(),
            ));
        }
        Ok(())
    }
}

fn validate_control_references(
    requirement_id: &str,
    control_ids: &[String],
    controls: &std::collections::BTreeMap<&str, &EaaBusinessControl>,
) -> Result<()> {
    let mut unique = BTreeSet::new();
    for control_id in control_ids {
        if !unique.insert(control_id.as_str()) {
            return Err(invalid(format!(
                "duplicate business control reference {control_id} for {requirement_id}"
            )));
        }
        let Some(control) = controls.get(control_id.as_str()) else {
            return Err(invalid(format!(
                "requirement {requirement_id} references undeclared business control {control_id}"
            )));
        };
        if control.requirement_id != requirement_id {
            return Err(invalid(format!(
                "business control {control_id} belongs to {}, not {requirement_id}",
                control.requirement_id
            )));
        }
    }
    Ok(())
}

fn invalid(message: String) -> RgaaError {
    RgaaError::EaaProfile(message)
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::{EaaProfile, EaaRequirementClassification, EaaTechnicalCrosswalk};
    use crate::QualifiedId;

    fn eaa_id(value: &str) -> QualifiedId {
        QualifiedId::from_str(value).expect("test ID is valid")
    }

    fn crosswalk_mapping<'a>(
        profile: &'a EaaProfile,
        id: &str,
    ) -> &'a super::EaaCrosswalkRequirement {
        profile
            .technical_crosswalk
            .as_ref()
            .expect("crosswalk exists")
            .requirement
            .iter()
            .find(|mapping| mapping.id.to_string() == id)
            .unwrap_or_else(|| panic!("missing crosswalk row for {id}"))
    }

    fn complete_profile() -> EaaProfile {
        let mut profile = EaaProfile::embedded().expect("embedded EAA profile is valid");
        profile.profile.dossier_output_allowed = true;
        // Les références techniques doivent désigner une source déclarée : les sources
        // synthétiques citées plus bas le sont, sur le modèle d'une source réelle.
        for id in ["synthetic-vii-reference", "synthetic-technical-reference"] {
            let mut source = profile.sources[0].clone();
            source.id = id.into();
            profile.sources.push(source);
        }
        profile
            .profile
            .conditional_mechanism
            .technical_mapping_status = "complete".into();
        profile
            .profile
            .conditional_mechanism
            .technical_mapping_references = vec!["synthetic-vii-reference".into()];
        for requirement in &mut profile.requirement {
            requirement.technical_mapping_status = "complete".into();
            requirement.technical_mapping_references = vec!["synthetic-technical-reference".into()];
            if requirement.id.to_string() == "eaa:annex-i-iii-a" {
                requirement.classification = EaaRequirementClassification::OutOfEngine;
            } else if requirement.classification == EaaRequirementClassification::Unclassified {
                requirement.classification = EaaRequirementClassification::ManualReview;
            }
        }
        let crosswalk = profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists");
        crosswalk.crosswalk.status = "complete".into();
        for mapping in &mut crosswalk.requirement {
            mapping.mapping_status = "complete".into();
            if mapping.id.to_string() == "eaa:annex-i-iii-a" {
                mapping.rgaa_mapping_status = "not_applicable".into();
                mapping.rgaa_links.clear();
            } else {
                mapping.rgaa_mapping_status = "proven".into();
                mapping.rgaa_links = vec!["synthetic-rgaa-link".into()];
            }
        }
        profile
    }

    #[test]
    fn embedded_loads_checked_in_draft_profile_with_incomplete_crosswalk() {
        let profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");

        assert_eq!(profile.profile.id.to_string(), "eaa:ecommerce-consumer-v1");
        assert!(!profile.requirement.is_empty());
        assert!(!profile.sources.is_empty());
        assert!(profile
            .requirement
            .iter()
            .all(|requirement| requirement.technical_mapping_status == "incomplete"));
        assert_eq!(
            profile.profile.readiness,
            "blocked_incomplete_technical_mapping"
        );
        assert!(!profile.profile.dossier_output_allowed);
    }

    #[test]
    fn french_source_availability_respects_jurisdiction_and_effective_date() {
        let profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        let day_before = chrono::NaiveDate::from_ymd_opt(2025, 6, 27).unwrap();
        let effective_day = chrono::NaiveDate::from_ymd_opt(2025, 6, 28).unwrap();
        let decree = profile
            .sources
            .iter()
            .find(|source| source.id == "fr-decree-2023-931")
            .expect("French implementation decree is catalogued");

        assert!(profile.has_applicable_source("FR", effective_day));
        assert!(!decree.applies_in("FR", day_before));
        assert!(decree.applies_in("FR", effective_day));
        assert!(!profile.has_applicable_source("BE", effective_day));
    }

    #[test]
    fn embedded_profile_blocks_dossier_until_technical_mapping_is_complete() {
        let profile = EaaProfile::embedded().expect("draft profile remains loadable");
        assert!(profile.validate_for_technical_dossier().is_err());
        assert_eq!(
            profile.profile.conformity_or_presumption_status,
            "not_assessed"
        );
        assert!(profile
            .requirement
            .iter()
            .any(|requirement| requirement.classification
                == EaaRequirementClassification::OutOfEngine));
        assert!(profile
            .requirement
            .iter()
            .all(|requirement| !requirement.existing_controls.is_empty()));
        assert_eq!(
            profile
                .requirement
                .iter()
                .find(|requirement| requirement.id.to_string() == "eaa:annex-i-iii-b")
                .expect("Annex I III(b) is in the profile")
                .existing_controls
                .len(),
            8,
            "the general control and each point (i) to (vii) have a registered procedure"
        );
    }

    #[test]
    fn integrity_validation_rejects_undeclared_or_misassigned_business_controls() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA profile is valid");
        profile.requirement[0].existing_controls[0] = "UNKNOWN-CONTROL".into();
        assert!(profile
            .validate()
            .expect_err("unknown control reference must fail")
            .to_string()
            .contains("undeclared business control"));

        let mut profile = EaaProfile::embedded().expect("embedded EAA profile is valid");
        profile.business_controls[0].requirement_id = "eaa:annex-i-iii-b".into();
        assert!(profile
            .validate()
            .expect_err("a control cannot be borrowed by another requirement")
            .to_string()
            .contains("belongs to"));
    }

    #[test]
    fn integrity_validation_rejects_unlinked_registered_control() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA profile is valid");
        let mut orphan = profile.business_controls[0].clone();
        orphan.id = "EAA-C-ORPHAN".into();
        profile.business_controls.push(orphan);
        assert!(profile
            .validate()
            .expect_err("every registered control must be linked")
            .to_string()
            .contains("no matching profile link"));
    }

    #[test]
    fn complete_crosswalk_requires_clause_coverage_for_each_row() {
        let mut profile = complete_profile();
        let mapping = profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement
            .iter_mut()
            .find(|mapping| mapping.id.to_string() == "eaa:annex-i-iii-b")
            .expect("III(b) mapping exists");
        mapping
            .en_clauses_by_row
            .retain(|row| row.row != "3 (b)(ii)");
        mapping
            .en_clause_scope_by_row
            .retain(|scope| scope.row != "3 (b)(ii)");
        assert!(profile
            .validate()
            .expect_err("all declared Annex ZB rows need clause coverage")
            .to_string()
            .contains("omits an Annex ZB row"));
    }

    #[test]
    fn validation_rejects_unverified_legal_pages_and_missing_per_row_scope() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA profile is valid");
        profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement[0]
            .legal_pdf_pages = "OJ L 151, p. 999".into();
        assert!(profile
            .validate()
            .expect_err("an invented OJ page must fail")
            .to_string()
            .contains("inconsistent legal OJ page pinpoint"));

        let mut profile = EaaProfile::embedded().expect("embedded EAA profile is valid");
        let mapping = &mut profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement[1];
        mapping.en_clause_scope_by_row.clear();
        mapping.en_clause_scope = Some("Global scope alone cannot replace row scopes.".into());
        assert!(profile
            .validate()
            .expect_err("each multi-row clause mapping needs its own scope")
            .to_string()
            .contains("missing conditional scope for an Annex ZB row"));
    }

    #[test]
    fn technical_dossier_validation_rejects_requirements_without_registered_controls() {
        let mut profile = complete_profile();
        let id = profile.requirement[0].id.clone();
        profile.requirement[0].existing_controls.clear();
        profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement
            .iter_mut()
            .find(|mapping| mapping.id == id)
            .expect("crosswalk row exists")
            .eaa_control_ids
            .clear();
        profile
            .business_controls
            .retain(|control| control.requirement_id != id.to_string());
        assert!(profile
            .validate_for_technical_dossier()
            .expect_err("control-less mapping must remain incomplete")
            .to_string()
            .contains("no complete technical method"));
    }

    #[test]
    fn technical_dossier_validation_honors_profile_output_flag() {
        let mut profile = complete_profile();
        profile.profile.dossier_output_allowed = false;
        assert!(profile
            .validate_for_technical_dossier()
            .expect_err("disabled output flag blocks a complete catalogue")
            .to_string()
            .contains("profile does not allow technical dossier output"));
    }

    #[test]
    fn integrity_validation_rejects_duplicate_qualified_id() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile.requirement[0].id = profile.profile.id.clone();

        assert!(profile.validate().is_err());
    }

    #[test]
    fn integrity_validation_rejects_wrong_referential_prefix() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile.profile.id = eaa_id("rgaa:2019-882");

        assert!(profile.validate().is_err());
    }

    #[test]
    fn integrity_validation_rejects_omitted_requirement_selection() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile.profile.selection.requirement_ids.pop();

        assert!(profile.validate().is_err());
    }

    #[test]
    fn integrity_validation_rejects_duplicated_requirement_selection() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        let selected_id = profile.profile.selection.requirement_ids[0].clone();
        profile.profile.selection.requirement_ids.push(selected_id);

        assert!(profile.validate().is_err());
    }

    #[test]
    fn integrity_validation_rejects_unknown_source_reference() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile.requirement[0].legal_source = "unknown-source".to_owned();

        assert!(profile.validate().is_err());
    }

    #[test]
    fn embedded_crosswalk_matches_verified_annex_zb_clause_lists_and_pinpoints() {
        let profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        let crosswalk = profile
            .technical_crosswalk
            .as_ref()
            .expect("crosswalk exists");
        assert_eq!(crosswalk.requirement.len(), 7);
        assert_eq!(crosswalk.crosswalk.version, "1.0.0");

        let expected_pages = [
            (
                "eaa:annex-i-iii-a",
                "OJ L 151, p. 102",
                Some(267),
                None::<&str>,
            ),
            (
                "eaa:annex-i-iii-b",
                "OJ L 151, pp. 102-103",
                None,
                Some("267-268"),
            ),
            ("eaa:annex-i-iii-c", "OJ L 151, p. 103", Some(269), None),
            ("eaa:annex-i-iii-d", "OJ L 151, p. 103", Some(269), None),
            ("eaa:annex-i-iv-g-i", "OJ L 151, p. 104", Some(273), None),
            ("eaa:annex-i-iv-g-ii", "OJ L 151, p. 104", Some(273), None),
            ("eaa:annex-i-iv-g-iii", "OJ L 151, p. 104", Some(273), None),
        ];
        for (id, legal_pages, single_page, page_span) in expected_pages {
            let mapping = crosswalk_mapping(&profile, id);
            assert_eq!(mapping.legal_pdf_pages, legal_pages, "{id} OJ pages");
            assert_eq!(mapping.annex_zb_pdf_page, single_page, "{id} printed page");
            assert_eq!(
                mapping.annex_zb_pdf_pages.as_deref(),
                page_span,
                "{id} printed page span"
            );
            assert_eq!(mapping.legal_source, "eu-eaa-2019-882", "{id} legal source");
        }

        let iii_a = crosswalk_mapping(&profile, "eaa:annex-i-iii-a");
        assert_eq!(iii_a.annex_zb_table, "ZB.4");
        assert_eq!(iii_a.annex_zb_row.as_deref(), Some("1 (a)"));
        assert!(iii_a.en_clauses.is_empty());

        let iii_b = crosswalk_mapping(&profile, "eaa:annex-i-iii-b");
        assert_eq!(iii_b.annex_zb_table, "ZB.4");
        assert_eq!(iii_b.annex_zb_rows.len(), 7);
        let expected_b_clauses = [
            (
                "2 (b)(i)",
                vec![
                    "4.2", "5.1", "5.2", "5.3", "5.4", "5.5", "5.6", "6", "7", "9.1", "10.1",
                    "11.1", "12.3", "13.1",
                ],
            ),
            ("3 (b)(ii)", vec!["4.2.10", "9.3", "10.3", "11.3", "12.3"]),
            (
                "4 (b)(iii)",
                vec![
                    "4.2.1", "4.2.2", "4.2.3", "4.2.4", "4.2.5", "5.1.3", "5.1.4", "5.1.5", "5.4",
                    "6", "7", "9.1", "10.1", "11.1", "12.3", "13.1",
                ],
            ),
            (
                "5 (b)(iv)",
                vec![
                    "4.2.1",
                    "4.2.2",
                    "4.2.3",
                    "4.2.4",
                    "4.2.5",
                    "5.4",
                    "5.10",
                    "9.1.1",
                    "10.1,1. (as printed; ambiguous)",
                    "11.1.1",
                    "11.5.2.10",
                ],
            ),
            (
                "6 (b)(v)",
                vec![
                    "4.2.2",
                    "9.1.4.3",
                    "10.1.4.3",
                    "11.1.4.3",
                    "9.1.4.4",
                    "10.1.4.4",
                    "11.1.4.4",
                    "9.1.4.12",
                    "10.1.4.12",
                    "11.1.4.12",
                    "11.5.2.10",
                    "9.7",
                    "10.7",
                    "11.7",
                ],
            ),
            (
                "7 (b)(vi)",
                vec![
                    "4.2.1", "4.2.2", "4.2.3", "4.2.4", "4.2.5", "5.1.3", "5.1.5", "5.10", "9.1",
                    "10.1", "11.1", "9.2", "10.2", "11.2", "9.1.4.1", "10.1.4.1", "11.1.4.1",
                    "9.1.4.3", "10.1.4.3", "11.1.4.3", "9.1.4.5", "10.1.4.5", "11.1.4.5",
                ],
            ),
            ("8 (b)(vii)", vec!["4.2", "12.2"]),
        ];
        for (row, expected) in expected_b_clauses {
            let actual = iii_b
                .en_clauses_by_row
                .iter()
                .find(|entry| entry.row == row)
                .unwrap_or_else(|| panic!("missing ZB.4 row {row}"));
            assert_eq!(actual.clauses, expected, "ZB.4 row {row}");
        }

        let expected_single_clauses = [
            ("eaa:annex-i-iii-c", "ZB.4", "9 (c)", vec!["4.2", "9", "11"]),
            (
                "eaa:annex-i-iii-d",
                "ZB.4",
                "10 (d)",
                vec!["4.2", "11.5.2", "12.3", "13.1"],
            ),
            (
                "eaa:annex-i-iv-g-i",
                "ZB.5",
                "10 (g)(i)",
                vec!["4.2", "5.4", "12.1", "12.2", "12.3"],
            ),
            (
                "eaa:annex-i-iv-g-ii",
                "ZB.5",
                "11 (g)(ii)",
                vec!["4.2", "5", "9", "10", "11"],
            ),
            (
                "eaa:annex-i-iv-g-iii",
                "ZB.5",
                "12 (g)(iii)",
                vec!["4.2", "5", "5.2", "9", "10", "11"],
            ),
        ];
        for (id, table, row, clauses) in expected_single_clauses {
            let mapping = crosswalk_mapping(&profile, id);
            assert_eq!(mapping.annex_zb_table, table, "{id} ZB table");
            assert_eq!(mapping.annex_zb_row.as_deref(), Some(row), "{id} ZB row");
            assert_eq!(mapping.en_clauses, clauses, "{id} EN clauses");
            assert!(
                mapping.en_clauses_by_row.is_empty(),
                "{id} single-row layout"
            );
        }
        assert_eq!(
            crosswalk_mapping(&profile, "eaa:annex-i-iv-g-ii").en_clause_emphasis,
            vec!["5.1"]
        );
        assert_eq!(
            crosswalk_mapping(&profile, "eaa:annex-i-iv-g-iii").en_clause_emphasis,
            vec!["4.2.12", "5.1"]
        );
    }

    #[test]
    fn embedded_crosswalk_keeps_all_seven_gates_blocked_and_rgaa_unproved() {
        let profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        let crosswalk = profile
            .technical_crosswalk
            .as_ref()
            .expect("crosswalk exists");
        assert_eq!(crosswalk.crosswalk.status, "draft_incomplete");
        assert_eq!(crosswalk.crosswalk.legal_effect, "not_assessed");
        assert!(!crosswalk.crosswalk.conformity_or_presumption_claimed);
        assert_eq!(crosswalk.source.len(), 2);
        assert_eq!(
            profile.profile.readiness,
            "blocked_incomplete_technical_mapping"
        );
        assert!(!profile.profile.dossier_output_allowed);
        assert_eq!(
            profile.profile.conformity_or_presumption_status,
            "not_assessed"
        );
        assert!(profile
            .validate_for_technical_dossier()
            .expect_err("draft must stay blocked")
            .to_string()
            .contains("does not allow technical dossier output"));

        for requirement in &profile.requirement {
            let id = requirement.id.to_string();
            let mapping = crosswalk_mapping(&profile, &id);
            assert_eq!(mapping.mapping_status, "incomplete", "{id} mapping status");
            assert_eq!(mapping.rgaa_mapping_status, "unproved", "{id} RGAA status");
            assert!(mapping.rgaa_links.is_empty(), "{id} has no RGAA links");
            assert!(!mapping.mapping_limits.is_empty(), "{id} mapping limits");
            assert!(
                !mapping.rgaa_mapping_limit.trim().is_empty(),
                "{id} RGAA mapping limit"
            );
        }
        let en_source = profile
            .sources
            .iter()
            .find(|source| source.id == "en-301-549-v4-1-1")
            .expect("EN V4.1.1 is catalogued");
        assert_eq!(en_source.presumption_claimed, Some(false));
        assert_eq!(
            en_source.mapping_status.as_deref(),
            Some("reference_for_manual_or_assisted_review")
        );
    }

    #[test]
    fn embedded_crosswalk_records_conditional_scope_and_standard_anomalies() {
        let profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");

        let iii_a = crosswalk_mapping(&profile, "eaa:annex-i-iii-a");
        let scope = iii_a.en_clause_scope.as_deref().expect("III(a) scope");
        assert!(scope.contains("Tables ZB.1, ZB.2 and ZB.3"));
        assert!(scope.contains("other standards harmonised"));

        let iii_b = crosswalk_mapping(&profile, "eaa:annex-i-iii-b");
        assert!(iii_b.en_clause_scope.is_some());
        assert_eq!(iii_b.en_clause_scope_by_row.len(), 7);
        assert!(iii_b
            .mapping_limits
            .iter()
            .any(|limit| limit.contains("10.1,1.")));

        let iii_c = crosswalk_mapping(&profile, "eaa:annex-i-iii-c");
        let scope = iii_c.en_clause_scope.as_deref().expect("III(c) scope");
        assert!(scope.contains("WCAG 2.2"));
        assert!(scope.contains("mobile applications"));
        assert!(scope.contains("does not cite clause 10"));

        let iii_d = crosswalk_mapping(&profile, "eaa:annex-i-iii-d");
        assert!(iii_d
            .en_clause_scope
            .as_deref()
            .expect("III(d) scope")
            .contains("only where support services"));

        let g_i = crosswalk_mapping(&profile, "eaa:annex-i-iv-g-i");
        assert!(g_i
            .en_clause_scope
            .as_deref()
            .expect("IV(g)(i) scope")
            .contains("responsible economic operator"));

        let g_ii = crosswalk_mapping(&profile, "eaa:annex-i-iv-g-ii");
        assert!(g_ii
            .en_clause_scope
            .as_deref()
            .expect("IV(g)(ii) scope")
            .contains("closed functionality"));
        assert!(g_ii
            .mapping_limits
            .iter()
            .any(|limit| limit.contains("instead of as a product")));

        let g_iii = crosswalk_mapping(&profile, "eaa:annex-i-iv-g-iii");
        assert!(g_iii
            .mapping_limits
            .iter()
            .any(|limit| limit.contains("4.2.12") && limit.contains("4.2.11")));
        assert!(g_iii
            .en_clause_scope
            .as_deref()
            .expect("IV(g)(iii) scope")
            .contains("4.2.12"));
    }

    #[test]
    fn embedded_crosswalk_links_registered_business_controls_to_each_requirement() {
        let profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        let controls: std::collections::BTreeMap<_, _> = profile
            .business_controls
            .iter()
            .map(|control| (control.id.as_str(), control))
            .collect();
        assert_eq!(profile.business_controls.len(), 16);

        for requirement in &profile.requirement {
            let id = requirement.id.to_string();
            let mapping = crosswalk_mapping(&profile, &id);
            assert_eq!(
                mapping.eaa_control_ids, requirement.existing_controls,
                "{id}"
            );
            assert!(!mapping.eaa_control_ids.is_empty(), "{id} has controls");
            for control_id in &mapping.eaa_control_ids {
                let control = controls
                    .get(control_id.as_str())
                    .unwrap_or_else(|| panic!("{control_id} is not registered"));
                assert_eq!(control.requirement_id, id, "{control_id} assignment");
                assert!(
                    !control.evidence_expected.is_empty(),
                    "{control_id} evidence"
                );
            }
        }
        assert_eq!(
            crosswalk_mapping(&profile, "eaa:annex-i-iii-b")
                .eaa_control_ids
                .len(),
            8
        );
    }

    #[test]
    fn validation_rejects_unproved_rgaa_mapping_with_links_or_proven_mapping_without_links() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement[0]
            .rgaa_links
            .push("rgaa:unvalidated".into());
        assert!(profile
            .validate()
            .expect_err("unproved links must fail")
            .to_string()
            .contains("inconsistent with its RGAA mapping status"));

        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement[0]
            .rgaa_mapping_status = "proven".into();
        assert!(profile
            .validate()
            .expect_err("proven without links must fail")
            .to_string()
            .contains("inconsistent with its RGAA mapping status"));
    }

    #[test]
    fn validation_rejects_missing_conditional_scope_and_ambiguous_row_layout() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement[0]
            .en_clause_scope = None;
        assert!(profile
            .validate()
            .expect_err("conditional scope is mandatory")
            .to_string()
            .contains("no conditional EN clause scope"));

        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement[0]
            .annex_zb_rows
            .push("2 (b)(i)".into());
        assert!(profile
            .validate()
            .expect_err("single and multi-row layout cannot be mixed")
            .to_string()
            .contains("ambiguous Annex ZB rows"));
    }

    #[test]
    fn validation_rejects_scope_row_without_matching_clause_row() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement[1]
            .en_clauses_by_row
            .retain(|row| row.row != "3 (b)(ii)");
        assert!(profile
            .validate()
            .expect_err("a conditional scope cannot reference a row without EN clauses")
            .to_string()
            .contains("scope rows without one matching clause row"));
    }

    #[test]
    fn validation_rejects_mismatched_zb_table_or_out_of_range_printed_page() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement[2]
            .annex_zb_table = "ZB.5".into();
        assert!(profile
            .validate()
            .expect_err("Section III(c) must map to ZB.4")
            .to_string()
            .contains("inconsistent legal pinpoint or OJ pages"));

        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement[0]
            .annex_zb_pdf_page = Some(273);
        assert!(profile
            .validate()
            .expect_err("ZB.4 row 1 is printed on page 267")
            .to_string()
            .contains("Annex ZB pages outside its pinned standard"));
    }

    #[test]
    fn validation_rejects_duplicate_emphasis_and_unknown_crosswalk_keys() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement[5]
            .en_clause_emphasis
            .push("5.1".into());
        assert!(profile
            .validate()
            .expect_err("duplicate emphasis must fail")
            .to_string()
            .contains("repeats an emphasized EN clause"));

        let mut tampered = String::new();
        let original = include_str!("../data/eaa-2019-882/crosswalk-v1.toml");
        let mut found_header = false;
        for line in original.lines() {
            if line.starts_with("[crosswalk]") && !found_header {
                tampered.push_str("[crosswalk]\nunknown_field = \"x\"\n");
                found_header = true;
            } else {
                tampered.push_str(line);
                tampered.push('\n');
            }
        }
        assert!(toml::from_str::<EaaTechnicalCrosswalk>(&tampered).is_err());
    }

    #[test]
    fn complete_mapping_gate_cannot_be_bypassed_by_status_change_alone() {
        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile.requirement[0].technical_mapping_status = "complete".into();
        profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement[0]
            .mapping_status = "complete".into();
        assert!(profile
            .validate()
            .expect_err("unproved RGAA blocks completion")
            .to_string()
            .contains("claims completion without proven RGAA links"));

        let mut profile = complete_profile();
        for mapping in &mut profile
            .technical_crosswalk
            .as_mut()
            .expect("crosswalk exists")
            .requirement
        {
            if mapping.id.to_string() != "eaa:annex-i-iii-a" {
                mapping.rgaa_links.clear();
            }
        }
        assert!(profile
            .validate()
            .expect_err("proven status with empty links blocks completion")
            .to_string()
            .contains("inconsistent with its RGAA mapping status"));

        let mut profile = EaaProfile::embedded().expect("embedded EAA TOML is valid");
        profile.profile.dossier_output_allowed = true;
        assert!(profile
            .validate()
            .expect_err("dossier export cannot be enabled on an incomplete crosswalk")
            .to_string()
            .contains("profile allows dossier output while the technical crosswalk is incomplete"));
    }
}
