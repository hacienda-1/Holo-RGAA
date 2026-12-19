//! Collecteurs de configuration par source

use super::config_evidence::{
    CiCdConfig, ComposeFileInfo, ComposeService, DockerConfig, DockerStage, DockerfileInfo,
    GitHubWorkflow, K8sConfig, LimitRange, ResourceQuota, TerraformConfig, TerraformModule,
    TerraformState, HPA, VPA,
};
use super::{ConfigCollector, ConfigCollectorError};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use walkdir::WalkDir;

/// Collector Kubernetes (kubectl, Helm, fichiers YAML)
pub struct K8sCollector;

impl ConfigCollector for K8sCollector {
    type Config = K8sConfig;
    type Error = ConfigCollectorError;

    async fn collect(
        project_root: &Path,
        kubeconfig: Option<&str>,
    ) -> Result<Self::Config, Self::Error> {
        let mut hpas = Vec::new();
        let mut vpas = Vec::new();
        let mut quotas = Vec::new();
        let mut limits = Vec::new();

        // 1. Fichiers YAML locaux (kustomize, helm templates, manifests)
        for entry in WalkDir::new(project_root)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|ext| ext == "yaml" || ext == "yml")
            })
        {
            let content = tokio::fs::read_to_string(entry.path()).await?;
            for doc in serde_yaml::Deserializer::from_str(&content) {
                if let Ok(value) = serde_yaml::Value::deserialize(doc) {
                    if let Some(kind) = value.get("kind").and_then(|k| k.as_str()) {
                        match kind {
                            "HorizontalPodAutoscaler" => {
                                if let Ok(hpa) = serde_yaml::from_value::<HPA>(value) {
                                    hpas.push(hpa);
                                }
                            }
                            "VerticalPodAutoscaler" => {
                                if let Ok(vpa) = serde_yaml::from_value::<VPA>(value) {
                                    vpas.push(vpa);
                                }
                            }
                            "ResourceQuota" => {
                                if let Ok(q) = serde_yaml::from_value::<ResourceQuota>(value) {
                                    quotas.push(q);
                                }
                            }
                            "LimitRange" => {
                                if let Ok(l) = serde_yaml::from_value::<LimitRange>(value) {
                                    limits.push(l);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        // 2. kubectl live (si kubeconfig fourni)
        let cluster_autoscaler = if let Some(kc) = kubeconfig {
            get_cluster_autoscaler(kc).await.ok()
        } else {
            None
        };

        Ok(K8sConfig {
            horizontal_pod_autoscalers: hpas,
            vertical_pod_autoscalers: vpas,
            cluster_autoscaler,
            resource_quotas: quotas,
            limit_ranges: limits,
            namespaces: vec!["default".into()],
        })
    }
}

async fn get_cluster_autoscaler(
    kubeconfig: &str,
) -> Result<super::config_evidence::ClusterAutoscaler, ConfigCollectorError> {
    let output = tokio::process::Command::new("kubectl")
        .arg("--kubeconfig")
        .arg(kubeconfig)
        .args([
            "get",
            "deployment",
            "cluster-autoscaler",
            "-n",
            "kube-system",
            "-o",
            "json",
        ])
        .output()
        .await?;

    if !output.status.success() {
        return Err(ConfigCollectorError::K8sConfig(
            "cluster-autoscaler non trouvé".into(),
        ));
    }

    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let enabled = json
        .get("status")
        .and_then(|s| s.get("replicas"))
        .and_then(|r| r.as_u64())
        .unwrap_or(0)
        > 0;

    Ok(super::config_evidence::ClusterAutoscaler {
        enabled,
        scale_down_unneeded_time: None,
        scale_down_utilization_threshold: None,
    })
}

/// Collector GitHub Actions
pub struct GitHubActionsCollector;

impl ConfigCollector for GitHubActionsCollector {
    type Config = CiCdConfig;
    type Error = ConfigCollectorError;

    async fn collect(
        project_root: &Path,
        _credentials: Option<&str>,
    ) -> Result<Self::Config, Self::Error> {
        let mut workflows = Vec::new();
        let workflows_dir = project_root.join(".github/workflows");

        if workflows_dir.exists() {
            for entry in WalkDir::new(&workflows_dir)
                .into_iter()
                .filter_map(|e| e.ok())
                .filter(|e| {
                    e.path()
                        .extension()
                        .is_some_and(|ext| ext == "yaml" || ext == "yml")
                })
            {
                let content = tokio::fs::read_to_string(entry.path()).await?;
                if let Ok(wf) = serde_yaml::from_str::<GitHubWorkflow>(&content) {
                    workflows.push(wf);
                }
            }
        }

        Ok(CiCdConfig {
            github_actions: workflows,
            gitlab_ci: vec![],
        })
    }
}

/// Collector Docker (Dockerfile, docker-compose)
pub struct DockerCollector;

impl ConfigCollector for DockerCollector {
    type Config = DockerConfig;
    type Error = ConfigCollectorError;

    async fn collect(
        project_root: &Path,
        _credentials: Option<&str>,
    ) -> Result<Self::Config, Self::Error> {
        let mut dockerfiles = Vec::new();
        let mut compose_files = Vec::new();

        for entry in WalkDir::new(project_root)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");

            if name == "Dockerfile" || name.starts_with("Dockerfile.") {
                if let Ok(df) = parse_dockerfile(path).await {
                    dockerfiles.push(df);
                }
            } else if name == "docker-compose.yml"
                || name == "docker-compose.yaml"
                || name.starts_with("docker-compose.")
                    && (name.ends_with(".yml") || name.ends_with(".yaml"))
            {
                if let Ok(cf) = parse_compose_file(path).await {
                    compose_files.push(cf);
                }
            }
        }

        Ok(DockerConfig {
            dockerfiles,
            compose_files,
            build_args: HashMap::new(),
        })
    }
}

async fn parse_dockerfile(path: &Path) -> Result<DockerfileInfo, ConfigCollectorError> {
    let content = tokio::fs::read_to_string(path).await?;
    let mut stages = Vec::new();
    let mut base_image = String::new();
    let mut current_stage: Option<DockerStage> = None;

    for line in content.lines() {
        let line = line.trim();
        if line.starts_with("FROM ") {
            if let Some(stage) = current_stage.take() {
                stages.push(stage);
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            base_image = parts.get(1).unwrap_or(&"").to_string();
            let stage_name = if parts.len() > 3 && parts[2] == "AS" {
                Some(parts[3].to_string())
            } else {
                None
            };
            current_stage = Some(DockerStage {
                name: stage_name,
                base: base_image.clone(),
                commands: Vec::new(),
            });
        } else if !line.is_empty() && !line.starts_with('#') {
            if let Some(ref mut stage) = current_stage {
                stage.commands.push(line.to_string());
            }
        }
    }
    if let Some(stage) = current_stage {
        stages.push(stage);
    }

    Ok(DockerfileInfo {
        path: path.display().to_string(),
        base_image,
        stages,
        labels: HashMap::new(),
        expose: Vec::new(),
        volumes: Vec::new(),
        entrypoint: None,
        cmd: None,
    })
}

async fn parse_compose_file(path: &Path) -> Result<ComposeFileInfo, ConfigCollectorError> {
    let content = tokio::fs::read_to_string(path).await?;
    let value: serde_yaml::Value = serde_yaml::from_str(&content)?;

    let version = value
        .get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let mut services = HashMap::new();

    if let Some(svcs) = value.get("services").and_then(|s| s.as_mapping()) {
        for (name, svc) in svcs {
            let service_name = name.as_str().unwrap_or("").to_string();
            let service = ComposeService {
                image: svc
                    .get("image")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                build: svc
                    .get("build")
                    .and_then(|value| serde_json::to_value(value).ok()),
                ports: svc
                    .get("ports")
                    .and_then(|v| v.as_sequence())
                    .map(|seq| {
                        seq.iter()
                            .filter_map(|v| v.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default(),
                environment: svc
                    .get("environment")
                    .and_then(|v| v.as_mapping())
                    .map(|map| {
                        map.iter()
                            .filter_map(|(k, v)| {
                                k.as_str().map(|ks| {
                                    (ks.to_string(), v.as_str().unwrap_or("").to_string())
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                volumes: svc
                    .get("volumes")
                    .and_then(|v| v.as_sequence())
                    .map(|seq| {
                        seq.iter()
                            .filter_map(|v| v.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default(),
                depends_on: svc
                    .get("depends_on")
                    .and_then(|v| v.as_sequence())
                    .map(|seq| {
                        seq.iter()
                            .filter_map(|v| v.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default(),
                deploy: svc
                    .get("deploy")
                    .and_then(|v| serde_yaml::from_value(v.clone()).ok()),
            };
            services.insert(service_name, service);
        }
    }

    Ok(ComposeFileInfo {
        path: path.display().to_string(),
        version,
        services,
        networks: HashMap::new(),
        volumes: HashMap::new(),
    })
}

/// Collector Terraform
pub struct TerraformCollector;

impl ConfigCollector for TerraformCollector {
    type Config = TerraformConfig;
    type Error = ConfigCollectorError;

    async fn collect(
        project_root: &Path,
        _credentials: Option<&str>,
    ) -> Result<Self::Config, Self::Error> {
        let mut state = None;
        let mut modules = Vec::new();

        // tfstate
        for entry in WalkDir::new(project_root)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path()
                    .file_name()
                    .is_some_and(|n| n == "terraform.tfstate")
            })
        {
            let content = tokio::fs::read_to_string(entry.path()).await?;
            if let Ok(s) = serde_json::from_str::<TerraformState>(&content) {
                state = Some(s);
            }
        }

        // modules (.tf files)
        for entry in WalkDir::new(project_root)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|ext| ext == "tf"))
        {
            let content = tokio::fs::read_to_string(entry.path()).await?;
            let parsed: hcl::Body = hcl::from_str(&content)?;
            modules.push(TerraformModule {
                path: entry.path().display().to_string(),
                source: "local".into(),
                variables: parsed
                    .attributes()
                    .filter_map(|attribute| {
                        serde_json::to_value(attribute.expr())
                            .ok()
                            .map(|value| (attribute.key().to_owned(), value))
                    })
                    .collect(),
            });
        }

        Ok(TerraformConfig {
            state,
            modules,
            variables: HashMap::new(),
            outputs: HashMap::new(),
        })
    }
}
