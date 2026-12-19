# rgaa-config-collector — Design Document

## Objectif
Collecter la configuration projet/serveur pour trancher les 8 critères RGESN de nature `configuration`, non observables depuis la page publique.

## Critères Cibles (8)

| Critère | Exigence | Preuve Requise |
|---------|----------|----------------|
| 3.2 | Architecture adaptative | Config autoscaling (K8s HPA, cloud provider) |
| 3.5 | Mises à jour correctives indépendantes | CI/CD pipeline, release manifests |
| 3.6 | Mises à jour incrémentielles | Build system, Docker layers, delta deployments |
| 3.7 | Optimisation env dev/preprod | Terraform/Helm/K8s manifests, resource limits |
| 7.1 | Cache serveur | Redis/Memcached config, TTLs, headers internes |
| 7.2 | Rétention données | DB schemas, TTLs, cron archivage, backup policies |
| 7.4 | Mécanisme consensus | Node config blockchain (si applicable) |
| 8.8 | Données chaudes/froides | S3 lifecycle, DB partitioning, ClickHouse tiers |

## Architecture

```
┌─────────────────────────────────────────────────────────────────┐
│                    rgaa-config-collector                        │
├─────────────────────────────────────────────────────────────────┤
│  Collectors (implémentent ConfigCollector trait)                │
│  ├── K8sCollector        → kubectl, Helm, Kustomize             │
│  ├── TerraformCollector  → tfstate, .tf files                   │
│  ├── GitHubActionsCollector → .github/workflows/*.yml           │
│  ├── GitLabCICollector   → .gitlab-ci.yml                       │
│  ├── DockerCollector     → Dockerfile, docker-compose.yml       │
│  ├── DBCollector         → migrations, schema.sql, ORM config   │
│  ├── CloudProviderCollector → AWS/GCP/Azure APIs (optionnel)    │
│  └── CustomCollector     → Extensible pour configs maison       │
├─────────────────────────────────────────────────────────────────┤
│  Normalizer → ConfigEvidence (structure unifiée)                │
├─────────────────────────────────────────────────────────────────┤
│  Evaluators (un par critère config)                             │
│  ├── eval_3_2_architecture_adaptive()                          │
│  ├── eval_3_5_corrective_independent()                         │
│  ├── eval_3_6_incremental_updates()                            │
│  ├── eval_3_7_env_optimization()                               │
│  ├── eval_7_1_server_cache()                                   │
│  ├── eval_7_2_data_retention()                                 │
│  ├── eval_7_4_consensus()                                      │
│  └── eval_8_8_hot_cold_separation()                            │
└─────────────────────────────────────────────────────────────────┘
```

## Structures de Données

```rust
// Preuve de configuration unifiée
pub struct ConfigEvidence {
    pub k8s: Option<K8sConfig>,
    pub terraform: Option<TerraformConfig>,
    pub ci_cd: Option<CiCdConfig>,
    pub docker: Option<DockerConfig>,
    pub databases: Vec<DatabaseConfig>,
    pub cloud: Option<CloudConfig>,
    pub custom: HashMap<String, serde_json::Value>,
}

// Résultat d'évaluation config
pub struct ConfigCheckResult {
    pub criterion: String,           // ex: "rgesn:3.2"
    pub requirement: String,         // ex: "3.2/exigence"
    pub status: ConfigStatus,        // Pass | Fail | NeedsReview | NotApplicable
    pub evidence: Vec<String>,       // Observations factuelles
    pub remediation: Option<String>, // Si Fail
}
```

## Intégration dans l'Audit

```rust
// Dans rgaa-audit-rgesn/src/lib.rs
pub fn auditer_avec(
    capture: Option<&NetworkCapture>,
    page_evidence: Option<&PageEvidence>,
    config_evidence: Option<&ConfigEvidence>,  // NOUVEAU
    declaration: Option<&Declaration>,
    date: &str,
    seuils: Option<&Seuils>,
    cle_signature: Option<&ReviewSigningKey>,
) -> RapportRgesn
```

Pour les critères `NaturePreuve::Configuration` :
- Sans `config_evidence` → `NeedsReview` + motif "config non fournie"
- Avec `config_evidence` → Exécute l'evaluateur dédié

## Priorité d'Implémentation

| Phase | Collectors | Critères Couverts |
|-------|------------|-------------------|
| 1 | K8s + GitHub Actions + Docker | 3.2, 3.5, 3.6, 3.7 |
| 2 | Terraform + DB (PostgreSQL/MySQL) | 7.1, 7.2, 8.8 |
| 3 | Cloud Provider (AWS/GCP) + GitLab CI | 7.4, compléments |

## Exemple: Évaluateur 3.2

```rust
fn eval_3_2_architecture_adaptive(evidence: &ConfigEvidence) -> ConfigCheckResult {
    let mut observations = vec![];
    
    // Vérifie K8s HPA
    if let Some(k8s) = &evidence.k8s {
        for hpa in &k8s.horizontal_pod_autoscalers {
            observations.push(format!("HPA trouvé: {} (min: {}, max: {})", 
                hpa.name, hpa.min_replicas, hpa.max_replicas));
            if hpa.metrics.contains(&MetricType::Resource(ResourceMetric::Cpu)) {
                return ConfigCheckResult {
                    criterion: "rgesn:3.2".into(),
                    requirement: "3.2/exigence".into(),
                    status: ConfigStatus::Pass,
                    evidence: observations,
                    remediation: None,
                };
            }
        }
    }
    
    // Vérifie cloud autoscaling (AWS ASG, GCP MIG)
    if let Some(cloud) = &evidence.cloud {
        for asg in &cloud.autoscaling_groups {
            observations.push(format!("ASG/MIG: {} (CPU target: {})", 
                asg.name, asg.cpu_target.unwrap_or("non configuré")));
            if asg.cpu_target.is_some() {
                return ConfigCheckResult { status: ConfigStatus::Pass, ... };
            }
        }
    }
    
    ConfigCheckResult {
        status: ConfigStatus::Fail,
        evidence: observations,
        remediation: Some("Configurez HPA Kubernetes ou Autoscaling Groups cloud avec métriques CPU/RAM".into()),
    }
}
```

## Sécurité & Secrets

- **Aucun secret** dans `ConfigEvidence` (masquage automatique tokens, passwords, keys)
- Collectors lisent **fichiers locaux** ou **APIs read-only** avec permissions minimales
- `ConfigEvidence` sérialisé sans secrets pour l'audit trail

## Tests

- Fixtures par collector (fichiers K8s, tfstate, workflows GH actions)
- Tests d'intégration: `cargo test -p rgaa-config-collector`
- Mock providers pour tests unitaires sans cloud réel