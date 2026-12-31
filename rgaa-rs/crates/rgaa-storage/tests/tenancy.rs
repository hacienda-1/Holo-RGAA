//! Tenant isolation at the storage seam.
//!
//! Requires `DATABASE_URL` pointing at a **disposable** database (orgs,
//! bundles and audit rows are created). Run with
//! `DATABASE_URL=... cargo nextest run -p rgaa-storage --test tenancy --run-ignored ignored-only`.

use rgaa_core::eaa_approbation::{Empreinte, EtatDossier, EvenementEaa};
use rgaa_core::{
    AuditBundle, AuditConfig, AuditResult, AuditRun, CheckpointResult, CriterionStatus, Finding,
};
use rgaa_storage::{compute_bundle_hash, PostgresStorage, Repository, Storage, StorageError};
use uuid::Uuid;

fn bundle(id: &str) -> AuditBundle {
    let mut bundle = AuditBundle::new(id, "https://example.test", AuditConfig::default());

    let mut first = Finding::new("f-1");
    first.rule = "image-alt".to_string();
    first.criterion_id = Some("1.1".parse().unwrap());
    first.url = "https://example.test".to_string();
    first.target = "img".to_string();
    first.status = CriterionStatus::Fail;
    first.source = "axe".to_string();

    let mut second = first.clone();
    second.id = "f-2".to_string();

    bundle.findings = vec![first, second];
    bundle.checkpoints = vec![
        CheckpointResult {
            checkpoint_id: "cp-1".into(),
            criterion_id: "1.1".into(),
            status: CriterionStatus::Fail,
            evidence: Vec::new(),
            summary: "one".into(),
        },
        CheckpointResult {
            checkpoint_id: "cp-2".into(),
            criterion_id: "1.2".into(),
            status: CriterionStatus::Fail,
            evidence: Vec::new(),
            summary: "two".into(),
        },
    ];
    bundle
}

fn audit(id: &str) -> AuditResult {
    AuditResult {
        echantillon_propose: Vec::new(),
        cost: None,
        audit_run: None,
        audit_id: id.to_owned(),
        url: "https://example.test".to_owned(),
        navigateur_audit: None,
        pages: Vec::new(),
        site_criteria: Vec::new(),
        total_criteria: 0,
        passed: 0,
        failed: 0,
        na: 0,
        overall_compliance: 0.0,
        taux_global: 0.0,
        coverage_percent: 0.0,
        automatic_verdict_coverage_percent: 0.0,
        test_evidence_coverage_percent: 0.0,
        verified_compliance_percent: 0.0,
        etat_conformite: "inconnu".to_owned(),
        duration_ms: 0,
        audit_complete: false,
        audit_type: rgaa_core::AuditType::Complet,
        domain_observations: Vec::new(),
        preuves_plugins: Vec::new(),
    }
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing at a disposable PostgreSQL database"]
async fn audit_save_is_idempotent_conflict_safe_and_tenant_scoped() {
    let url = std::env::var("DATABASE_URL").expect("set DATABASE_URL to a disposable database");
    let storage = PostgresStorage::new(&url)
        .await
        .expect("connect and provision schema");
    let repo = Repository::new(storage.pool());
    let suffix = uuid::Uuid::new_v4();
    let org_a = repo
        .create_organization(&format!("audit-contract-a-{suffix}"), "free")
        .await
        .expect("org A");
    let org_b = repo
        .create_organization(&format!("audit-contract-b-{suffix}"), "free")
        .await
        .expect("org B");
    let id = uuid::Uuid::new_v4().to_string();
    let original = audit(&id);

    assert_eq!(
        storage
            .save_audit_for_org(org_a.id, &original)
            .await
            .unwrap(),
        id
    );
    assert_eq!(
        storage
            .save_audit_for_org(org_a.id, &original)
            .await
            .unwrap(),
        id
    );
    let mut changed = original.clone();
    changed.taux_global = 100.0;
    assert!(matches!(
        storage.save_audit_for_org(org_a.id, &changed).await,
        Err(StorageError::Conflict(_))
    ));
    assert!(storage
        .get_audit_for_org(org_b.id, &id)
        .await
        .expect("foreign read")
        .is_none());
    assert!(matches!(
        storage.save_audit_for_org(org_b.id, &original).await,
        Err(StorageError::NotFound(_))
    ));
    storage
        .delete_audit_for_org(org_a.id, &id)
        .await
        .expect("cleanup audit");
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn org_isolation_stale_children_hash_and_cascade() {
    let url = std::env::var("DATABASE_URL").expect("set DATABASE_URL to a disposable database");
    assert!(sqlx::migrate!("./migrations")
        .migrations
        .iter()
        .any(|migration| migration.version == 4 && migration.no_tx));

    let storage = PostgresStorage::new(&url)
        .await
        .expect("connect and provision schema");
    let repo = Repository::new(storage.pool());
    let org_a = repo
        .create_organization("tenant-a-test", "free")
        .await
        .expect("org A");
    let org_b = repo
        .create_organization("tenant-b-test", "free")
        .await
        .expect("org B");
    let audit_id = format!("tenant-text-id-{}", uuid::Uuid::new_v4());

    let mut payload = bundle(&audit_id);
    storage
        .put_bundle_for_org(org_a.id, &payload)
        .await
        .expect("write in org A");

    // Cross-org read is indistinguishable from a missing row.
    assert!(storage
        .get_bundle_for_org(org_b.id, &audit_id)
        .await
        .expect("read in org B")
        .is_none());
    assert!(storage
        .get_bundle_for_org(org_a.id, &audit_id)
        .await
        .expect("read in org A")
        .is_some());

    // Cross-org write cannot take over the id.
    assert!(storage
        .put_bundle_for_org(org_b.id, &payload)
        .await
        .is_err());

    // Full-content hash is stored, not the old partial DefaultHasher value.
    let hashes: Vec<String> = sqlx::query_scalar(
        "SELECT bundle_hash FROM audit_bundle_versions WHERE audit_id = $1 ORDER BY version",
    )
    .bind(&audit_id)
    .fetch_all(storage.pool())
    .await
    .expect("hashes");
    assert_eq!(
        hashes.first().map(String::as_str),
        Some(compute_bundle_hash(&payload).expect("hash").as_str())
    );

    // Replacing a bundle removes children absent from the new one, in the
    // same transaction as the upsert.
    payload.findings.pop();
    payload.checkpoints.pop();
    storage
        .put_bundle_for_org(org_a.id, &payload)
        .await
        .expect("replace bundle");
    let findings = repo
        .list_findings_for_org(org_a.id, &audit_id, None, None, None, 100, 0)
        .await
        .expect("findings after replacement");
    assert_eq!(findings.len(), 1);
    assert!(findings.iter().all(|f| f.org_id == org_a.id));
    let checkpoints: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM checkpoints WHERE audit_id = $1")
            .bind(&audit_id)
            .fetch_one(storage.pool())
            .await
            .expect("checkpoints after replacement");
    assert_eq!(checkpoints, 1, "replacement prunes removed checkpoints");

    // Deleting as the wrong org is a NotFound and removes nothing.
    assert!(storage
        .delete_audit_for_org(org_b.id, &audit_id)
        .await
        .is_err());
    storage
        .delete_audit_for_org(org_a.id, &audit_id)
        .await
        .expect("delete as owner");
    assert!(storage
        .get_bundle_for_org(org_a.id, &audit_id)
        .await
        .expect("read after delete")
        .is_none());
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM findings WHERE audit_id = $1")
        .bind(&audit_id)
        .fetch_one(storage.pool())
        .await
        .expect("orphan check");
    assert_eq!(remaining, 0, "cascade must not leave stale children");
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM checkpoints WHERE audit_id = $1")
        .bind(&audit_id)
        .fetch_one(storage.pool())
        .await
        .expect("checkpoint orphan check");
    assert_eq!(remaining, 0, "cascade must not leave stale checkpoints");
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn account_scoped_bundle_replacement_prunes_removed_children() {
    let url = std::env::var("DATABASE_URL").expect("set DATABASE_URL to a disposable database");
    let storage = PostgresStorage::new(&url)
        .await
        .expect("connect and migrate schema");
    let repo = Repository::new(storage.pool());
    let org = repo
        .create_organization("account-bundle-replace", "free")
        .await
        .expect("org");
    let account = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO comptes_clients (id, org_id, nom, statut) VALUES ($1, $2, 'client', 'client')",
    )
    .bind(account)
    .bind(org.id)
    .execute(storage.pool())
    .await
    .expect("account");
    let id = format!("account-replace-{}", uuid::Uuid::new_v4());
    let mut payload = bundle(&id);
    storage
        .put_bundle_for_org_and_compte(org.id, Some(account), &payload)
        .await
        .expect("initial bundle");
    payload.findings.pop();
    payload.checkpoints.pop();
    payload.checkpoints[0].criterion_id = "9.9".into();
    storage
        .put_bundle_for_org_and_compte(org.id, Some(account), &payload)
        .await
        .expect("replacement bundle");
    let criterion: String = sqlx::query_scalar(
        "SELECT criterion_id FROM checkpoints WHERE audit_id=$1 AND checkpoint_id='cp-1'",
    )
    .bind(&id)
    .fetch_one(storage.pool())
    .await
    .expect("checkpoint criterion");
    assert_eq!(criterion, "9.9", "replacement refreshes the criterion");
    let findings: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM findings WHERE audit_id=$1 AND org_id=$2 AND compte_id=$3",
    )
    .bind(&id)
    .bind(org.id)
    .bind(account)
    .fetch_one(storage.pool())
    .await
    .expect("findings");
    let checkpoints: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM checkpoints WHERE audit_id=$1 AND org_id=$2 AND compte_id=$3",
    )
    .bind(&id)
    .bind(org.id)
    .bind(account)
    .fetch_one(storage.pool())
    .await
    .expect("checkpoints");
    assert_eq!((findings, checkpoints), (1, 1));
    sqlx::query("DELETE FROM audit_logs WHERE audit_id=$1 AND org_id=$2")
        .bind(&id)
        .bind(org.id)
        .execute(storage.pool())
        .await
        .expect("cleanup logs");
    sqlx::query("DELETE FROM audit_bundle_versions WHERE audit_id=$1 AND org_id=$2")
        .bind(&id)
        .bind(org.id)
        .execute(storage.pool())
        .await
        .expect("cleanup bundles");
    sqlx::query("DELETE FROM audits WHERE id=$1 AND org_id=$2")
        .bind(&id)
        .bind(org.id)
        .execute(storage.pool())
        .await
        .expect("cleanup audit");
    sqlx::query("DELETE FROM organizations WHERE id=$1")
        .bind(org.id)
        .execute(storage.pool())
        .await
        .expect("cleanup");
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn account_scoped_writes_refuse_foreign_orgs_foreign_accounts_and_reassignment() {
    let url = std::env::var("DATABASE_URL").expect("set DATABASE_URL to a disposable database");
    let storage = PostgresStorage::new(&url)
        .await
        .expect("connect and migrate schema");
    let repo = Repository::new(storage.pool());
    let org_a = repo
        .create_organization("acct-guard-a", "free")
        .await
        .expect("org A");
    let org_b = repo
        .create_organization("acct-guard-b", "free")
        .await
        .expect("org B");
    let mut accounts = Vec::new();
    for org in [&org_a, &org_b, &org_a] {
        let id = uuid::Uuid::new_v4();
        sqlx::query(
            "INSERT INTO comptes_clients (id, org_id, nom, statut) VALUES ($1, $2, 'client', 'client')",
        )
        .bind(id)
        .bind(org.id)
        .execute(storage.pool())
        .await
        .expect("account");
        accounts.push(id);
    }
    let (acct_a, acct_b, acct_a2) = (accounts[0], accounts[1], accounts[2]);

    // Idempotent audit retries must preserve the requested account association.
    let audit_id = uuid::Uuid::new_v4().to_string();
    let account_audit = audit(&audit_id);
    storage
        .save_audit_for_org_and_compte(org_a.id, Some(acct_a), &account_audit)
        .await
        .expect("initial account-scoped audit");
    storage
        .save_audit_for_org_and_compte(org_a.id, Some(acct_a), &account_audit)
        .await
        .expect("same-account retry");
    assert!(matches!(
        storage
            .save_audit_for_org_and_compte(org_a.id, None, &account_audit)
            .await,
        Err(StorageError::Conflict(_))
    ));
    assert!(matches!(
        storage
            .save_audit_for_org_and_compte(org_a.id, Some(acct_a2), &account_audit)
            .await,
        Err(StorageError::Conflict(_))
    ));

    let id = format!("account-guard-{}", uuid::Uuid::new_v4());
    let payload = bundle(&id);
    storage
        .put_bundle_for_org_and_compte(org_a.id, Some(acct_a), &payload)
        .await
        .expect("owner writes");

    // Another organization cannot overwrite the audit or its children.
    let mut hostile = bundle(&id);
    hostile.findings[0].rule = "hostile-rule".into();
    assert!(matches!(
        storage
            .put_bundle_for_org_and_compte(org_b.id, Some(acct_b), &hostile)
            .await,
        Err(StorageError::NotFound(_))
    ));
    let rule: String =
        sqlx::query_scalar("SELECT rule FROM findings WHERE audit_id=$1 AND finding_id='f-1'")
            .bind(&id)
            .fetch_one(storage.pool())
            .await
            .expect("rule");
    assert_eq!(rule, "image-alt", "foreign write must not touch children");

    // Same org, another account: refused, nothing moves.
    assert!(matches!(
        storage
            .put_bundle_for_org_and_compte(org_a.id, Some(acct_a2), &payload)
            .await,
        Err(StorageError::Conflict(_))
    ));
    let moved: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM findings WHERE audit_id=$1 AND compte_id IS DISTINCT FROM $2",
    )
    .bind(&id)
    .bind(acct_a)
    .fetch_one(storage.pool())
    .await
    .expect("moved");
    assert_eq!(moved, 0);

    // A replacement refreshes the audit row, not only its JSON.
    let mut replacement = bundle(&id);
    replacement.url = "https://replacement.test".into();
    storage
        .put_bundle_for_org_and_compte(org_a.id, Some(acct_a), &replacement)
        .await
        .expect("replacement");
    let url: String = sqlx::query_scalar("SELECT url FROM audits WHERE id=$1")
        .bind(&id)
        .fetch_one(storage.pool())
        .await
        .expect("url");
    assert_eq!(url, "https://replacement.test");

    // A foreign account is a NotFound, not a database error, for both writers.
    let fresh = format!("account-guard-{}", uuid::Uuid::new_v4());
    assert!(matches!(
        storage
            .put_bundle_for_org_and_compte(org_a.id, Some(acct_b), &bundle(&fresh))
            .await,
        Err(StorageError::NotFound(_))
    ));
    assert!(matches!(
        storage
            .save_audit_for_org_and_compte(
                org_a.id,
                Some(acct_b),
                &audit(&uuid::Uuid::new_v4().to_string())
            )
            .await,
        Err(StorageError::NotFound(_))
    ));

    // Deleting the organizations cascades the accounts and their artifacts.
    for org in [org_a.id, org_b.id] {
        sqlx::query("DELETE FROM audit_logs WHERE org_id=$1")
            .bind(org)
            .execute(storage.pool())
            .await
            .expect("logs");
        sqlx::query("DELETE FROM audit_bundle_versions WHERE org_id=$1")
            .bind(org)
            .execute(storage.pool())
            .await
            .expect("versions");
        sqlx::query("DELETE FROM audits WHERE org_id=$1")
            .bind(org)
            .execute(storage.pool())
            .await
            .expect("audits");
        sqlx::query("DELETE FROM organizations WHERE id=$1")
            .bind(org)
            .execute(storage.pool())
            .await
            .expect("org");
    }
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing at a disposable PostgreSQL database"]
async fn eaa_dossiers_are_account_scoped_expire_and_cascade_on_account_delete() {
    let url = std::env::var("DATABASE_URL").expect("set DATABASE_URL to a disposable database");
    let storage = PostgresStorage::new(&url)
        .await
        .expect("connect and migrate schema");
    let repo = Repository::new(storage.pool());
    let org_name = format!("eaa-dossier-scope-test-{}", uuid::Uuid::new_v4());
    let org = repo
        .create_organization(&org_name, "professional")
        .await
        .expect("organization");
    let account = uuid::Uuid::new_v4();
    let other_account = uuid::Uuid::new_v4();
    for id in [account, other_account] {
        sqlx::query("INSERT INTO comptes_clients (id, org_id, nom, statut) VALUES ($1, $2, 'client', 'client')")
            .bind(id)
            .bind(org.id)
            .execute(storage.pool())
            .await
            .expect("account");
    }
    let expires_at = chrono::Utc::now() + chrono::Duration::days(1);
    let id = storage
        .save_eaa_dossier(
            org.id,
            account,
            &serde_json::json!({"profile_id":"eaa:test"}),
            b"archive bytes",
            expires_at,
            &propose(),
        )
        .await
        .expect("save dossier");
    let stored = storage
        .get_eaa_dossier(org.id, account, id)
        .await
        .expect("read dossier")
        .expect("unexpired dossier");
    assert_eq!(stored.dossier["profile_id"], "eaa:test");
    assert_eq!(stored.archive, b"archive bytes");
    assert!(storage
        .get_eaa_dossier(org.id, other_account, id)
        .await
        .expect("read from other account")
        .is_none());

    assert!(matches!(
        storage
            .save_eaa_dossier(
                org.id,
                uuid::Uuid::new_v4(),
                &serde_json::json!({}),
                b"orphan",
                expires_at,
                &propose()
            )
            .await,
        Err(rgaa_storage::StorageError::NotFound(_))
    ));

    let expired_id = storage
        .save_eaa_dossier(
            org.id,
            other_account,
            &serde_json::json!({"profile_id":"eaa:test"}),
            b"expired archive",
            chrono::Utc::now() - chrono::Duration::seconds(1),
            &propose(),
        )
        .await
        .expect("save expired dossier");
    // An `expires_at` shorter than the 5-year floor does not hide the dossier.
    assert!(storage
        .get_eaa_dossier(org.id, other_account, expired_id)
        .await
        .expect("floored read")
        .is_some());
    // Past the effective retention it is hidden.
    sqlx::query("UPDATE eaa_dossiers SET created_at = NOW() - interval '6 years' WHERE id = $1")
        .bind(expired_id)
        .execute(storage.pool())
        .await
        .expect("age dossier");
    assert!(storage
        .get_eaa_dossier(org.id, other_account, expired_id)
        .await
        .expect("expired read")
        .is_none());
    // Reading hides an expired dossier but nothing deletes it before the
    // 5-year retention purge (`purge_retention`, see `rls_retention.rs`).
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM eaa_dossiers WHERE id = $1")
        .bind(expired_id)
        .fetch_one(storage.pool())
        .await
        .expect("count expired dossier");
    assert_eq!(kept, 1);

    sqlx::query("DELETE FROM comptes_clients WHERE org_id = $1 AND id = $2")
        .bind(org.id)
        .bind(account)
        .execute(storage.pool())
        .await
        .expect("delete owning account");
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM eaa_dossiers WHERE id = $1")
        .bind(id)
        .fetch_one(storage.pool())
        .await
        .expect("count cascaded dossier");
    assert_eq!(remaining, 0);
    sqlx::query("DELETE FROM organizations WHERE id = $1")
        .bind(org.id)
        .execute(storage.pool())
        .await
        .expect("cleanup organization");
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn account_purge_cascades_capture_dom_bundle_and_derivatives() {
    let url = std::env::var("DATABASE_URL").expect("set DATABASE_URL to a disposable database");
    let storage = PostgresStorage::new(&url)
        .await
        .expect("connect and provision schema");
    let repo = Repository::new(storage.pool());
    let org = repo
        .create_organization("account-purge-test", "free")
        .await
        .expect("organization");
    let account = uuid::Uuid::new_v4();
    let survivor = uuid::Uuid::new_v4();
    sqlx::query("INSERT INTO comptes_clients (id, org_id, nom, statut) VALUES ($1, $2, 'purged', 'client'), ($3, $2, 'survivor', 'client')")
        .bind(account)
        .bind(org.id)
        .bind(survivor)
        .execute(storage.pool())
        .await
        .expect("accounts");

    let audit_id = format!("account-purge-{}", uuid::Uuid::new_v4());
    let survivor_audit_id = format!("account-survivor-{}", uuid::Uuid::new_v4());
    for (id, compte_id) in [(&audit_id, account), (&survivor_audit_id, survivor)] {
        sqlx::query(
            "INSERT INTO audits (id, url, data, taux_global, etat_conformite, org_id, compte_id) \
             VALUES ($1, 'https://example.test', '{\"capture\":\"png\",\"dom\":\"html\"}', 0, 'inconnu', $2, $3)",
        )
        .bind(id)
        .bind(org.id)
        .bind(compte_id)
        .execute(storage.pool())
        .await
        .expect("audit with capture and DOM");
    }
    sqlx::query(
        "INSERT INTO findings (id, audit_id, finding_id, rule, url, target, status, fingerprint, source, org_id, compte_id) \
         VALUES ($1, $2, 'finding', 'image-alt', 'https://example.test', 'img', 'fail', 'hash', 'axe', $3, $4)",
    )
    .bind(uuid::Uuid::new_v4())
    .bind(&audit_id)
    .bind(org.id)
    .bind(account)
    .execute(storage.pool())
    .await
    .expect("finding");
    sqlx::query(
        "INSERT INTO audit_bundle_versions (id, audit_id, version, bundle_hash, schema_version, org_id, compte_id) \
         VALUES ($1, $2, 1, 'bundle-hash', '1', $3, $4)",
    )
    .bind(uuid::Uuid::new_v4())
    .bind(&audit_id)
    .bind(org.id)
    .bind(account)
    .execute(storage.pool())
    .await
    .expect("bundle");
    sqlx::query(
        "INSERT INTO checkpoints (id, audit_id, checkpoint_id, criterion_id, status, summary, org_id, compte_id) \
         VALUES ($1, $2, 'checkpoint', '1.1', 'fail', 'summary', $3, $4)",
    )
    .bind(uuid::Uuid::new_v4())
    .bind(&audit_id)
    .bind(org.id)
    .bind(account)
    .execute(storage.pool())
    .await
    .expect("checkpoint");
    sqlx::query(
        "INSERT INTO audit_logs (id, audit_id, action, org_id, compte_id) \
         VALUES ($1, $2, 'captured', $3, $4)",
    )
    .bind(format!("purge-log-{}", uuid::Uuid::new_v4()))
    .bind(&audit_id)
    .bind(org.id)
    .bind(account)
    .execute(storage.pool())
    .await
    .expect("audit log");
    sqlx::query(
        "INSERT INTO audit_batches (batch_id, record, org_id, created_at, expires_at, compte_id) \
         VALUES ($1, '{}', $2, now(), now(), $3)",
    )
    .bind(format!("purge-batch-{}", uuid::Uuid::new_v4()))
    .bind(org.id)
    .bind(account)
    .execute(storage.pool())
    .await
    .expect("audit batch");

    sqlx::query("DELETE FROM comptes_clients WHERE org_id = $1 AND id = $2")
        .bind(org.id)
        .bind(account)
        .execute(storage.pool())
        .await
        .expect("purge account");
    for query in [
        "SELECT count(*) FROM audits WHERE org_id = $1 AND compte_id = $2",
        "SELECT count(*) FROM findings WHERE org_id = $1 AND compte_id = $2",
        "SELECT count(*) FROM checkpoints WHERE org_id = $1 AND compte_id = $2",
        "SELECT count(*) FROM audit_bundle_versions WHERE org_id = $1 AND compte_id = $2",
        "SELECT count(*) FROM audit_logs WHERE org_id = $1 AND compte_id = $2",
        "SELECT count(*) FROM audit_batches WHERE org_id = $1 AND compte_id = $2",
    ] {
        let count: i64 = sqlx::query_scalar(query)
            .bind(org.id)
            .bind(account)
            .fetch_one(storage.pool())
            .await
            .expect("purged rows");
        assert_eq!(count, 0, "purge left account artifacts");
    }
    let survivor_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audits WHERE org_id = $1 AND compte_id = $2")
            .bind(org.id)
            .bind(survivor)
            .fetch_one(storage.pool())
            .await
            .expect("survivor audit");
    assert_eq!(survivor_count, 1, "purge crossed account boundary");

    // audits.org_id has no ON DELETE CASCADE (003_tenancy.sql), so the surviving audit must go first.
    sqlx::query("DELETE FROM audits WHERE org_id = $1")
        .bind(org.id)
        .execute(storage.pool())
        .await
        .expect("cleanup audits");
    sqlx::query("DELETE FROM organizations WHERE id = $1")
        .bind(org.id)
        .execute(storage.pool())
        .await
        .expect("cleanup organization");
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing at a disposable PostgreSQL database"]
async fn batch_item_replay_keeps_one_audit_and_distinct_items_stay_independent() {
    let url = std::env::var("DATABASE_URL").expect("set DATABASE_URL to a disposable database");
    let storage = PostgresStorage::new(&url)
        .await
        .expect("connect and provision schema");
    let repo = Repository::new(storage.pool());
    let org = repo
        .create_organization(&format!("batch-replay-{}", uuid::Uuid::new_v4()), "free")
        .await
        .expect("org");
    let key = |batch: &str, url: &str| rgaa_storage::batch_item_audit_id(org.id, None, batch, url);

    // First run commits the audit, then "crashes" before the checkpoint.
    let mut first = audit(&key("b1", "https://a.test"));
    first.taux_global = 10.0;
    let stored = storage
        .save_audit_once_for_org_and_compte(org.id, None, &first)
        .await
        .unwrap();
    assert_eq!(stored.taux_global, 10.0);
    let run = AuditRun::from_rgaa_result(&stored, org.id.to_string(), "account-test");
    storage
        .update_audit_run_for_org_and_compte(org.id, None, &stored.audit_id, &run)
        .await
        .unwrap();
    let stored = storage
        .get_audit_for_org(org.id, &stored.audit_id)
        .await
        .unwrap()
        .expect("updated audit");
    assert!(stored.audit_run.is_some());

    // Replay re-audits the item (different content, same key): the first
    // observation is returned and no second row appears.
    let mut replay = audit(&key("b1", "https://a.test"));
    replay.taux_global = 99.0;
    let stored = storage
        .save_audit_once_for_org_and_compte(org.id, None, &replay)
        .await
        .unwrap();
    assert_eq!(stored.taux_global, 10.0);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM audits WHERE org_id = $1")
        .bind(org.id)
        .fetch_one(storage.pool())
        .await
        .unwrap();
    assert_eq!(count, 1);

    // Another URL, and the same URL in another scheduled batch, are new rows.
    for (batch, url) in [("b1", "https://b.test"), ("b2", "https://a.test")] {
        storage
            .save_audit_once_for_org_and_compte(org.id, None, &audit(&key(batch, url)))
            .await
            .unwrap();
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM audits WHERE org_id = $1")
        .bind(org.id)
        .fetch_one(storage.pool())
        .await
        .unwrap();
    assert_eq!(count, 3);
}

fn propose() -> EvenementEaa {
    EvenementEaa {
        seq: 1,
        etat: EtatDossier::Propose,
        acteur: "cle".into(),
        horodatage: chrono::Utc::now(),
        dossier_hash: "h".into(),
        empreinte: Empreinte {
            sources: "s".into(),
            mapping: "m".into(),
            preuves: "p".into(),
        },
        motif: None,
    }
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn eaa_journal_is_scoped_append_only_and_outlives_its_dossier() {
    let url = std::env::var("DATABASE_URL").expect("set DATABASE_URL to a disposable database");
    let storage = PostgresStorage::new(&url).await.expect("connect");
    let org = Uuid::new_v4();
    sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)")
        .bind(org)
        .bind(format!("eaa-journal-{org}"))
        .execute(storage.pool())
        .await
        .expect("organization");
    let compte: Uuid = sqlx::query_scalar(
        "INSERT INTO comptes_clients (org_id, nom) VALUES ($1, 'compte') RETURNING id",
    )
    .bind(org)
    .fetch_one(storage.pool())
    .await
    .expect("account");
    let dossier = serde_json::json!({"service_id": "boutique"});
    let id = storage
        .save_eaa_dossier(
            org,
            compte,
            &dossier,
            b"zip",
            chrono::Utc::now() + chrono::Duration::days(1),
            &propose(),
        )
        .await
        .expect("save");
    assert_eq!(
        storage
            .latest_eaa_dossier(org, compte, "boutique")
            .await
            .expect("latest"),
        Some(dossier)
    );

    let approval = EvenementEaa {
        seq: 2,
        etat: EtatDossier::Approuve,
        ..propose()
    };
    for stored in [true, false] {
        let appended = storage
            .append_eaa_dossier_event(org, compte, id, &approval)
            .await
            .expect("append");
        assert_eq!(appended, stored, "a taken seq stores nothing");
    }
    assert!(storage
        .eaa_dossier_events(Uuid::new_v4(), compte, id)
        .await
        .expect("foreign read")
        .is_empty());
    for statement in [
        "UPDATE eaa_dossier_events SET etat = 'rejete' WHERE dossier_id = $1",
        "DELETE FROM eaa_dossier_events WHERE dossier_id = $1",
    ] {
        let error = sqlx::query(statement)
            .bind(id)
            .execute(storage.pool())
            .await
            .expect_err("append-only");
        assert!(error.to_string().contains("append-only"), "{error}");
    }

    sqlx::query("DELETE FROM comptes_clients WHERE org_id = $1 AND id = $2")
        .bind(org)
        .bind(compte)
        .execute(storage.pool())
        .await
        .expect("delete account");
    let journal = storage
        .eaa_dossier_events(org, compte, id)
        .await
        .expect("journal");
    assert_eq!(
        journal.iter().map(|e| (e.seq, e.etat)).collect::<Vec<_>>(),
        [(1, EtatDossier::Propose), (2, EtatDossier::Approuve)]
    );
}
