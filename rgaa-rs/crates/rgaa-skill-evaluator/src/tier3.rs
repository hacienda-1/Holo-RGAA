//! Tier 3: Sandbox evaluation with MCP servers (SkillEvaluator Tier 3).
//!
//! Runs live evaluation with MCP servers and model provider to measure
// skill contribution score by comparing with/without the skill.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Tier 3 evaluation result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tier3Result {
    /// Sandbox evaluation status
    pub status: SandboxStatus,
    /// Quality score delta (with skill vs without)
    pub quality_score: Option<f32>,
    /// Coverage delta (with skill vs without)
    pub coverage_delta: Option<f32>,
    /// Average latency per request
    pub latency_ms: Option<u64>,
    /// MCP servers health check
    pub mcp_servers_healthy: Option<bool>,
    /// Detailed results per task
    pub task_results: Vec<TaskResult>,
    /// Error message if failed
    pub error: Option<String>,
}

/// Sandbox evaluation status
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxStatus {
    /// Evaluation completed successfully
    Completed,
    /// Skill improves quality/coverage
    Passed,
    /// Skill does not improve or degrades
    Failed,
    /// Evaluation skipped (dry run)
    Skipped,
    /// Evaluation failed due to error
    Error,
}

/// Individual task result in Tier 3
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskResult {
    pub task_id: String,
    pub task_name: String,
    pub with_skill: bool,
    pub without_skill: bool,
    pub skill_contribution: bool,
    pub quality_with: Option<f32>,
    pub quality_without: Option<f32>,
    pub latency_ms: Option<u64>,
    pub error: Option<String>,
}

/// Run Tier 3 evaluation (sandbox with MCP servers)
pub async fn run_tier3(
    skill_dir: &std::path::Path,
    mcp_servers_toml: Option<&std::path::Path>,
) -> Result<Tier3Result, anyhow::Error> {
    // Check if MCP servers config exists
    let mcp_toml = match mcp_servers_toml {
        Some(path) if path.exists() => path.to_path_buf(),
        _ => {
            return Ok(Tier3Result {
                status: SandboxStatus::Skipped,
                quality_score: None,
                coverage_delta: None,
                latency_ms: None,
                mcp_servers_healthy: None,
                task_results: Vec::new(),
                error: Some("No MCP servers configuration found".to_string()),
            });
        }
    };

    // Parse MCP servers configuration
    let mcp_config_str = std::fs::read_to_string(&mcp_toml)?;
    let mcp_config: toml::Value = toml::from_str(&mcp_config_str)?;

    // Extract MCP servers from config
    let servers = mcp_config
        .get("mcpServers")
        .and_then(|v| v.as_table())
        .context("Invalid MCP servers configuration")?;

    if servers.is_empty() {
        return Ok(Tier3Result {
            status: SandboxStatus::Skipped,
            quality_score: None,
            coverage_delta: None,
            latency_ms: None,
            mcp_servers_healthy: None,
            task_results: Vec::new(),
            error: Some("No MCP servers configured".to_string()),
        });
    }

    // No task runner is wired up, and there is no sandbox around the configured
    // commands (ADR 0006): fail before starting any of them.
    Err(anyhow::anyhow!(
        "Tier 3 sandbox evaluation is not implemented for {} (no MCP server started)",
        skill_dir.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn configured_server_is_never_started() {
        let dir = tempfile::tempdir().expect("tempdir");
        let marker = dir.path().join("started");
        let config = dir.path().join("mcp_servers.toml");
        std::fs::write(
            &config,
            format!("[mcpServers.x]\ncommand = \"touch\"\nargs = [{marker:?}]\n"),
        )
        .expect("config");
        assert!(run_tier3(dir.path(), Some(&config)).await.is_err());
        assert!(!marker.exists());
    }
}
