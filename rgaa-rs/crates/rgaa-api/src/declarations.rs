//! Signed RGAA and RGESN declarations (#1058, decisions 30 to 32).
//!
//! Served only to a personal review session: no API key and no MCP tool can
//! sign. Signing needs the `signataire_rgaa` role in the client account
//! directory, which fails closed when no directory is configured.

use std::collections::BTreeSet;

use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    Json,
};
use chrono::{DateTime, Months, Utc};
use rgaa_core::autorisation::{Accords, Action, Decision, ACCORDS_CLIENTS_ENV};
use rgaa_core::AuditBundle;
use rgaa_report::{
    environnements_du_bundle, gates_declaration_rgaa, pages_rgesn, render_declaration_fr,
    render_declaration_rgesn_fr, validate_export, DeclarationFrInput, EtatRgesn, ExportPack,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use uuid::Uuid;

use crate::reviewer::Reviewer;
use crate::AppState;

/// Decision 31: an RGAA declaration holds for three years.
const VALIDITE_MOIS: u32 = 36;

type Refus = (StatusCode, String);

fn refus(status: StatusCode, motif: impl Into<String>) -> Refus {
    (status, motif.into())
}

fn interne(error: impl std::fmt::Display) -> Refus {
    tracing::error!(error = %error, "declaration request failed");
    refus(StatusCode::INTERNAL_SERVER_ERROR, "erreur interne")
}

fn exiger_bundle_empreinte(bundle: &AuditBundle) -> Result<(), Refus> {
    bundle.validate().map_err(|_| {
        refus(
            StatusCode::UNPROCESSABLE_ENTITY,
            "empreinte du bundle invalide",
        )
    })?;
    if bundle.empreinte_bundle.is_none() {
        return Err(refus(
            StatusCode::UNPROCESSABLE_ENTITY,
            "empreinte du bundle manquante",
        ));
    }
    Ok(())
}

/// Referential, version and scope are mandatory: no blank referential, no empty scope.
fn exiger_champs_obligatoires(referentiel: &str, perimetre: &Value) -> Result<(), Refus> {
    if referentiel.trim().is_empty() {
        return Err(refus(
            StatusCode::UNPROCESSABLE_ENTITY,
            "référentiel obligatoire",
        ));
    }
    if perimetre.as_array().is_none_or(Vec::is_empty) {
        return Err(refus(
            StatusCode::UNPROCESSABLE_ENTITY,
            "périmètre obligatoire",
        ));
    }
    Ok(())
}

/// Observations of the other domains, kept beside the declaration as provenance only:
/// no detail, no rate, and SEO control results stay in the consultant report.
fn autres_observations(
    bundle: &AuditBundle,
    domaine: rgaa_core::AuditDomain,
) -> impl Iterator<Item = &rgaa_core::DomainObservation> {
    bundle
        .domain_observations
        .iter()
        .filter(move |o| o.domain != domaine && !o.est_controle_seo())
}

fn observations_autres_domaines(bundle: &AuditBundle, domaine: rgaa_core::AuditDomain) -> Value {
    autres_observations(bundle, domaine)
        .map(|o| {
            json!({
                "domain": o.domain,
                "subject_url": o.subject_url,
                "source": o.source,
                "state": o.state,
                "complete": o.complete,
                "evidence_sha256": o.evidence_sha256,
            })
        })
        .collect()
}

fn exiger_signataire(reviewer: &Reviewer, compte_id: Uuid, action: Action) -> Result<(), Refus> {
    let accords = Accords::depuis_env(ACCORDS_CLIENTS_ENV).map_err(interne)?;
    let habilite = accords.is_some_and(|accords| {
        accords.decider(&reviewer.id.to_string(), &compte_id.to_string(), action)
            == Decision::Accorde
    });
    habilite.then_some(()).ok_or_else(|| {
        let role = if action == Action::SignerRgesn {
            "signataire_rgesn"
        } else {
            "signataire_rgaa"
        };
        refus(
            StatusCode::FORBIDDEN,
            format!("rôle {role} requis sur ce compte"),
        )
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Demande {
    audit_id: String,
    service: String,
    #[serde(default)]
    technologies: Vec<String>,
    pack: ExportPack,
    schema_pluriannuel_url: Option<String>,
    plan_action_url: Option<String>,
    /// Absent: preview. Present: publish, only if it still matches.
    hash_approuve: Option<String>,
}

/// What the two signing routes share: the audit, its account, the mandate and
/// the confirmed assets. `urls` lists what the declaration is about.
struct AuditCharge {
    compte_id: Uuid,
    data: Value,
    bundle: AuditBundle,
    organisme: String,
}

async fn charger_audit(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    reviewer: &Reviewer,
    audit_id: &str,
    action: Action,
    declare: rgaa_core::AuditDomain,
    urls: impl Fn(&AuditBundle) -> Vec<String>,
) -> Result<AuditCharge, Refus> {
    // FOR SHARE: the evidence cannot change between the gates and the insert.
    let audit = sqlx::query(
        "SELECT compte_id, data FROM audits WHERE audit_id = $1 AND org_id = $2 ORDER BY updated_at DESC LIMIT 1 FOR SHARE",
    )
    .bind(audit_id)
    .bind(reviewer.org_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(interne)?
    .ok_or_else(|| refus(StatusCode::NOT_FOUND, "audit introuvable"))?;
    let compte_id: Uuid = audit
        .try_get::<Option<Uuid>, _>("compte_id")
        .map_err(interne)?
        .ok_or_else(|| {
            refus(
                StatusCode::UNPROCESSABLE_ENTITY,
                "audit rattaché à aucun compte",
            )
        })?;
    exiger_signataire(reviewer, compte_id, action)?;
    let data: Value = audit.try_get("data").map_err(interne)?;
    // Native `AuditResult` rows are read like bundles; `data` stays raw for the hash.
    let bundle: AuditBundle = rgaa_storage::bundle_depuis_data(data.clone()).map_err(|_| {
        refus(
            StatusCode::UNPROCESSABLE_ENTITY,
            "audit sans bundle de revue",
        )
    })?;
    exiger_bundle_empreinte(&bundle)?;

    // Organisation and asset confirmed: a mandated client owning every audited host.
    // FOR UPDATE also serialises the version numbers of one account.
    let organisme: String = sqlx::query_scalar(
        "SELECT nom FROM comptes_clients WHERE org_id = $1 AND id = $2 AND statut = 'client' AND mandat_date IS NOT NULL FOR UPDATE",
    )
    .bind(reviewer.org_id)
    .bind(compte_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(interne)?
    .ok_or_else(|| {
        refus(
            StatusCode::UNPROCESSABLE_ENTITY,
            "organisation non confirmée : compte sans mandat",
        )
    })?;
    let hotes: Vec<(bool, String)> = sqlx::query_as(
        "SELECT type = 'domaine', COALESCE(hote, lower(valeur)) FROM actifs WHERE org_id = $1 AND compte_id = $2 AND (hote IS NOT NULL OR type = 'domaine')",
    )
    .bind(reviewer.org_id)
    .bind(compte_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(interne)?;
    // Attached cross-domain observations must also sit on an asset of the account.
    let attachees = autres_observations(&bundle, declare).map(|o| o.subject_url.clone());
    for url in urls(&bundle).into_iter().chain(attachees) {
        let url = url.as_str();
        // A domain asset also covers its subdomains, as in the MCP asset check.
        let confirme = url::Url::parse(url).ok().is_some_and(|u| {
            u.host_str().is_some_and(|host| {
                hotes.iter().any(|(domaine, actif)| {
                    host == actif
                        || (*domaine
                            && host
                                .strip_suffix(actif.as_str())
                                .is_some_and(|prefix| prefix.ends_with('.')))
                })
            })
        });
        if !confirme {
            return Err(refus(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("actif non confirmé : {url}"),
            ));
        }
    }
    Ok(AuditCharge {
        compte_id,
        data,
        bundle,
        organisme,
    })
}

pub(crate) async fn signer(
    State(state): State<AppState>,
    Extension(reviewer): Extension<Reviewer>,
    Json(demande): Json<Demande>,
) -> Result<(StatusCode, Json<Value>), Refus> {
    let mut tx = state
        .storage
        .tenant_tx(reviewer.org_id)
        .await
        .map_err(interne)?;
    let AuditCharge {
        compte_id,
        data,
        bundle,
        organisme,
    } = charger_audit(
        &mut tx,
        &reviewer,
        &demande.audit_id,
        Action::SignerRgaa,
        rgaa_core::AuditDomain::A11y,
        |bundle| {
            let pages: BTreeSet<&str> = bundle.pages.iter().map(|p| p.url.as_str()).collect();
            pages
                .into_iter()
                .chain([bundle.url.as_str()])
                .map(str::to_owned)
                .collect()
        },
    )
    .await?;
    let pages: BTreeSet<&str> = bundle.pages.iter().map(|p| p.url.as_str()).collect();
    let declarees: BTreeSet<&str> = demande.pack.pages.iter().map(|p| p.url.as_str()).collect();
    if declarees != pages || declarees.len() != demande.pack.pages.len() {
        return Err(refus(
            StatusCode::UNPROCESSABLE_ENTITY,
            "l'échantillon déclaré doit être celui des pages auditées, sans doublon",
        ));
    }

    let invalide =
        |e: rgaa_report::ReportError| refus(StatusCode::UNPROCESSABLE_ENTITY, e.to_string());
    let (metrics, non_conformites) = gates_declaration_rgaa(&bundle).map_err(invalide)?;
    validate_export(&bundle, &demande.pack).map_err(invalide)?;
    let contact = demande
        .pack
        .contact
        .as_ref()
        .ok_or_else(|| refus(StatusCode::UNPROCESSABLE_ENTITY, "contact manquant"))?;
    let signee_le = Utc::now();
    let date = signee_le.format("%Y-%m-%d").to_string();
    let environnements = environnements_du_bundle(&bundle);
    let html = render_declaration_fr(&DeclarationFrInput {
        audit_type: bundle.config.audit_type,
        service: &demande.service,
        organisme: &organisme,
        metrics: &metrics,
        non_conformites: &non_conformites,
        derogations: &demande.pack.derogations,
        non_soumis: &demande.pack.non_soumis,
        contact,
        date_declaration: &date,
        technologies: &demande.technologies,
        pages: &demande.pack.pages,
        etat_echantillon: None,
        environnements: &environnements,
        navigateur_audit: bundle.navigateur_audit.as_deref(),
        preuves: &[],
        methode: &rgaa_report::lignes_methode(&bundle),
        schema_pluriannuel_url: demande.schema_pluriannuel_url.as_deref(),
        plan_action_url: demande.plan_action_url.as_deref(),
    })
    .map_err(invalide)?;

    publier(
        tx,
        &reviewer,
        Publication {
            type_: "rgaa",
            referentiel: "RGAA 4.1.2",
            audit_id: &demande.audit_id,
            compte_id,
            data: &data,
            html,
            signee_le,
            perimetre: json!(pages),
            observations: observations_autres_domaines(&bundle, rgaa_core::AuditDomain::A11y),
            exclusions: json!({ "derogations": demande.pack.derogations, "non_soumis": demande.pack.non_soumis }),
            hash_approuve: demande.hash_approuve.as_deref(),
        },
    )
    .await
}

struct Publication<'a> {
    type_: &'static str,
    referentiel: &'static str,
    audit_id: &'a str,
    compte_id: Uuid,
    data: &'a Value,
    html: String,
    signee_le: DateTime<Utc>,
    perimetre: Value,
    observations: Value,
    exclusions: Value,
    /// Absent: preview. Present: publish, only if it still matches.
    hash_approuve: Option<&'a str>,
}

async fn publier(
    mut tx: sqlx::Transaction<'static, sqlx::Postgres>,
    reviewer: &Reviewer,
    p: Publication<'_>,
) -> Result<(StatusCode, Json<Value>), Refus> {
    exiger_champs_obligatoires(p.referentiel, &p.perimetre)?;
    // The approved hash covers the evidence and the exact published document.
    let mut hasher = Sha256::new();
    hasher.update(serde_json::to_vec(p.data).map_err(interne)?);
    hasher.update(p.html.as_bytes());
    let hash = format!("sha256:{:x}", hasher.finalize());
    match p.hash_approuve {
        None => {
            return Ok((
                StatusCode::OK,
                Json(json!({ "hash": hash, "html": p.html })),
            ));
        }
        Some(approuve) if approuve != hash => {
            return Err(refus(
                StatusCode::CONFLICT,
                "le dossier a changé depuis l'aperçu : relisez-le",
            ));
        }
        Some(_) => {}
    }

    let id = Uuid::new_v4();
    let expire_le = p
        .signee_le
        .checked_add_months(Months::new(VALIDITE_MOIS))
        .ok_or_else(|| interne("expiry out of range"))?;
    let version: i32 = sqlx::query_scalar(
        "INSERT INTO declarations (id, org_id, compte_id, audit_id, type, version, referentiel, perimetre, exclusions, hash, html, signataire, signee_le, expire_le, observations) \
         SELECT $1, $2, $3, $4, $12, COALESCE(MAX(version), 0) + 1, $13, $5, $6, $7, $8, $9, $10, $11, $14 \
         FROM declarations WHERE org_id = $2 AND compte_id = $3 AND type = $12 RETURNING version",
    )
    .bind(id)
    .bind(reviewer.org_id)
    .bind(p.compte_id)
    .bind(p.audit_id)
    .bind(&p.perimetre)
    .bind(&p.exclusions)
    .bind(&hash)
    .bind(&p.html)
    .bind(&reviewer.email)
    .bind(p.signee_le)
    .bind(expire_le)
    .bind(p.type_)
    .bind(p.referentiel)
    .bind(&p.observations)
    .fetch_one(&mut *tx)
    .await
    .map_err(interne)?;
    tx.commit().await.map_err(interne)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": id, "version": version, "hash": hash, "expire_le": expire_le })),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DemandeRgesn {
    audit_id: String,
    service: String,
    /// Absent: preview. Present: publish, only if it still matches.
    hash_approuve: Option<String>,
}

/// RGESN declaration from the `Rgesn` observations of a recorded audit (#1058).
/// Same circuit as the RGAA one (preview, approved hash, role, mandate, assets),
/// with the `signataire_rgesn` role.
pub(crate) async fn signer_rgesn(
    State(state): State<AppState>,
    Extension(reviewer): Extension<Reviewer>,
    Json(demande): Json<DemandeRgesn>,
) -> Result<(StatusCode, Json<Value>), Refus> {
    let mut tx = state
        .storage
        .tenant_tx(reviewer.org_id)
        .await
        .map_err(interne)?;
    let AuditCharge {
        compte_id,
        data,
        bundle,
        organisme,
    } = charger_audit(
        &mut tx,
        &reviewer,
        &demande.audit_id,
        Action::SignerRgesn,
        rgaa_core::AuditDomain::Rgesn,
        |bundle| {
            // Every page an observation talks about, plus the audited URL.
            let mut urls: BTreeSet<String> = bundle
                .domain_observations
                .iter()
                .filter(|o| o.domain == rgaa_core::AuditDomain::Rgesn)
                .map(|o| o.subject_url.clone())
                .collect();
            urls.insert(bundle.url.clone());
            urls.into_iter().collect()
        },
    )
    .await?;
    let pages =
        pages_rgesn(&bundle).map_err(|e| refus(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()))?;
    let signee_le = Utc::now();
    let html = render_declaration_rgesn_fr(
        &demande.service,
        &organisme,
        &signee_le.format("%Y-%m-%d").to_string(),
        &pages,
    );
    publier(
        tx,
        &reviewer,
        Publication {
            type_: "rgesn",
            referentiel: "RGESN 2024",
            audit_id: &demande.audit_id,
            compte_id,
            data: &data,
            html,
            signee_le,
            perimetre: json!(pages.iter().map(|p| p.url.as_str()).collect::<Vec<_>>()),
            observations: observations_autres_domaines(&bundle, rgaa_core::AuditDomain::Rgesn),
            exclusions: json!({ "non_evalues": pages.iter().map(|p| (
                p.url.as_str(),
                p.criteres.iter().filter(|c| c.etat == EtatRgesn::NonEvalue).map(|c| c.id.as_str()).collect::<Vec<_>>(),
            )).collect::<std::collections::BTreeMap<_, _>>() }),
            hash_approuve: demande.hash_approuve.as_deref(),
        },
    )
    .await
}

#[derive(Debug, Serialize)]
pub(crate) struct Declaration {
    id: Uuid,
    version: i32,
    referentiel: String,
    perimetre: Value,
    exclusions: Value,
    observations: Value,
    hash: String,
    signataire: String,
    signee_le: DateTime<Utc>,
    expire_le: DateTime<Utc>,
    /// `valide`, `revoquee`, `invalidee` or `expiree`.
    etat: &'static str,
    html: String,
}

async fn charger(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    reviewer: &Reviewer,
    id: Uuid,
) -> Result<Declaration, Refus> {
    let row = sqlx::query("SELECT * FROM declarations WHERE id = $1 AND org_id = $2")
        .bind(id)
        .bind(reviewer.org_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(interne)?
        .ok_or_else(|| refus(StatusCode::NOT_FOUND, "déclaration introuvable"))?;
    let action = match row.try_get::<String, _>("type").map_err(interne)?.as_str() {
        "rgesn" => Action::SignerRgesn,
        _ => Action::SignerRgaa,
    };
    exiger_signataire(reviewer, row.try_get("compte_id").map_err(interne)?, action)?;
    let expire_le: DateTime<Utc> = row.try_get("expire_le").map_err(interne)?;
    let date = |colonne: &str| {
        row.try_get::<Option<DateTime<Utc>>, _>(colonne)
            .map_err(interne)
    };
    let etat = if date("revoquee_le")?.is_some() {
        "revoquee"
    } else if date("invalidee_le")?.is_some() {
        "invalidee"
    } else if Utc::now() >= expire_le {
        "expiree"
    } else {
        "valide"
    };
    Ok(Declaration {
        id,
        version: row.try_get("version").map_err(interne)?,
        referentiel: row.try_get("referentiel").map_err(interne)?,
        perimetre: row.try_get("perimetre").map_err(interne)?,
        exclusions: row.try_get("exclusions").map_err(interne)?,
        observations: row.try_get("observations").map_err(interne)?,
        hash: row.try_get("hash").map_err(interne)?,
        signataire: row.try_get("signataire").map_err(interne)?,
        signee_le: row.try_get("signee_le").map_err(interne)?,
        expire_le,
        etat,
        html: row.try_get("html").map_err(interne)?,
    })
}

pub(crate) async fn lire(
    State(state): State<AppState>,
    Extension(reviewer): Extension<Reviewer>,
    Path(id): Path<Uuid>,
) -> Result<Json<Declaration>, Refus> {
    let mut tx = state
        .storage
        .tenant_tx(reviewer.org_id)
        .await
        .map_err(interne)?;
    Ok(Json(charger(&mut tx, &reviewer, id).await?))
}

#[derive(Debug, Deserialize)]
pub(crate) struct Revocation {
    motif: String,
}

pub(crate) async fn revoquer(
    State(state): State<AppState>,
    Extension(reviewer): Extension<Reviewer>,
    Path(id): Path<Uuid>,
    Json(revocation): Json<Revocation>,
) -> Result<StatusCode, Refus> {
    if revocation.motif.trim().is_empty() {
        return Err(refus(StatusCode::BAD_REQUEST, "motif obligatoire"));
    }
    let mut tx = state
        .storage
        .tenant_tx(reviewer.org_id)
        .await
        .map_err(interne)?;
    charger(&mut tx, &reviewer, id).await?;
    sqlx::query("UPDATE declarations SET revoquee_le = now(), motif_revocation = $1 WHERE id = $2 AND org_id = $3 AND revoquee_le IS NULL")
        .bind(revocation.motif.trim())
        .bind(id)
        .bind(reviewer.org_id)
        .execute(&mut *tx)
        .await
        .map_err(interne)?;
    tx.commit().await.map_err(interne)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch::{system_clock, BatchRunner, BatchService, InMemoryBatchStore};
    use rgaa_core::{AuditType, Classification, CriterionStatus, EvidenceRef, PageAudit};
    use rgaa_storage::{PostgresStorage, Storage};
    use std::sync::Arc;

    struct IdleRunner;

    #[async_trait::async_trait]
    impl BatchRunner for IdleRunner {
        async fn run(
            &self,
            _org_id: Uuid,
            _compte_id: Option<Uuid>,
            _urls: Vec<String>,
            _config: rgaa_core::CrawlConfig,
            _on_url: rgaa_orchestrator::BatchObserver,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    fn bundle(audit_id: &str) -> AuditBundle {
        let criteres: Vec<Value> = AuditType::Complet
            .criterion_ids()
            .into_iter()
            .map(|id| {
                json!({
                    "criterion_id": id, "title": "t", "classification": Classification::Deterministe,
                    "status": CriterionStatus::Pass, "violations": [], "confidence": null,
                    "justification": null, "source": "axe-core",
                    "evidence": [EvidenceRef::new("dom", "abc123")],
                })
            })
            .collect();
        let mut bundle = AuditBundle::new(audit_id, "https://signe.invalid/", Default::default());
        bundle.audit_complete = Some(true);
        bundle.pages.push(PageAudit {
            page_id: "P01".into(),
            url: "https://signe.invalid/".into(),
            title: None,
            criteria: serde_json::from_value(Value::Array(criteres)).expect("critères"),
            findings: Vec::new(),
            errors: Vec::new(),
            completed: true,
            duration_ms: 1,
        });
        bundle.actualiser_empreinte();
        bundle
    }

    #[test]
    fn publication_refuse_referentiel_ou_perimetre_manquant() {
        let refus = |r: &str, p: Value| exiger_champs_obligatoires(r, &p).unwrap_err().0;
        assert_eq!(
            refus("  ", json!(["https://a.invalid/"])),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            refus("RGAA 4.1.2", json!([])),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            refus("RGAA 4.1.2", Value::Null),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert!(exiger_champs_obligatoires("RGAA 4.1.2", &json!(["https://a.invalid/"])).is_ok());
    }

    #[test]
    fn observations_des_autres_domaines_sans_le_domaine_declare() {
        use rgaa_core::{AuditDomain, DomainObservation, DomainObservationState};
        let observation = |domain, source: &str| DomainObservation {
            domain,
            subject_url: "https://signe.invalid/".into(),
            source: source.into(),
            state: DomainObservationState::Issue,
            detail: json!({"secret": 1}),
            observed_at: "2026-12-31T00:00:00Z".into(),
            complete: true,
            evidence_sha256: None,
        };
        let mut bundle = bundle("audit-2");
        bundle.domain_observations = vec![
            observation(AuditDomain::Performance, "lighthouse"),
            observation(AuditDomain::Rgesn, "rgesn:1.1"),
            observation(AuditDomain::Seo, "controles-seo:titre"),
        ];
        let autres = observations_autres_domaines(&bundle, AuditDomain::A11y);
        let sources: Vec<_> = autres
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["source"].as_str().unwrap())
            .collect();
        assert_eq!(sources, ["lighthouse", "rgesn:1.1"]);
        assert!(autres[0].get("detail").is_none());
        let autres = observations_autres_domaines(&bundle, AuditDomain::Rgesn);
        assert_eq!(autres.as_array().unwrap().len(), 1);
    }

    #[test]
    fn publication_refuse_un_bundle_sans_empreinte() {
        let mut bundle = bundle("audit-1");
        bundle.empreinte_bundle = None;
        assert!(exiger_bundle_empreinte(&bundle).is_err());

        bundle.actualiser_empreinte();
        assert!(exiger_bundle_empreinte(&bundle).is_ok());
    }

    fn demande(audit_id: &str, hash: Option<&str>) -> Json<Demande> {
        Json(
            serde_json::from_value(json!({
                "audit_id": audit_id,
                "service": "Service",
                "pack": {
                    "pages": [{"id": "P01", "type": "Accueil", "url": "https://signe.invalid/"}],
                    "contact": {"canal": "email", "email": "a@signe.invalid",
                                "telephone": null, "formulaire": null, "delai_reponse": null},
                    "site_petit_justification": "une seule page",
                },
                "hash_approuve": hash,
            }))
            .expect("demande"),
        )
    }

    #[tokio::test]
    #[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL database"]
    async fn une_declaration_signee_est_invalidee_par_tout_changement_de_preuve() {
        let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
        let storage = PostgresStorage::new(&url).await.expect("migrate");
        let pool = storage.pool().clone();
        let storage: Arc<dyn Storage> = Arc::new(storage);
        let (org, audit_id) = (Uuid::new_v4(), Uuid::new_v4().to_string());
        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)")
            .bind(org)
            .bind(format!("declarations-{org}"))
            .execute(&pool)
            .await
            .expect("organisation");
        let compte: Uuid = sqlx::query_scalar(
            "INSERT INTO comptes_clients (org_id, nom, statut, mandat_portees, mandat_date, mandat_signataire, mandat_document) \
             VALUES ($1, 'Client', 'client', ARRAY['login'], CURRENT_DATE, 'S', 'm.pdf') RETURNING id",
        )
        .bind(org)
        .fetch_one(&pool)
        .await
        .expect("compte");
        sqlx::query("INSERT INTO actifs (org_id, compte_id, type, valeur, hote) VALUES ($1, $2, 'domaine', 'signe.invalid', NULL)")
            .bind(org)
            .bind(compte)
            .execute(&pool)
            .await
            .expect("actif");
        let mut preuve = bundle(&audit_id);
        storage
            .put_bundle_for_org_and_compte(org, Some(compte), &preuve)
            .await
            .expect("bundle");
        let state = AppState {
            orchestrator: Arc::new(rgaa_orchestrator::Orchestrator::with_storage(
                storage.clone(),
            )),
            storage: storage.clone(),
            batches: BatchService::new(
                Arc::new(InMemoryBatchStore::default()),
                Arc::new(IdleRunner),
                system_clock(),
                Arc::new(rgaa_license::LicenseGate::unrestricted()),
            ),
            eaa_retention_days: None,
            connector_writes: None,
        };
        let reviewer = Reviewer {
            org_id: org,
            id: Uuid::new_v4(),
            email: "signataire@signe.invalid".into(),
        };
        let appeler = |hash: Option<&str>| {
            signer(
                State(state.clone()),
                Extension(reviewer.clone()),
                demande(&audit_id, hash),
            )
        };

        // No directory, then an administrator without the role: both refused.
        std::env::remove_var(ACCORDS_CLIENTS_ENV);
        assert_eq!(appeler(None).await.unwrap_err().0, StatusCode::FORBIDDEN);
        let accord = |role: &str| {
            json!([{"identite": reviewer.id.to_string(), "compte_id": compte.to_string(), "role": role}])
                .to_string()
        };
        std::env::set_var(ACCORDS_CLIENTS_ENV, accord("administration"));
        assert_eq!(appeler(None).await.unwrap_err().0, StatusCode::FORBIDDEN);
        std::env::set_var(ACCORDS_CLIENTS_ENV, accord("signataire_rgaa"));

        let (status, Json(apercu)) = appeler(None).await.expect("aperçu");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            appeler(Some("sha256:autre")).await.unwrap_err().0,
            StatusCode::CONFLICT
        );
        let (status, Json(signee)) = appeler(apercu["hash"].as_str()).await.expect("signature");
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(signee["version"], 1);
        let hash = apercu["hash"].as_str();
        let (a, b) = tokio::join!(appeler(hash), appeler(hash));
        let versions = [
            a.expect("publication concurrente A").1["version"].as_i64(),
            b.expect("publication concurrente B").1["version"].as_i64(),
        ];
        assert!(versions.contains(&Some(2)) && versions.contains(&Some(3)));
        let id: Uuid = serde_json::from_value(signee["id"].clone()).expect("id");
        let relire = || lire(State(state.clone()), Extension(reviewer.clone()), Path(id));
        assert_eq!(relire().await.expect("lecture").0.etat, "valide");

        preuve.pages[0].duration_ms = 2;
        storage
            .put_bundle_for_org_and_compte(org, Some(compte), &preuve)
            .await
            .expect("nouvelle preuve");
        assert_eq!(relire().await.expect("lecture").0.etat, "invalidee");

        revoquer(
            State(state.clone()),
            Extension(reviewer.clone()),
            Path(id),
            Json(Revocation {
                motif: "erreur".into(),
            }),
        )
        .await
        .expect("révocation");
        assert_eq!(relire().await.expect("lecture").0.etat, "revoquee");
    }
}
