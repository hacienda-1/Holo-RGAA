//! Plugin catalog for skill discovery and metadata

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Skill specification loaded from SKILL.md
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SkillSpec {
    pub id: String,
    pub version: String,
    pub description: String,
    pub tests: Vec<String>,
    pub models: Vec<ModelSpec>,
    pub tools: Vec<String>,
    pub commande: Option<String>,
    pub kind: PluginKind,
}

/// Model specification for a skill
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelSpec {
    pub nom: String,
    pub licence: String,
    pub present: bool,
}

/// Plugin kind
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PluginKind {
    #[default]
    Natif,
    Sidecar,
}

/// Catalog skill entry for overlap detection
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogSkill {
    pub id: String,
    pub path: PathBuf,
}

/// Plugin catalog for skill discovery and metadata
pub struct PluginCatalog {
    skills_dir: PathBuf,
    skills: BTreeMap<String, SkillSpec>,
}

impl PluginCatalog {
    /// Load catalog from skills directory
    pub fn load(skills_dir: &Path) -> Result<Self, anyhow::Error> {
        let mut catalog = Self {
            skills_dir: skills_dir.to_path_buf(),
            skills: BTreeMap::new(),
        };
        catalog.discover_skills()?;
        Ok(catalog)
    }

    /// Discover all skills in the skills directory
    fn discover_skills(&mut self) -> Result<(), anyhow::Error> {
        if !self.skills_dir.exists() {
            return Err(anyhow::anyhow!(
                "Skills directory not found: {:?}",
                self.skills_dir
            ));
        }

        for entry in WalkDir::new(&self.skills_dir)
            .max_depth(2)
            .into_iter()
            .filter_map(Result::ok)
        {
            let path = entry.path();
            if path.file_name() == Some(std::ffi::OsStr::new("SKILL.md")) {
                let skill = Self::parse_skill(path)?;
                self.skills.insert(skill.id.clone(), skill);
            }
        }
        Ok(())
    }

    /// Parse skill metadata from SKILL.md front matter.
    ///
    /// The whole front matter is parsed as YAML so that `tests`, `models` and
    /// `tools` lists are preserved — the previous hand-rolled parser discarded
    /// them, which made cross-skill overlap detection impossible.
    fn parse_skill(skill_md: &Path) -> Result<SkillSpec, anyhow::Error> {
        let content = std::fs::read_to_string(skill_md).context("Failed to read SKILL.md")?;

        let rest = content.strip_prefix("---").unwrap_or(&content);
        let rest = rest.trim_start_matches(|c| c == '\r' || c == '\n');
        let Some(end) = rest.find("---") else {
            return Ok(SkillSpec::default());
        };
        let mut front: serde_yaml::Value = serde_yaml::from_str(&rest[..end])
            .with_context(|| format!("Failed to parse front matter in {:?}", skill_md))?;

        let Some(map) = front.as_mapping_mut() else {
            return Ok(SkillSpec::default());
        };

        // Normalise the aliases used in SKILL.md files onto SkillSpec fields.
        let name_key = serde_yaml::Value::String("name".into());
        let id_key = serde_yaml::Value::String("id".into());
        if !map.contains_key(&id_key) {
            if let Some(name) = map.get(&name_key).cloned() {
                map.insert(id_key, name);
            }
        }
        let command_key = serde_yaml::Value::String("command".into());
        let commande_key = serde_yaml::Value::String("commande".into());
        if !map.contains_key(&commande_key) {
            if let Some(command) = map.get(&command_key).cloned() {
                map.insert(commande_key, command);
            }
        }

        let mut spec: SkillSpec = serde_yaml::from_value(front)
            .with_context(|| format!("Failed to decode SkillSpec from {:?}", skill_md))?;

        // `name: "foo"` must not leave stray quotes in the identity used by
        // Tier 2 to match the skill directory name.
        spec.id = spec.id.trim_matches(|c| c == '"' || c == '\'').to_owned();
        if spec.id.is_empty() {
            spec.id = skill_md
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("unknown")
                .to_owned();
        }
        if spec.version.is_empty() {
            spec.version = "0.1.0".to_owned();
        }

        Ok(spec)
    }

    /// Get all skills in the catalog
    pub fn list_skills(&self) -> Result<Vec<SkillSpec>, anyhow::Error> {
        Ok(self.skills.values().cloned().collect())
    }

    /// Get a specific skill by ID
    pub fn get_skill(&self, id: &str) -> Option<SkillSpec> {
        self.skills.get(id).cloned()
    }

    /// Get skill directory path
    pub fn skill_dir(&self, id: &str) -> Option<PathBuf> {
        self.skills.get(id).map(|s| self.skills_dir.join(&s.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_catalog_load() {
        let dir = tempdir().unwrap();
        let skill_dir = dir.path().join("test_skill");
        std::fs::create_dir(&skill_dir).unwrap();

        let skill_md = skill_dir.join("SKILL.md");
        std::fs::write(
            &skill_md,
            r#"---
name: test_skill
version: "1.0.0"
description: "Test skill"
kind: natif
---"#,
        )
        .unwrap();

        let catalog = PluginCatalog::load(dir.path()).unwrap();
        let skills = catalog.list_skills().unwrap();
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].id, "test_skill");
        assert_eq!(skills[0].kind, PluginKind::Natif);
    }

    #[test]
    fn front_matter_lists_are_preserved() {
        let dir = tempdir().unwrap();
        let skill_dir = dir.path().join("overlap_skill");
        std::fs::create_dir(&skill_dir).unwrap();

        std::fs::write(
            skill_dir.join("SKILL.md"),
            r#"---
name: "overlap_skill"
version: 2.0.0
tests:
  - "1.1"
  - "13.12"
tools:
  - axe-core
models:
  - nom: local-model
    licence: MIT
    present: true
command: rgaa-mcp
kind: sidecar
---
# Skill body
"#,
        )
        .unwrap();

        let catalog = PluginCatalog::load(dir.path()).unwrap();
        let skill = &catalog.list_skills().unwrap()[0];
        assert_eq!(skill.id, "overlap_skill");
        assert_eq!(skill.tests, vec!["1.1", "13.12"]);
        assert_eq!(skill.tools, vec!["axe-core"]);
        assert_eq!(skill.models.len(), 1);
        assert_eq!(skill.models[0].nom, "local-model");
        assert_eq!(skill.commande.as_deref(), Some("rgaa-mcp"));
        assert_eq!(skill.kind, PluginKind::Sidecar);
    }
}
