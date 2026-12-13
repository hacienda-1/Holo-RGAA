//! Python runner for SkillEvaluator integration

use anyhow::{Context, Result};
use tokio::process::Command as TokioCommand;

/// Python module name of the installed SkillEvaluator package.
/// Every invocation must use this single source of truth.
pub const SKILL_EVALUATOR_MODULE: &str = "skillevaluator";

/// Python runner for executing SkillEvaluator
pub struct PythonRunner {
    python_path: std::path::PathBuf,
}

impl PythonRunner {
    /// Create a new Python runner
    pub async fn new(python_path: Option<std::path::PathBuf>) -> Result<Self, anyhow::Error> {
        let path = python_path.unwrap_or_else(|| std::path::PathBuf::from("python3"));

        // Verify Python is available
        let output = TokioCommand::new(&path)
            .arg("--version")
            .output()
            .await
            .context("Failed to execute python --version")?;

        if !output.status.success() {
            return Err(anyhow::anyhow!(
                "Python not found or failed: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }

        Ok(Self { python_path: path })
    }

    /// Run a Python script with arguments
    pub async fn run_script(&self, script: &str, args: &[&str]) -> Result<String, anyhow::Error> {
        let mut cmd = tokio::process::Command::new(&self.python_path);
        cmd.arg("-c");
        cmd.arg(script);
        cmd.args(args);

        let output = cmd
            .output()
            .await
            .context("Failed to execute Python script")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(anyhow::anyhow!("Python script failed: {}", stderr));
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    /// Run a Python file with arguments
    pub async fn run_file(
        &self,
        file: &std::path::Path,
        args: &[&str],
    ) -> Result<String, anyhow::Error> {
        let mut cmd = tokio::process::Command::new(&self.python_path);
        cmd.arg(file);
        cmd.args(args);

        let output = cmd
            .output()
            .await
            .context("Failed to execute Python file")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(anyhow::anyhow!("Python file failed: {}", stderr));
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    /// Run SkillEvaluator CLI with arguments
    pub async fn run_skill_evaluator(&self, args: &[&str]) -> Result<String, anyhow::Error> {
        let mut cmd = tokio::process::Command::new(&self.python_path);
        cmd.arg("-m").arg(SKILL_EVALUATOR_MODULE).args(args);

        let output = cmd.output().await.context("Failed to run SkillEvaluator")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(anyhow::anyhow!("SkillEvaluator failed: {}", stderr));
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    /// Check if SkillEvaluator is installed
    pub async fn check_installed(&self) -> Result<bool, anyhow::Error> {
        let output = tokio::process::Command::new(&self.python_path)
            .arg("-c")
            .arg("import skillevaluator; print('OK')")
            .output()
            .await;

        match output {
            Ok(output) => Ok(output.status.success()),
            Err(_) => Ok(false),
        }
    }

    /// Install SkillEvaluator via pip
    pub async fn install_skill_evaluator(
        &self,
        version: Option<&str>,
    ) -> Result<(), anyhow::Error> {
        let version_spec = version.unwrap_or("1.4.0");
        let mut cmd = tokio::process::Command::new(&self.python_path);
        cmd.arg("-m");
        cmd.arg("pip");
        cmd.arg("install");
        cmd.arg(format!("skillevaluator=={}", version_spec));

        let output = cmd
            .output()
            .await
            .context("Failed to install SkillEvaluator")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(anyhow::anyhow!(
                "Failed to install SkillEvaluator: {}",
                stderr
            ));
        }

        Ok(())
    }

    /// Run SkillEvaluator Tier 1 checks
    pub async fn run_tier1(&self, skill_dir: &std::path::Path) -> Result<String, anyhow::Error> {
        let script = r#"
import sys
sys.path.insert(0, '.')
from skillevaluator import Tier1Evaluator

import json
import sys

skill_dir = sys.argv[1]
evaluator = Tier1Evaluator()
result = evaluator.evaluate(skill_dir)
print(json.dumps(result.to_dict()))
"#;

        let output = self
            .run_script(script, &[&skill_dir.to_string_lossy()])
            .await?;
        Ok(output)
    }

    pub async fn run_tier2(
        &self,
        _catalog_path: &std::path::Path,
        _skill_id: &str,
        _threshold: f32,
    ) -> Result<String, anyhow::Error> {
        // Returning an empty string used to look like a successful evaluation.
        // Fail explicitly until the Python-side overlap analysis exists.
        Err(anyhow::anyhow!(
            "Python SkillEvaluator Tier 2 overlap analysis is not implemented"
        ))
    }

    pub async fn run_tier3(
        &self,
        _skill_dir: &std::path::Path,
        _mcp_servers_toml: Option<&std::path::Path>,
        _timeout_secs: u64,
    ) -> Result<String, anyhow::Error> {
        Err(anyhow::anyhow!(
            "Python SkillEvaluator Tier 3 sandbox evaluation is not implemented"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_python_runner_creation() {
        let runner = PythonRunner::new(Some(std::path::PathBuf::from("python3"))).await;
        assert!(runner.is_ok());
    }
}
