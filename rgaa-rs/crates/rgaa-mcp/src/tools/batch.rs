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

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use chrono::Utc;
#[cfg(not(test))]
use rgaa_api::batch::deliver_completion_webhook;
// Les tests livrent à un faux récepteur local : la garde de production (HTTPS public) le refuserait.
#[cfg(test)]
use rgaa_api::batch::deliver_completion_webhook_to_local_receiver as deliver_completion_webhook;
use rgaa_api::batch::{
    all_urls_allowed, is_public_webhook_url, BatchRecord, BatchState, BatchWebhook,
    CreateBatchRequest, CreateBatchResponse, UrlState, BATCH_RUNNER_LEASE,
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

/// Lots dont une livraison est en cours dans ce processus : un lecteur qui reprend
/// un lot n'en double pas la livraison pendant que son coureur l'envoie.
static DELIVERING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

struct Delivering(String);

impl Delivering {
    fn claim(batch_id: &str) -> Option<Self> {
        let mut set = DELIVERING.lock().unwrap_or_else(|e| e.into_inner());
        set.insert(batch_id.to_owned())
            .then(|| Self(batch_id.to_owned()))
    }
}

impl Drop for Delivering {
    fn drop(&mut self) {
        DELIVERING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

/// Envoie le webhook du lot réglé, s'il en a un (voir [`deliver_once`]).
async fn notify_completed(storage: &dyn AuditStorageService, mut record: BatchRecord) {
    if let Some(hook) = record.webhook.take() {
        deliver_once(storage, record, hook).await;
    }
}

/// Livre le webhook d'un lot réglé (2 essais au plus, même identifiant à chacun), enregistre
/// « livré » après un succès, puis efface le secret du stockage. Un webhook déjà livré n'est
/// jamais renvoyé : seul le secret restant est effacé. `record` ne porte plus le secret.
async fn deliver_once(
    storage: &dyn AuditStorageService,
    mut record: BatchRecord,
    hook: BatchWebhook,
) {
    let Some(_claim) = Delivering::claim(&record.batch_id) else {
        return;
    };
    if record.webhook_delivered_at.is_none() {
        match deliver_completion_webhook(&record, &hook).await {
            Ok(()) => record.webhook_delivered_at = Some(Utc::now()),
            Err(error) => {
                tracing::warn!(batch_id = %record.batch_id, %error, "batch completion webhook not delivered");
            }
        }
    }
    for attempt in 1..=3u64 {
        match persist(storage, &record).await {
            Ok(()) => return,
            Err(e) => {
                tracing::warn!(batch_id = %record.batch_id, attempt, error = %e, "batch webhook state not stored");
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
///
/// Ce lot orphelin, comme un lot réglé dont le coureur est mort avant d'avoir livré, reprend ici
/// son webhook s'il en porte encore le secret : livraison détachée, sans « livré » enregistré.
pub(crate) async fn load(
    shared: &Arc<dyn AuditStorageService>,
    input: &BatchRefInput,
) -> Result<BatchRecord, McpFailure> {
    let storage = shared.as_ref();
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
            let mut fresh = fresh;
            resume_webhook(shared, &mut fresh);
            return Ok(fresh);
        }
        record = fresh;
        record.fail_pending_as(
            "batch interrupted: the server running it stopped before it finished; \
             resubmit the URLs that were not audited",
            BatchState::Failed,
        );
        record.runner_lease_until = None;
        // Le secret ne retourne jamais au stockage : la reprise le garde en mémoire le temps d'envoyer.
        let hook = record.webhook.take();
        if let Err(e) = persist(storage, &record).await {
            tracing::warn!(batch_id = %record.batch_id, error = %e, "could not persist the interrupted batch");
        }
        if let Some(hook) = hook {
            spawn_delivery(shared, &record, hook);
        }
    } else {
        resume_webhook(shared, &mut record);
    }
    Ok(record)
}

/// Un lot réglé qui porte encore son secret n'a pas fini sa livraison (coureur mort avant
/// l'envoi ou avant l'effacement) : elle reprend. Un lot encore en cours n'est pas concerné.
fn resume_webhook(shared: &Arc<dyn AuditStorageService>, record: &mut BatchRecord) {
    if record.state == BatchState::Running {
        return;
    }
    if let Some(hook) = record.webhook.take() {
        spawn_delivery(shared, record, hook);
    }
}

/// Livraison détachée : une lecture de statut n'attend pas le récepteur.
fn spawn_delivery(shared: &Arc<dyn AuditStorageService>, record: &BatchRecord, hook: BatchWebhook) {
    let (storage, record) = (Arc::clone(shared), record.clone());
    tokio::spawn(async move { deliver_once(storage.as_ref(), record, hook).await });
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

    fn record(id: &str, state: BatchState, lease: Option<chrono::Duration>, url: &str) -> String {
        let now = Utc::now();
        let mut record = BatchRecord::new(
            id.into(),
            vec!["https://93.184.216.34/a".into()],
            CrawlConfig::default(),
            now,
        );
        record.state = state;
        record.runner_lease_until = lease.map(|l| now + l);
        record.webhook = Some(BatchWebhook {
            url: url.into(),
            secret: "s3cr3t".into(),
        });
        serde_json::to_string(&record).expect("json")
    }

    fn input(id: &str) -> BatchRefInput {
        BatchRefInput {
            batch_id: id.into(),
            compte_id: None,
        }
    }

    /// Ce qu'un faux récepteur a reçu : en-têtes (noms en minuscules) et corps.
    type Seen = Arc<Mutex<Vec<(HashMap<String, String>, String)>>>;

    /// Récepteur local, sans réseau réel : répond `statuses[n]` à la n-ième livraison
    /// (la dernière valeur se répète).
    async fn receiver(statuses: Vec<u16>) -> (String, Seen) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let seen: Seen = Arc::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let url = format!("http://{}/hook", listener.local_addr().expect("addr"));
        let log = Arc::clone(&seen);
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let mut raw = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head, mut body) = loop {
                    let n = socket.read(&mut chunk).await.unwrap_or(0);
                    raw.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&raw).into_owned();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        break (head.to_owned(), body.to_owned());
                    }
                    if n == 0 {
                        return;
                    }
                };
                let headers: HashMap<String, String> = head
                    .lines()
                    .skip(1)
                    .filter_map(|l| l.split_once(':'))
                    .map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_owned()))
                    .collect();
                let length: usize = headers
                    .get("content-length")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                while body.len() < length {
                    let n = socket.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    body.push_str(&String::from_utf8_lossy(&chunk[..n]));
                }
                let status = {
                    let mut log = log.lock().expect("log");
                    log.push((headers, body));
                    statuses[(log.len() - 1).min(statuses.len() - 1)]
                };
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        (url, seen)
    }

    /// Stockage d'un lot qui garde la dernière écriture, comme le vrai.
    #[derive(Default)]
    struct Mem(Mutex<Option<String>>);

    impl AuditStorageService for Mem {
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
            *self.0.lock().expect("batch") = Some(record);
            Box::pin(async { Ok(()) })
        }
        fn get_batch<'a>(&'a self, _: &'a str) -> Fut<'a, Option<String>> {
            let stored = self.0.lock().expect("batch").clone();
            Box::pin(async { Ok(stored) })
        }
    }

    impl Mem {
        fn with(json: String) -> Arc<Self> {
            Arc::new(Self(Mutex::new(Some(json))))
        }
        fn stored(&self) -> BatchRecord {
            let json = self.0.lock().expect("batch").clone().expect("stored");
            serde_json::from_str(&json).expect("parse")
        }
    }

    /// Attend (5 s au plus) qu'une condition sur l'état du faux récepteur et du stockage soit vraie.
    async fn eventually(mut condition: impl FnMut() -> bool) {
        for _ in 0..100 {
            if condition() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("condition never met");
    }

    #[tokio::test]
    async fn an_interrupted_snapshot_never_stores_the_webhook_secret() {
        let (url, _seen) = receiver(vec![200]).await;
        let stale = record(
            "secret-never-stored",
            BatchState::Running,
            Some(chrono::Duration::seconds(-1)),
            &url,
        );
        let storage = Arc::new(Scripted {
            reads: Mutex::new(vec![stale]),
            writes: Mutex::default(),
        });
        let shared: Arc<dyn AuditStorageService> = storage.clone();
        let loaded = load(&shared, &input("secret-never-stored"))
            .await
            .expect("load");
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
        let stale = record(
            "settled-during-read",
            BatchState::Running,
            Some(chrono::Duration::seconds(-1)),
            "https://93.184.216.34/h",
        );
        let mut settled: BatchRecord = serde_json::from_str(&stale).expect("parse");
        settled.state = BatchState::Completed;
        settled.runner_lease_until = None;
        settled.webhook = None;
        let storage = Arc::new(Scripted {
            reads: Mutex::new(vec![stale, serde_json::to_string(&settled).expect("json")]),
            writes: Mutex::default(),
        });
        let shared: Arc<dyn AuditStorageService> = storage.clone();
        let loaded = load(&shared, &input("settled-during-read"))
            .await
            .expect("load");
        assert_eq!(loaded.state, BatchState::Completed);
        assert!(storage.writes.lock().expect("writes").is_empty());
    }

    #[tokio::test]
    async fn an_orphaned_batch_delivers_its_webhook_once_on_resume() {
        let (url, seen) = receiver(vec![200]).await;
        let storage = Mem::with(record(
            "orphan-resume",
            BatchState::Running,
            Some(chrono::Duration::seconds(-1)),
            &url,
        ));
        let shared: Arc<dyn AuditStorageService> = storage.clone();

        let loaded = load(&shared, &input("orphan-resume")).await.expect("load");
        assert_eq!(loaded.state, BatchState::Failed);
        eventually(|| storage.stored().webhook_delivered_at.is_some()).await;

        let stored = storage.stored();
        assert!(stored.webhook.is_none(), "secret must be erased");
        {
            let seen = seen.lock().expect("seen");
            assert_eq!(seen.len(), 1);
            assert_eq!(
                seen[0].0["x-rgaa-delivery-id"],
                "batch.completed:orphan-resume"
            );
            assert!(seen[0]
                .1
                .contains("\"delivery_id\":\"batch.completed:orphan-resume\""));
            assert!(seen[0].1.contains("\"state\":\"failed\""));
            assert!(seen[0].0.contains_key("x-rgaa-signature"));
        }
        // Lecture suivante, ou redémarrage : rien ne repart.
        load(&shared, &input("orphan-resume"))
            .await
            .expect("reload");
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(seen.lock().expect("seen").len(), 1);
    }

    #[tokio::test]
    async fn a_delivered_webhook_is_never_sent_again_after_a_restart() {
        let (url, seen) = receiver(vec![200]).await;
        // Livré, mais le coureur est mort avant d'effacer le secret.
        let mut settled: BatchRecord = serde_json::from_str(&record(
            "already-delivered",
            BatchState::Completed,
            None,
            &url,
        ))
        .expect("parse");
        settled.webhook_delivered_at = Some(Utc::now());
        let storage = Mem::with(serde_json::to_string(&settled).expect("json"));
        let shared: Arc<dyn AuditStorageService> = storage.clone();

        load(&shared, &input("already-delivered"))
            .await
            .expect("load");
        eventually(|| storage.stored().webhook.is_none()).await;

        assert!(seen.lock().expect("seen").is_empty());
        assert!(storage.stored().webhook_delivered_at.is_some());
    }

    #[tokio::test]
    async fn a_settled_batch_whose_runner_died_before_sending_is_delivered_on_resume() {
        let (url, seen) = receiver(vec![200]).await;
        let storage = Mem::with(record(
            "died-before-send",
            BatchState::Completed,
            None,
            &url,
        ));
        let shared: Arc<dyn AuditStorageService> = storage.clone();

        load(&shared, &input("died-before-send"))
            .await
            .expect("load");
        eventually(|| storage.stored().webhook_delivered_at.is_some()).await;

        let seen = seen.lock().expect("seen");
        assert_eq!(seen.len(), 1);
        assert!(seen[0].1.contains("\"state\":\"completed\""));
    }

    #[tokio::test]
    async fn every_attempt_carries_the_same_delivery_id() {
        let (url, seen) = receiver(vec![503, 200]).await;
        let storage = Mem::with(record("same-id", BatchState::Completed, None, &url));
        let shared: Arc<dyn AuditStorageService> = storage.clone();

        load(&shared, &input("same-id")).await.expect("load");
        eventually(|| storage.stored().webhook_delivered_at.is_some()).await;

        let seen = seen.lock().expect("seen");
        assert_eq!(seen.len(), 2, "un échec passager, puis le succès");
        for (headers, body) in seen.iter() {
            assert_eq!(headers["x-rgaa-delivery-id"], "batch.completed:same-id");
            assert!(body.contains("\"delivery_id\":\"batch.completed:same-id\""));
        }
    }

    #[tokio::test]
    async fn a_client_error_is_not_retried_and_the_secret_is_still_erased() {
        let (url, seen) = receiver(vec![404]).await;
        let storage = Mem::with(record("no-replay", BatchState::Completed, None, &url));
        let shared: Arc<dyn AuditStorageService> = storage.clone();

        load(&shared, &input("no-replay")).await.expect("load");
        eventually(|| storage.stored().webhook.is_none()).await;

        assert_eq!(seen.lock().expect("seen").len(), 1);
        assert!(storage.stored().webhook_delivered_at.is_none());
    }
}
