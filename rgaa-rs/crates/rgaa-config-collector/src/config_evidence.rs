//! Structures d'évidence de configuration unifiées

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Preuve de configuration complète, agrégée depuis tous les collectors
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConfigEvidence {
    pub k8s: Option<K8sConfig>,
    pub terraform: Option<TerraformConfig>,
    pub ci_cd: Option<CiCdConfig>,
    pub docker: Option<DockerConfig>,
    pub databases: Vec<DatabaseConfig>,
    pub cloud: Option<CloudConfig>,
    pub custom: HashMap<String, serde_json::Value>,
}

/// Configuration Kubernetes
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct K8sConfig {
    pub horizontal_pod_autoscalers: Vec<HPA>,
    pub vertical_pod_autoscalers: Vec<VPA>,
    pub cluster_autoscaler: Option<ClusterAutoscaler>,
    pub resource_quotas: Vec<ResourceQuota>,
    pub limit_ranges: Vec<LimitRange>,
    pub namespaces: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HPA {
    pub name: String,
    pub namespace: String,
    pub min_replicas: i32,
    pub max_replicas: i32,
    pub metrics: Vec<MetricType>,
    pub target_ref: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum MetricType {
    Resource(ResourceMetric),
    Pods(PodsMetric),
    Object(ObjectMetric),
    External(ExternalMetric),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ResourceMetric {
    Cpu,
    Memory,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PodsMetric {
    pub metric_name: String,
    pub target_average_value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectMetric {
    pub metric_name: String,
    pub target_value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalMetric {
    pub metric_name: String,
    pub target_value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VPA {
    pub name: String,
    pub namespace: String,
    pub target_ref: String,
    pub update_mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClusterAutoscaler {
    pub enabled: bool,
    pub scale_down_unneeded_time: Option<String>,
    pub scale_down_utilization_threshold: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceQuota {
    pub name: String,
    pub namespace: String,
    pub hard: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LimitRange {
    pub name: String,
    pub namespace: String,
    pub limits: Vec<LimitRangeItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LimitRangeItem {
    pub type_: String,
    pub max: Option<HashMap<String, String>>,
    pub min: Option<HashMap<String, String>>,
    pub default: Option<HashMap<String, String>>,
    pub default_request: Option<HashMap<String, String>>,
}

/// Configuration Terraform
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerraformConfig {
    pub state: Option<TerraformState>,
    pub modules: Vec<TerraformModule>,
    pub variables: HashMap<String, serde_json::Value>,
    pub outputs: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerraformState {
    pub version: u32,
    pub resources: Vec<TerraformResource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerraformResource {
    pub mode: String,
    pub type_: String,
    pub name: String,
    pub provider: String,
    pub instances: Vec<TerraformInstance>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerraformInstance {
    pub attributes: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerraformModule {
    pub path: String,
    pub source: String,
    pub variables: HashMap<String, serde_json::Value>,
}

/// Configuration CI/CD
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CiCdConfig {
    pub github_actions: Vec<GitHubWorkflow>,
    pub gitlab_ci: Vec<GitLabPipeline>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitHubWorkflow {
    pub name: String,
    pub file: String,
    pub on: serde_json::Value,
    pub jobs: HashMap<String, GitHubJob>,
    pub permissions: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitHubJob {
    pub name: Option<String>,
    pub runs_on: serde_json::Value,
    pub steps: Vec<GitHubStep>,
    pub needs: Option<Vec<String>>,
    pub if_: Option<String>,
    pub environment: Option<String>,
    pub permissions: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitHubStep {
    pub name: Option<String>,
    pub uses: Option<String>,
    pub run: Option<String>,
    pub with: Option<HashMap<String, serde_json::Value>>,
    pub env: Option<HashMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitLabPipeline {
    pub file: String,
    pub stages: Vec<String>,
    pub jobs: HashMap<String, GitLabJob>,
    pub variables: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitLabJob {
    pub stage: Option<String>,
    pub script: Vec<String>,
    pub rules: Option<Vec<GitLabRule>>,
    pub only: Option<Vec<String>>,
    pub except: Option<Vec<String>>,
    pub environment: Option<String>,
    pub artifacts: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitLabRule {
    pub if_: Option<String>,
    pub exists: Option<Vec<String>>,
    pub changes: Option<Vec<String>>,
}

/// Configuration Docker
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerConfig {
    pub dockerfiles: Vec<DockerfileInfo>,
    pub compose_files: Vec<ComposeFileInfo>,
    pub build_args: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerfileInfo {
    pub path: String,
    pub base_image: String,
    pub stages: Vec<DockerStage>,
    pub labels: HashMap<String, String>,
    pub expose: Vec<String>,
    pub volumes: Vec<String>,
    pub entrypoint: Option<String>,
    pub cmd: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerStage {
    pub name: Option<String>,
    pub base: String,
    pub commands: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposeFileInfo {
    pub path: String,
    pub version: Option<String>,
    pub services: HashMap<String, ComposeService>,
    pub networks: HashMap<String, serde_json::Value>,
    pub volumes: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposeService {
    pub image: Option<String>,
    pub build: Option<serde_json::Value>,
    pub ports: Vec<String>,
    pub environment: HashMap<String, String>,
    pub volumes: Vec<String>,
    pub depends_on: Vec<String>,
    pub deploy: Option<ComposeDeploy>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposeDeploy {
    pub replicas: Option<u32>,
    pub resources: Option<ComposeResources>,
    pub restart_policy: Option<ComposeRestartPolicy>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposeResources {
    pub limits: Option<HashMap<String, String>>,
    pub reservations: Option<HashMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposeRestartPolicy {
    pub condition: Option<String>,
    pub delay: Option<String>,
    pub max_attempts: Option<u32>,
    pub window: Option<String>,
}

/// Configuration Base de Données
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseConfig {
    pub r#type: DatabaseType,
    pub host: String,
    pub port: u16,
    pub name: String,
    pub schemas: Vec<DatabaseSchema>,
    pub retention_policies: Vec<RetentionPolicy>,
    pub backup_config: Option<BackupConfig>,
    pub partitioning: Vec<PartitionConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DatabaseType {
    PostgreSQL,
    MySQL,
    SQLite,
    ClickHouse,
    MongoDB,
    Redis,
    Other(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseSchema {
    pub name: String,
    pub tables: Vec<DatabaseTable>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseTable {
    pub name: String,
    pub columns: Vec<DatabaseColumn>,
    pub indexes: Vec<DatabaseIndex>,
    pub partitioning: Option<TablePartitioning>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseColumn {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub default: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseIndex {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TablePartitioning {
    pub strategy: String,
    pub key: String,
    pub partitions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetentionPolicy {
    pub table: String,
    pub column: String,
    pub retention_period: String,
    pub action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupConfig {
    pub schedule: String,
    pub retention: String,
    pub storage: String,
    pub encryption: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartitionConfig {
    pub table: String,
    pub strategy: String,
    pub tier: String,
}

/// Configuration Cloud Provider
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudConfig {
    pub provider: CloudProvider,
    pub autoscaling_groups: Vec<AutoscalingGroup>,
    pub load_balancers: Vec<LoadBalancer>,
    pub storage_tiers: Vec<StorageTier>,
    pub cache_clusters: Vec<CacheCluster>,
    pub cdn: Option<CdnConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CloudProvider {
    AWS,
    GCP,
    Azure,
    Other(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoscalingGroup {
    pub name: String,
    pub min_size: u32,
    pub max_size: u32,
    pub desired_capacity: u32,
    pub cpu_target: Option<f64>,
    pub memory_target: Option<f64>,
    pub metrics: Vec<String>,
    pub launch_template: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoadBalancer {
    pub name: String,
    pub type_: String,
    pub scheme: String,
    pub listeners: Vec<Listener>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Listener {
    pub protocol: String,
    pub port: u16,
    pub target_group: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageTier {
    pub name: String,
    pub tier_type: String,
    pub lifecycle_rules: Vec<LifecycleRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LifecycleRule {
    pub id: String,
    pub prefix: Option<String>,
    pub transitions: Vec<Transition>,
    pub expiration: Option<Expiration>,
    pub abort_incomplete_multipart_upload: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transition {
    pub days: u32,
    pub storage_class: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Expiration {
    pub days: Option<u32>,
    pub date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheCluster {
    pub engine: String,
    pub node_type: String,
    pub num_nodes: u32,
    pub parameter_group: Option<String>,
    pub ttl: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CdnConfig {
    pub provider: String,
    pub distributions: Vec<CdnDistribution>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CdnDistribution {
    pub id: String,
    pub origins: Vec<CdnOrigin>,
    pub behaviors: Vec<CdnBehavior>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CdnOrigin {
    pub domain_name: String,
    pub origin_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CdnBehavior {
    pub path_pattern: String,
    pub cache_policy: String,
    pub compress: bool,
    pub viewer_protocol_policy: String,
}

/// Trait pour les collectors
pub trait ConfigCollector {
    type Config;
    type Error;

    fn collect(
        project_root: &std::path::Path,
        credentials: Option<&str>,
    ) -> impl std::future::Future<Output = Result<Self::Config, Self::Error>> + Send;
}
