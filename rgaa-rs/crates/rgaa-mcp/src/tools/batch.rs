//! Workflow multi-audit exposé en MCP (#1038) : `audit.batch_run`,
//! `audit.batch_status`, `audit.batch_result`.
//!
//! Le modèle de campagne n'est pas redéfini ici : l'enregistrement, la
//! validation, les états et la vue finale (couverture, pages non testées,
//! `declaration_allowed`, findings regroupés) viennent de `rgaa_api::batch` et
//! `rgaa_api::campaign` (#1042), donc l'API REST et le MCP rendent le même
//! contrat. Ce module ne possède que ce qui est propre au MCP : l'exécution
//! détachée dans ce processus et la persistance dans le stockage local, pour
//! qu'une campagne survive à un redémarrage.
//!
//! Une campagne est un appel (`batch_run`) puis des lectures par identifiant :
//! l'agent n'orchestre jamais URL par URL.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::Utc;
use rgaa_api::batch::{
    all_urls_allowed, deliver_completion_webhook, is_public_webhook_url, BatchRecord, BatchState,
    BatchWebhook, CreateBatchRequest, CreateBatchResponse, UrlState, BATCH_RUNNER_LEASE,
};
use rgaa_api::campaign::{
    CampaignConfig, ExcludedPage, SamplingDeclaration, CAMPAIGN_CONTRACT_VERSION,
};
use rgaa_core::{AuditResult, AuditType, CrawlConfig};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::server::{AuditOrchestrationService, AuditStorageService, McpFailure};
use crate::tools::analyze::CrawlConfigInput;

/// Renouvellement du bail du coureur : tant qu'il est vivant, un lecteur ne
/// peut pas prendre la campagne pour orpheline.
const HEARTBEAT: std::time::Duration = std::time::Duration::from_secs(30);

// Pas de `Serialize` : l'entrée porte le secret du webhook, elle ne doit jamais être réécrite.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct BatchRunInput {
    /// Pages à auditer (1 à 1000, sans doublon). Une seule invocation pour toute la campagne.
    pub urls: Vec<String>,
    /// Compte client de la campagne. Obligatoire ensuite pour relire le lot.
    #[serde(default)]
    pub compte_id: Option<String>,
    /// Périmètre de chaque audit ; absent = audit complet (106 critères).
    #[serde(default)]
    pub audit_type: AuditType,
    #[serde(default)]
    pub config: Option<CrawlConfigInput>,
    /// Comment les pages ont été choisies ; restituée telle quelle, jamais déduite.
    #[serde(default)]
    pub sampling: Option<SamplingDeclaration>,
    /// Pages volontairement hors périmètre, avec leur raison. Jamais auditées.
    #[serde(default)]
    pub excluded_pages: Vec<ExcludedPage>,
    /// Webhook de fin de campagne, pour cette campagne seulement : POST signé (HMAC-SHA256, en-tête `x-rgaa-signature`) une fois le lot réglé. Absent = aucun envoi.
    #[serde(default)]
    pub webhook: Option<BatchWebhookInput>,
}

// `Debug` masque tout : l'URL porte souvent un jeton.
/// Cible et clé de signature du webhook de la campagne.
#[derive(Clone, Deserialize, JsonSchema)]
pub struct BatchWebhookInput {
    /// URL `https://` publique, sans identifiants (2048 octets au plus).
    pub url: String,
    /// Secret de signature, 1 à 256 octets. Jamais renvoyé ni journalisé ; effacé après l'envoi.
    pub secret: String,
}

impl std::fmt::Debug for BatchWebhookInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BatchWebhookInput(<redacted>)")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BatchRefInput {
    /// Identifiant rendu par `audit.batch_run`.
    pub batch_id: String,
    /// Le compte client du lot, s'il en a un : un lot lié à un compte ne se lit pas sans lui.
    #[serde(default)]
    pub compte_id: Option<String>,
}

fn parse_compte(raw: Option<&str>) -> Result<Option<Uuid>, McpFailure> {
    raw.map(|id| {
        Uuid::parse_str(id.trim()).map_err(|_| McpFailure::invalid("compte_id must be a UUID"))
    })
    .transpose()
}

impl BatchRunInput {
    /// Validation partagée avec `POST /v1/batches`, puis contrôle d'egress de
    /// chaque URL. Rien n'est créé ni facturé si l'une des deux échoue.
    pub(crate) async fn into_request(self) -> Result<CreateBatchRequest, McpFailure> {
        let mut config: CrawlConfig = self.config.unwrap_or_default().into();
        config.audit_type = self.audit_type;
        let request = CreateBatchRequest {
            batch_id: None,
            compte_id: parse_compte(self.compte_id.as_deref())?,
            audit_type: Some(self.audit_type),
            config: Some(config),
            urls: self.urls,
            sampling: self.sampling,
            excluded_pages: self.excluded_pages,
            webhook: self.webhook.map(|hook| BatchWebhook {
                url: hook.url,
                secret: hook.secret,
            }),
        };
        request.validate().map_err(McpFailure::invalid)?;
        if request
            .webhook
            .as_ref()
            .is_some_and(|hook| !is_public_webhook_url(&hook.url))
        {
            // Même message que `POST /v1/batches` : il ne répète jamais l'URL.
            return Err(McpFailure::invalid(
                "webhook url must be a public https url",
            ));
        }
        if !all_urls_allowed(&request.urls).await {
            return Err(McpFailure::policy("url is not an allowed audit target"));
        }
        Ok(request)
    }
}

async fn persist(storage: &dyn AuditStorageService, record: &BatchRecord) -> Result<(), String> {
    let json = serde_json::to_string(record).map_err(|e| e.to_string())?;
    storage
        .save_batch(&record.batch_id, json, record.expires_at.timestamp())
        .await
}

/// Enregistre la campagne puis lance son exécution détachée ; rend l'identifiant.
pub(crate) async fn launch(
    audit: Arc<dyn AuditOrchestrationService>,
    storage: Arc<dyn AuditStorageService>,
    request: CreateBatchRequest,
) -> Result<CreateBatchResponse, McpFailure> {
    let now = Utc::now();
    let config = request.config.unwrap_or_default();
    let mut record = BatchRecord::new(Uuid::new_v4().to_string(), request.urls, config, now);
    record.compte_id = request.compte_id;
    record.webhook = request.webhook;
    record.runner_lease_until = Some(now + BATCH_RUNNER_LEASE);
    record.campaign = CampaignConfig {
        contract_version: CAMPAIGN_CONTRACT_VERSION,
        sampling: request.sampling,
    };
    record.exclude(request.excluded_pages);
    // Sans enregistrement durable, l'identifiant rendu serait une promesse vide.
    persist(storage.as_ref(), &record)
        .await
        .map_err(|e| McpFailure::execution(format!("batch not stored: {e}")))?;

    let response = CreateBatchResponse {
        execution_mode: "fan_out",
        batch_id: record.batch_id.clone(),
        state: record.state,
        url_count: record.urls.len(),
        expires_at: record.expires_at,
    };
    tokio::spawn(run(audit, storage, record));
    Ok(response)
}

type Outcome = (usize, Result<AuditResult, String>);

/// Exécute les pages en attente et consigne chaque résultat dès qu'il arrive.
async fn run(
    audit: Arc<dyn AuditOrchestrationService>,
    storage: Arc<dyn AuditStorageService>,
    mut record: BatchRecord,
) {
    let slots: HashMap<String, usize> = record
        .urls
        .iter()
        .filter(|slot| slot.state == UrlState::Pending)
        .map(|slot| (slot.url.clone(), slot.item_id))
        .collect();
    let urls: Vec<String> = record
        .urls
        .iter()
        .filter(|slot| slot.state == UrlState::Pending)
        .map(|slot| slot.url.clone())
        .collect();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Outcome>();
    // L'observateur est synchrone, l'écriture ne l'est pas : un seul rédacteur
    // consomme le canal, donc rien n'est en vol quand le coureur rend la main.
    let observer: rgaa_orchestrator::BatchObserver =
        Arc::new(move |url, outcome| match slots.get(url) {
            Some(&item_id) => {
                let _ = tx.send((item_id, outcome.cloned().map_err(str::to_owned)));
            }
            None => tracing::warn!(url, "batch runner reported an unknown url"),
        });
    let config = record.config.clone();
    let runner = audit.run_batch(urls, config, observer);

    let writer = async {
        let mut infrastructure_error: Option<String> = None;
        let mut heartbeat = tokio::time::interval(HEARTBEAT);
        heartbeat.tick().await;
        loop {
            tokio::select! {
                received = rx.recv() => {
                    let Some((item_id, outcome)) = received else { break };
                    // Un audit introuvable par son `audit_id` n'est pas un résultat.
                    let outcome = match outcome {
                        Ok(mut result) => {
                            // #1160: the campaign's account owns each of its stored audits.
                            if let Some(compte_id) = record.compte_id {
                                result.audit_run = Some(rgaa_core::AuditRun::from_result_for_domains(
                                    &result,
                                    &record.config.domains,
                                    crate::server::ORGANISATION_MONO_AGENCE,
                                    compte_id.to_string(),
                                ).with_campaign(&record.batch_id));
                            }
                            match storage.save_audit(&result).await {
                            Ok(()) => Ok(result),
                                Err(e) => Err(format!("audit not stored: {e}")),
                            }
                        }
                        Err(e) => Err(e),
                    };
                    record.record_outcome(item_id, outcome.as_ref().map_err(String::as_str));
                }
                _ = heartbeat.tick() => {}
            }
            record.runner_lease_until = Some(Utc::now() + BATCH_RUNNER_LEASE);
            if let Err(e) = persist(storage.as_ref(), &record).await {
                tracing::error!(batch_id = %record.batch_id, error = %e, "failed to record batch progress");
                infrastructure_error
                    .get_or_insert(format!("failed to persist batch progress: {e}"));
            }
        }
        infrastructure_error
    };

    let (run_result, infrastructure_error) = tokio::join!(runner, writer);
    let failure = infrastructure_error.or(run_result.err());
    match failure {
        Some(reason) => record.fail_pending_as(&reason, BatchState::Failed),
        None => {
            // Une page sans résultat ne doit jamais rester « en attente » d'un lot terminé.
            record.fail_pending_as("audit produced no result", BatchState::Completed);
            record.error = None;
        }
    }
    record.runner_lease_until = None;
    for attempt in 1..=3u64 {
        match persist(storage.as_ref(), &record).await {
            Ok(()) => return notify_completed(storage.as_ref(), record).await,
            Err(e) => {
                tracing::warn!(batch_id = %record.batch_id, attempt, error = %e, "failed to settle batch");
                tokio::time::sleep(std::time::Duration::from_millis(100 * attempt)).await;
            }
        }
    }
}

/// Envoie le webhook du lot réglé, s'il en a un, puis efface son secret du stockage :
/// une seule tentative de livraison (3 essais), le secret n'a plus d'usage ensuite.
async fn notify_completed(storage: &dyn AuditStorageService, mut record: BatchRecord) {
    let Some(hook) = record.webhook.take() else {
        return;
    };
    if let Err(error) = deliver_completion_webhook(&record, &hook).await {
        tracing::warn!(batch_id = %record.batch_id, %error, "batch completion webhook not delivered");
    }
    for attempt in 1..=3u64 {
        match persist(storage, &record).await {
            Ok(()) => return,
            Err(e) => {
                tracing::warn!(batch_id = %record.batch_id, attempt, error = %e, "batch webhook secret not erased");
                tokio::time::sleep(std::time::Duration::from_millis(100 * attempt)).await;
            }
        }
    }
}

/// Relit une campagne vivante, dans la portée du compte demandé.
///
/// Un lot lié à un compte ne se lit qu'avec ce compte : la garde d'accès du
/// transport HTTP décide sur l'argument `compte_id`, donc l'omettre ne doit
/// pas contourner la portée. Un lot « en cours » dont le coureur a disparu
/// (redémarrage) est réglé en échec explicite, jamais laissé « en cours ».
pub(crate) async fn load(
    storage: &dyn AuditStorageService,
    input: &BatchRefInput,
) -> Result<BatchRecord, McpFailure> {
    let scope = parse_compte(input.compte_id.as_deref())?;
    // Expired and purged rows look the same to the caller: both are gone.
    let unknown = || McpFailure::empty(format!("unknown or expired batch {}", input.batch_id));
    let json = storage
        .get_batch(&input.batch_id)
        .await
        .map_err(McpFailure::execution)?
        .ok_or_else(unknown)?;
    let mut record = parse_record(&json)?;
    if record.compte_id != scope {
        return Err(unknown());
    }
    let now = Utc::now();
    if record.is_expired(now) {
        return Err(unknown());
    }
    if is_orphaned(&record, now) {
        // Le coureur a pu régler le lot pendant la lecture (pause du processus) :
        // relire juste avant d'écrire, sinon ce cliché périmé écraserait `Completed`.
        let fresh = storage
            .get_batch(&input.batch_id)
            .await
            .map_err(McpFailure::execution)?
            .ok_or_else(unknown)?;
        let fresh = parse_record(&fresh)?;
        if !is_orphaned(&fresh, now) {
            return Ok(fresh);
        }
        record = fresh;
        record.fail_pending_as(
            "batch interrupted: the server running it stopped before it finished; \
             resubmit the URLs that were not audited",
            BatchState::Failed,
        );
        record.runner_lease_until = None;
        // Aucun coureur ne livrera ce webhook : ne jamais le rendre au stockage.
        record.webhook = None;
        if let Err(e) = persist(storage, &record).await {
            tracing::warn!(batch_id = %record.batch_id, error = %e, "could not persist the interrupted batch");
        }
    }
    Ok(record)
}

fn parse_record(json: &str) -> Result<BatchRecord, McpFailure> {
    serde_json::from_str(json)
        .map_err(|e| McpFailure::execution(format!("stored batch is unreadable: {e}")))
}

/// « En cours » sans bail vivant : le coureur a disparu.
fn is_orphaned(record: &BatchRecord, now: chrono::DateTime<Utc>) -> bool {
    record.state == BatchState::Running && record.runner_lease_until.is_none_or(|l| l <= now)
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Mutex;

    use super::*;

    /// Stockage d'un seul lot : `reads` est rendu dans l'ordre, puis le dernier se répète.
    struct Scripted {
        reads: Mutex<Vec<String>>,
        writes: Mutex<Vec<String>>,
    }

    type Fut<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

    impl AuditStorageService for Scripted {
        fn save_audit<'a>(&'a self, _: &'a AuditResult) -> Fut<'a, ()> {
            Box::pin(async { Ok(()) })
        }
        fn get_audit(&self, _: &str) -> Fut<'_, Option<AuditResult>> {
            Box::pin(async { Ok(None) })
        }
        fn list_audits(&self, _: usize, _: usize) -> Fut<'_, Vec<rgaa_local_store::AuditSummary>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn save_batch<'a>(&'a self, _: &'a str, record: String, _: i64) -> Fut<'a, ()> {
            self.writes.lock().expect("writes").push(record);
            Box::pin(async { Ok(()) })
        }
        fn get_batch<'a>(&'a self, _: &'a str) -> Fut<'a, Option<String>> {
            let mut reads = self.reads.lock().expect("reads");
            let next = if reads.len() > 1 {
                reads.remove(0)
            } else {
                reads[0].clone()
            };
            Box::pin(async { Ok(Some(next)) })
        }
    }

    fn record(state: BatchState, lease: Option<chrono::Duration>) -> String {
        let now = Utc::now();
        let mut record = BatchRecord::new(
            "b".into(),
            vec!["https://93.184.216.34/a".into()],
            CrawlConfig::default(),
            now,
        );
        record.state = state;
        record.runner_lease_until = lease.map(|l| now + l);
        record.webhook = Some(BatchWebhook {
            url: "https://93.184.216.34/h".into(),
            secret: "s3cr3t".into(),
        });
        serde_json::to_string(&record).expect("json")
    }

    fn input() -> BatchRefInput {
        BatchRefInput {
            batch_id: "b".into(),
            compte_id: None,
        }
    }

    #[tokio::test]
    async fn an_interrupted_snapshot_never_stores_the_webhook_secret() {
        let stale = record(BatchState::Running, Some(chrono::Duration::seconds(-1)));
        let storage = Scripted {
            reads: Mutex::new(vec![stale]),
            writes: Mutex::default(),
        };
        let loaded = load(&storage, &input()).await.expect("load");
        assert_eq!(loaded.state, BatchState::Failed);
        let writes = storage.writes.lock().expect("writes");
        assert_eq!(writes.len(), 1);
        assert!(
            !writes[0].contains("s3cr3t"),
            "secret stored: {}",
            writes[0]
        );
    }

    #[tokio::test]
    async fn a_batch_settled_during_the_read_is_not_overwritten_as_interrupted() {
        let stale = record(BatchState::Running, Some(chrono::Duration::seconds(-1)));
        let mut settled: BatchRecord = serde_json::from_str(&stale).expect("parse");
        settled.state = BatchState::Completed;
        settled.runner_lease_until = None;
        settled.webhook = None;
        let storage = Scripted {
            reads: Mutex::new(vec![stale, serde_json::to_string(&settled).expect("json")]),
            writes: Mutex::default(),
        };
        let loaded = load(&storage, &input()).await.expect("load");
        assert_eq!(loaded.state, BatchState::Completed);
        assert!(storage.writes.lock().expect("writes").is_empty());
    }
}
