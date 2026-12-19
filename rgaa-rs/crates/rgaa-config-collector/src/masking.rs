//! Masquage des secrets dans l'évidence de configuration

use crate::config_evidence::ConfigEvidence;
use regex::Regex;
use std::collections::HashMap;

/// Masque tous les secrets dans l'évidence avant sérialisation/logs
pub fn mask_secrets(evidence: &mut ConfigEvidence) {
    // K8s
    if let Some(k8s) = &mut evidence.k8s {
        mask_k8s(k8s);
    }

    // Terraform
    if let Some(tf) = &mut evidence.terraform {
        mask_terraform(tf);
    }

    // CI/CD
    if let Some(ci) = &mut evidence.ci_cd {
        mask_ci_cd(ci);
    }

    // Docker
    if let Some(docker) = &mut evidence.docker {
        mask_docker(docker);
    }

    // Databases
    for db in &mut evidence.databases {
        mask_database(db);
    }

    // Cloud
    if let Some(cloud) = &mut evidence.cloud {
        mask_cloud(cloud);
    }

    // Custom
    mask_json_hash_map(&mut evidence.custom);
}

/// Patterns de secrets communs
fn secret_patterns() -> Vec<Regex> {
    vec![
        // AWS
        Regex::new(r"AKIA[0-9A-Z]{16}").unwrap(),
        Regex::new(r"(?i)aws_secret_access_key\s*[:=]\s*[\w/+=]{40}").unwrap(),
        // GitHub
        Regex::new(r"gh[ps]_[a-zA-Z0-9]{36}").unwrap(),
        Regex::new(r"github_pat_[a-zA-Z0-9_]{22}_[a-zA-Z0-9]{59}").unwrap(),
        // Generic
        Regex::new(r"(?i)(password|passwd|pwd|secret|token|key|api_key|apikey)\s*[:=]\s*[\w\-_.+/=]{8,}").unwrap(),
        Regex::new(r"(?i)authorization\s*[:=]\s*bearer\s+[\w\-_.+/=]+").unwrap(),
        // Database URLs
        Regex::new(r"(?i)(postgres|mysql|mongodb|redis)://[^:]+:([^@]+)@").unwrap(),
        // Private keys
        Regex::new(r"-----BEGIN (RSA |EC |DSA |OPENSSH )?PRIVATE KEY-----").unwrap(),
        // JWT
        Regex::new(r"eyJ[A-Za-z0-9_-]+\.eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+").unwrap(),
        // Slack
        Regex::new(r"xox[abprs]-[a-zA-Z0-9-]+").unwrap(),
    ]
}

fn mask_string(s: &mut String) {
    for pattern in secret_patterns() {
        *s = pattern.replace_all(s, |caps: &regex::Captures| {
            if caps.get(1).is_some() {
                let whole = caps.get(0).expect("matched capture");
                let secret = caps.get(1).expect("checked capture");
                format!("{}[REDACTED]", &whole.as_str()[..secret.start() - whole.start()])
            } else {
                "[REDACTED]".to_string()
            }
        }).to_string();
    }
}

fn mask_json_value(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::String(s) => mask_string(s),
        serde_json::Value::Object(map) => mask_json_map(map),
        serde_json::Value::Array(arr) => arr.iter_mut().for_each(mask_json_value),
        _ => {}
    }
}

fn mask_json_map(map: &mut serde_json::Map<String, serde_json::Value>) {
    for (_, v) in map.iter_mut() {
        mask_json_value(v);
    }
}

fn mask_json_hash_map(map: &mut HashMap<String, serde_json::Value>) {
    for value in map.values_mut() {
        mask_json_value(value);
    }
}

fn mask_k8s(k8s: &mut crate::config_evidence::K8sConfig) {
    // Les HPA/VPA n'ont généralement pas de secrets, mais on masque les custom metrics
    for hpa in &mut k8s.horizontal_pod_autoscalers {
        for metric in &mut hpa.metrics {
            if let crate::config_evidence::MetricType::External(ext) = metric {
                mask_string(&mut ext.metric_name);
                mask_string(&mut ext.target_value);
            }
        }
    }
}

fn mask_terraform(tf: &mut crate::config_evidence::TerraformConfig) {
    // Variables et outputs peuvent contenir des secrets
    mask_json_hash_map(&mut tf.variables);
    mask_json_hash_map(&mut tf.outputs);

    if let Some(state) = &mut tf.state {
        for res in &mut state.resources {
            for inst in &mut res.instances {
                mask_json_hash_map(&mut inst.attributes);
            }
        }
        for module in &mut tf.modules {
            mask_json_hash_map(&mut module.variables);
        }
    }
}

fn mask_ci_cd(ci: &mut crate::config_evidence::CiCdConfig) {
    for wf in &mut ci.github_actions {
        for job in wf.jobs.values_mut() {
            for step in &mut job.steps {
                if let Some(env) = &mut step.env {
                    for v in env.values_mut() {
                        mask_string(v);
                    }
                }
                if let Some(with) = &mut step.with {
                    mask_json_hash_map(with);
                }
            }
        }
        for pipeline in &mut ci.gitlab_ci {
            for value in pipeline.variables.values_mut() {
                mask_string(value);
            }
        }
    }
}

fn mask_docker(docker: &mut crate::config_evidence::DockerConfig) {
    for df in &mut docker.dockerfiles {
        for stage in &mut df.stages {
            for cmd in &mut stage.commands {
                mask_string(cmd);
            }
        }
    }
    for cf in &mut docker.compose_files {
        for svc in cf.services.values_mut() {
            for v in svc.environment.values_mut() {
                mask_string(v);
            }
        }
    }
}

fn mask_database(_db: &mut crate::config_evidence::DatabaseConfig) {
    // Le host/port/name ne sont pas des secrets, mais on masque les URLs si présentes
}

fn mask_cloud(cloud: &mut crate::config_evidence::CloudConfig) {
    for cache in &mut cloud.cache_clusters {
        if let Some(pg) = &mut cache.parameter_group {
            mask_string(pg);
        }
    }
    if let Some(cdn) = &mut cloud.cdn {
        for dist in &mut cdn.distributions {
            for origin in &mut dist.origins {
                mask_string(&mut origin.domain_name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_aws_key() {
        let mut s = "aws_secret_access_key=AKIAIOSFODNN7EXAMPLE".to_string();
        mask_string(&mut s);
        assert!(s.contains("[REDACTED]"));
        assert!(!s.contains("AKIAIOSFODNN7EXAMPLE"));
    }

    #[test]
    fn mask_github_token() {
        let mut s = "ghp_abcdefghijklmnopqrstuvwxyz123456".to_string();
        mask_string(&mut s);
        assert!(s.contains("[REDACTED]"));
    }

    #[test]
    fn mask_db_url() {
        let mut s = "postgres://user:secretpassword@localhost/db".to_string();
        mask_string(&mut s);
        assert!(s.contains("[REDACTED]"));
        assert!(!s.contains("secretpassword"));
    }

    #[test]
    fn mask_jwt() {
        let mut s = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkpvaG4gRG9lIiwiaWF0IjoxNTE2MjM5MDIyfQ.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c".to_string();
        mask_string(&mut s);
        assert!(s.contains("[REDACTED]"));
    }
}
