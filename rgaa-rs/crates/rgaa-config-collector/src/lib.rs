//! Collecteur de configuration projet/serveur pour critères RGESN `configuration`.
//!
//! 8 critères non observables depuis la page publique, tranchables uniquement
//! via l'accès à la configuration infra/CI/CD/base de données.

pub mod collectors;
pub mod config_evidence;
pub mod evaluators;
pub mod masking;

use collectors::{DockerCollector, GitHubActionsCollector, K8sCollector, TerraformCollector};
use config_evidence::ConfigCollector;
pub use config_evidence::ConfigEvidence;
use evaluators::{
    eval_3_2_architecture_adaptive, eval_3_5_corrective_independent, eval_3_6_incremental_updates,
    eval_3_7_env_optimization, eval_7_1_server_cache, eval_7_2_data_retention, eval_7_4_consensus,
    eval_8_8_hot_cold_separation,
};
use masking::mask_secrets;
use thiserror::Error;

/// Erreurs du collecteur de configuration
#[derive(Debug, Error)]
pub enum ConfigCollectorError {
    #[error("Configuration K8s introuvable: {0}")]
    K8sConfig(String),
    #[error("Erreur lecture fichier: {0}")]
    Io(#[from] std::io::Error),
    #[error("Erreur parsing JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Erreur parsing YAML: {0}")]
    Yaml(#[from] serde_yaml::Error),
    #[error("Erreur parsing HCL: {0}")]
    Hcl(#[from] hcl::Error),
    #[error("Erreur parsing: {0}")]
    Parse(String),
    #[error("Collector non disponible: {0}")]
    Unavailable(String),
}

/// Résultat d'un contrôle de configuration — alias vers le type core
pub use rgaa_core::ConfigEvaluationResult;

/// Collecte toute la configuration disponible et évalue les 8 critères
pub async fn collect_and_evaluate(
    project_root: &std::path::Path,
    kubeconfig: Option<&std::path::Path>,
    github_token: Option<&str>,
    gitlab_token: Option<&str>,
) -> Result<ConfigEvidence, ConfigCollectorError> {
    let mut evidence = ConfigEvidence::default();

    // K8s Collector
    let kubeconfig = kubeconfig.and_then(|path| path.to_str());
    evidence.k8s = Some(K8sCollector::collect(project_root, kubeconfig).await?);

    // GitHub Actions Collector
    if let Some(token) = github_token {
        evidence.ci_cd = Some(GitHubActionsCollector::collect(project_root, Some(token)).await?);
    } else {
        evidence.ci_cd = Some(GitHubActionsCollector::collect(project_root, None).await?);
    }

    // Docker Collector
    evidence.docker = Some(DockerCollector::collect(project_root, None).await?);

    // Terraform Collector
    evidence.terraform = Some(TerraformCollector::collect(project_root, gitlab_token).await?);

    // Masque les secrets avant retour
    mask_secrets(&mut evidence);

    Ok(evidence)
}

/// Évalue tous les critères de nature `configuration` à partir de l'évidence
pub fn evaluate_config_criteria(
    evidence: &ConfigEvidence,
) -> Vec<rgaa_core::ConfigEvaluationResult> {
    vec![
        eval_3_2_architecture_adaptive(evidence),
        eval_3_5_corrective_independent(evidence),
        eval_3_6_incremental_updates(evidence),
        eval_3_7_env_optimization(evidence),
        eval_7_1_server_cache(evidence),
        eval_7_2_data_retention(evidence),
        eval_7_4_consensus(evidence),
        eval_8_8_hot_cold_separation(evidence),
    ]
}

/// Intégration dans `RapportRgesn::auditer_avec` pour critères `Configuration`
/// Retourne un `ConfigEvaluationResult` qui sera converti en `StatutExigence` par l'audit
pub fn evaluate_configuration_requirement(
    requirement_id: &str,
    evidence: Option<&ConfigEvidence>,
) -> rgaa_core::ConfigEvaluationResult {
    let Some(evidence) = evidence else {
        return rgaa_core::ConfigEvaluationResult {
            criterion: "unknown".into(),
            requirement: requirement_id.into(),
            status: rgaa_core::CriterionStatus::NeedsReview,
            evidence: vec!["à revoir : configuration projet non fournie — impossible de trancher le critère configuration".into()],
            remediation: None,
        };
    };

    let results = evaluate_config_criteria(evidence);
    let result = results.iter().find(|r| r.requirement == requirement_id);

    match result {
        Some(r) => r.clone(),
        None => rgaa_core::ConfigEvaluationResult {
            criterion: "unknown".into(),
            requirement: requirement_id.into(),
            status: rgaa_core::CriterionStatus::NeedsReview,
            evidence: vec![format!(
                "à revoir : aucune règle d'évaluation pour {requirement_id}"
            )],
            remediation: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn collection_errors_are_returned() {
        let directory = tempfile::tempdir().expect("temp directory");
        std::fs::write(
            directory.path().join("invalid.tf"),
            "this is not valid HCL {",
        )
        .expect("fixture");

        assert!(collect_and_evaluate(directory.path(), None, None, None)
            .await
            .is_err());
    }

    #[test]
    fn evaluate_config_returns_8_results() {
        let evidence = ConfigEvidence::default();
        let results = evaluate_config_criteria(&evidence);
        assert_eq!(results.len(), 8);
    }

    #[test]
    fn criteria_ids_are_correct() {
        let evidence = ConfigEvidence::default();
        let results = evaluate_config_criteria(&evidence);
        let expected = [
            "rgesn:3.2",
            "rgesn:3.5",
            "rgesn:3.6",
            "rgesn:3.7",
            "rgesn:7.1",
            "rgesn:7.2",
            "rgesn:7.4",
            "rgesn:8.8",
        ];
        for (i, r) in results.iter().enumerate() {
            assert_eq!(r.criterion, expected[i]);
        }
    }
}
