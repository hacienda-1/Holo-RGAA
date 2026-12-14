//! SkillEvaluator Harness - orchestrates evaluation harness for skills

use crate::catalog::PluginCatalog;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Configuration for SkillEvaluator runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluationConfig {
    /// SkillEvaluator version to use (pinned)
    pub skill_evaluator_version: String,
    /// Path to SkillEvaluator installation or venv
    pub skill_evaluator_path: Option<PathBuf>,
    /// Python interpreter to use
    pub python_path: Option<PathBuf>,
    /// Skill plugins directory to evaluate
    pub skills_dir: PathBuf,
    /// Output directory for evaluation results
    pub output_dir: PathBuf,
    /// Whether to run Tier 1 (static checks)
    pub run_tier1: bool,
    /// Whether to run Tier 2 (catalog overlap)
    pub run_tier2: bool,
    /// Whether to run Tier 3 (sandbox)
    pub run_tier3: bool,
    /// Tier 1 quality threshold (0-100)
    pub tier1_quality_threshold: u8,
    /// Tier 2 overlap threshold
    pub tier2_overlap_threshold: f32,
    /// Tier 3 timeout in seconds
    pub tier3_timeout_secs: u64,
    /// Tier 3 MCP servers configuration
    pub mcp_servers_toml: Option<PathBuf>,
    /// Model provider for Tier 3
    pub model_provider: Option<String>,
    /// Model API key (env var name)
    pub model_api_key_env: Option<String>,
    /// Dry run mode
    pub dry_run: bool,
    /// Fail CI on Tier 1 failures
    pub fail_on_tier1: bool,
    /// Timeout for evaluation in seconds
    pub timeout_seconds: u64,
}

impl Default for EvaluationConfig {
    fn default() -> Self {
        Self {
            skill_evaluator_version: "1.4.0".to_string(),
            skill_evaluator_path: None,
            python_path: Some(PathBuf::from("python3")),
            skills_dir: PathBuf::from("rgaa-rs/plugins/rgaa-consultant/skills"),
            output_dir: PathBuf::from("evals/results"),
            run_tier1: true,
            run_tier2: true,
            run_tier3: false,
            tier1_quality_threshold: 70,
            tier2_overlap_threshold: 0.3,
            tier3_timeout_secs: 300,
            mcp_servers_toml: Some(PathBuf::from("evals/environment/mcp_servers.toml")),
            model_provider: None,
            model_api_key_env: None,
            dry_run: false,
            fail_on_tier1: true,
            timeout_seconds: 300,
        }
    }
}

/// SkillEvaluator harness for running evaluations
pub struct SkillEvaluatorHarness {
    config: EvaluationConfig,
    catalog: PluginCatalog,
}

impl SkillEvaluatorHarness {
    pub fn new(config: EvaluationConfig) -> Result<Self, anyhow::Error> {
        let catalog = PluginCatalog::load(&config.skills_dir)?;
        Ok(Self { config, catalog })
    }

    pub fn config(&self) -> &EvaluationConfig {
        &self.config
    }

    pub fn catalog(&self) -> &PluginCatalog {
        &self.catalog
    }

    /// Run Tier 1 evaluation
    pub async fn run_tier1(&self, skill_dir: &Path) -> Result<crate::Tier1Result, anyhow::Error> {
        crate::tier1::run_tier1(skill_dir).await
    }

    /// Run Tier 2 evaluation
    pub async fn run_tier2(
        &self,
        skill_dir: &Path,
        catalog_path: &Path,
    ) -> Result<crate::Tier2Result, anyhow::Error> {
        crate::tier2::run_tier2(skill_dir, catalog_path, self.config.tier2_overlap_threshold).await
    }

    /// Run Tier 3 evaluation
    pub async fn run_tier3(
        &self,
        skill_dir: &Path,
        mcp_path: Option<&Path>,
    ) -> Result<crate::Tier3Result, anyhow::Error> {
        crate::tier3::run_tier3(skill_dir, mcp_path).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = EvaluationConfig::default();
        assert_eq!(config.skill_evaluator_version, "1.4.0");
        assert!(config.run_tier1);
        assert!(!config.run_tier3);
    }
}
