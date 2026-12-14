//! Read-only MCP access to the embedded draft EAA profile.

use rgaa_core::{EaaProfile, QualifiedId};
use schemars::JsonSchema;
use serde::Deserialize;
use std::str::FromStr;

use crate::server::McpFailure;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetEaaRequirementInput {
    /// Qualified ID from the embedded EAA profile, for example `eaa:annex-i-iii-c`.
    pub requirement_id: String,
}

pub(crate) fn get_eaa_profile() -> Result<serde_json::Value, McpFailure> {
    let profile = EaaProfile::embedded().map_err(|error| {
        McpFailure::execution(format!("embedded EAA profile unavailable: {error}"))
    })?;
    let mut value = serde_json::to_value(&profile).map_err(|error| {
        McpFailure::execution(format!("EAA profile serialization failed: {error}"))
    })?;
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "sources".into(),
            serde_json::to_value(&profile.sources).map_err(|error| {
                McpFailure::execution(format!("EAA sources serialization failed: {error}"))
            })?,
        );
    }
    Ok(value)
}

pub(crate) fn get_eaa_requirement(
    input: GetEaaRequirementInput,
) -> Result<serde_json::Value, McpFailure> {
    let id = QualifiedId::from_str(&input.requirement_id)
        .map_err(|error| McpFailure::invalid(format!("invalid EAA requirement ID: {error}")))?;
    if id.referential() != "eaa" {
        return Err(McpFailure::invalid(
            "requirement_id must use the eaa: prefix",
        ));
    }

    let profile = EaaProfile::embedded().map_err(|error| {
        McpFailure::execution(format!("embedded EAA profile unavailable: {error}"))
    })?;
    let requirement = profile
        .requirement
        .iter()
        .find(|requirement| requirement.id == id)
        .ok_or_else(|| McpFailure::invalid(format!("unknown EAA requirement: {id}")))?;
    let controls: Vec<_> = profile
        .business_controls
        .iter()
        .filter(|control| control.requirement_id == id.to_string())
        .collect();
    let crosswalk = profile
        .technical_crosswalk
        .as_ref()
        .and_then(|crosswalk| crosswalk.requirement.iter().find(|item| item.id == id));

    Ok(serde_json::json!({
        "profile_id": profile.profile.id,
        "profile_version": profile.profile.version,
        "profile_status": profile.profile.status,
        "conformity_or_presumption_status": profile.profile.conformity_or_presumption_status,
        "requirement": requirement,
        "business_controls": controls,
        "technical_crosswalk": crosswalk,
    }))
}
