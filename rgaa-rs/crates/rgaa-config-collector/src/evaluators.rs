use super::config_evidence::{ConfigEvidence, MetricType, ResourceMetric};
use rgaa_core::{ConfigEvaluationResult, CriterionStatus};

/// 3.2 — Architecture adaptative (autoscaling)
pub fn eval_3_2_architecture_adaptive(evidence: &ConfigEvidence) -> ConfigEvaluationResult {
    let mut obs = Vec::new();

    // K8s HPA
    if let Some(k8s) = &evidence.k8s {
        for hpa in &k8s.horizontal_pod_autoscalers {
            obs.push(format!(
                "HPA {}/{} : min={}, max={}, metrics={:?}",
                hpa.namespace, hpa.name, hpa.min_replicas, hpa.max_replicas, hpa.metrics
            ));
            if hpa.metrics.iter().any(|m| {
                matches!(
                    m,
                    MetricType::Resource(ResourceMetric::Cpu | ResourceMetric::Memory)
                )
            }) {
                return ConfigEvaluationResult {
                    criterion: "rgesn:3.2".into(),
                    requirement: "3.2/exigence".into(),
                    status: CriterionStatus::Pass,
                    evidence: obs,
                    remediation: None,
                };
            }
        }
        // VPA
        for vpa in &k8s.vertical_pod_autoscalers {
            obs.push(format!(
                "VPA {}/{} : mode={}, target={}",
                vpa.namespace, vpa.name, vpa.update_mode, vpa.target_ref
            ));
            if !vpa.update_mode.eq_ignore_ascii_case("off") {
                return ConfigEvaluationResult {
                    criterion: "rgesn:3.2".into(),
                    requirement: "3.2/exigence".into(),
                    status: CriterionStatus::Pass,
                    evidence: obs,
                    remediation: None,
                };
            }
        }
        // Cluster Autoscaler
        if let Some(ca) = &k8s.cluster_autoscaler {
            if ca.enabled {
                obs.push("Cluster Autoscaler activé".into());
                return ConfigEvaluationResult {
                    criterion: "rgesn:3.2".into(),
                    requirement: "3.2/exigence".into(),
                    status: CriterionStatus::Pass,
                    evidence: obs,
                    remediation: None,
                };
            }
        }
    }

    // Cloud Autoscaling Groups
    if let Some(cloud) = &evidence.cloud {
        for asg in &cloud.autoscaling_groups {
            obs.push(format!(
                "ASG {} : min={}, max={}, desired={}, cpu_target={:?}",
                asg.name, asg.min_size, asg.max_size, asg.desired_capacity, asg.cpu_target
            ));
            if asg.cpu_target.is_some() || asg.memory_target.is_some() {
                return ConfigEvaluationResult {
                    criterion: "rgesn:3.2".into(),
                    requirement: "3.2/exigence".into(),
                    status: CriterionStatus::Pass,
                    evidence: obs,
                    remediation: None,
                };
            }
        }
    }

    ConfigEvaluationResult {
        criterion: "rgesn:3.2".into(),
        requirement: "3.2/exigence".into(),
        status: CriterionStatus::NeedsReview,
        evidence: if obs.is_empty() { vec!["Aucun autoscaling détecté (K8s HPA/VPA, Cluster Autoscaler, Cloud ASG)".into()] } else { obs },
        remediation: Some("Configurez HPA Kubernetes (CPU/RAM), VPA, Cluster Autoscaler, ou Cloud Autoscaling Groups avec métriques CPU/RAM".into()),
    }
}

/// 3.5 — Mises à jour correctives indépendantes (CI/CD)
pub fn eval_3_5_corrective_independent(evidence: &ConfigEvidence) -> ConfigEvaluationResult {
    let mut obs = Vec::new();

    if let Some(ci) = &evidence.ci_cd {
        for wf in &ci.github_actions {
            let mut has_hotfix = false;
            let mut has_independent_deploy = false;

            for job in wf.jobs.values() {
                // Vérifie déclencheur hotfix
                if let Some(on) = wf.on.as_object() {
                    if on.contains_key("workflow_dispatch") {
                        has_hotfix = true;
                    }
                }

                for step in &job.steps {
                    if let Some(run) = &step.run {
                        let run_lower = run.to_lowercase();
                        if run_lower.contains("hotfix")
                            || run_lower.contains("patch")
                            || run_lower.contains("correctif")
                        {
                            has_hotfix = true;
                        }
                        if run_lower.contains("deploy")
                            && !run_lower.contains("build")
                            && job.environment.is_some()
                        {
                            has_independent_deploy = true;
                        }
                    }
                }
            }

            if has_hotfix && has_independent_deploy {
                obs.push(format!(
                    "Workflow {} : hotfix + déploiement indépendant détectés",
                    wf.name
                ));
                return ConfigEvaluationResult {
                    criterion: "rgesn:3.5".into(),
                    requirement: "3.5/exigence".into(),
                    status: CriterionStatus::Pass,
                    evidence: obs,
                    remediation: None,
                };
            } else {
                obs.push(format!(
                    "Workflow {} : hotfix={}, independent_deploy={}",
                    wf.name, has_hotfix, has_independent_deploy
                ));
            }
        }

        // GitLab CI
        for pipeline in &ci.gitlab_ci {
            for (job_name, job) in &pipeline.jobs {
                let script = job.script.join(" ");
                let has_hotfix =
                    script.to_lowercase().contains("hotfix") || job_name.contains("hotfix");
                let has_deploy =
                    script.to_lowercase().contains("deploy") && job.environment.is_some();

                if has_hotfix && has_deploy {
                    obs.push(format!(
                        "GitLab job {} : hotfix + deploy détectés",
                        job_name
                    ));
                    return ConfigEvaluationResult {
                        criterion: "rgesn:3.5".into(),
                        requirement: "3.5/exigence".into(),
                        status: CriterionStatus::Pass,
                        evidence: obs,
                        remediation: None,
                    };
                }
            }
        }
    }

    ConfigEvaluationResult {
        criterion: "rgesn:3.5".into(),
        requirement: "3.5/exigence".into(),
        status: if obs.is_empty() {
            CriterionStatus::NeedsReview
        } else {
            CriterionStatus::Fail
        },
        evidence: if obs.is_empty() { vec!["Aucun pipeline CI/CD détecté (.github/workflows, .gitlab-ci.yml)".into()] } else { obs },
        remediation: Some("Ajoutez un workflow hotfix avec déclencheur manuel (workflow_dispatch) et déploiement indépendant vers un environnement".into()),
    }
}

/// 3.6 — Mises à jour incrémentielles (Docker layers, delta)
pub fn eval_3_6_incremental_updates(evidence: &ConfigEvidence) -> ConfigEvaluationResult {
    let mut obs = Vec::new();

    // Docker multi-stage
    if let Some(docker) = &evidence.docker {
        for df in &docker.dockerfiles {
            let stage_count = df.stages.len();
            obs.push(format!("Dockerfile {} : {} stages", df.path, stage_count));
            if stage_count >= 2 {
                // Vérifie COPY --from
                for stage in &df.stages {
                    for cmd in &stage.commands {
                        if cmd.contains("COPY --from") || cmd.contains("--from=") {
                            obs.push("COPY --from détecté (build incrémental)".into());
                            return ConfigEvaluationResult {
                                criterion: "rgesn:3.6".into(),
                                requirement: "3.6/exigence".into(),
                                status: CriterionStatus::Pass,
                                evidence: obs,
                                remediation: None,
                            };
                        }
                    }
                }
            }
        }

        // Docker Compose build
        for cf in &docker.compose_files {
            for (name, svc) in &cf.services {
                if svc.build.is_some() {
                    obs.push(format!("Compose service {} : build configuré", name));
                }
            }
        }
    }

    // Terraform modules (code incrémental)
    if let Some(tf) = &evidence.terraform {
        if !tf.modules.is_empty() {
            obs.push(format!("Terraform : {} modules détectés", tf.modules.len()));
        }
    }

    ConfigEvaluationResult {
        criterion: "rgesn:3.6".into(),
        requirement: "3.6/exigence".into(),
        status: CriterionStatus::NeedsReview,
        evidence: if obs.is_empty() {
            vec!["Aucun build incrémental détecté (Docker multi-stage, Terraform modules)".into()]
        } else {
            obs
        },
        remediation: Some(
            "Utilisez Docker multi-stage avec COPY --from, Terraform modules, ou build cache CI/CD"
                .into(),
        ),
    }
}

/// 3.7 — Optimisation environnements dev/preprod
pub fn eval_3_7_env_optimization(evidence: &ConfigEvidence) -> ConfigEvaluationResult {
    let mut obs = Vec::new();

    // K8s LimitRange / ResourceQuota
    if let Some(k8s) = &evidence.k8s {
        for lr in &k8s.limit_ranges {
            obs.push(format!(
                "LimitRange {}/{} : limits={:?}",
                lr.namespace, lr.name, lr.limits
            ));
        }
        for rq in &k8s.resource_quotas {
            obs.push(format!(
                "ResourceQuota {}/{} : hard={:?}",
                rq.namespace, rq.name, rq.hard
            ));
        }
    }

    // Docker Compose resources
    if let Some(docker) = &evidence.docker {
        for cf in &docker.compose_files {
            for (name, svc) in &cf.services {
                if let Some(deploy) = &svc.deploy {
                    if let Some(resources) = &deploy.resources {
                        obs.push(format!(
                            "Compose {} : limits={:?}, reservations={:?}",
                            name, resources.limits, resources.reservations
                        ));
                    }
                }
            }
        }
    }

    // Terraform resources (cloud)
    if let Some(tf) = &evidence.terraform {
        if let Some(state) = &tf.state {
            for res in &state.resources {
                if res.type_.contains("instance")
                    || res.type_.contains("container")
                    || res.type_.contains("function")
                {
                    obs.push(format!("Terraform resource : {} ({})", res.name, res.type_));
                }
            }
        }
    }

    ConfigEvaluationResult {
        criterion: "rgesn:3.7".into(),
        requirement: "3.7/profils".into(),
        status: CriterionStatus::NeedsReview,
        evidence: if obs.is_empty() { vec!["Aucune limite de ressources détectée (K8s LimitRange/Quota, Docker Compose deploy.resources, Terraform)".into()] } else { obs },
        remediation: Some("Définissez limits/requests CPU/RAM dans K8s (LimitRange, ResourceQuota), Docker Compose (deploy.resources), ou Terraform (instance sizing)".into()),
    }
}

/// 7.1 — Cache serveur
pub fn eval_7_1_server_cache(evidence: &ConfigEvidence) -> ConfigEvaluationResult {
    let mut obs = Vec::new();

    // Cloud cache clusters
    if let Some(cloud) = &evidence.cloud {
        for cache in &cloud.cache_clusters {
            obs.push(format!(
                "Cache cluster {} : engine={}, nodes={}, ttl={:?}",
                cache.engine, cache.node_type, cache.num_nodes, cache.ttl
            ));
        }
    }

    // Terraform cache resources
    if let Some(tf) = &evidence.terraform {
        if let Some(state) = &tf.state {
            for res in &state.resources {
                if res.type_.contains("cache")
                    || res.type_.contains("redis")
                    || res.type_.contains("memcached")
                {
                    obs.push(format!(
                        "Terraform cache resource : {} ({})",
                        res.name, res.type_
                    ));
                }
            }
        }
    }

    // Docker Redis/Memcached
    if let Some(docker) = &evidence.docker {
        for cf in &docker.compose_files {
            for (name, svc) in &cf.services {
                if let Some(img) = &svc.image {
                    if img.contains("redis") || img.contains("memcached") {
                        obs.push(format!("Compose {} : cache image={}", name, img));
                    }
                }
            }
        }
    }

    ConfigEvaluationResult {
        criterion: "rgesn:7.1".into(),
        requirement: "7.1/donnees".into(),
        status: CriterionStatus::NeedsReview,
        evidence: if obs.is_empty() { vec!["Aucun cache serveur détecté (Redis, Memcached, Cloud cache clusters)".into()] } else { obs },
        remediation: Some("Déployez Redis/Memcached (Docker, K8s, Cloud ElastiCache/Memorystore/Azure Cache) avec TTL configuré".into()),
    }
}

/// 7.2 — Rétention données
pub fn eval_7_2_data_retention(evidence: &ConfigEvidence) -> ConfigEvaluationResult {
    let mut obs = Vec::new();

    // DB retention policies
    for db in &evidence.databases {
        for policy in &db.retention_policies {
            obs.push(format!(
                "DB {} : table={}, column={}, retention={}, action={}",
                db.name, policy.table, policy.column, policy.retention_period, policy.action
            ));
        }
        if !db.retention_policies.is_empty() {
            return ConfigEvaluationResult {
                criterion: "rgesn:7.2".into(),
                requirement: "7.2/donnees".into(),
                status: CriterionStatus::Pass,
                evidence: obs,
                remediation: None,
            };
        }

        // Backup config
        if let Some(backup) = &db.backup_config {
            obs.push(format!(
                "Backup {} : schedule={}, retention={}, storage={}",
                db.name, backup.schedule, backup.retention, backup.storage
            ));
        }

        // Partitioning
        for part in &db.partitioning {
            obs.push(format!(
                "Partition {} : table={}, strategy={}, tier={}",
                db.name, part.table, part.strategy, part.tier
            ));
        }
    }

    // S3/Cloud lifecycle
    if let Some(cloud) = &evidence.cloud {
        for tier in &cloud.storage_tiers {
            for rule in &tier.lifecycle_rules {
                obs.push(format!(
                    "Lifecycle {} : transitions={:?}, expiration={:?}",
                    rule.id, rule.transitions, rule.expiration
                ));
            }
            if !tier.lifecycle_rules.is_empty() {
                return ConfigEvaluationResult {
                    criterion: "rgesn:7.2".into(),
                    requirement: "7.2/donnees".into(),
                    status: CriterionStatus::Pass,
                    evidence: obs,
                    remediation: None,
                };
            }
        }
    }

    // Terraform lifecycle
    if let Some(tf) = &evidence.terraform {
        if let Some(state) = &tf.state {
            for res in &state.resources {
                if res.type_.contains("s3_bucket") || res.type_.contains("storage_bucket") {
                    obs.push(format!("Terraform bucket : {} ({})", res.name, res.type_));
                }
            }
        }
    }

    ConfigEvaluationResult {
        criterion: "rgesn:7.2".into(),
        requirement: "7.2/donnees".into(),
        status: CriterionStatus::NeedsReview,
        evidence: if obs.is_empty() { vec!["Aucune politique de rétention détectée (DB, S3 lifecycle, Terraform)".into()] } else { obs },
        remediation: Some("Configurez TTL/retention en DB (PARTITION BY, cron jobs), S3 lifecycle rules (transitions vers Glacier, expiration), ou Terraform bucket lifecycle".into()),
    }
}

/// 7.4 — Mécanisme consensus (blockchain)
pub fn eval_7_4_consensus(evidence: &ConfigEvidence) -> ConfigEvaluationResult {
    let mut obs = Vec::new();

    // Cloud blockchain services
    if let Some(cloud) = &evidence.cloud {
        for asg in &cloud.autoscaling_groups {
            if asg.name.contains("blockchain")
                || asg.name.contains("validator")
                || asg.name.contains("node")
            {
                obs.push(format!("ASG potentiellement blockchain : {}", asg.name));
            }
        }
    }

    // Docker blockchain nodes
    if let Some(docker) = &evidence.docker {
        for df in &docker.dockerfiles {
            for stage in &df.stages {
                for cmd in &stage.commands {
                    let cmd_lower = cmd.to_lowercase();
                    if cmd_lower.contains("geth")
                        || cmd_lower.contains("besu")
                        || cmd_lower.contains("nethermind")
                        || cmd_lower.contains("validator")
                        || cmd_lower.contains("consensus")
                    {
                        obs.push(format!(
                            "Dockerfile {} : commande blockchain détectée",
                            df.path
                        ));
                    }
                }
            }
        }
    }

    ConfigEvaluationResult {
        criterion: "rgesn:7.4".into(),
        requirement: "7.4/exigence".into(),
        status: CriterionStatus::NeedsReview,
        evidence: if obs.is_empty() {
            vec!["Aucun mécanisme consensus détecté (non applicable si service non blockchain)".into()]
        } else { obs },
        remediation: Some("Si blockchain : documentez le mécanisme (PoS, PoW, PoA) et son efficacité énergétique. Sinon : N/A".into()),
    }
}

/// 8.8 — Données chaudes/froides séparées
pub fn eval_8_8_hot_cold_separation(evidence: &ConfigEvidence) -> ConfigEvaluationResult {
    let mut obs = Vec::new();

    // DB partitioning tiers
    for db in &evidence.databases {
        for part in &db.partitioning {
            obs.push(format!(
                "DB {} : table={}, tier={}, strategy={}",
                db.name, part.table, part.tier, part.strategy
            ));
        }
        if !db.partitioning.is_empty() {
            return ConfigEvaluationResult {
                criterion: "rgesn:8.8".into(),
                requirement: "8.8/donnees".into(),
                status: CriterionStatus::Pass,
                evidence: obs,
                remediation: None,
            };
        }
    }

    // S3/Cloud storage tiers
    if let Some(cloud) = &evidence.cloud {
        for tier in &cloud.storage_tiers {
            obs.push(format!(
                "Storage tier {} : type={}, lifecycle_rules={}",
                tier.name,
                tier.tier_type,
                tier.lifecycle_rules.len()
            ));
            for rule in &tier.lifecycle_rules {
                for trans in &rule.transitions {
                    obs.push(format!(
                        "  Transition {}j -> {}",
                        trans.days, trans.storage_class
                    ));
                }
            }
            if !tier.lifecycle_rules.is_empty() {
                return ConfigEvaluationResult {
                    criterion: "rgesn:8.8".into(),
                    requirement: "8.8/donnees".into(),
                    status: CriterionStatus::Pass,
                    evidence: obs,
                    remediation: None,
                };
            }
        }
    }

    // Terraform buckets with lifecycle
    if let Some(tf) = &evidence.terraform {
        if let Some(state) = &tf.state {
            for res in &state.resources {
                if res.type_.contains("s3_bucket") || res.type_.contains("storage_bucket") {
                    obs.push(format!("Terraform bucket : {} ({})", res.name, res.type_));
                }
            }
        }
    }

    ConfigEvaluationResult {
        criterion: "rgesn:8.8".into(),
        requirement: "8.8/donnees".into(),
        status: CriterionStatus::NeedsReview,
        evidence: if obs.is_empty() { vec!["Aucune séparation chaude/froide détectée (DB partitioning, S3 lifecycle, ClickHouse tiers)".into()] } else { obs },
        remediation: Some("Séparez données chaudes/froides : DB partitioning (range/hash), S3 lifecycle (Standard -> IA -> Glacier), ClickHouse tiers, ou tiered storage".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::config_evidence::ConfigEvidence;
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn all_evaluators_return_results() {
        let evidence = ConfigEvidence::default();
        let r1 = eval_3_2_architecture_adaptive(&evidence);
        let r2 = eval_3_5_corrective_independent(&evidence);
        let r3 = eval_3_6_incremental_updates(&evidence);
        let r4 = eval_3_7_env_optimization(&evidence);
        let r5 = eval_7_1_server_cache(&evidence);
        let r6 = eval_7_2_data_retention(&evidence);
        let r7 = eval_7_4_consensus(&evidence);
        let r8 = eval_8_8_hot_cold_separation(&evidence);

        assert_eq!(r1.criterion, "rgesn:3.2");
        assert_eq!(r2.criterion, "rgesn:3.5");
        assert_eq!(r3.criterion, "rgesn:3.6");
        assert_eq!(r4.criterion, "rgesn:3.7");
        assert_eq!(r5.criterion, "rgesn:7.1");
        assert_eq!(r6.criterion, "rgesn:7.2");
        assert_eq!(r7.criterion, "rgesn:7.4");
        assert_eq!(r8.criterion, "rgesn:8.8");
        assert_eq!(r2.status, CriterionStatus::NeedsReview);
        assert_eq!(r3.status, CriterionStatus::NeedsReview);
        assert_eq!(r6.status, CriterionStatus::NeedsReview);
        assert_eq!(r8.status, CriterionStatus::NeedsReview);
    }

    #[test]
    fn disabled_vpa_is_not_a_pass() {
        let evidence = ConfigEvidence {
            k8s: Some(super::super::config_evidence::K8sConfig {
                horizontal_pod_autoscalers: vec![],
                vertical_pod_autoscalers: vec![super::super::config_evidence::VPA {
                    name: "api".into(),
                    namespace: "default".into(),
                    target_ref: "Deployment/api".into(),
                    update_mode: "Off".into(),
                }],
                cluster_autoscaler: None,
                resource_quotas: vec![],
                limit_ranges: vec![],
                namespaces: vec!["default".into()],
            }),
            ..ConfigEvidence::default()
        };

        assert_ne!(
            eval_3_2_architecture_adaptive(&evidence).status,
            CriterionStatus::Pass
        );
    }

    #[test]
    fn generic_push_and_environment_are_not_hotfix_evidence() {
        let mut jobs = HashMap::new();
        jobs.insert(
            "deploy".into(),
            super::super::config_evidence::GitHubJob {
                name: Some("deploy".into()),
                runs_on: serde_json::json!("ubuntu-latest"),
                steps: vec![],
                needs: None,
                if_: None,
                environment: Some("production".into()),
                permissions: None,
            },
        );
        let evidence = ConfigEvidence {
            ci_cd: Some(super::super::config_evidence::CiCdConfig {
                github_actions: vec![super::super::config_evidence::GitHubWorkflow {
                    name: "deploy".into(),
                    file: ".github/workflows/deploy.yml".into(),
                    on: serde_json::json!({"push": {}}),
                    jobs,
                    permissions: None,
                }],
                gitlab_ci: vec![],
            }),
            ..ConfigEvidence::default()
        };

        assert_ne!(
            eval_3_5_corrective_independent(&evidence).status,
            CriterionStatus::Pass
        );
    }

    #[test]
    fn terraform_module_alone_is_not_incremental_delivery_evidence() {
        let evidence = ConfigEvidence {
            terraform: Some(super::super::config_evidence::TerraformConfig {
                state: None,
                modules: vec![super::super::config_evidence::TerraformModule {
                    path: "main.tf".into(),
                    source: "local".into(),
                    variables: HashMap::new(),
                }],
                variables: HashMap::new(),
                outputs: HashMap::new(),
            }),
            ..ConfigEvidence::default()
        };

        assert_ne!(
            eval_3_6_incremental_updates(&evidence).status,
            CriterionStatus::Pass
        );
    }
}
