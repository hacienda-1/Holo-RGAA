//! Row Level Security (migration 022) and retention purge (migration 023).
//!
//! Requires `DATABASE_URL` pointing at a **disposable** PostgreSQL database
//! whose user may create roles (CI uses the `postgres` superuser). Run with
//! `DATABASE_URL=... cargo nextest run -p rgaa-storage --test rls_retention --run-ignored ignored-only`.

use chrono::{DateTime, Duration, Utc};
use rgaa_storage::{
    declaration_valide_par_precaution, eaa_retention_effective, PostgresStorage, Storage,
};
use sqlx::PgPool;
use uuid::Uuid;

async fn storage() -> PostgresStorage {
    let url = std::env::var("DATABASE_URL").expect("set DATABASE_URL to a disposable database");
    PostgresStorage::new(&url)
        .await
        .expect("connect and provision schema")
}

async fn organization(pool: &PgPool, years: Option<i32>) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO organizations (id, name, retention_audit_years) VALUES ($1, $2, COALESCE($3, 5))")
        .bind(id)
        .bind(format!("rls-retention-{id}"))
        .bind(years)
        .execute(pool)
        .await
        .expect("organization");
    id
}

/// Seeds one audit with a version (preuve) and a log, created at `created_at`.
async fn audit(pool: &PgPool, org: Uuid, id: &str, created_at: DateTime<Utc>) {
    sqlx::query("INSERT INTO audits (id, url, data, taux_global, etat_conformite, org_id, created_at) VALUES ($1, 'https://example.test', '{}', 0, 'inconnu', $2, $3)")
        .bind(id).bind(org).bind(created_at).execute(pool).await.expect("audit");
    sqlx::query("INSERT INTO audit_bundle_versions (id, audit_id, version, bundle_hash, schema_version, org_id) VALUES ($1, $2, 1, 'h', '1', $3)")
        .bind(Uuid::new_v4()).bind(id).bind(org).execute(pool).await.expect("preuve");
    sqlx::query("INSERT INTO audit_logs (id, audit_id, action, timestamp, org_id) VALUES ($1, $2, 'x', $3, $4)")
        .bind(Uuid::new_v4().to_string()).bind(id).bind(created_at).bind(org).execute(pool).await.expect("log");
}

async fn count(pool: &PgPool, table: &str, org: Uuid) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM {table} WHERE org_id = $1"
    )))
    .bind(org)
    .fetch_one(pool)
    .await
    .expect("count")
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn a_query_without_org_filter_only_sees_its_own_organization() {
    let storage = storage().await;
    let pool = storage.pool();
    // Superusers and BYPASSRLS roles skip RLS: assert as a plain role.
    for statement in [
        "DO $$ BEGIN IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'rgaa_rls_app') THEN CREATE ROLE rgaa_rls_app NOLOGIN NOBYPASSRLS; END IF; END $$",
        "GRANT SELECT, INSERT, UPDATE, DELETE ON audits, findings, checkpoints, audit_bundle_versions, audit_batches, comptes_clients, actifs, aeo_import_snapshots TO rgaa_rls_app",
    ] {
        sqlx::query(statement).execute(pool).await.expect("app role");
    }
    let (org_a, org_b) = (
        organization(pool, None).await,
        organization(pool, None).await,
    );
    let now = Utc::now();
    for (org, n) in [(org_a, 2), (org_b, 1)] {
        for i in 0..n {
            audit(pool, org, &format!("rls-{org}-{i}"), now).await;
        }
        let compte_id: Uuid = sqlx::query_scalar(
            "INSERT INTO comptes_clients (org_id, nom) VALUES ($1, 'compte') RETURNING id",
        )
        .bind(org)
        .fetch_one(pool)
        .await
        .expect("compte");
        sqlx::query("INSERT INTO aeo_import_snapshots (org_id, compte_id, version_schema, site, empreinte_sha256, contenu_sha256, snapshot) VALUES ($1, $2, 1, 'https://example.test', $3, $4, '{\"observations\":[]}'::jsonb)")
            .bind(org)
            .bind(compte_id)
            .bind("a".repeat(64))
            .bind("c".repeat(64))
            .execute(pool)
            .await
            .expect("snapshot AEO");
        sqlx::query("INSERT INTO aeo_import_snapshots (org_id, compte_id, version_schema, site, empreinte_sha256, contenu_sha256, snapshot) VALUES ($1, $2, 1, 'https://example.test', $3, $4, '{\"observations\":[]}'::jsonb) ON CONFLICT (org_id, compte_id, contenu_sha256) DO NOTHING")
            .bind(org)
            .bind(compte_id)
            .bind("a".repeat(64))
            .bind("c".repeat(64))
            .execute(pool)
            .await
            .expect("idempotent snapshot");
        sqlx::query("INSERT INTO audit_batches (batch_id, record, created_at, expires_at, org_id) VALUES ($1, '{}', $2, $2, $3)")
            .bind(Uuid::new_v4().to_string()).bind(now).bind(org).execute(pool).await.expect("batch");
    }

    for (org, expected_audits) in [(org_a, 2), (org_b, 1)] {
        let mut tx = storage.tenant_tx(org).await.expect("tenant tx");
        sqlx::query("SET LOCAL ROLE rgaa_rls_app")
            .execute(&mut *tx)
            .await
            .expect("set role");
        // No `WHERE org_id`: the policy alone narrows the result.
        for (table, expected) in [
            ("audits", expected_audits),
            ("audit_bundle_versions", expected_audits),
            ("comptes_clients", 1),
            ("aeo_import_snapshots", 1),
            ("audit_batches", 1),
        ] {
            let orgs: Vec<Uuid> =
                sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT org_id FROM {table}")))
                    .fetch_all(&mut *tx)
                    .await
                    .expect("select");
            assert!(
                orgs.iter().all(|o| *o == org),
                "{table} leaked another organization"
            );
            assert!(
                orgs.len() >= expected as usize,
                "{table} hid the organization's own rows"
            );
            if table == "aeo_import_snapshots" {
                assert_eq!(orgs.len(), expected as usize, "retry duplicated a snapshot");
            }
        }
        let foreign = if org == org_a { org_b } else { org_a };
        let write = sqlx::query("INSERT INTO comptes_clients (org_id, nom) VALUES ($1, 'intrus')")
            .bind(foreign)
            .execute(&mut *tx)
            .await;
        assert!(
            write.is_err(),
            "a tenant must not write another organization's rows"
        );
    }

    // A transaction that never declared its organization sees nothing.
    let mut tx = pool.begin().await.expect("tx");
    sqlx::query("SET LOCAL ROLE rgaa_rls_app")
        .execute(&mut *tx)
        .await
        .expect("set role");
    let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM audits")
        .fetch_one(&mut *tx)
        .await
        .expect("count");
    assert_eq!(seen, 0, "unscoped transaction must fail closed");
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn purge_applies_each_duration_spares_declared_audits_and_journals_the_run() {
    let storage = storage().await;
    let pool = storage.pool();
    let now = Utc::now();
    let default_org = organization(pool, None).await;
    let short_org = organization(pool, Some(1)).await;
    let (old, recent) = (now - Duration::days(6 * 365), now - Duration::days(400));

    // Default org: 6-year-old audits go, one with a valid declaration stays.
    let (gone, kept) = (
        format!("old-{default_org}"),
        format!("declared-{default_org}"),
    );
    let compte_id: Uuid = sqlx::query_scalar(
        "INSERT INTO comptes_clients (org_id, nom) VALUES ($1, 'snapshot retention') RETURNING id",
    )
    .bind(default_org)
    .fetch_one(pool)
    .await
    .expect("snapshot account");
    for created_at in [old, recent] {
        sqlx::query("INSERT INTO aeo_import_snapshots (org_id, compte_id, version_schema, site, empreinte_sha256, contenu_sha256, snapshot, created_at) VALUES ($1, $2, 1, 'https://example.test', $3, $4, '{}', $5)")
            .bind(default_org)
            .bind(compte_id)
            .bind("b".repeat(64))
            .bind(if created_at == old { "d".repeat(64) } else { "e".repeat(64) })
            .bind(created_at)
            .execute(pool)
            .await
            .expect("snapshot retention");
    }
    audit(pool, default_org, &gone, old).await;
    audit(pool, default_org, &kept, old).await;
    audit(pool, default_org, &format!("young-{default_org}"), recent).await;
    // 400-day-old audit: kept by default (5 years), purged at 1 year.
    audit(pool, short_org, &format!("short-{short_org}"), recent).await;
    sqlx::query("INSERT INTO audit_batches (batch_id, record, created_at, expires_at, org_id) VALUES ($1, '{}', $2, $2, $3)")
        .bind(Uuid::new_v4().to_string()).bind(recent).bind(default_org).execute(pool).await.expect("old batch");

    // EAA dossiers are technical documentation: 5 years like audits, never the
    // 90 days of generated exports, even once their own `expires_at` has passed.
    let compte: Uuid = sqlx::query_scalar(
        "INSERT INTO comptes_clients (org_id, nom) VALUES ($1, 'compte') RETURNING id",
    )
    .bind(default_org)
    .fetch_one(pool)
    .await
    .expect("compte");
    for created_at in [now - Duration::days(180), old] {
        sqlx::query("INSERT INTO eaa_dossiers (id, org_id, compte_id, dossier, archive, created_at, expires_at) VALUES ($1, $2, $3, '{}', '\\x00', $4, $5)")
            .bind(Uuid::new_v4()).bind(default_org).bind(compte).bind(created_at).bind(now - Duration::days(1))
            .execute(pool).await.expect("eaa dossier");
    }

    // RGAA_EAA_DOSSIER_RETENTION_DAYS=30 is floored to 1826 days, and the purge
    // keeps EAA dossiers 5 years even for an organization whose audit duration is 1 year.
    let short_compte: Uuid = sqlx::query_scalar(
        "INSERT INTO comptes_clients (org_id, nom) VALUES ($1, 'compte') RETURNING id",
    )
    .bind(short_org)
    .fetch_one(pool)
    .await
    .expect("short compte");
    let created = now - Duration::days(180);
    sqlx::query("INSERT INTO eaa_dossiers (id, org_id, compte_id, dossier, archive, created_at, expires_at) VALUES ($1, $2, $3, '{}', '\\x00', $4, $5)")
        .bind(Uuid::new_v4()).bind(short_org).bind(short_compte).bind(created)
        .bind(created + Duration::days(i64::from(eaa_retention_effective(30))))
        .execute(pool).await.expect("short-org eaa dossier");

    // The job's predicate covers everything: no audit or dossier may be purged
    // in doubt (only the 12-month-old batch, which no declaration covers).
    let before = count(pool, "audits", default_org).await;
    storage
        .purge_retention(now, &declaration_valide_par_precaution)
        .await
        .expect("cautious purge");
    assert_eq!(count(pool, "audits", default_org).await, before);
    assert_eq!(count(pool, "eaa_dossiers", default_org).await, 2);
    assert_eq!(count(pool, "aeo_import_snapshots", default_org).await, 1);
    assert_eq!(count(pool, "audit_batches", default_org).await, 0);

    let kept_id = kept.clone();
    let valide = move |org: Uuid, id: &str| org == default_org && id == kept_id;
    let reports = storage.purge_retention(now, &valide).await.expect("purge");

    let report = reports
        .iter()
        .find(|r| r.org_id == default_org)
        .expect("report");
    assert_eq!((report.audits, report.preuves), (1, 1));
    assert_eq!(report.snapshots_aeo, 0);
    assert!(
        report.proteges >= 1,
        "the declared audit is reported as kept"
    );
    assert_eq!(report.dossiers_eaa, 1, "only the 6-year-old dossier goes");
    assert_eq!(
        count(pool, "eaa_dossiers", default_org).await,
        1,
        "a 6-month-old EAA dossier is never purged"
    );
    assert_eq!(
        count(pool, "audits", default_org).await,
        2,
        "declared + young audit stay"
    );
    assert_eq!(count(pool, "audit_bundle_versions", default_org).await, 2);
    assert_eq!(count(pool, "audit_batches", default_org).await, 0);
    assert_eq!(
        count(pool, "eaa_dossiers", short_org).await,
        1,
        "EAA dossiers keep the 5-year floor whatever the organization's audit duration"
    );
    assert_eq!(
        count(pool, "audits", short_org).await,
        0,
        "per-organization duration"
    );

    let journal: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM retention_purges WHERE org_id = $1 AND audits = 1",
    )
    .bind(default_org)
    .fetch_one(pool)
    .await
    .expect("journal");
    assert_eq!(journal, 1, "every purge is journaled");
}

#[tokio::test]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn an_eaa_dossier_stays_readable_through_its_effective_retention() {
    let storage = storage().await;
    let pool = storage.pool();
    let org = organization(pool, None).await;
    let compte: Uuid = sqlx::query_scalar(
        "INSERT INTO comptes_clients (org_id, nom) VALUES ($1, 'compte') RETURNING id",
    )
    .bind(org)
    .fetch_one(pool)
    .await
    .expect("compte");
    // expires_at = creation + 30 days, created 6 months ago.
    let created = Utc::now() - Duration::days(180);
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO eaa_dossiers (id, org_id, compte_id, dossier, archive, created_at, expires_at) VALUES ($1, $2, $3, '{}', '\\x00', $4, $5)")
        .bind(id).bind(org).bind(compte).bind(created).bind(created + Duration::days(30))
        .execute(pool).await.expect("eaa dossier");

    let read = storage
        .get_eaa_dossier(org, compte, id)
        .await
        .expect("read")
        .expect("a 6-month-old dossier is still readable");
    assert!(
        read.expires_at >= created + Duration::days(i64::from(eaa_retention_effective(0))),
        "the reported expiry is the effective one"
    );
}
