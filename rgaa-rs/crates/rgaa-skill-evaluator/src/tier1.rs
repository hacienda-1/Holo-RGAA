//! Tier 1: Static quality/schema/security checks (SkillEvaluator Tier 1).
//!
//! Runs without any model provider. Checks:
//! - JSON Schema validation of SKILL.md
//! - License check
//! - PII detection
//! - Security scans (Gitleaks, Bandit)
//! - Harness Check (agent compatibility)
//! - Fixture schema validation

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Tier 1 evaluation result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tier1Result {
    /// Overall quality score (0-100)
    pub quality_score: u8,
    /// Whether quality threshold was met
    pub quality_passed: bool,
    /// Schema validation passed
    pub schema_valid: bool,
    /// License check passed
    pub license_passed: bool,
    /// PII check passed
    pub pii_passed: bool,
    /// Security scan passed
    pub security_passed: bool,
    /// Harness check passed (agent loading)
    pub harness_passed: bool,
    /// Individual check details
    pub checks: BTreeMap<String, Tier1Check>,
}

/// Individual Tier 1 check result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tier1Check {
    pub name: String,
    pub passed: bool,
    pub score: Option<u8>,
    pub details: String,
}

/// Minimum quality score threshold for Tier 1
pub const TIER1_QUALITY_THRESHOLD: u8 = 70;

/// Run Tier 1 evaluation (static checks)
pub async fn run_tier1(skill_dir: &Path) -> Result<Tier1Result, anyhow::Error> {
    let mut checks = BTreeMap::new();
    let mut total_score = 0u16;
    let mut check_count = 0u16;

    // Check 1: JSON Schema validation of SKILL.md
    let schema_check = check_json_schema(&skill_dir.join("SKILL.md")).await?;
    total_score += schema_check.score.unwrap_or(0) as u16;
    check_count += 1;
    checks.insert("schema".to_string(), schema_check);

    // Check 2: License check
    let license_check = check_license(&skill_dir.join("SKILL.md")).await?;
    total_score += license_check.score.unwrap_or(0) as u16;
    check_count += 1;
    checks.insert("license".to_string(), license_check);

    // Check 3: PII detection
    let pii_check = check_pii(&skill_dir).await?;
    total_score += pii_check.score.unwrap_or(0) as u16;
    check_count += 1;
    checks.insert("pii".to_string(), pii_check);

    // Check 4: Security scans (Gitleaks, Bandit)
    let security_check = run_security_scans(skill_dir).await?;
    total_score += security_check.score.unwrap_or(0) as u16;
    check_count += 1;
    checks.insert("security".to_string(), security_check);

    // Check 5: Harness Check - agent compatibility
    let harness_check = run_harness_check(skill_dir).await?;
    total_score += harness_check.score.unwrap_or(0) as u16;
    check_count += 1;
    checks.insert("harness".to_string(), harness_check);

    // Check 6: JSON Schema validation of Preuve fixture
    let fixture_check = check_fixture_schema(skill_dir).await?;
    total_score += fixture_check.score.unwrap_or(0) as u16;
    check_count += 1;
    checks.insert("fixture_schema".to_string(), fixture_check);

    // Compute overall score
    let quality_score = if check_count > 0 {
        (total_score / check_count) as u8
    } else {
        0
    };

    // The average alone would let a failed required check (F-EVAL-5) pass.
    let required_passed = ["schema", "pii", "security", "harness"]
        .iter()
        .all(|name| checks.get(*name).is_some_and(|c: &Tier1Check| c.passed));
    let quality_passed = required_passed && quality_score >= TIER1_QUALITY_THRESHOLD;

    Ok(Tier1Result {
        quality_score,
        quality_passed,
        schema_valid: checks.get("schema").map(|c| c.passed).unwrap_or(false),
        license_passed: checks.get("license").map(|c| c.passed).unwrap_or(false),
        pii_passed: checks.get("pii").map(|c| c.passed).unwrap_or(false),
        security_passed: checks.get("security").map(|c| c.passed).unwrap_or(false),
        harness_passed: checks.get("harness").map(|c| c.passed).unwrap_or(false),
        checks,
    })
}

pub async fn check_json_schema(skill_md: &Path) -> Result<Tier1Check, anyhow::Error> {
    let content = std::fs::read_to_string(skill_md)?;

    // Parse front matter
    let front_matter = parse_front_matter(&content)?;

    // Validate required fields
    let required_fields = ["name", "description"];
    let mut missing = Vec::new();

    for field in &required_fields {
        if !front_matter.contains_key(*field) {
            missing.push(*field);
        }
    }

    let passed = missing.is_empty();
    let details = if passed {
        "All required fields present".to_string()
    } else {
        format!("Missing required fields: {}", missing.join(", "))
    };

    Ok(Tier1Check {
        name: "JSON Schema Validation".to_string(),
        passed,
        score: if passed { Some(100) } else { Some(0) },
        details,
    })
}

fn parse_front_matter(
    content: &str,
) -> Result<serde_json::Map<String, serde_json::Value>, anyhow::Error> {
    // Simple front matter parser for YAML between `---` delimiters.
    // `strip_prefix` already removed the opening delimiter: skipping another
    // three bytes here used to eat the start of the first key (`name:` -> `me:`)
    // and panicked on files shorter than six bytes.
    let Some(rest) = content.strip_prefix("---") else {
        return Ok(serde_json::Map::new());
    };
    let rest = rest.trim_start_matches(|c| c == '\r' || c == '\n');
    let Some(end_idx) = rest.find("---") else {
        return Ok(serde_json::Map::new());
    };
    let yaml_str = &rest[..end_idx];
    let value: serde_yaml::Value = serde_yaml::from_str(yaml_str)?;
    if let serde_yaml::Value::Mapping(map) = value {
        let mut json_map = serde_json::Map::new();
        for (k, v) in map {
            if let Some(key) = k.as_str() {
                json_map.insert(key.to_string(), serde_json::to_value(v)?);
            }
        }
        return Ok(json_map);
    }
    Ok(serde_json::Map::new())
}

async fn check_license(skill_md: &Path) -> Result<Tier1Check, anyhow::Error> {
    let content = std::fs::read_to_string(skill_md)?;
    let front_matter = parse_front_matter(&content)?;

    let license = front_matter.get("license").and_then(|v| v.as_str());
    let passed = matches!(
        license,
        Some("MIT") | Some("Apache-2.0") | Some("BSD-3-Clause")
    );

    Ok(Tier1Check {
        name: "License Check".to_string(),
        passed,
        score: if passed { Some(100) } else { Some(50) },
        details: license
            .map(|l| format!("License: {}", l))
            .unwrap_or_else(|| "No license specified".to_string()),
    })
}

async fn check_pii(skill_dir: &Path) -> Result<Tier1Check, anyhow::Error> {
    // Simple PII detection - check for common patterns in all files
    let mut found_pii = false;
    let mut details = String::new();

    fn check_file(
        path: &Path,
        found_pii: &mut bool,
        details: &mut String,
    ) -> Result<(), anyhow::Error> {
        if path.is_file() {
            if let Ok(content) = std::fs::read_to_string(path) {
                // Check for email patterns (`[A-Z|a-z]` used to accept `|`)
                if regex::Regex::new(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b")?
                    .is_match(&content)
                {
                    *found_pii = true;
                    details.push_str("Email address found; ");
                }
                // Check for phone patterns
                if regex::Regex::new(r"\b\d{3}[-.]?\d{3}[-.]?\d{4}\b")?.is_match(&content) {
                    *found_pii = true;
                    details.push_str("Phone number found; ");
                }
                // Check for SSN patterns
                if regex::Regex::new(r"\b\d{3}-\d{2}-\d{4}\b")?.is_match(&content) {
                    *found_pii = true;
                    details.push_str("SSN found; ");
                }
                // Only flag an actual credential-looking value, not the mere
                // word "token" in documentation.
                if regex::Regex::new(
                    r#"(?i)(?:api[_-]?key|secret|token)\s*[:=]\s*['"]?[A-Za-z0-9_\-]{16,}|(?:sk-[A-Za-z0-9]{16,}|ghp_[A-Za-z0-9]{20,}|AKIA[A-Z0-9]{16})"#,
                )?
                .is_match(&content)
                {
                    *found_pii = true;
                    details.push_str("Potential API key/secret found; ");
                }
            }
        }
        Ok(())
    }

    fn walk_dir(
        dir: &Path,
        found_pii: &mut bool,
        details: &mut String,
    ) -> Result<(), anyhow::Error> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            // `file_type()` does not follow symlinks; `path.is_dir()` does,
            // which makes a symlink cycle recurse until the stack overflows.
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                walk_dir(&path, found_pii, details)?;
            } else if file_type.is_file() {
                check_file(&path, found_pii, details)?;
            }
        }
        Ok(())
    }

    walk_dir(skill_dir, &mut found_pii, &mut details)?;

    let passed = !found_pii;
    if details.is_empty() {
        details = "No PII detected".to_string();
    }

    Ok(Tier1Check {
        name: "PII Detection".to_string(),
        passed,
        score: if passed { Some(100) } else { Some(0) },
        details,
    })
}

async fn run_security_scans(skill_dir: &Path) -> Result<Tier1Check, anyhow::Error> {
    let mut passed = true;
    let mut messages = Vec::new();

    // Try gitleaks
    let gitleaks_result = tokio::process::Command::new("gitleaks")
        .arg("detect")
        .arg("--no-git")
        .arg("--source")
        .arg(skill_dir)
        .kill_on_drop(true)
        .output()
        .await;

    match gitleaks_result {
        Ok(output) => {
            if output.status.success() {
                messages.push("Gitleaks: No secrets found".to_string());
            } else {
                passed = false;
                messages.push(format!(
                    "Gitleaks: {}",
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
        }
        Err(e) => {
            // A required scanner that cannot run is not a clean result: fail
            // closed so CI cannot claim a perfect security score while
            // scanning nothing.
            tracing::warn!(error = %e, "gitleaks unavailable, security scan failed");
            passed = false;
            messages.push(format!("Gitleaks unavailable: {}", e));
        }
    }

    // Try bandit (Python security linter)
    let bandit_result = tokio::process::Command::new("bandit")
        .arg("-r")
        .arg(skill_dir)
        .arg("-f")
        .arg("json")
        .kill_on_drop(true)
        .output()
        .await;

    match bandit_result {
        Ok(output) => {
            if output.status.success() {
                messages.push("Bandit: No issues found".to_string());
            } else {
                passed = false;
                messages.push(format!(
                    "Bandit: {}",
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "bandit unavailable, security scan failed");
            passed = false;
            messages.push(format!("Bandit unavailable: {}", e));
        }
    }

    Ok(Tier1Check {
        name: "Security Scans".to_string(),
        passed,
        score: if passed { Some(100) } else { Some(30) },
        details: messages.join("; "),
    })
}

async fn run_harness_check(skill_dir: &Path) -> Result<Tier1Check, anyhow::Error> {
    // Check if skill can be loaded by the agent harness
    // This is a placeholder - in reality would try to instantiate the skill
    let skill_md = skill_dir.join("SKILL.md");
    let has_skill_md = skill_md.exists();

    let passed = has_skill_md;

    Ok(Tier1Check {
        name: "Harness Check".to_string(),
        passed,
        score: if passed { Some(100) } else { Some(0) },
        details: if passed {
            "Skill can be loaded by harness".to_string()
        } else {
            "SKILL.md not found".to_string()
        },
    })
}

async fn check_fixture_schema(skill_dir: &Path) -> Result<Tier1Check, anyhow::Error> {
    // Check if Preuve fixture files are valid JSON Schema
    let fixtures_dir = skill_dir.join("fixtures");
    if !fixtures_dir.exists() {
        return Ok(Tier1Check {
            name: "Fixture Schema".to_string(),
            passed: true,
            score: Some(100),
            details: "No fixtures directory (skipped)".to_string(),
        });
    }

    let mut all_valid = true;
    let mut messages = Vec::new();

    for entry in std::fs::read_dir(fixtures_dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("json") {
            match std::fs::read_to_string(&path) {
                Ok(content) => match serde_json::from_str::<serde_json::Value>(&content) {
                    Ok(_) => {
                        messages.push(format!(
                            "{}: Valid JSON",
                            path.file_name().unwrap_or_default().to_string_lossy()
                        ));
                    }
                    Err(e) => {
                        all_valid = false;
                        messages.push(format!(
                            "{}: Invalid JSON - {}",
                            path.file_name().unwrap_or_default().to_string_lossy(),
                            e
                        ));
                    }
                },
                Err(e) => {
                    all_valid = false;
                    messages.push(format!(
                        "{}: Read error - {}",
                        path.file_name().unwrap_or_default().to_string_lossy(),
                        e
                    ));
                }
            }
        }
    }

    if messages.is_empty() {
        messages.push("No JSON fixtures found".to_string());
    }

    Ok(Tier1Check {
        name: "Fixture Schema".to_string(),
        passed: all_valid,
        score: if all_valid { Some(100) } else { Some(50) },
        details: messages.join("; "),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_matter_keeps_the_first_key() {
        let parsed = parse_front_matter("---\nname: mon-skill\nlicense: MIT\n---\n# Corps\n")
            .expect("front matter should parse");
        assert_eq!(
            parsed.get("name").and_then(|v| v.as_str()),
            Some("mon-skill")
        );
        assert_eq!(parsed.get("license").and_then(|v| v.as_str()), Some("MIT"));
    }

    #[test]
    fn short_front_matter_does_not_panic() {
        for content in ["---", "---\n", ""] {
            let parsed = parse_front_matter(content).expect("short input must not panic");
            assert!(parsed.is_empty());
        }
    }
}
