//! Collecteur de configuration projet/serveur pour critères RGESN `configuration`.
//!
//! 8 critères non observables depuis la page publique, tranchables uniquement
//! via l'accès à la configuration infra/CI/CD/base de données.

pub mod config_evidence;
pub mod collectors;
pub mod evaluators;
pub mod masking;

use config_evidence::{ConfigEvidence, ConfigCollector};
use collectors::{K8sCollector, GitHubActionsCollector, DockerCollector, TerraformCollector};
use evaluators::{
    eval_3_2_architecture_adaptive,
    eval_3_5_corrective_independent,
    eval_3_6_incremental_updates,
    eval_3_7_env_optimization,
    eval_7_1_server_cache,
    eval_7_2_data_retention,
    eval_7_4_consensus,
    eval_8_8_hot_cold_separation,
};
use masking::mask_secrets;
use rgaa_core::{CriterionStatus, NaturePreuve};
use thiserror::Error;

/// Erreurs du collecteur de configuration
#[derive(Debug, Error)]
pub enum ConfigCollectorError {
    #[error("Configuration K8s introuvable: {0}")]
    K8sConfig(String),
    #[error("Erreur lecture fichier: {0}")]
    Io(#[from] std::io::Error),
    #[error("Erreur parsing: {0}")]
    Parse(String),
    #[error("Collector non disponible: {0}")]
    Unavailable(String),
}

/// Résultat d'un contrôle de configuration
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ConfigCheckResult {
    pub criterion: String,
    pub requirement: String,
    pub status: CriterionStatus,
    pub evidence: Vec<String>,
    pub remediation: Option<String>,
}

/// Collecte toute la configuration disponible et évalue les 8 critères
pub async fn collect_and_evaluate(
    project_root: &std::path::Path,
    kubeconfig: Option<&std::path::Path>,
    github_token: Option<&str>,
    gitlab_token: Option<&str>,
) -> Result<ConfigEvidence, ConfigCollectorError> {
    let mut evidence = ConfigEvidence::default();

    // K8s Collector
    if let Ok(k8s) = K8sCollector::collect(project_root, kubeconfig).await {
        evidence.k8s = Some(k8s);
    }

    // GitHub Actions Collector
    if let Some(token) = github_token {
        if let Ok(gh) = GitHubActionsCollector::collect(project_root, token).await {
            evidence.ci_cd = Some(gh);
        }
    }

    // Docker Collector
    if let Ok(docker) = DockerCollector::collect(project_root).await {
        evidence.docker = Some(docker);
    }

    // Terraform Collector
    if let Ok(tf) = TerraformCollector::collect(project_root).await {
        evidence.terraform = Some(tf);
    }

    // Masque les secrets avant retour
    mask_secrets(&mut evidence);

    Ok(evidence)
}

/// Évalue tous les critères de nature `configuration` à partir de l'évidence
pub fn evaluate_config_criteria(
    evidence: &ConfigEvidence,
) -> Vec<ConfigCheckResult> {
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
pub fn evaluate_configuration_requirement(
    requirement_id: &str,
    evidence: Option<&ConfigEvidence>,
) -> rgaa_audit_rgesn::StatutExigence {
    use rgaa_audit_rgesn::{StatutExigence, checks::Motif};
    use rgaa_core::Exigence;

    let base = |status: CriterionStatus, justification: String| StatutExigence {
        id: requirement_id.to_owned(),
        nature: Some(NaturePreuve::Configuration),
        status,
        proposition: None,
        etablis: false,
        provenance: Some("configuration".to_owned()),
        motifs: vec![],
        justification,
    };

    let Some(evidence) = evidence else {
        return base(
            CriterionStatus::NeedsReview,
            "à revoir : configuration projet non fournie — impossible de trancher le critère configuration".to_owned(),
        );
    };

    let results = evaluate_config_criteria(evidence);
    let result = results.iter().find(|r| r.requirement == requirement_id);

    match result {
        Some(r) => {
            let mut statut = base(r.status, r.evidence.join("; "));
            statut.motifs = r.evidence.iter().map(|e| Motif::simple(e)).collect();
            if let Some(rem) = &r.remediation {
                statut.justification = format!("{} — Remédiation: {}", statut.justification, rem);
            }
            statut
        }
        None => base(
            CriterionStatus::NeedsReview,
            format!("à revoir : aucune règle d'évaluation pour {requirement_id}"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            "rgesn:3.2", "rgesn:3.5", "rgesn:3.6", "rgesn:3.7",
            "rgesn:7.1", "rgesn:7.2", "rgesn:7.4", "rgesn:8.8",
        ];
        for (i, r) in results.iter().enumerate() {
            assert_eq!(r.criterion, expected[i]);
        }
    }
}
