//! Versioned, domain-neutral context for a Holo audit run.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// Schema version for newly-created global audit runs.
pub const AUDIT_RUN_SCHEMA_VERSION: u16 = 1;

/// Shared source that started or supplied an audit run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AuditRunSource {
    Url,
    Import,
    Schedule,
    Api,
}

/// Lifecycle of a run, independent of any domain verdict.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AuditRunLifecycle {
    Queued,
    Running,
    Completed,
    Failed,
}

/// Domain observation or reusable evidence reference with its own fingerprint.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditRunRecord {
    pub domain: String,
    /// Emitting tool (for example, `"chrome"`), distinct from the run trigger [`AuditRunSource`].
    pub source: String,
    pub completeness: String,
    pub provenance: String,
    pub canonical_hash: String,
    #[serde(
        default,
        deserialize_with = "deserialize_payload",
        skip_serializing_if = "Option::is_none"
    )]
    pub payload: Option<Value>,
}

fn deserialize_payload<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

/// Account and asset scoped envelope shared by all Holo audit domains.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditRun {
    pub schema_version: u16,
    pub run_id: String,
    pub organization_id: String,
    pub account_id: String,
    pub asset_id: String,
    pub source: AuditRunSource,
    pub created_at: String,
    pub updated_at: String,
    pub lifecycle: AuditRunLifecycle,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captures: Vec<AuditRunRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observations: Vec<AuditRunRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence_bundles: Vec<AuditRunRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_decisions: Vec<AuditRunRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remediation_references: Vec<AuditRunRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_fingerprint: Option<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AuditRunError {
    #[error("audit run account or asset binding does not match")]
    ForeignBinding,
    #[error("unsupported audit run schema version: {0}")]
    UnsupportedSchemaVersion(u16),
}

impl AuditRun {
    /// Rejects runs whose schema version differs from the supported one.
    pub fn validate_schema(&self) -> Result<(), AuditRunError> {
        if self.schema_version != AUDIT_RUN_SCHEMA_VERSION {
            return Err(AuditRunError::UnsupportedSchemaVersion(self.schema_version));
        }
        Ok(())
    }

    /// Rejects a run or handoff whose account or asset differs from the run binding.
    pub fn validate_binding(
        &self,
        organization_id: &str,
        account_id: &str,
        asset_id: &str,
    ) -> Result<(), AuditRunError> {
        if self.organization_id != organization_id
            || self.account_id != account_id
            || self.asset_id != asset_id
        {
            return Err(AuditRunError::ForeignBinding);
        }
        Ok(())
    }

    /// Returns stable JSON with recursively sorted object keys for replay and hashing.
    #[must_use]
    pub fn canonical_json(&self) -> String {
        let value = serde_json::to_value(self).expect("AuditRun is serializable");
        serde_json::to_string(&crate::domain_observation::canonical_value(value))
            .expect("JSON value is serializable")
    }
}
