use super::config_evidence::{
    ConfigEvidence, K8sConfig, MetricType, ResourceMetric, CiCdConfig, GitHubWorkflow, GitHubJob,
    DockerConfig, ComposeFileInfo, ComposeService, DatabaseConfig, DatabaseType, RetentionPolicy,
    BackupConfig, PartitionConfig, CloudConfig, AutoscalingGroup, StorageTier, LifecycleRule,
    Transition, CacheCluster,
};
use rgaa_core::{ConfigEvaluationResult, CriterionStatus};

/// 3.2 — Architecture adaptative (autoscaling)
pub fn eval_3_2_architecture_adaptive(evidence: &ConfigEvidence) -> ConfigEvaluationResult {
    let mut obs = Vec::new();

    // K8s HPA
    if let Some(k8s) = &evidence.k8s {
        for hpa in &k8s.horizontal_pod_autoscalers {
            obs.push(format!("HPA {}/{} : min={}, max={}, metrics={:?}",
                hpa.namespace, hpa.name, hpa.min_replicas, hpa.max_replicas, hpa.metrics));
            if hpa.metrics.iter().any(|m| matches!(m, MetricType::Resource(ResourceMetric::Cpu | ResourceMetric::Memory))) {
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
            obs.push(format!("VPA {}/{} : mode={}, target={}",
                vpa.namespace, vpa.name, vpa.update_mode, vpa.target_ref));
            return ConfigEvaluationResult {
                criterion: "rgesn:3.2".into(),
                requirement: "3.2/exigence".into(),
                status: CriterionStatus::Pass,
                evidence: obs,
                remediation: None,
            };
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
            obs.push(format!("ASG {} : min={}, max={}, desired={}, cpu_target={:?}",
                asg.name, asg.min_size, asg.max_size, asg.desired_capacity, asg.cpu_target));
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

    ConfigCheckResult {
        criterion: "rgesn:3.2".into(),
        requirement: "3.2/exigence".into(),
        status: CriterionStatus::Fail,
        evidence: if obs.is_empty() { vec!["Aucun autoscaling détecté (K8s HPA/VPA, Cluster Autoscaler, Cloud ASG)".into()] } else { obs },
        remediation: Some("Configurez HPA Kubernetes (CPU/RAM), VPA, Cluster Autoscaler, ou Cloud Autoscaling Groups avec métriques CPU/RAM".into()),
    }
}

/// 3.5 — Mises à jour correctives indépendantes (CI/CD)
pub fn eval_3_5_corrective_independent(evidence: &ConfigEvidence) -> ConfigCheckResult {
    let mut obs = Vec::new();

    if let Some(ci) = &evidence.ci_cd {
        for wf in &ci.github_actions {
            let mut has_hotfix = false;
            let mut has_independent_deploy = false;

            for (job_name, job) in &wf.jobs {
                // Vérifie déclencheur hotfix
                if let Some(on) = wf.on.as_object() {
                    if on.contains_key("workflow_dispatch") || on.contains_key("push") {
                        has_hotfix = true;
                    }
                }

                // Vérifie déploiement indépendant (environment, needs)
                if job.environment.is_some() {
                    has_independent_deploy = true;
                }

                for step in &job.steps {
                    if let Some(run) = &step.run {
                        let run_lower = run.to_lowercase();
                        if run_lower.contains("hotfix") || run_lower.contains("patch") || run_lower.contains("correctif") {
                            has_hotfix = true;
                        }
                        if run_lower.contains("deploy") && !run_lower.contains("build") {
                            has_independent_deploy = true;
                        }
                    }
                }
            }

            if has_hotfix && has_independent_deploy {
                obs.push(format!("Workflow {} : hotfix + déploiement indépendant détectés", wf.name));
                return ConfigEvaluationResult {
                    criterion: "rgesn:3.5".into(),
                    requirement: "3.5/exigence".into(),
                    status: CriterionStatus::Pass,
                    evidence: obs,
                    remediation: None,
                };
            } else {
                obs.push(format!("Workflow {} : hotfix={}, independent_deploy={}", wf.name, has_hotfix, has_independent_deploy));
            }
        }

        // GitLab CI
        for pipeline in &ci.gitlab_ci {
            for (job_name, job) in &pipeline.jobs {
                let script = job.script.join(" ");
                let has_hotfix = script.to_lowercase().contains("hotfix") || job_name.contains("hotfix");
                let has_deploy = script.to_lowercase().contains("deploy") && job.environment.is_some();

                if has_hotfix && has_deploy {
                    obs.push(format!("GitLab job {} : hotfix + deploy détectés", job_name));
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

    ConfigCheckResult {
        criterion: "rgesn:3.5".into(),
        requirement: "3.5/exigence".into(),
        status: CriterionStatus::Fail,
        evidence: if obs.is_empty() { vec!["Aucun pipeline CI/CD détecté (.github/workflows, .gitlab-ci.yml)".into()] } else { obs },
        remediation: Some("Ajoutez un workflow hotfix avec déclencheur manuel (workflow_dispatch) et déploiement indépendant vers un environnement".into()),
    }
}

/// 3.6 — Mises à jour incrémentielles (Docker layers, delta)
pub fn eval_3_6_incremental_updates(evidence: &ConfigEvidence) -> ConfigCheckResult {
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
            return ConfigEvaluationResult {
                criterion: "rgesn:3.6".into(),
                requirement: "3.6/exigence".into(),
                status: CriterionStatus::Pass,
                evidence: obs,
                remediation: None,
            };
        }
    }

    ConfigCheckResult {
        criterion: "rgesn:3.6".into(),
        requirement: "3.6/exigence".into(),
        status: if obs.is_empty() { CriterionStatus::Fail } else { CriterionStatus::NeedsReview },
        evidence: if obs.is_empty() { vec!["Aucun build incrémental détecté (Docker multi-stage, Terraform modules)".into()] } else { obs },
        remediation: Some("Utilisez Docker multi-stage avec COPY --from, Terraform modules, ou build cache CI/CD".into()),
    }
}

/// 3.7 — Optimisation environnements dev/preprod
pub fn eval_3_7_env_optimization(evidence: &ConfigEvidence) -> ConfigCheckResult {
    let mut obs = Vec::new();
    let mut has_limits = false;

    // K8s LimitRange / ResourceQuota
    if let Some(k8s) = &evidence.k8s {
        for lr in &k8s.limit_ranges {
            obs.push(format!("LimitRange {}/{} : limits={:?}", lr.namespace, lr.name, lr.limits));
            has_limits = true;
        }
        for rq in &k8s.resource_quotas {
            obs.push(format!("ResourceQuota {}/{} : hard={:?}", rq.namespace, rq.name, rq.hard));
            has_limits = true;
        }
    }

    // Docker Compose resources
    if let Some(docker) = &evidence.docker {
        for cf in &docker.compose_files {
            for (name, svc) in &cf.services {
                if let Some(deploy) = &svc.deploy {
                    if let Some(resources) = &deploy.resources {
                        obs.push(format!("Compose {} : limits={:?}, reservations={:?}", name, resources.limits, resources.reservations));
                        has_limits = true;
                    }
                }
            }
        }
    }

    // Terraform resources (cloud)
    if let Some(tf) = &evidence.terraform {
        if let Some(state) = &tf.state {
            for res in &state.resources {
                if res.type_.contains("instance") || res.type_.contains("container") || res.type_.contains("function") {
                    obs.push(format!("Terraform resource : {} ({})", res.name, res.type_));
                }
            }
        }
    }

    ConfigCheckResult {
        criterion: "rgesn:3.7".into(),
        requirement: "3.7/profils".into(),
        status: if has_limits { CriterionStatus::Pass } else { CriterionStatus::Fail },
        evidence: if obs.is_empty() { vec!["Aucune limite de ressources détectée (K8s LimitRange/Quota, Docker Compose deploy.resources, Terraform)".into()] } else { obs },
        remediation: Some("Définissez limits/requests CPU/RAM dans K8s (LimitRange, ResourceQuota), Docker Compose (deploy.resources), ou Terraform (instance sizing)".into()),
    }
}

/// 7.1 — Cache serveur
pub fn eval_7_1_server_cache(evidence: &ConfigEvidence) -> ConfigCheckResult {
    let mut obs = Vec::new();

    // Cloud cache clusters
    if let Some(cloud) = &evidence.cloud {
        for cache in &cloud.cache_clusters {
            obs.push(format!("Cache cluster {} : engine={}, nodes={}, ttl={:?}", cache.engine, cache.node_type, cache.num_nodes, cache.ttl));
            return ConfigEvaluationResult {
                criterion: "rgesn:7.1".into(),
                requirement: "7.1/donnees".into(),
                status: CriterionStatus::Pass,
                evidence: obs,
                remediation: None,
            };
        }
    }

    // Terraform cache resources
    if let Some(tf) = &evidence.terraform {
        if let Some(state) = &tf.state {
            for res in &state.resources {
                if res.type_.contains("cache") || res.type_.contains("redis") || res.type_.contains("memcached") {
                    obs.push(format!("Terraform cache resource : {} ({})", res.name, res.type_));
                    return ConfigEvaluationResult {
                        criterion: "rgesn:7.1".into(),
                        requirement: "7.1/donnees".into(),
                        status: CriterionStatus::Pass,
                        evidence: obs,
                        remediation: None,
                    };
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
                        return ConfigEvaluationResult {
                            criterion: "rgesn:7.1".into(),
                            requirement: "7.1/donnees".into(),
                            status: CriterionStatus::Pass,
                            evidence: obs,
                            remediation: None,
                        };
                    }
                }
            }
        }
    }

    ConfigCheckResult {
        criterion: "rgesn:7.1".into(),
        requirement: "7.1/donnees".into(),
        status: CriterionStatus::Fail,
        evidence: if obs.is_empty() { vec!["Aucun cache serveur détecté (Redis, Memcached, Cloud cache clusters)".into()] } else { obs },
        remediation: Some("Déployez Redis/Memcached (Docker, K8s, Cloud ElastiCache/Memorystore/Azure Cache) avec TTL configuré".into()),
    }
}

/// 7.2 — Rétention données
pub fn eval_7_2_data_retention(evidence: &ConfigEvidence) -> ConfigCheckResult {
    let mut obs = Vec::new();

    // DB retention policies
    for db in &evidence.databases {
        for policy in &db.retention_policies {
            obs.push(format!("DB {} : table={}, column={}, retention={}, action={}",
                db.name, policy.table, policy.column, policy.retention_period, policy.action));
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
            obs.push(format!("Backup {} : schedule={}, retention={}, storage={}",
                db.name, backup.schedule, backup.retention, backup.storage));
        }

        // Partitioning
        for part in &db.partitioning {
            obs.push(format!("Partition {} : table={}, strategy={}, tier={}",
                db.name, part.table, part.strategy, part.tier));
        }
    }

    // S3/Cloud lifecycle
    if let Some(cloud) = &evidence.cloud {
        for tier in &cloud.storage_tiers {
            for rule in &tier.lifecycle_rules {
                obs.push(format!("Lifecycle {} : transitions={:?}, expiration={:?}",
                    rule.id, rule.transitions, rule.expiration));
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

    ConfigCheckResult {
        criterion: "rgesn:7.2".into(),
        requirement: "7.2/donnees".into(),
        status: if obs.is_empty() { CriterionStatus::Fail } else { CriterionStatus::NeedsReview },
        evidence: if obs.is_empty() { vec!["Aucune politique de rétention détectée (DB, S3 lifecycle, Terraform)".into()] } else { obs },
        remediation: Some("Configurez TTL/retention en DB (PARTITION BY, cron jobs), S3 lifecycle rules (transitions vers Glacier, expiration), ou Terraform bucket lifecycle".into()),
    }
}

/// 7.4 — Mécanisme consensus (blockchain)
pub fn eval_7_4_consensus(evidence: &ConfigEvidence) -> ConfigCheckResult {
    let mut obs = Vec::new();

    // Cloud blockchain services
    if let Some(cloud) = &evidence.cloud {
        for asg in &cloud.autoscaling_groups {
            if asg.name.contains("blockchain") || asg.name.contains("validator") || asg.name.contains("node") {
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
                    if cmd_lower.contains("geth") || cmd_lower.contains("besu") || cmd_lower.contains("nethermind")
                        || cmd_lower.contains("validator") || cmd_lower.contains("consensus") {
                        obs.push(format!("Dockerfile {} : commande blockchain détectée", df.path));
                        return ConfigEvaluationResult {
                            criterion: "rgesn:7.4".into(),
                            requirement: "7.4/exigence".into(),
                            status: CriterionStatus::Pass,
                            evidence: obs,
                            remediation: None,
                        };
                    }
                }
            }
        }
    }

    ConfigCheckResult {
        criterion: "rgesn:7.4".into(),
        requirement: "7.4/exigence".into(),
        status: CriterionStatus::NotApplicable,
        evidence: if obs.is_empty() {
            vec!["Aucun mécanisme consensus détecté (non applicable si service non blockchain)".into()]
        } else { obs },
        remediation: Some("Si blockchain : documentez le mécanisme (PoS, PoW, PoA) et son efficacité énergétique. Sinon : N/A".into()),
    }
}

/// 8.8 — Données chaudes/froides séparées
pub fn eval_8_8_hot_cold_separation(evidence: &ConfigEvidence) -> ConfigCheckResult {
    let mut obs = Vec::new();

    // DB partitioning tiers
    for db in &evidence.databases {
        for part in &db.partitioning {
            obs.push(format!("DB {} : table={}, tier={}, strategy={}",
                db.name, part.table, part.tier, part.strategy));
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
            obs.push(format!("Storage tier {} : type={}, lifecycle_rules={}",
                tier.name, tier.tier_type, tier.lifecycle_rules.len()));
            for rule in &tier.lifecycle_rules {
                for trans in &rule.transitions {
                    obs.push(format!("  Transition {}j -> {}", trans.days, trans.storage_class));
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

    ConfigCheckResult {
        criterion: "rgesn:8.8".into(),
        requirement: "8.8/donnees".into(),
        status: if obs.is_empty() { CriterionStatus::Fail } else { CriterionStatus::NeedsReview },
        evidence: if obs.is_empty() { vec!["Aucune séparation chaude/froide détectée (DB partitioning, S3 lifecycle, ClickHouse tiers)".into()] } else { obs },
        remediation: Some("Séparez données chaudes/froides : DB partitioning (range/hash), S3 lifecycle (Standard -> IA -> Glacier), ClickHouse tiers, ou tiered storage".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::config_evidence::ConfigEvidence;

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
    }
}