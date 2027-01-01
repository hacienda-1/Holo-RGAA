//! Controlled GitHub issue writes (#1054).
//!
//! The service deliberately depends on a journal and a GitHub adapter: the
//! application supplies tenant-scoped durable storage and a short-lived App
//! installation token, while tests can exercise the whole decision flow with
//! fakes and no network access.

pub mod github_app;

use crate::reviewer::Reviewer;
use crate::{routes::AuthContext, AppState};
use async_trait::async_trait;
use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    Json,
};
use chrono::{DateTime, Utc};
use rgaa_core::{ConnectorWriteJournal, MAX_CONNECTOR_WRITE_BATCH_SIZE};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub(crate) struct DryRunRequest {
    writes: Vec<IssueWrite>,
}

pub(crate) async fn dry_run(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Json(input): Json<DryRunRequest>,
) -> Result<Json<DryRun>, StatusCode> {
    let service = state
        .connector_writes
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    service
        .dry_run(auth.org_id, input.writes, Utc::now())
        .await
        .map(Json)
        .map_err(status_for)
}

pub(crate) async fn confirm(
    State(state): State<AppState>,
    Extension(reviewer): Extension<Reviewer>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<String>>, StatusCode> {
    let service = state
        .connector_writes
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    service
        .confirm(&reviewer, id, Utc::now())
        .await
        .map(Json)
        .map_err(status_for)
}

fn status_for(error: WriteError) -> StatusCode {
    match error {
        WriteError::InvalidBatch | WriteError::DuplicateKey | WriteError::InvalidWrite => {
            StatusCode::BAD_REQUEST
        }
        WriteError::IdempotencyConflict => StatusCode::CONFLICT,
        WriteError::InvalidDryRun | WriteError::ForeignReviewer | WriteError::ForeignAccount => {
            StatusCode::NOT_FOUND
        }
        WriteError::GitHub(_) => StatusCode::BAD_GATEWAY,
        WriteError::Journal(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum IssueChange {
    Create {
        title: String,
        body: String,
    },
    Update {
        issue_number: u64,
        title: Option<String>,
        body: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IssueWrite {
    pub idempotency_key: String,
    pub compte_id: Uuid,
    pub repository: String,
    pub change: IssueChange,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DryRun {
    pub id: Uuid,
    pub org_id: Uuid,
    pub writes: Vec<IssueWrite>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeginWrite {
    Reserved,
    /// Carries the reserved payload so a reused key with another payload is still a conflict.
    InProgress {
        write: IssueWrite,
    },
    Completed {
        write: IssueWrite,
        after: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeginCompensation {
    Reserved,
    InProgress,
    Completed { reference: String },
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum WriteError {
    #[error("lot vide ou supérieur à 50 écritures")]
    InvalidBatch,
    #[error("clé d’idempotence vide ou dupliquée")]
    DuplicateKey,
    #[error("clé d’idempotence déjà utilisée pour une autre écriture")]
    IdempotencyConflict,
    #[error("dry-run inconnu, expiré ou non confirmé")]
    InvalidDryRun,
    #[error("relecteur d’une autre organisation")]
    ForeignReviewer,
    #[error("compte client absent ou étranger à l’organisation")]
    ForeignAccount,
    #[error("écriture GitHub invalide")]
    InvalidWrite,
    #[error("écriture GitHub refusée: {0}")]
    GitHub(String),
    #[error("journal connecteur indisponible: {0}")]
    Journal(String),
}

pub struct GitHubAppGrant {
    pub installation_reference: String,
    pub expires_at: DateTime<Utc>,
    token: String,
    binding: Option<github_app::Installation>,
}

impl GitHubAppGrant {
    pub fn new(installation_reference: String, expires_at: DateTime<Utc>, token: String) -> Self {
        Self {
            installation_reference,
            expires_at,
            token,
            binding: None,
        }
    }

    /// The adapter uses this token only in the authenticated GitHub request.
    pub fn token(&self) -> &str {
        &self.token
    }
}

#[async_trait]
pub trait GitHubIssueClient: Send + Sync {
    /// Must resolve the tenant's installation and reject repositories outside it.
    async fn grant(
        &self,
        org_id: Uuid,
        compte_id: Uuid,
        repository: &str,
    ) -> Result<GitHubAppGrant, String>;
    async fn snapshot(&self, grant: &GitHubAppGrant, write: &IssueWrite) -> Result<String, String>;
    async fn apply(
        &self,
        grant: &GitHubAppGrant,
        write: &IssueWrite,
        idempotency_key: &str,
    ) -> Result<String, String>;
    async fn compensate(
        &self,
        grant: &GitHubAppGrant,
        journal: &ConnectorWriteJournal,
    ) -> Result<String, String>;
    async fn revoke(&self, grant: GitHubAppGrant) -> Result<(), String>;
}

#[async_trait]
pub trait ConnectorWriteJournalStore: Send + Sync {
    /// Must use the tenant boundary and hide a foreign account as absent.
    async fn account_belongs_to_org(&self, org_id: Uuid, compte_id: Uuid) -> Result<bool, String>;
    async fn save_dry_run(&self, plan: &DryRun) -> Result<(), String>;
    async fn load_dry_run(&self, org_id: Uuid, id: Uuid) -> Result<Option<DryRun>, String>;
    /// Atomically reserve a key scoped by organization and persist `before` before any write.
    async fn begin(
        &self,
        org_id: Uuid,
        journal: &ConnectorWriteJournal,
        write: &IssueWrite,
    ) -> Result<BeginWrite, String>;
    /// Atomically claim compensation so concurrent requests cannot call GitHub twice.
    async fn begin_compensation(
        &self,
        org_id: Uuid,
        key: &str,
    ) -> Result<BeginCompensation, String>;
    async fn finish(&self, org_id: Uuid, key: &str, after: &str) -> Result<(), String>;
    async fn load_write(
        &self,
        org_id: Uuid,
        key: &str,
    ) -> Result<Option<(IssueWrite, ConnectorWriteJournal)>, String>;
    async fn compensated(&self, org_id: Uuid, key: &str, reference: &str) -> Result<(), String>;
}

pub struct GitHubIssueWrites {
    journal: Arc<dyn ConnectorWriteJournalStore>,
    github: Arc<dyn GitHubIssueClient>,
}

impl GitHubIssueWrites {
    pub fn new(
        journal: Arc<dyn ConnectorWriteJournalStore>,
        github: Arc<dyn GitHubIssueClient>,
    ) -> Self {
        Self { journal, github }
    }

    /// Persist a preview only; this method has no GitHub write path.
    pub async fn dry_run(
        &self,
        org_id: Uuid,
        writes: Vec<IssueWrite>,
        now: DateTime<Utc>,
    ) -> Result<DryRun, WriteError> {
        validate_writes(&writes)?;
        for write in &writes {
            if !self
                .journal
                .account_belongs_to_org(org_id, write.compte_id)
                .await
                .map_err(WriteError::Journal)?
            {
                return Err(WriteError::ForeignAccount);
            }
        }
        let plan = DryRun {
            id: Uuid::new_v4(),
            org_id,
            writes,
            expires_at: now + chrono::Duration::minutes(15),
        };
        self.journal
            .save_dry_run(&plan)
            .await
            .map_err(WriteError::Journal)?;
        Ok(plan)
    }

    /// A `Reviewer` can only be constructed by the authenticated review session middleware.
    pub(crate) async fn confirm(
        &self,
        reviewer: &Reviewer,
        dry_run_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<Vec<String>, WriteError> {
        let plan = self
            .journal
            .load_dry_run(reviewer.org_id, dry_run_id)
            .await
            .map_err(WriteError::Journal)?
            .ok_or(WriteError::InvalidDryRun)?;
        if plan.org_id != reviewer.org_id {
            return Err(WriteError::ForeignReviewer);
        }
        if plan.expires_at <= now {
            return Err(WriteError::InvalidDryRun);
        }

        let mut results = Vec::with_capacity(plan.writes.len());
        for write in &plan.writes {
            let grant = self
                .github
                .grant(reviewer.org_id, write.compte_id, &write.repository)
                .await
                .map_err(WriteError::GitHub)?;
            if grant.expires_at <= now {
                let _ = self.github.revoke(grant).await;
                return Err(WriteError::GitHub("grant GitHub déjà expiré".into()));
            }
            let operation = async {
                let before = self
                    .github
                    .snapshot(&grant, write)
                    .await
                    .map_err(WriteError::GitHub)?;
                let journal = ConnectorWriteJournal {
                    idempotency_key: write.idempotency_key.clone(),
                    provider: "github".into(),
                    scope: "issues".into(),
                    authorization_reference: grant.installation_reference.clone(),
                    confirmed_by: format!("{}:{}", reviewer.id, reviewer.email),
                    dry_run_reference: plan.id.to_string(),
                    before,
                    after: None,
                    compensation_reference: None,
                    expires_at: grant.expires_at.to_rfc3339(),
                };
                journal
                    .validate()
                    .map_err(|err| WriteError::Journal(err.to_string()))?;
                match self
                    .journal
                    .begin(reviewer.org_id, &journal, write)
                    .await
                    .map_err(WriteError::Journal)?
                {
                    BeginWrite::Completed {
                        write: existing,
                        after,
                    } => {
                        if existing != *write {
                            return Err(WriteError::IdempotencyConflict);
                        }
                        Ok(after)
                    }
                    BeginWrite::InProgress { write: existing } => {
                        if existing != *write {
                            return Err(WriteError::IdempotencyConflict);
                        }
                        Err(WriteError::Journal(
                            "clé déjà réservée, reprise à vérifier".into(),
                        ))
                    }
                    BeginWrite::Reserved => {
                        let after = self
                            .github
                            .apply(&grant, write, &write.idempotency_key)
                            .await
                            .map_err(WriteError::GitHub)?;
                        self.journal
                            .finish(reviewer.org_id, &write.idempotency_key, &after)
                            .await
                            .map_err(WriteError::Journal)?;
                        Ok(after)
                    }
                }
            }
            .await;
            let revoked = self.github.revoke(grant).await.map_err(WriteError::GitHub);
            results.push(operation?);
            revoked?;
        }
        Ok(results)
    }

    /// Compensation follows the v1 issue rule: close it and leave a comment.
    pub(crate) async fn compensate(
        &self,
        reviewer: &Reviewer,
        key: &str,
    ) -> Result<String, WriteError> {
        let (write, journal) = self
            .journal
            .load_write(reviewer.org_id, key)
            .await
            .map_err(WriteError::Journal)?
            .ok_or(WriteError::InvalidDryRun)?;
        if journal.after.is_none() {
            return Err(WriteError::InvalidDryRun);
        }
        // The grant comes first: a failure here dispatches nothing, so it must not reserve the key.
        let grant = self
            .github
            .grant(reviewer.org_id, write.compte_id, &write.repository)
            .await
            .map_err(WriteError::GitHub)?;
        let reserved = self
            .journal
            .begin_compensation(reviewer.org_id, key)
            .await
            .map_err(WriteError::Journal);
        match reserved {
            Ok(BeginCompensation::Reserved) => {}
            other => {
                let _ = self.github.revoke(grant).await;
                return match other? {
                    BeginCompensation::Completed { reference } => Ok(reference),
                    _ => Err(WriteError::Journal("compensation déjà réservée".into())),
                };
            }
        }
        let result = self.github.compensate(&grant, &journal).await;
        let revoked = self.github.revoke(grant).await;
        let reference = result.map_err(WriteError::GitHub)?;
        // A revocation failure must not lose a compensation that did happen.
        self.journal
            .compensated(reviewer.org_id, key, &reference)
            .await
            .map_err(WriteError::Journal)?;
        revoked.map_err(WriteError::GitHub)?;
        Ok(reference)
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct CompensateRequest {
    idempotency_key: String,
}

pub(crate) async fn compensate(
    State(state): State<AppState>,
    Extension(reviewer): Extension<Reviewer>,
    Json(input): Json<CompensateRequest>,
) -> Result<Json<String>, StatusCode> {
    let service = state
        .connector_writes
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    service
        .compensate(&reviewer, &input.idempotency_key)
        .await
        .map(Json)
        .map_err(status_for)
}

fn validate_writes(writes: &[IssueWrite]) -> Result<(), WriteError> {
    if writes.is_empty() || writes.len() > MAX_CONNECTOR_WRITE_BATCH_SIZE {
        return Err(WriteError::InvalidBatch);
    }
    let mut keys = std::collections::HashSet::with_capacity(writes.len());
    for write in writes {
        if write.idempotency_key.trim().is_empty()
            || !valid_repository(&write.repository)
            || match &write.change {
                IssueChange::Create { title, .. } => title.trim().is_empty(),
                IssueChange::Update {
                    issue_number,
                    title,
                    body,
                } => {
                    *issue_number == 0
                        || (title.is_none() && body.is_none())
                        || title.as_ref().is_some_and(|title| title.trim().is_empty())
                }
            }
        {
            return Err(WriteError::InvalidWrite);
        }
        if !keys.insert(write.idempotency_key.as_str()) {
            return Err(WriteError::DuplicateKey);
        }
    }
    Ok(())
}

fn valid_repository(repository: &str) -> bool {
    let Some((owner, repo)) = repository.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && !repo.is_empty()
        && !repo.contains('/')
        && [owner, repo].iter().all(|part| {
            part.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::HashMap,
        sync::{
            atomic::{AtomicBool, Ordering},
            Mutex,
        },
    };

    #[derive(Default)]
    struct FakeJournal {
        plans: Mutex<HashMap<(Uuid, Uuid), DryRun>>,
        writes: Mutex<HashMap<(Uuid, String), FakeWriteRow>>,
    }

    #[derive(Clone)]
    struct FakeWriteRow {
        write: IssueWrite,
        after: Option<String>,
        compensation_in_progress: bool,
        compensation_reference: Option<String>,
    }

    #[async_trait]
    impl ConnectorWriteJournalStore for FakeJournal {
        async fn account_belongs_to_org(
            &self,
            _org_id: Uuid,
            compte_id: Uuid,
        ) -> Result<bool, String> {
            Ok(compte_id.is_nil())
        }

        async fn save_dry_run(&self, plan: &DryRun) -> Result<(), String> {
            self.plans
                .lock()
                .unwrap()
                .insert((plan.org_id, plan.id), plan.clone());
            Ok(())
        }

        async fn load_dry_run(&self, org_id: Uuid, id: Uuid) -> Result<Option<DryRun>, String> {
            Ok(self.plans.lock().unwrap().get(&(org_id, id)).cloned())
        }

        async fn begin(
            &self,
            org_id: Uuid,
            journal: &ConnectorWriteJournal,
            write: &IssueWrite,
        ) -> Result<BeginWrite, String> {
            let mut rows = self.writes.lock().unwrap();
            let key = (org_id, journal.idempotency_key.clone());
            if let Some(row) = rows.get(&key) {
                if let Some(after) = &row.after {
                    return Ok(BeginWrite::Completed {
                        write: row.write.clone(),
                        after: after.clone(),
                    });
                }
                return Ok(BeginWrite::InProgress {
                    write: row.write.clone(),
                });
            }
            rows.insert(
                key,
                FakeWriteRow {
                    write: write.clone(),
                    after: None,
                    compensation_in_progress: false,
                    compensation_reference: None,
                },
            );
            Ok(BeginWrite::Reserved)
        }

        async fn begin_compensation(
            &self,
            org_id: Uuid,
            key: &str,
        ) -> Result<BeginCompensation, String> {
            let mut rows = self.writes.lock().unwrap();
            let Some(row) = rows.get_mut(&(org_id, key.into())) else {
                return Err("missing write".into());
            };
            if let Some(reference) = &row.compensation_reference {
                return Ok(BeginCompensation::Completed {
                    reference: reference.clone(),
                });
            }
            if row.compensation_in_progress {
                return Ok(BeginCompensation::InProgress);
            }
            row.compensation_in_progress = true;
            Ok(BeginCompensation::Reserved)
        }

        async fn finish(&self, org_id: Uuid, key: &str, after: &str) -> Result<(), String> {
            self.writes
                .lock()
                .unwrap()
                .get_mut(&(org_id, key.into()))
                .ok_or_else(|| "missing write".to_owned())?
                .after = Some(after.into());
            Ok(())
        }

        async fn load_write(
            &self,
            org_id: Uuid,
            key: &str,
        ) -> Result<Option<(IssueWrite, ConnectorWriteJournal)>, String> {
            let row = self
                .writes
                .lock()
                .unwrap()
                .get(&(org_id, key.into()))
                .cloned();
            Ok(row.and_then(|row| {
                row.after.map(|after| {
                    (
                        row.write,
                        ConnectorWriteJournal {
                            idempotency_key: key.into(),
                            provider: "github".into(),
                            scope: "issues".into(),
                            authorization_reference: "installation-1".into(),
                            confirmed_by: "alice".into(),
                            dry_run_reference: "dry-1".into(),
                            before: "absent".into(),
                            after: Some(after),
                            compensation_reference: row.compensation_reference,
                            expires_at: (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339(),
                        },
                    )
                })
            }))
        }

        async fn compensated(
            &self,
            org_id: Uuid,
            key: &str,
            reference: &str,
        ) -> Result<(), String> {
            let mut rows = self.writes.lock().unwrap();
            let row = rows.get_mut(&(org_id, key.into())).ok_or("missing write")?;
            row.compensation_reference = Some(reference.into());
            row.compensation_in_progress = false;
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeGitHub(Mutex<Vec<String>>, AtomicBool, AtomicBool);

    #[async_trait]
    impl GitHubIssueClient for FakeGitHub {
        async fn grant(
            &self,
            _org_id: Uuid,
            _compte_id: Uuid,
            _repository: &str,
        ) -> Result<GitHubAppGrant, String> {
            if self.1.load(Ordering::SeqCst) {
                return Err("grant indisponible".into());
            }
            Ok(GitHubAppGrant::new(
                "installation-1".into(),
                Utc::now() + chrono::Duration::minutes(5),
                "short-lived-test-token".into(),
            ))
        }

        async fn snapshot(
            &self,
            _grant: &GitHubAppGrant,
            _write: &IssueWrite,
        ) -> Result<String, String> {
            Ok("absent".into())
        }

        async fn apply(
            &self,
            _grant: &GitHubAppGrant,
            _write: &IssueWrite,
            key: &str,
        ) -> Result<String, String> {
            self.0.lock().unwrap().push(key.into());
            Ok("https://github.test/issues/41".into())
        }

        async fn compensate(
            &self,
            _grant: &GitHubAppGrant,
            _journal: &ConnectorWriteJournal,
        ) -> Result<String, String> {
            Ok("closed-with-comment".into())
        }

        async fn revoke(&self, _grant: GitHubAppGrant) -> Result<(), String> {
            if self.2.load(Ordering::SeqCst) {
                return Err("révocation indisponible".into());
            }
            Ok(())
        }
    }

    fn issue_write(key: &str) -> IssueWrite {
        IssueWrite {
            idempotency_key: key.into(),
            compte_id: Uuid::nil(),
            repository: "owner/repo".into(),
            change: IssueChange::Create {
                title: "Finding title".into(),
                body: "Finding details".into(),
            },
        }
    }

    fn reviewer(org_id: Uuid) -> Reviewer {
        Reviewer {
            org_id,
            id: Uuid::new_v4(),
            email: "alice@example.test".into(),
        }
    }

    #[tokio::test]
    async fn dry_run_is_side_effect_free_and_confirmation_is_idempotent() {
        let journal = Arc::new(FakeJournal::default());
        let github = Arc::new(FakeGitHub::default());
        let service = GitHubIssueWrites::new(journal, github.clone());
        let org_id = Uuid::new_v4();
        let plan = service
            .dry_run(org_id, vec![issue_write("idempotent-1")], Utc::now())
            .await
            .unwrap();
        assert!(github.0.lock().unwrap().is_empty());

        let actor = reviewer(org_id);
        let first = service.confirm(&actor, plan.id, Utc::now()).await.unwrap();
        let replay = service.confirm(&actor, plan.id, Utc::now()).await.unwrap();
        assert_eq!(first, replay);
        assert_eq!(*github.0.lock().unwrap(), ["idempotent-1"]);
        assert_eq!(
            service.compensate(&actor, "idempotent-1").await,
            Ok("closed-with-comment".into())
        );
        assert_eq!(
            service.compensate(&actor, "idempotent-1").await,
            Ok("closed-with-comment".into())
        );
    }

    #[tokio::test]
    async fn an_idempotency_key_cannot_be_reused_for_another_issue_payload() {
        let journal = Arc::new(FakeJournal::default());
        let github = Arc::new(FakeGitHub::default());
        let service = GitHubIssueWrites::new(journal, github.clone());
        let org_id = Uuid::new_v4();
        let actor = reviewer(org_id);
        let first = service
            .dry_run(org_id, vec![issue_write("same-key")], Utc::now())
            .await
            .unwrap();
        service.confirm(&actor, first.id, Utc::now()).await.unwrap();

        let mut changed = issue_write("same-key");
        changed.change = IssueChange::Create {
            title: "Different finding".into(),
            body: "Different details".into(),
        };
        let second = service
            .dry_run(org_id, vec![changed], Utc::now())
            .await
            .unwrap();
        assert_eq!(
            service.confirm(&actor, second.id, Utc::now()).await,
            Err(WriteError::IdempotencyConflict)
        );
        assert_eq!(*github.0.lock().unwrap(), ["same-key"]);
    }

    #[tokio::test]
    async fn compensation_reservation_blocks_concurrent_replays() {
        let store = FakeJournal::default();
        let org_id = Uuid::new_v4();
        let write = issue_write("compensate-key");
        let plan = DryRun {
            id: Uuid::new_v4(),
            org_id,
            writes: vec![write.clone()],
            expires_at: Utc::now() + chrono::Duration::minutes(5),
        };
        store.save_dry_run(&plan).await.unwrap();
        let journal = ConnectorWriteJournal {
            idempotency_key: write.idempotency_key.clone(),
            provider: "github".into(),
            scope: "issues".into(),
            authorization_reference: "installation-1".into(),
            confirmed_by: "alice".into(),
            dry_run_reference: plan.id.to_string(),
            before: "absent".into(),
            after: Some("created".into()),
            compensation_reference: None,
            expires_at: (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339(),
        };
        store.begin(org_id, &journal, &write).await.unwrap();
        store
            .finish(org_id, "compensate-key", "created")
            .await
            .unwrap();

        assert_eq!(
            store
                .begin_compensation(org_id, "compensate-key")
                .await
                .unwrap(),
            BeginCompensation::Reserved
        );
        assert_eq!(
            store
                .begin_compensation(org_id, "compensate-key")
                .await
                .unwrap(),
            BeginCompensation::InProgress
        );
        store
            .compensated(org_id, "compensate-key", "closed")
            .await
            .unwrap();
        assert_eq!(
            store
                .begin_compensation(org_id, "compensate-key")
                .await
                .unwrap(),
            BeginCompensation::Completed {
                reference: "closed".into()
            }
        );
    }

    async fn confirmed(service: &GitHubIssueWrites, actor: &Reviewer, key: &str) {
        let plan = service
            .dry_run(actor.org_id, vec![issue_write(key)], Utc::now())
            .await
            .unwrap();
        service.confirm(actor, plan.id, Utc::now()).await.unwrap();
    }

    #[tokio::test]
    async fn a_pending_key_reused_for_another_payload_is_a_conflict() {
        let journal = Arc::new(FakeJournal::default());
        let service = GitHubIssueWrites::new(journal.clone(), Arc::new(FakeGitHub::default()));
        let org_id = Uuid::new_v4();
        let pending = issue_write("pending-key");
        let reserved = ConnectorWriteJournal {
            idempotency_key: "pending-key".into(),
            provider: "github".into(),
            scope: "issues".into(),
            authorization_reference: "installation-1".into(),
            confirmed_by: "alice".into(),
            dry_run_reference: Uuid::new_v4().to_string(),
            before: "absent".into(),
            after: None,
            compensation_reference: None,
            expires_at: (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339(),
        };
        journal.begin(org_id, &reserved, &pending).await.unwrap();
        let mut changed = pending.clone();
        changed.change = IssueChange::Create {
            title: "Different finding".into(),
            body: "Different details".into(),
        };
        let actor = reviewer(org_id);
        let plan = service
            .dry_run(org_id, vec![changed], Utc::now())
            .await
            .unwrap();
        assert_eq!(
            service.confirm(&actor, plan.id, Utc::now()).await,
            Err(WriteError::IdempotencyConflict)
        );
        let same = service
            .dry_run(org_id, vec![pending], Utc::now())
            .await
            .unwrap();
        assert!(matches!(
            service.confirm(&actor, same.id, Utc::now()).await,
            Err(WriteError::Journal(_))
        ));
    }

    #[tokio::test]
    async fn a_failed_grant_leaves_the_compensation_retryable() {
        let github = Arc::new(FakeGitHub::default());
        let service = GitHubIssueWrites::new(Arc::new(FakeJournal::default()), github.clone());
        let actor = reviewer(Uuid::new_v4());
        confirmed(&service, &actor, "grant-key").await;

        github.1.store(true, Ordering::SeqCst);
        assert!(matches!(
            service.compensate(&actor, "grant-key").await,
            Err(WriteError::GitHub(_))
        ));
        github.1.store(false, Ordering::SeqCst);
        assert_eq!(
            service.compensate(&actor, "grant-key").await,
            Ok("closed-with-comment".into())
        );
    }

    #[tokio::test]
    async fn a_failed_revocation_still_records_the_compensation() {
        let github = Arc::new(FakeGitHub::default());
        let service = GitHubIssueWrites::new(Arc::new(FakeJournal::default()), github.clone());
        let actor = reviewer(Uuid::new_v4());
        confirmed(&service, &actor, "revoke-key").await;

        github.2.store(true, Ordering::SeqCst);
        assert!(matches!(
            service.compensate(&actor, "revoke-key").await,
            Err(WriteError::GitHub(_))
        ));
        github.2.store(false, Ordering::SeqCst);
        assert_eq!(
            service.compensate(&actor, "revoke-key").await,
            Ok("closed-with-comment".into())
        );
    }

    #[tokio::test]
    async fn a_foreign_reviewer_cannot_confirm_another_tenants_dry_run() {
        let journal = Arc::new(FakeJournal::default());
        let github = Arc::new(FakeGitHub::default());
        let service = GitHubIssueWrites::new(journal, github.clone());
        let plan = service
            .dry_run(
                Uuid::new_v4(),
                vec![issue_write("idempotent-1")],
                Utc::now(),
            )
            .await
            .unwrap();

        assert_eq!(
            service
                .confirm(&reviewer(Uuid::new_v4()), plan.id, Utc::now())
                .await,
            Err(WriteError::InvalidDryRun)
        );
        assert!(github.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_expired_dry_run_cannot_be_confirmed() {
        let github = Arc::new(FakeGitHub::default());
        let service = GitHubIssueWrites::new(Arc::new(FakeJournal::default()), github.clone());
        let org_id = Uuid::new_v4();
        let past = Utc::now() - chrono::Duration::minutes(16);
        let plan = service
            .dry_run(org_id, vec![issue_write("expired")], past)
            .await
            .unwrap();

        assert_eq!(
            service
                .confirm(&reviewer(org_id), plan.id, Utc::now())
                .await,
            Err(WriteError::InvalidDryRun)
        );
        assert!(github.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn compensation_needs_an_applied_write_of_the_same_tenant() {
        let github = Arc::new(FakeGitHub::default());
        let service = GitHubIssueWrites::new(Arc::new(FakeJournal::default()), github);
        let org_id = Uuid::new_v4();
        let actor = reviewer(org_id);
        assert_eq!(
            service.compensate(&actor, "never-written").await,
            Err(WriteError::InvalidDryRun)
        );

        confirmed(&service, &actor, "tenant-key").await;
        assert_eq!(
            service
                .compensate(&reviewer(Uuid::new_v4()), "tenant-key")
                .await,
            Err(WriteError::InvalidDryRun)
        );
    }

    #[tokio::test]
    async fn a_foreign_account_cannot_be_added_to_a_dry_run() {
        let service = GitHubIssueWrites::new(
            Arc::new(FakeJournal::default()),
            Arc::new(FakeGitHub::default()),
        );
        let mut write = issue_write("foreign-account");
        write.compte_id = Uuid::new_v4();

        assert_eq!(
            service
                .dry_run(Uuid::new_v4(), vec![write], Utc::now())
                .await,
            Err(WriteError::ForeignAccount)
        );
    }

    #[test]
    fn batches_reject_empty_duplicate_and_oversized_writes() {
        assert_eq!(validate_writes(&[]), Err(WriteError::InvalidBatch));
        assert_eq!(
            validate_writes(&[issue_write("same"), issue_write("same")]),
            Err(WriteError::DuplicateKey)
        );
        let writes = (0..=MAX_CONNECTOR_WRITE_BATCH_SIZE)
            .map(|n| issue_write(&n.to_string()))
            .collect::<Vec<_>>();
        assert_eq!(validate_writes(&writes), Err(WriteError::InvalidBatch));
        let mut invalid_repository = issue_write("repo-check");
        invalid_repository.repository = "owner/repo/other".into();
        assert_eq!(
            validate_writes(&[invalid_repository]),
            Err(WriteError::InvalidWrite)
        );
    }
}
