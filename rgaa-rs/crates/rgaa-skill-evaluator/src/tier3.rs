//! Tier 3: Sandbox evaluation with MCP servers (SkillEvaluator Tier 3).
//!
//! Runs live evaluation with MCP servers and model provider to measure
// skill contribution score by comparing with/without the skill.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::process::Stdio;
use tokio::process::Command as TokioCommand;
use tokio::time::Duration;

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

    // Start MCP servers
    let mut server_handles = Vec::new();
    for (name, config) in servers {
        let handle = start_mcp_server(name, config).await?;
        server_handles.push((name.clone(), handle));
    }

    // Wait a moment for servers to start
    tokio::time::sleep(Duration::from_secs(2)).await;

    // Check server health
    let mut all_healthy = true;
    for (name, handle) in &mut server_handles {
        if !check_server_health(name, handle).await {
            all_healthy = false;
        }
    }

    if !all_healthy {
        // Terminate servers
        for (_, mut handle) in server_handles {
            let _ = handle.kill().await;
        }
        return Ok(Tier3Result {
            status: SandboxStatus::Error,
            quality_score: None,
            coverage_delta: None,
            latency_ms: None,
            mcp_servers_healthy: Some(false),
            task_results: Vec::new(),
            error: Some("One or more MCP servers failed health check".to_string()),
        });
    }

    // Run evaluation tasks using SkillEvaluator Python package
    let task_results = run_evaluation_tasks(skill_dir).await?;

    // Calculate quality score delta
    let quality_score = calculate_quality_delta(&task_results);
    let coverage_delta = calculate_coverage_delta(&task_results);

    // Terminate servers
    for (_, mut handle) in server_handles {
        let _ = handle.kill().await;
    }

    Ok(Tier3Result {
        status: SandboxStatus::Completed,
        quality_score,
        coverage_delta,
        latency_ms: None,
        mcp_servers_healthy: Some(true),
        task_results,
        error: None,
    })
}

async fn start_mcp_server(
    name: &str,
    config: &toml::Value,
) -> Result<tokio::process::Child, anyhow::Error> {
    let command = config
        .get("command")
        .and_then(|v| v.as_str())
        .context("MCP server missing command")?;
    let args = config
        .get("args")
        .and_then(|v| v.as_array())
        .context("MCP server missing args")?
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>();
    let env = config.get("env").and_then(|v| v.as_table());

    let mut cmd = TokioCommand::new(command);
    cmd.args(&args);

    if let Some(env_vars) = env {
        for (key, value) in env_vars {
            if let Some(val) = value.as_str() {
                cmd.env(key, val);
            }
        }
    }

    // Undrained pipes can fill up and block the child forever. We only need a
    // liveness check, so discard the output. `kill_on_drop` makes sure an
    // earlier server is terminated when a later `start_mcp_server` fails and
    // `?` unwinds through `run_tier3`.
    cmd.stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("Failed to start MCP server: {}", name))
}

async fn check_server_health(name: &str, handle: &mut tokio::process::Child) -> bool {
    // Simple check: if process is still running, assume healthy
    // In a real implementation, this would make an actual health check request
    match handle.try_wait() {
        Ok(None) => true, // Still running
        Ok(Some(status)) => {
            tracing::warn!(server = name, %status, "MCP server exited during health check");
            false
        }
        Err(e) => {
            tracing::warn!(server = name, error = %e, "MCP server health check failed");
            false
        }
    }
}

async fn run_evaluation_tasks(
    skill_dir: &std::path::Path,
) -> Result<Vec<TaskResult>, anyhow::Error> {
    // The real SkillEvaluator Python runner is not wired up yet. Emitting
    // plausible-looking scores here would let a skill pass a CI gate on
    // fabricated data, so fail explicitly until a runner is available.
    Err(anyhow::anyhow!(
        "Tier 3 sandbox evaluation is not implemented for {} (no SkillEvaluator runner configured)",
        skill_dir.display()
    ))
}

fn calculate_quality_delta(tasks: &[TaskResult]) -> Option<f32> {
    let with_scores: Vec<f32> = tasks.iter().filter_map(|t| t.quality_with).collect();
    let without_scores: Vec<f32> = tasks.iter().filter_map(|t| t.quality_without).collect();

    if with_scores.is_empty() || without_scores.is_empty() {
        return None;
    }

    let avg_with = with_scores.iter().sum::<f32>() / with_scores.len() as f32;
    let avg_without = without_scores.iter().sum::<f32>() / without_scores.len() as f32;

    Some(avg_with - avg_without)
}

fn calculate_coverage_delta(tasks: &[TaskResult]) -> Option<f32> {
    let with_count = tasks.iter().filter(|t| t.with_skill).count();
    let without_count = tasks.iter().filter(|t| t.without_skill).count();

    if with_count == 0 && without_count == 0 {
        return None;
    }

    let total = with_count.max(without_count) as f32;
    Some(with_count as f32 / total - without_count as f32 / total)
}
