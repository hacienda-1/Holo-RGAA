//! Routes `/v1/research` (#749, F-AR-1) : plans Auto Research en Mode
//! Instance.
//!
//! Un plan est un livrable (R10/D7) : la décision (approuver, refuser,
//! annuler) exige une clé portant `admin:*`, et l'acteur journalisé est cette
//! clé, jamais un identifiant fourni par le corps. Les prix viennent de la configuration de l'instance
//! (`RGAA_RESEARCH_COUT_PAR_PAGE`), jamais du corps de la requête (R9,
//! DC-5) ; la création part en `pending_approval` comme dans
//! `rgaa-research::EtatPlan`.

use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Extension, Path, Query, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{routes::AuthContext, AppState};
use rgaa_core::{AuditDomain, DomainObservation};

const MAX_GSC_IMPORT_BYTES: usize = 8 * 1024 * 1024;
const MAX_AEO_CONFIG_BYTES: usize = 3 * 1024 * 1024;

#[derive(Debug, Serialize)]
pub struct ImportGscResponse {
    pub source: rgaa_research::SourceGsc,
    pub empreinte_sha256: String,
    pub nombre_lignes: usize,
    pub complet: bool,
    /// Lignes sérialisées sans la requête brute; seul son hash est exposé.
    pub lignes: Vec<rgaa_research::LigneGsc>,
    /// Absent pour un export tronqué: aucune conclusion partielle n'est publiée.
    pub constats: Option<Vec<ConstatGscResponse>>,
}

#[derive(Debug, Serialize)]
pub struct ConstatGscResponse {
    pub controle_rgaa: Option<String>,
    pub mecanisme: Option<String>,
    pub actif: String,
    pub empreinte_preuve: String,
}

#[derive(Debug, Serialize)]
pub struct CrossCheckGscResponse {
    pub audit_id: String,
    pub source: rgaa_research::SourceGsc,
    pub empreinte_sha256: String,
    pub export_complet: bool,
    pub preuves_completes: bool,
    /// `None` means the export is incomplete.
    pub gaps_confirmes: Option<Vec<rgaa_research::GapConfirme>>,
    pub constats: Option<Vec<ConstatGscResponse>>,
    pub lignes_a_revoir: usize,
    /// Opportunities are absent when the organization has not enabled AEO.
    pub opportunites: Option<Vec<OpportuniteGscResponse>>,
    /// Distinct offers referenced by the opportunities, included once each.
    pub offres: Option<Vec<rgaa_catalogue::Offre>>,
    pub configuration_active: bool,
}

#[derive(Debug, Serialize)]
pub struct OpportuniteGscResponse {
    pub regle_id: String,
    pub offre_id: String,
    pub actif: String,
    pub levier_id: String,
    pub pourquoi_maintenant: Option<String>,
    pub preuves: Vec<String>,
    /// Constats bloquants de la page cible, tirés du même audit (F-AR-8, F-CYC-2).
    /// `None` : les preuves de l'audit n'ont pas pu être relues, blockers non vérifiés.
    pub blockers: Option<Vec<rgaa_opportunites::Blocker>>,
}

fn offres_distinctes(
    opportunites: &[rgaa_opportunites::Opportunite],
) -> Vec<rgaa_catalogue::Offre> {
    let mut offres = std::collections::BTreeMap::new();
    for opportunite in opportunites {
        offres
            .entry(opportunite.offre.id.clone())
            .or_insert_with(|| opportunite.offre.clone());
    }
    offres.into_values().collect()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveAeoConfig {
    pub offre_id: String,
    pub levier_id: String,
    pub catalogue_toml: String,
    pub leviers_toml: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetAeoEnabled {
    pub enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportAeoSnapshot {
    pub compte_id: Uuid,
    pub site: String,
    pub version_schema: u32,
    pub observations: Vec<serde_json::Value>,
}

#[derive(Serialize)]
struct AeoImportPayload {
    version_schema: u32,
    observations: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct AeoSnapshotRecord {
    pub id: Uuid,
    pub compte_id: Uuid,
    pub version_schema: i32,
    pub site: String,
    pub empreinte_sha256: String,
    pub snapshot: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

pub async fn import_aeo_snapshot(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Json(input): Json<ImportAeoSnapshot>,
) -> Result<(StatusCode, Json<AeoSnapshotRecord>), (StatusCode, String)> {
    crate::autorisation::ensure_compte_autorise(
        &auth,
        input.compte_id,
        rgaa_core::autorisation::Action::Collecter,
    )
    .map_err(|status| (status, "accès au compte refusé".into()))?;
    let payload = serde_json::to_vec(&AeoImportPayload {
        version_schema: input.version_schema,
        observations: input.observations,
    })
    .map_err(|_| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "import AEO invalide".into(),
        )
    })?;
    let snapshot = rgaa_seo::aeo_geo::importer_json(&input.site, &payload).map_err(|_| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "import AEO invalide".into(),
        )
    })?;
    let version_schema = i32::try_from(snapshot.version_schema).map_err(|_| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "version du snapshot AEO invalide".into(),
        )
    })?;
    let mut tx = state.storage.tenant_tx(auth.org_id).await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "snapshot AEO indisponible".into(),
        )
    })?;
    let compte_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM comptes_clients WHERE org_id = $1 AND id = $2)",
    )
    .bind(auth.org_id)
    .bind(input.compte_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "snapshot AEO indisponible".into(),
        )
    })?;
    if !compte_exists {
        return Err((StatusCode::NOT_FOUND, "compte introuvable".into()));
    }
    let snapshot_json = serde_json::to_value(&snapshot).map_err(|_| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "snapshot AEO invalide".into(),
        )
    })?;
    let contenu_sha256 = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&snapshot).map_err(|_| {
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "snapshot AEO invalide".into(),
            )
        })?)
    );
    let created = sqlx::query_as::<_, AeoSnapshotRecord>(
        "INSERT INTO aeo_import_snapshots (org_id, compte_id, version_schema, site, empreinte_sha256, contenu_sha256, snapshot) VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (org_id, compte_id, contenu_sha256) DO NOTHING RETURNING id, compte_id, version_schema, site, empreinte_sha256, snapshot, created_at",
    )
    .bind(auth.org_id)
    .bind(input.compte_id)
    .bind(version_schema)
    .bind(&snapshot.site)
    .bind(&snapshot.empreinte)
    .bind(&contenu_sha256)
    .bind(snapshot_json)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "snapshot AEO non enregistré".into()))?;
    let (record, status) = match created {
        Some(record) => (record, StatusCode::CREATED),
        None => {
            let record = sqlx::query_as::<_, AeoSnapshotRecord>(
                "SELECT id, compte_id, version_schema, site, empreinte_sha256, snapshot, created_at FROM aeo_import_snapshots WHERE org_id = $1 AND compte_id = $2 AND contenu_sha256 = $3",
            )
            .bind(auth.org_id)
            .bind(input.compte_id)
            .bind(&contenu_sha256)
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "snapshot AEO non enregistré".into(),
                )
            })?;
            (record, StatusCode::OK)
        }
    };
    tx.commit().await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "snapshot AEO non enregistré".into(),
        )
    })?;
    Ok((status, Json(record)))
}

pub async fn get_aeo_snapshot(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<AeoSnapshotRecord>, (StatusCode, String)> {
    let mut tx = state.storage.tenant_tx(auth.org_id).await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "snapshot AEO indisponible".into(),
        )
    })?;
    let record = sqlx::query_as::<_, AeoSnapshotRecord>(
        "SELECT id, compte_id, version_schema, site, empreinte_sha256, snapshot, created_at FROM aeo_import_snapshots WHERE org_id = $1 AND id = $2",
    )
    .bind(auth.org_id)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "snapshot AEO indisponible".into()))?
    .ok_or((StatusCode::NOT_FOUND, "snapshot AEO introuvable".into()))?;
    crate::autorisation::ensure_compte_autorise(
        &auth,
        record.compte_id,
        rgaa_core::autorisation::Action::Lire,
    )
    .map_err(|status| (status, "accès au compte refusé".into()))?;
    tx.commit().await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "snapshot AEO indisponible".into(),
        )
    })?;
    Ok(Json(record))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct AeoConfigResponse {
    pub enabled: bool,
    pub offre_id: Option<String>,
    pub levier_id: Option<String>,
    pub schema_version: Option<i32>,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, sqlx::FromRow)]
struct AeoConfigRow {
    enabled: bool,
    offre_id: Option<String>,
    levier_id: Option<String>,
    regles_toml: Option<String>,
    catalogue_toml: Option<String>,
    leviers_toml: Option<String>,
    updated_at: Option<DateTime<Utc>>,
}

/// Importe un JSON GSC versionné sans conserver son contenu ni ses requêtes.
pub async fn import_gsc(
    Extension(_auth): Extension<AuthContext>,
    body: Bytes,
) -> Result<Json<ImportGscResponse>, (StatusCode, String)> {
    let export = rgaa_research::importer_json(&body).map_err(|_| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "export Search Console invalide".into(),
        )
    })?;
    Ok(Json(import_gsc_response(export)))
}

/// Croise un export GSC brut avec les observations SEO persistées de cet audit.
pub async fn cross_check_gsc(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(audit_id): Path<String>,
    body: Bytes,
) -> Result<Json<CrossCheckGscResponse>, (StatusCode, String)> {
    crate::routes::ensure_audit_read(&state, &auth, &audit_id)
        .await
        .map_err(|status| {
            (
                status,
                if status == StatusCode::NOT_FOUND {
                    "audit inconnu"
                } else {
                    "autorisation indisponible"
                }
                .into(),
            )
        })?;
    let export = rgaa_research::importer_json(&body).map_err(|_| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "export Search Console invalide".into(),
        )
    })?;
    let audit = state
        .storage
        .get_audit_for_org(auth.org_id, &audit_id)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "lecture de l'audit impossible".into(),
            )
        })?
        .ok_or((StatusCode::NOT_FOUND, "audit inconnu".into()))?;

    let source = export.source();
    let empreinte_sha256 = export.empreinte_sha256().to_owned();
    let configuration = charger_configuration_aeo(state.storage.pool(), auth.org_id).await?;
    let configuration = configuration.filter(|configuration| configuration.enabled);
    if !export.complet() {
        return Ok(Json(CrossCheckGscResponse {
            audit_id,
            source,
            empreinte_sha256,
            export_complet: false,
            preuves_completes: false,
            gaps_confirmes: None,
            constats: None,
            lignes_a_revoir: export.nombre_lignes(),
            opportunites: None,
            offres: None,
            configuration_active: configuration.is_some(),
        }));
    }

    let (candidats, lignes_a_revoir) = candidats_seo(&export, &audit.domain_observations);
    let gaps_confirmes =
        rgaa_research::confirmer_gaps(&export, &candidats, &rgaa_research::Seuils::default());
    let mut offres = None;
    let opportunites = match configuration.as_ref() {
        Some(configuration) => {
            let (regles, catalogue, leviers) = parser_configuration_aeo(configuration)?;
            let constats = gaps_confirmes
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(rgaa_research::GapConfirme::constat)
                .collect::<Vec<_>>();
            let mut resultats = rgaa_opportunites::evaluate(
                &regles,
                &catalogue,
                &leviers,
                &constats,
                Utc::now().date_naive(),
            );
            // Même preuve que l'audit de la page cible (F-CYC-2) : le bundle est
            // dérivé de l'audit déjà lu, sans seconde lecture.
            let blockers_verifies = match rgaa_core::AuditBundle::try_from(audit.clone()) {
                Ok(bundle) => {
                    rgaa_opportunites::attacher_blockers(&mut resultats, &regles, &bundle);
                    true
                }
                Err(_) => false,
            };
            offres = Some(offres_distinctes(&resultats));
            Some(
                resultats
                    .into_iter()
                    .map(|opportunite| OpportuniteGscResponse {
                        regle_id: opportunite.regle_id,
                        offre_id: opportunite.offre.id,
                        actif: opportunite.actif,
                        levier_id: opportunite.levier_id,
                        pourquoi_maintenant: opportunite.pourquoi_maintenant,
                        preuves: opportunite.preuves,
                        blockers: blockers_verifies.then_some(opportunite.blockers),
                    })
                    .collect::<Vec<_>>(),
            )
        }
        _ => None,
    };
    let configuration_active = configuration.is_some();
    let constats = gaps_confirmes.as_ref().map(|gaps| {
        gaps.iter()
            .map(|gap| {
                let constat = gap.constat();
                ConstatGscResponse {
                    controle_rgaa: constat.controle_rgaa,
                    mecanisme: constat.mecanisme,
                    actif: constat.actif,
                    empreinte_preuve: constat.empreinte_preuve,
                }
            })
            .collect()
    });
    Ok(Json(CrossCheckGscResponse {
        audit_id,
        source,
        empreinte_sha256,
        export_complet: true,
        preuves_completes: lignes_a_revoir == 0,
        gaps_confirmes,
        constats,
        lignes_a_revoir,
        opportunites,
        offres,
        configuration_active,
    }))
}

fn parser_configuration_aeo(
    configuration: &AeoConfigRow,
) -> Result<
    (
        rgaa_opportunites::Regles,
        rgaa_catalogue::Catalogue,
        rgaa_leviers::Registre,
    ),
    (StatusCode, String),
> {
    let règles_toml = configuration.regles_toml.as_deref().ok_or((
        StatusCode::PRECONDITION_FAILED,
        "configuration AEO incomplète".into(),
    ))?;
    let catalogue_toml = configuration.catalogue_toml.as_deref().ok_or((
        StatusCode::PRECONDITION_FAILED,
        "catalogue AEO absent".into(),
    ))?;
    let leviers_toml = configuration.leviers_toml.as_deref().ok_or((
        StatusCode::PRECONDITION_FAILED,
        "registre de leviers AEO absent".into(),
    ))?;
    let mut regles = rgaa_opportunites::depuis_toml(règles_toml).map_err(|_| {
        (
            StatusCode::PRECONDITION_FAILED,
            "règles AEO invalides".into(),
        )
    })?;
    // Les règles stockées sont toujours générées par `regles_par_defaut` ; celles
    // écrites avant #829 n'ont pas de blockers et reçoivent les cinq types par défaut.
    for regle in &mut regles.regles {
        if regle.est_auto_research() && regle.blockers.is_empty() {
            regle.blockers = rgaa_opportunites::BlockerType::TOUS.to_vec();
        }
    }
    let catalogue = rgaa_catalogue::depuis_toml(catalogue_toml).map_err(|_| {
        (
            StatusCode::PRECONDITION_FAILED,
            "catalogue AEO invalide".into(),
        )
    })?;
    rgaa_catalogue::validate(&catalogue).map_err(|_| {
        (
            StatusCode::PRECONDITION_FAILED,
            "catalogue AEO invalide".into(),
        )
    })?;
    let leviers = rgaa_leviers::charger(leviers_toml).map_err(|_| {
        (
            StatusCode::PRECONDITION_FAILED,
            "registre AEO invalide".into(),
        )
    })?;
    rgaa_leviers::validate(&leviers).map_err(|_| {
        (
            StatusCode::PRECONDITION_FAILED,
            "registre AEO invalide".into(),
        )
    })?;
    rgaa_opportunites::validate(&regles, &catalogue).map_err(|_| {
        (
            StatusCode::PRECONDITION_FAILED,
            "règles AEO non valides".into(),
        )
    })?;
    let regle_gap_valide = regles.regles.iter().any(|regle| {
        regle.id == "seo-gap-couverture"
            && regle.offre_id == configuration.offre_id.as_deref().unwrap_or_default()
            && regle.levier_id == configuration.levier_id.as_deref().unwrap_or_default()
            && regle
                .mecanismes
                .iter()
                .any(|mecanisme| mecanisme == rgaa_research::MECANISME_GAP)
            && regle.origine == rgaa_opportunites::OrigineConstat::VerdictAutomatique
    });
    let now = Utc::now().date_naive();
    let offre_validee = configuration.offre_id.as_deref().is_some_and(|offre_id| {
        rgaa_catalogue::citable_offers(&catalogue).any(|offre| offre.id == offre_id)
    });
    let levier_revu = configuration.levier_id.as_deref().is_some_and(|levier_id| {
        rgaa_leviers::usable_levers(&leviers, now).any(|levier| levier.id == levier_id)
    });
    if !regle_gap_valide || !offre_validee || !levier_revu {
        return Err((
            StatusCode::PRECONDITION_FAILED,
            "l'offre et le levier doivent avoir été validés par l'agence".into(),
        ));
    }
    Ok((regles, catalogue, leviers))
}

async fn charger_configuration_aeo(
    pool: &sqlx::PgPool,
    org_id: Uuid,
) -> Result<Option<AeoConfigRow>, (StatusCode, String)> {
    sqlx::query_as::<_, AeoConfigRow>(concat!(
        "SELECT enabled, offre_id, levier_id, regles_toml, catalogue_toml, leviers_toml, updated_at ",
        "FROM ",
        "organization_aeo_config",
        " WHERE org_id = $1"
    ))
    .bind(org_id)
    .fetch_optional(pool)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "configuration AEO indisponible".into()))
}

pub async fn get_aeo_config(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<AeoConfigResponse>, (StatusCode, String)> {
    let configuration = charger_configuration_aeo(state.storage.pool(), auth.org_id).await?;
    Ok(Json(configuration.map_or(
        AeoConfigResponse {
            enabled: false,
            offre_id: None,
            levier_id: None,
            schema_version: None,
            updated_at: None,
        },
        |configuration| {
            AeoConfigResponse {
                enabled: configuration.enabled,
                offre_id: configuration.offre_id,
                levier_id: configuration.levier_id,
                schema_version: configuration
                    .regles_toml
                    .as_deref()
                    .and_then(|toml| rgaa_opportunites::depuis_toml(toml).ok())
                    .and_then(|regles| i32::try_from(regles.schema_version).ok()),
                updated_at: configuration.updated_at,
            }
        },
    )))
}

pub async fn save_aeo_config(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Json(input): Json<SaveAeoConfig>,
) -> Result<(StatusCode, Json<AeoConfigResponse>), (StatusCode, String)> {
    if input.catalogue_toml.len() > rgaa_catalogue::MAX_CATALOGUE_BYTES
        || input.leviers_toml.len() > rgaa_leviers::MAX_REGISTRE_BYTES
    {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            "configuration AEO trop volumineuse".into(),
        ));
    }
    let rules = rgaa_research::regles_par_defaut(
        (&input.offre_id, &input.levier_id),
        (&input.offre_id, &input.levier_id),
        (&input.offre_id, &input.levier_id),
    );
    let row = AeoConfigRow {
        enabled: true,
        offre_id: Some(input.offre_id.clone()),
        levier_id: Some(input.levier_id.clone()),
        regles_toml: Some(rules),
        catalogue_toml: Some(input.catalogue_toml.clone()),
        leviers_toml: Some(input.leviers_toml.clone()),
        updated_at: None,
    };
    let (regles, catalogue, leviers) = parser_configuration_aeo(&row)?;
    let _ = (regles, catalogue, leviers);

    let saved: AeoConfigResponse = sqlx::query_as(concat!(
        "INSERT INTO ",
        "organization_aeo_config",
        " (org_id, enabled, offre_id, levier_id, regles_toml, catalogue_toml, leviers_toml, updated_at) ",
        "VALUES ($1, TRUE, $2, $3, $4, $5, $6, NOW()) ",
        "ON CONFLICT (org_id) DO UPDATE SET enabled = TRUE, offre_id = EXCLUDED.offre_id, ",
        "levier_id = EXCLUDED.levier_id, regles_toml = EXCLUDED.regles_toml, ",
        "catalogue_toml = EXCLUDED.catalogue_toml, leviers_toml = EXCLUDED.leviers_toml, updated_at = NOW() ",
        "RETURNING enabled, offre_id, levier_id, 1::INTEGER AS schema_version, updated_at"
    ))
    .bind(auth.org_id)
    .bind(&input.offre_id)
    .bind(&input.levier_id)
    .bind(row.regles_toml.as_deref())
    .bind(&input.catalogue_toml)
    .bind(&input.leviers_toml)
    .fetch_one(state.storage.pool())
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "configuration AEO non enregistrée".into()))?;
    Ok((StatusCode::OK, Json(saved)))
}

pub async fn set_aeo_enabled(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Json(input): Json<SetAeoEnabled>,
) -> Result<Json<AeoConfigResponse>, (StatusCode, String)> {
    let current = charger_configuration_aeo(state.storage.pool(), auth.org_id).await?;
    if input.enabled {
        let current = current.as_ref().ok_or((
            StatusCode::PRECONDITION_FAILED,
            "configurez une offre et un levier avant d'activer AEO".into(),
        ))?;
        parser_configuration_aeo(current)?;
        sqlx::query(concat!(
            "UPDATE ",
            "organization_aeo_config",
            " SET enabled = TRUE, updated_at = NOW() WHERE org_id = $1"
        ))
        .bind(auth.org_id)
        .execute(state.storage.pool())
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "configuration AEO indisponible".into(),
            )
        })?;
    } else {
        sqlx::query(concat!(
            "INSERT INTO ",
            "organization_aeo_config",
            " (org_id, enabled, updated_at) VALUES ($1, FALSE, NOW()) ",
            "ON CONFLICT (org_id) DO UPDATE SET enabled = FALSE, updated_at = NOW()"
        ))
        .bind(auth.org_id)
        .execute(state.storage.pool())
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "configuration AEO indisponible".into(),
            )
        })?;
    }
    let configuration = charger_configuration_aeo(state.storage.pool(), auth.org_id)
        .await?
        .ok_or((
            StatusCode::INTERNAL_SERVER_ERROR,
            "configuration AEO indisponible après mise à jour".into(),
        ))?;
    Ok(Json(AeoConfigResponse {
        enabled: configuration.enabled,
        offre_id: configuration.offre_id,
        levier_id: configuration.levier_id,
        schema_version: configuration
            .regles_toml
            .as_deref()
            .and_then(|toml| rgaa_opportunites::depuis_toml(toml).ok())
            .and_then(|regles| i32::try_from(regles.schema_version).ok()),
        updated_at: configuration.updated_at,
    }))
}

fn candidats_seo(
    export: &rgaa_research::ExportGsc,
    observations: &[DomainObservation],
) -> (Vec<rgaa_research::CandidatSeo>, usize) {
    let mut candidats = Vec::new();
    let mut lignes_a_revoir = 0;
    for ligne in export.lignes() {
        if ligne.impressions < rgaa_research::Seuils::default().impressions_min {
            continue;
        }
        let Some(url) = ligne.page.as_deref().filter(|url| !url.is_empty()) else {
            lignes_a_revoir += 1;
            continue;
        };
        let Some(url_normalisee) = normaliser_url_page(url) else {
            lignes_a_revoir += 1;
            continue;
        };
        let statut = observations.iter().find(|observation| {
            observation.domain == AuditDomain::Seo
                && normaliser_url_page(&observation.subject_url).as_deref()
                    == Some(url_normalisee.as_str())
                && matches!(
                    observation.source.as_str(),
                    "spider HTTP response" | "sitemap link HEAD" | "audit page HEAD"
                )
                && observation_status_usable(observation)
        });
        let Some(statut) = statut else {
            lignes_a_revoir += 1;
            continue;
        };
        if statut
            .detail
            .get("start_url")
            .and_then(serde_json::Value::as_str)
            != Some(statut.subject_url.as_str())
        {
            lignes_a_revoir += 1;
            continue;
        }
        let Some(statut_sha256) = statut
            .evidence_sha256
            .as_deref()
            .filter(|hash| est_sha256(hash))
            .filter(|_| empreinte_detail_valide(statut))
        else {
            lignes_a_revoir += 1;
            continue;
        };
        let Some(statut_http) = statut
            .detail
            .get("http_status")
            .and_then(serde_json::Value::as_u64)
            .and_then(|status| u16::try_from(status).ok())
        else {
            lignes_a_revoir += 1;
            continue;
        };
        if statut_http >= 500 || matches!(statut_http, 408 | 425 | 429) {
            lignes_a_revoir += 1;
            continue;
        }
        let robots: Vec<_> = observations
            .iter()
            .filter(|observation| {
                observation.domain == AuditDomain::Seo
                    && normaliser_url_page(&observation.subject_url).as_deref()
                        == Some(url_normalisee.as_str())
                    && observation.source.starts_with("robots.txt / ")
            })
            .collect();
        if robots.is_empty() {
            lignes_a_revoir += 1;
            continue;
        }
        let mut candidat_trouve = false;
        for robot in &robots {
            if !robot.complete
                || robot
                    .detail
                    .get("page_url")
                    .and_then(serde_json::Value::as_str)
                    != Some(robot.subject_url.as_str())
                || robot
                    .detail
                    .get("access")
                    .and_then(serde_json::Value::as_str)
                    != Some("autorise")
            {
                continue;
            }
            let Some(robot_cible) = robot.source.strip_prefix("robots.txt / ") else {
                continue;
            };
            if robot
                .detail
                .get("robot")
                .and_then(serde_json::Value::as_str)
                != Some(robot_cible)
                || !rgaa_audit_lisibilite_ia::LisibiliteIaAuditor::controles().is_ok_and(
                    |controles| {
                        controles
                            .iter()
                            .any(|controle| controle.robot == robot_cible)
                    },
                )
            {
                continue;
            }
            let Some(robot_sha256) = robot
                .evidence_sha256
                .as_deref()
                .filter(|hash| est_sha256(hash))
                .filter(|_| empreinte_detail_valide(robot))
            else {
                continue;
            };
            let mut preuve = Sha256::new();
            preuve.update(statut_sha256.as_bytes());
            preuve.update(robot_sha256.as_bytes());
            let preuve_sha256 = format!("{:x}", preuve.finalize());
            candidats.push(rgaa_research::CandidatSeo {
                requete_sha256: ligne.requete_sha256().to_owned(),
                url: url.to_owned(),
                source_preuve: statut.source.clone(),
                etat_page: rgaa_research::EtatPageCandidate::Http {
                    statut: statut_http,
                    url_finale: statut
                        .detail
                        .get("final_url")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned),
                },
                robot_cible: robot_cible.to_owned(),
                robot_autorise: Some(true),
                complet: true,
                preuve_sha256,
            });
            candidat_trouve = true;
        }
        if !candidat_trouve {
            lignes_a_revoir += 1;
        }
    }
    (candidats, lignes_a_revoir)
}

fn observation_status_usable(observation: &DomainObservation) -> bool {
    observation.complete
        && observation.state != rgaa_core::DomainObservationState::NeedsReview
        && observation
            .detail
            .get("start_url")
            .and_then(serde_json::Value::as_str)
            == Some(observation.subject_url.as_str())
        && observation
            .evidence_sha256
            .as_deref()
            .filter(|hash| est_sha256(hash))
            .is_some_and(|_| empreinte_detail_valide(observation))
        && observation
            .detail
            .get("http_status")
            .and_then(serde_json::Value::as_u64)
            .and_then(|status| u16::try_from(status).ok())
            .is_some_and(|status| status < 500 && !matches!(status, 408 | 425 | 429))
}

fn normaliser_url_page(value: &str) -> Option<String> {
    let mut url = url::Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return None;
    }
    url.set_fragment(None);
    Some(url.to_string())
}

fn est_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn empreinte_detail(detail: &serde_json::Value) -> String {
    rgaa_core::domain_observation_detail_sha256(detail)
}

fn empreinte_detail_valide(observation: &DomainObservation) -> bool {
    let Some(stored) = observation.evidence_sha256.as_deref() else {
        return false;
    };
    if stored == empreinte_detail(&observation.detail) {
        return true;
    }

    empreintes_legacy_detail(&observation.source, &observation.detail)
        .iter()
        .any(|fingerprint| fingerprint == stored)
}

fn empreintes_legacy_detail(source: &str, detail: &serde_json::Value) -> Vec<String> {
    let orders: &[&[&str]] = match source {
        "spider HTTP response" => &[&[
            "start_url",
            "final_url",
            "http_status",
            "redirect_chain",
            "html_truncated",
        ]],
        "sitemap link HEAD" | "audit page HEAD" => &[&[
            "start_url",
            "final_url",
            "http_status",
            "redirect_chain",
            "sitemap_url",
        ]],
        _ if source.starts_with("robots.txt / ") => &[&[
            "page_url",
            "robot",
            "control",
            "access",
            "rule",
            "robots_url",
            "http_status",
            "truncated",
            "collection_sha256",
        ]],
        _ => return Vec::new(),
    };
    orders
        .iter()
        .filter_map(|order| legacy_detail_sha256(detail, order))
        .collect()
}

fn legacy_detail_sha256(detail: &serde_json::Value, field_order: &[&str]) -> Option<String> {
    let object = detail.as_object()?;
    if object.len() != field_order.len()
        || field_order.iter().any(|field| !object.contains_key(*field))
    {
        return None;
    }
    let mut serialized = String::from("{");
    for (index, field) in field_order.iter().enumerate() {
        if index > 0 {
            serialized.push(',');
        }
        serialized.push_str(&serde_json::to_string(field).ok()?);
        serialized.push(':');
        serialized.push_str(&serde_json::to_string(&object[*field]).ok()?);
    }
    serialized.push('}');
    Some(format!("{:x}", Sha256::digest(serialized.as_bytes())))
}

fn import_gsc_response(export: rgaa_research::ExportGsc) -> ImportGscResponse {
    let source = export.source();
    let empreinte_sha256 = export.empreinte_sha256().to_owned();
    let nombre_lignes = export.nombre_lignes();
    let complet = export.complet();
    let constats = export
        .constats(&rgaa_research::Seuils::default())
        .map(|constats| {
            constats
                .into_iter()
                .map(|constat| ConstatGscResponse {
                    controle_rgaa: constat.controle_rgaa,
                    mecanisme: constat.mecanisme,
                    actif: constat.actif,
                    empreinte_preuve: constat.empreinte_preuve,
                })
                .collect()
        });
    let lignes = export.into_lignes();
    ImportGscResponse {
        source,
        empreinte_sha256,
        nombre_lignes,
        complet,
        lignes,
        constats,
    }
}

/// Colonnes lues, alignées sur `016_research.sql` : `requetes` est exposée
/// sous `requetes_ciblees` et `estimation_cout` (NUMERIC) en `float8`, que
/// sqlx décode en `f64` (un NUMERIC brut est refusé).
macro_rules! colonnes {
    () => {
        "id, compte_id, statut, description, marche, langue, concurrents, seeds, \
         pages_cibles, requetes AS requetes_ciblees, \
         estimation_cout::float8 AS estimation_cout, cout_reel::float8 AS cout_reel, created_at, completed_at"
    };
}

const MAX_DESCRIPTION_CHARS: usize = 4_096;
const MAX_CONCURRENTS: usize = 50;
const MAX_SEEDS: usize = 200;
const MAX_PAGES: u32 = 100_000;
const MAX_REQUETES: u32 = 1_000_000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateResearchPlan {
    pub compte_id: Uuid,
    pub description: String,
    pub marche: String,
    pub langue: String,
    #[serde(default)]
    pub concurrents: Vec<String>,
    #[serde(default)]
    pub seeds: Vec<String>,
    pub pages: u32,
    pub requetes: u32,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ResearchPlan {
    pub id: Uuid,
    pub compte_id: Uuid,
    pub statut: String,
    pub description: String,
    pub marche: String,
    pub langue: String,
    pub concurrents: Vec<String>,
    pub seeds: Vec<String>,
    pub pages_cibles: i32,
    pub requetes_ciblees: i32,
    pub estimation_cout: f64,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// Tarif par page depuis la configuration de l'instance. Sans réglage, la
/// création de plan est refusée avec l'instruction (aucun prix dans le code).
pub fn cout_par_page() -> Result<f64, String> {
    std::env::var("RGAA_RESEARCH_COUT_PAR_PAGE")
        .ok()
        .filter(|valeur| !valeur.trim().is_empty())
        .ok_or_else(|| {
            "research cost per page is not configured; set RGAA_RESEARCH_COUT_PAR_PAGE from the instance configuration"
                .to_string()
        })?
        .parse::<f64>()
        .map_err(|_| "invalid research cost per page".to_string())
        .and_then(|cout| {
            if cout.is_finite() && cout >= 0.0 {
                Ok(cout)
            } else {
                Err("invalid research cost per page".to_string())
            }
        })
}

/// Journalise l'erreur SQL côté serveur et ne renvoie au client qu'un message
/// générique : le texte sqlx expose noms de tables, contraintes et valeurs.
fn erreur_interne(operation: &'static str, erreur: impl std::fmt::Display) -> (StatusCode, String) {
    tracing::error!(operation, error = %erreur, "research API operation failed");
    (StatusCode::INTERNAL_SERVER_ERROR, "erreur interne".into())
}

fn estimation(pages: u32, cout_par_page: f64) -> f64 {
    (f64::from(pages) * cout_par_page * 100.0).round() / 100.0
}

fn valider(demande: &CreateResearchPlan) -> Result<(), (StatusCode, String)> {
    if demande.description.trim().is_empty()
        || demande.description.chars().count() > MAX_DESCRIPTION_CHARS
    {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "description invalide".into(),
        ));
    }
    if demande.marche.trim().is_empty() || demande.langue.trim().is_empty() {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "marche et langue obligatoires".into(),
        ));
    }
    if demande.concurrents.len() > MAX_CONCURRENTS {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "trop de concurrents".into(),
        ));
    }
    if demande.seeds.len() > MAX_SEEDS {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, "trop de seeds".into()));
    }
    if demande.pages == 0 || demande.pages > MAX_PAGES {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, "pages hors bornes".into()));
    }
    if demande.requetes == 0 || demande.requetes > MAX_REQUETES {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "requetes hors bornes".into(),
        ));
    }
    Ok(())
}

/// Destination et empreinte du fichier JSON issu de SQLite (ADR 0009).
#[derive(Deserialize)]
struct ImportPlan {
    compte_id: Uuid,
    sha256: String,
}

fn lire_bundle(
    body: &[u8],
    org: Uuid,
    compte: Uuid,
    hash: &str,
) -> Result<rgaa_storage::ResearchPlanRow, (StatusCode, String)> {
    if format!("{:x}", Sha256::digest(body)) != hash {
        return Err((
            StatusCode::BAD_REQUEST,
            "empreinte SHA-256 incorrecte".into(),
        ));
    }
    let plan: rgaa_storage::ResearchPlanRow = serde_json::from_slice(body).map_err(|_| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "bundle de recherche invalide".into(),
        )
    })?;
    if plan.org_id != org || plan.compte_id != compte {
        return Err((
            StatusCode::NOT_FOUND,
            "organisation ou compte incompatible".into(),
        ));
    }
    if plan.statut != "pending_approval" || plan.completed_at.is_some() || plan.cout_reel != 0.0 {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "seul un plan pending_approval sans exécution peut être importé".into(),
        ));
    }
    Ok(plan)
}

async fn import_plan(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Query(destination): Query<ImportPlan>,
    body: Bytes,
) -> Result<(StatusCode, Json<ResearchPlan>), (StatusCode, String)> {
    let plan = lire_bundle(
        &body,
        auth.org_id,
        destination.compte_id,
        &destination.sha256,
    )?;
    // Le tarif et la date d'entrée en Instance restent sous contrôle du serveur.
    let demande = CreateResearchPlan {
        compte_id: plan.compte_id,
        description: plan.description,
        marche: plan.marche,
        langue: plan.langue,
        concurrents: plan.concurrents,
        seeds: plan.seeds,
        pages: u32::try_from(plan.pages_cibles).unwrap_or(0),
        requetes: u32::try_from(plan.requetes_ciblees).unwrap_or(0),
    };
    inserer_plan(state, auth, demande, plan.id).await
}

/// Crée un plan en `pending_approval`, borné au tenant. Le compte doit
/// appartenir à l'organisation : la jointure garantit la frontière tenant.
#[tracing::instrument(skip(state, auth, demande), fields(org_id = %auth.org_id))]
pub async fn create_plan(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Json(demande): Json<CreateResearchPlan>,
) -> Result<(StatusCode, Json<ResearchPlan>), (StatusCode, String)> {
    inserer_plan(state, auth, demande, Uuid::new_v4()).await
}

async fn inserer_plan(
    state: AppState,
    auth: AuthContext,
    demande: CreateResearchPlan,
    id: Uuid,
) -> Result<(StatusCode, Json<ResearchPlan>), (StatusCode, String)> {
    valider(&demande)?;
    let cout = cout_par_page().map_err(|message| (StatusCode::PRECONDITION_FAILED, message))?;
    let estimation = estimation(demande.pages, cout);

    let mut tx = state
        .storage
        .tenant_tx(auth.org_id)
        .await
        .map_err(|e| erreur_interne("create_plan", e))?;
    let plan: ResearchPlan = sqlx::query_as::<_, ResearchPlan>(concat!(
        "INSERT INTO research_plans
            (org_id, compte_id, statut, description, marche, langue,
             concurrents, seeds, pages_cibles, requetes, estimation_cout, id)
         SELECT $1, c.id, 'pending_approval', $3, $4, $5, $6, $7, $8, $9, $10, $11
         FROM comptes_clients c
         WHERE c.org_id = $1 AND c.id = $2
         RETURNING ",
        colonnes!(),
        ""
    ))
    .bind(auth.org_id)
    .bind(demande.compte_id)
    .bind(demande.description.trim())
    .bind(demande.marche.trim())
    .bind(demande.langue.trim())
    .bind(&demande.concurrents)
    .bind(&demande.seeds)
    .bind(i32::try_from(demande.pages).unwrap_or(i32::MAX))
    .bind(i32::try_from(demande.requetes).unwrap_or(i32::MAX))
    .bind(estimation)
    .bind(id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|erreur| match erreur {
        sqlx::Error::RowNotFound => (
            StatusCode::NOT_FOUND,
            "compte inconnu pour cette organisation".into(),
        ),
        sqlx::Error::Database(e) if e.is_unique_violation() => (
            StatusCode::CONFLICT,
            "identifiant de plan déjà utilisé".into(),
        ),
        autre => erreur_interne("create_plan", autre),
    })?;
    tx.commit()
        .await
        .map_err(|e| erreur_interne("create_plan", e))?;

    Ok((StatusCode::CREATED, Json(plan)))
}

/// Lit un plan, borné au tenant (U-3 : tout identifiant renvoyé est relisible).
pub async fn get_plan(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(plan_id): Path<Uuid>,
) -> Result<Json<ResearchPlan>, (StatusCode, String)> {
    let plan: ResearchPlan = sqlx::query_as::<_, ResearchPlan>(concat!(
        "SELECT ",
        colonnes!(),
        "
         FROM research_plans
         WHERE org_id = $1 AND id = $2"
    ))
    .bind(auth.org_id)
    .bind(plan_id)
    .fetch_optional(state.storage.pool())
    .await
    .map_err(|erreur| erreur_interne("research", erreur))?
    .ok_or((StatusCode::NOT_FOUND, "plan inconnu".into()))?;

    Ok(Json(plan))
}

#[derive(Debug, Deserialize)]
pub struct ListResearchPlans {
    #[serde(default)]
    pub compte_id: Option<Uuid>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
}

pub async fn list_plans(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Query(params): Query<ListResearchPlans>,
) -> Result<Json<Vec<ResearchPlan>>, (StatusCode, String)> {
    let limite = params.limit.unwrap_or(50).clamp(1, 200);
    let decalage = params.offset.unwrap_or(0).max(0);
    let plans = match params.compte_id {
        Some(compte_id) => {
            sqlx::query_as::<_, ResearchPlan>(concat!(
                "SELECT ",
                colonnes!(),
                "
                 FROM research_plans
                 WHERE org_id = $1 AND compte_id = $2
                 ORDER BY created_at DESC
                 LIMIT $3 OFFSET $4"
            ))
            .bind(auth.org_id)
            .bind(compte_id)
            .bind(limite)
            .bind(decalage)
            .fetch_all(state.storage.pool())
            .await
        }
        None => {
            sqlx::query_as::<_, ResearchPlan>(concat!(
                "SELECT ",
                colonnes!(),
                "
                 FROM research_plans
                 WHERE org_id = $1
                 ORDER BY created_at DESC
                 LIMIT $2 OFFSET $3"
            ))
            .bind(auth.org_id)
            .bind(limite)
            .bind(decalage)
            .fetch_all(state.storage.pool())
            .await
        }
    }
    .map_err(|erreur| erreur_interne("research", erreur))?;

    Ok(Json(plans))
}

use rgaa_core::{CoreReviewDecision as ReviewDecision, CoreReviewTarget as ReviewTarget};

/// DTO pour l'approbation d'un plan par un relecteur humain (R10/D7, #573).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApproveResearchPlan {
    /// Commentaire optionnel du relecteur.
    #[serde(default)]
    pub commentaire: Option<String>,
}

/// DTO pour le refus d'un plan par un relecteur humain.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefuseResearchPlan {
    pub motif: String,
}

/// DTO pour une review/approval générique sur un plan de recherche (#572, #573).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewResearchPlan {
    /// Type de review (test, control, deliverable, research_plan).
    pub target: ReviewTarget,
    /// Décision du relecteur.
    pub decision: ReviewDecision,
    /// Commentaire/motif optionnel.
    #[serde(default)]
    pub commentaire: Option<String>,
}

/// Réponse avec l'état d'approbation mis à jour (#573).
#[derive(Debug, Serialize)]
pub struct ResearchPlanReviewOutcome {
    pub plan_id: Uuid,
    pub approval_state: rgaa_core::ApprovalState,
}

/// Approve un plan : transition `pending_approval` → `approved`.
/// Seule une clé `admin:*` peut appeler.
/// L'API ne crée jamais d'état `approved` par elle-même (R10/D7).
#[tracing::instrument(skip(state, auth), fields(org_id = %auth.org_id))]
pub async fn approve_plan(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(plan_id): Path<Uuid>,
    Json(input): Json<ApproveResearchPlan>,
) -> Result<Json<ResearchPlan>, (StatusCode, String)> {
    exiger_relecteur(&auth)?;
    let mut tx = state
        .storage
        .pool()
        .begin()
        .await
        .map_err(|e| erreur_interne("approve_plan", e))?;

    // Vérifier que le plan existe et appartient au tenant, et est en pending_approval
    let current: Option<(String,)> = sqlx::query_as(
        "SELECT statut FROM research_plans WHERE id = $1 AND org_id = $2 FOR UPDATE",
    )
    .bind(plan_id)
    .bind(auth.org_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| erreur_interne("approve_plan", e))?;

    let Some((statut,)) = current else {
        return Err((StatusCode::NOT_FOUND, "plan inconnu".into()));
    };

    if statut != "pending_approval" {
        return Err((
            StatusCode::CONFLICT,
            format!("seuls les plans en pending_approval peuvent être approuvés (statut actuel: {statut})"),
        ));
    }

    // Mettre à jour le statut et l'horodatage de completion
    let now = chrono::Utc::now();
    sqlx::query(
        "UPDATE research_plans SET statut = 'approved', completed_at = $1 WHERE id = $2 AND org_id = $3",
    )
    .bind(now)
    .bind(plan_id)
    .bind(auth.org_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| erreur_interne("approve_plan", e))?;

    // Enregistrer l'action d'approbation dans les logs
    let log_id = Uuid::new_v4().to_string();
    let details = serde_json::json!({
        "relecteur_id": auth.key_id,
        "commentaire": input.commentaire,
        "action": "approve"
    });
    sqlx::query(JOURNAL_DECISION)
        .bind(&log_id)
        .bind(plan_id.to_string())
        .bind("research_plan_approved")
        .bind(now)
        .bind(&details)
        .bind(auth.org_id)
        .bind(plan_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| erreur_interne("approve_plan", e))?;

    tx.commit()
        .await
        .map_err(|e| erreur_interne("approve_plan", e))?;

    // Retourner le plan mis à jour
    get_plan(State(state), Extension(auth), Path(plan_id)).await
}

/// Refuse un plan : transition `pending_approval` → `refused`.
#[tracing::instrument(skip(state, auth), fields(org_id = %auth.org_id))]
pub async fn refuse_plan(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(plan_id): Path<Uuid>,
    Json(input): Json<RefuseResearchPlan>,
) -> Result<Json<ResearchPlan>, (StatusCode, String)> {
    exiger_relecteur(&auth)?;
    let mut tx = state
        .storage
        .pool()
        .begin()
        .await
        .map_err(|e| erreur_interne("refuse_plan", e))?;

    let current: Option<(String,)> = sqlx::query_as(
        "SELECT statut FROM research_plans WHERE id = $1 AND org_id = $2 FOR UPDATE",
    )
    .bind(plan_id)
    .bind(auth.org_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| erreur_interne("refuse_plan", e))?;

    let Some((statut,)) = current else {
        return Err((StatusCode::NOT_FOUND, "plan inconnu".into()));
    };

    if statut != "pending_approval" {
        return Err((
            StatusCode::CONFLICT,
            format!("seuls les plans en pending_approval peuvent être refusés (statut actuel: {statut})"),
        ));
    }

    let now = chrono::Utc::now();
    sqlx::query(
        "UPDATE research_plans SET statut = 'refused', completed_at = $1 WHERE id = $2 AND org_id = $3",
    )
    .bind(now)
    .bind(plan_id)
    .bind(auth.org_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| erreur_interne("refuse_plan", e))?;

    let log_id = Uuid::new_v4().to_string();
    let details = serde_json::json!({
        "relecteur_id": auth.key_id,
        "motif": input.motif,
        "action": "refuse"
    });
    sqlx::query(JOURNAL_DECISION)
        .bind(&log_id)
        .bind(plan_id.to_string())
        .bind("research_plan_refused")
        .bind(now)
        .bind(&details)
        .bind(auth.org_id)
        .bind(plan_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| erreur_interne("refuse_plan", e))?;

    tx.commit()
        .await
        .map_err(|e| erreur_interne("refuse_plan", e))?;

    get_plan(State(state), Extension(auth), Path(plan_id)).await
}

/// `compte_id` vient du plan : la purge d'un compte emporte aussi ses décisions.
const JOURNAL_DECISION: &str = "INSERT INTO audit_logs \
    (id, audit_id, action, timestamp, details, org_id, compte_id) \
    VALUES ($1, $2, $3, $4, $5, $6, \
    (SELECT compte_id FROM research_plans WHERE org_id = $6 AND id = $7))";

/// Frontière de relecture humaine (R7, R10) : une clé `compte:write`, celle des
/// agents, propose un plan mais ne décide pas.
fn exiger_relecteur(auth: &AuthContext) -> Result<(), (StatusCode, String)> {
    if auth.has_scope(crate::routes::ADMIN_SCOPE) {
        Ok(())
    } else {
        Err((
            StatusCode::FORBIDDEN,
            "la décision sur un plan exige une clé admin".into(),
        ))
    }
}

/// Le contrat U-3 : tout identifiant renvoyé est relisible. Ces routes ne
/// touchent jamais la route historique `/audit`.
pub fn research_router() -> Router<AppState> {
    Router::new()
        .route(
            "/v1/research/aeo/snapshots",
            post(import_aeo_snapshot).layer(DefaultBodyLimit::max(MAX_GSC_IMPORT_BYTES)),
        )
        .route("/v1/research/aeo/snapshots/:id", get(get_aeo_snapshot))
        .route("/v1/research/plans", post(create_plan).get(list_plans))
        .route("/v1/research/plans/import", post(import_plan))
        .route("/v1/research/plans/:id", get(get_plan))
        .route(
            "/v1/research/search-console/import",
            post(import_gsc).layer(DefaultBodyLimit::max(MAX_GSC_IMPORT_BYTES)),
        )
        .route("/v1/research/plans/:id/approve", post(approve_plan))
        .route("/v1/research/plans/:id/refuse", post(refuse_plan))
        // Review/approval générique (#572, #573) : test, control, deliverable, research_plan
        .route("/v1/research/plans/:id/review", post(review_plan))
}

fn cible_est_le_plan(cible: &ReviewTarget, plan_id: Uuid) -> bool {
    matches!(cible, ReviewTarget::ResearchPlan { plan_id: id } if Uuid::parse_str(id) == Ok(plan_id))
}

/// Review/approval générique sur un plan de recherche (#572, #573).
/// Accepte test, control, deliverable, research_plan comme cibles.
#[tracing::instrument(skip(state, auth), fields(org_id = %auth.org_id))]
pub async fn review_plan(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(plan_id): Path<Uuid>,
    Json(input): Json<ReviewResearchPlan>,
) -> Result<Json<ResearchPlanReviewOutcome>, (StatusCode, String)> {
    exiger_relecteur(&auth)?;
    // Cette route ne change que l'état du plan de l'URL : toute autre cible
    // (test RGAA, contrôle, livrable) ou un autre plan serait revue à tort.
    if !cible_est_le_plan(&input.target, plan_id) {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "la cible de la review doit être le plan de l'URL".into(),
        ));
    }
    let mut tx = state
        .storage
        .pool()
        .begin()
        .await
        .map_err(|e| erreur_interne("review_plan", e))?;

    // Vérifier que le plan existe et appartient au tenant
    let current: Option<(String,)> = sqlx::query_as(
        "SELECT statut FROM research_plans WHERE id = $1 AND org_id = $2 FOR UPDATE",
    )
    .bind(plan_id)
    .bind(auth.org_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| erreur_interne("review_plan", e))?;

    let Some((statut,)) = current else {
        return Err((StatusCode::NOT_FOUND, "plan inconnu".into()));
    };

    // Seuls les plans en pending_approval peuvent être review
    if statut != "pending_approval" {
        return Err((
            StatusCode::CONFLICT,
            format!(
                "seuls les plans en pending_approval peuvent être revus (statut actuel: {statut})"
            ),
        ));
    }

    let now = chrono::Utc::now();
    let (new_status, approval_state) = match input.decision {
        ReviewDecision::Approve => (
            "approved",
            rgaa_core::ApprovalState::Approved {
                approver: auth.key_id.to_string(),
                approved_at: now.to_rfc3339(),
                token: None,
            },
        ),
        ReviewDecision::Refuse => (
            "refused",
            rgaa_core::ApprovalState::Refused {
                reviewer: auth.key_id.to_string(),
                refused_at: now.to_rfc3339(),
                reason: input.commentaire.as_deref().unwrap_or_default().to_string(),
            },
        ),
        ReviewDecision::Cancel => (
            "cancelled",
            rgaa_core::ApprovalState::Cancelled {
                cancelled_by: auth.key_id.to_string(),
                cancelled_at: now.to_rfc3339(),
                reason: input.commentaire.as_deref().unwrap_or_default().to_string(),
            },
        ),
        ReviewDecision::NotApplicable => {
            return Err((
                StatusCode::BAD_REQUEST,
                "decision NotApplicable non supportée pour les plans".into(),
            ));
        }
    };

    sqlx::query(
        "UPDATE research_plans SET statut = $1, completed_at = $2 WHERE id = $3 AND org_id = $4",
    )
    .bind(new_status)
    .bind(now)
    .bind(plan_id)
    .bind(auth.org_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| erreur_interne("review_plan", e))?;

    // Log l'action
    let log_id = Uuid::new_v4().to_string();
    let details = serde_json::json!({
        "relecteur_id": auth.key_id,
        "commentaire": input.commentaire,
        "decision": format!("{:?}", input.decision),
        "target": format!("{:?}", input.target),
        "action": "review"
    });
    sqlx::query(JOURNAL_DECISION)
        .bind(&log_id)
        .bind(plan_id.to_string())
        .bind("research_plan_reviewed")
        .bind(now)
        .bind(&details)
        .bind(auth.org_id)
        .bind(plan_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| erreur_interne("review_plan", e))?;

    tx.commit()
        .await
        .map_err(|e| erreur_interne("review_plan", e))?;

    Ok(Json(ResearchPlanReviewOutcome {
        plan_id,
        approval_state,
    }))
}

pub fn research_cross_check_router() -> Router<AppState> {
    Router::new().route(
        "/v1/research/search-console/audits/:audit_id/cross-check",
        post(cross_check_gsc).layer(DefaultBodyLimit::max(MAX_GSC_IMPORT_BYTES)),
    )
}

pub fn aeo_config_router() -> Router<AppState> {
    Router::new()
        .route(
            "/v1/admin/research/seo-configuration",
            get(get_aeo_config)
                .put(save_aeo_config)
                .patch(set_aeo_enabled),
        )
        .layer(DefaultBodyLimit::max(MAX_AEO_CONFIG_BYTES))
}

#[cfg(test)]
mod tests {
    #[test]
    fn import_aeo_conserve_les_lignes_refusees_sans_les_evaluer() {
        let snapshot = rgaa_seo::aeo_geo::importer_json(
            "https://example.test",
            br#"{"version_schema":1,"observations":[{"assistant":"","date":"2026-12-31","prompt":"p","reponse":"r"}]}"#,
        )
        .expect("snapshot valide");
        assert!(snapshot.observations.is_empty());
        assert_eq!(snapshot.rejets.len(), 1);
    }

    #[test]
    fn import_research_valide_le_bundle_local() {
        let org = Uuid::new_v4();
        let compte = Uuid::new_v4();
        let mut plan = rgaa_local_store::ResearchPlanRow {
            id: Uuid::new_v4().to_string(),
            org_id: org.to_string(),
            compte_id: compte.to_string(),
            statut: "pending_approval".into(),
            description: "site".into(),
            marche: "FR".into(),
            langue: "fr".into(),
            concurrents: vec![],
            seeds: vec![],
            pages_cibles: 2,
            requetes_ciblees: 4,
            estimation_cout: 1.0,
            cout_reel: 0.0,
            created_at: chrono::Utc::now(),
            completed_at: None,
        };
        let verifier = |plan: &rgaa_local_store::ResearchPlanRow, org, compte| {
            let body = serde_json::to_vec(plan).unwrap();
            let hash = format!("{:x}", Sha256::digest(&body));
            lire_bundle(&body, org, compte, &hash)
        };
        assert!(verifier(&plan, org, compte).is_ok());
        assert!(verifier(&plan, Uuid::new_v4(), compte).is_err());
        assert!(verifier(&plan, org, Uuid::new_v4()).is_err());
        assert!(lire_bundle(&serde_json::to_vec(&plan).unwrap(), org, compte, "faux").is_err());
        plan.completed_at = Some(chrono::Utc::now());
        assert!(verifier(&plan, org, compte).is_err());
        plan.completed_at = None;
        plan.cout_reel = 1.5;
        assert!(verifier(&plan, org, compte).is_err());
        plan.cout_reel = 0.0;
        for statut in ["approved", "running", "completed", "draft"] {
            plan.statut = statut.into();
            assert!(verifier(&plan, org, compte).is_err());
        }
    }

    use super::*;
    use rgaa_core::DomainObservationState;
    use sha2::Digest;

    #[test]
    fn une_cle_d_agent_ne_decide_pas() {
        let avec = |scopes: &[&str]| AuthContext {
            org_id: Uuid::nil(),
            key_id: Uuid::nil(),
            scopes: scopes.iter().map(ToString::to_string).collect(),
        };
        let refus = exiger_relecteur(&avec(&[crate::routes::COMPTE_SCOPE]));
        assert_eq!(refus.map_err(|e| e.0), Err(StatusCode::FORBIDDEN));
        assert!(exiger_relecteur(&avec(&[crate::routes::ADMIN_SCOPE])).is_ok());
    }

    #[test]
    fn la_review_ne_vise_que_le_plan_de_l_url() {
        let plan = Uuid::from_u128(7);
        let cible = |plan_id: &str| ReviewTarget::ResearchPlan {
            plan_id: plan_id.into(),
        };
        assert!(cible_est_le_plan(&cible(&plan.to_string()), plan));
        assert!(!cible_est_le_plan(
            &cible(&Uuid::from_u128(8).to_string()),
            plan
        ));
        assert!(!cible_est_le_plan(&cible("pas-un-uuid"), plan));
        let controle = ReviewTarget::Control {
            control_id: plan.to_string(),
        };
        assert!(!cible_est_le_plan(&controle, plan));
    }

    fn demande() -> CreateResearchPlan {
        CreateResearchPlan {
            compte_id: Uuid::nil(),
            description: "site vitrine".into(),
            marche: "FR".into(),
            langue: "fr".into(),
            concurrents: vec![],
            seeds: vec![],
            pages: 10,
            requetes: 100,
        }
    }

    fn configuration_aeo(offre_validee: bool, levier_revu: bool) -> AeoConfigRow {
        let mut catalogue = rgaa_catalogue::gabarits().expect("gabarits valides");
        let offre = catalogue
            .offres
            .iter_mut()
            .find(|offre| offre.id == "lisibilite-moteurs-ia")
            .expect("gabarit AEO livré");
        if offre_validee {
            offre.validation = Some(rgaa_catalogue::Validation {
                relecteur: "responsable agence".into(),
                date: Utc::now(),
            });
        }
        let date = Utc::now().date_naive().to_string();
        let catalogue_toml = toml::to_string(&catalogue).expect("catalogue sérialisable");
        let mut leviers_toml = format!(
            "schema_version = 1\n\n[[leviers]]\nid = \"seo-guidance\"\ntexte = \"Guide SEO\"\netat = \"orientation non réglementaire\"\ndate = \"{date}\"\nsource = \"https://example.invalid/seo\"\n"
        );
        if levier_revu {
            leviers_toml.push_str(&format!("date_revue_humaine = \"{date}\"\n"));
        }
        let rules = rgaa_research::regles_par_defaut(
            ("lisibilite-moteurs-ia", "seo-guidance"),
            ("lisibilite-moteurs-ia", "seo-guidance"),
            ("lisibilite-moteurs-ia", "seo-guidance"),
        );
        AeoConfigRow {
            enabled: true,
            offre_id: Some("lisibilite-moteurs-ia".into()),
            levier_id: Some("seo-guidance".into()),
            regles_toml: Some(rules),
            catalogue_toml: Some(catalogue_toml),
            leviers_toml: Some(leviers_toml),
            updated_at: None,
        }
    }

    #[test]
    fn configuration_aeo_exige_une_offre_et_un_levier_valides() {
        let (regles, catalogue, leviers) =
            parser_configuration_aeo(&configuration_aeo(true, true)).expect("config valide");
        assert_eq!(
            rgaa_opportunites::evaluate(
                &regles,
                &catalogue,
                &leviers,
                &[rgaa_opportunites::Constat {
                    controle_rgaa: None,
                    mecanisme: Some(rgaa_research::MECANISME_GAP.into()),
                    actif: "https://example.invalid/page".into(),
                    origine: rgaa_opportunites::OrigineConstat::VerdictAutomatique,
                    empreinte_preuve: format!("sha256:{}", "a".repeat(64)),
                    impact_relecteur: None,
                    proposition_impact_machine: None,
                }],
                Utc::now().date_naive(),
            )
            .len(),
            1,
            "le croisement SEO applique l'offre et le levier configurés"
        );
        assert_eq!(
            parser_configuration_aeo(&configuration_aeo(false, true))
                .expect_err("une offre non validée ne doit pas être citable")
                .0,
            StatusCode::PRECONDITION_FAILED
        );
        assert_eq!(
            parser_configuration_aeo(&configuration_aeo(true, false))
                .expect_err("un levier non relu ne doit pas être utilisable")
                .0,
            StatusCode::PRECONDITION_FAILED
        );
    }

    #[test]
    fn opportunites_ne_repetent_pas_les_offres_completes() {
        let offre = rgaa_catalogue::Offre {
            id: "offre-1".into(),
            intitule: "Audit SEO".into(),
            description: "description longue".into(),
            unite: "page".into(),
            validation: None,
            prix: None,
        };
        let opportunite = || rgaa_opportunites::Opportunite {
            regle_id: "regle".into(),
            offre: offre.clone(),
            actif: "https://example.test/page".into(),
            levier_id: "levier".into(),
            pourquoi_maintenant: None,
            preuves: vec![],
            impact_relecteur: None,
            proposition_impact_machine: None,
            prix: None,
            blockers: vec![],
        };

        assert_eq!(
            offres_distinctes(&[opportunite(), opportunite()]),
            vec![offre]
        );
    }

    #[test]
    fn configuration_aeo_migration_is_scoped_and_disabled_by_default() {
        let migration =
            include_str!("../../rgaa-storage/migrations/020_organization_aeo_config.sql");
        assert!(migration.contains("org_id UUID PRIMARY KEY REFERENCES organizations(id)"));
        assert!(migration.contains("enabled BOOLEAN NOT NULL DEFAULT FALSE"));
        assert!(migration.contains("regles_toml"));
        assert!(migration.contains("catalogue_toml"));
        assert!(migration.contains("leviers_toml"));
    }

    #[test]
    fn valider_accepte_une_demande_correcte() {
        assert!(valider(&demande()).is_ok());
    }

    #[test]
    fn valider_refuse_les_valeurs_hors_bornes() {
        let mut vide = demande();
        vide.description = "   ".into();
        let mut sans_marche = demande();
        sans_marche.marche = " ".into();
        let mut zero_page = demande();
        zero_page.pages = 0;
        let mut trop_de_pages = demande();
        trop_de_pages.pages = MAX_PAGES + 1;
        let mut zero_requete = demande();
        zero_requete.requetes = 0;
        let mut trop_de_seeds = demande();
        trop_de_seeds.seeds = vec!["s".into(); MAX_SEEDS + 1];
        for invalide in [
            vide,
            sans_marche,
            zero_page,
            trop_de_pages,
            zero_requete,
            trop_de_seeds,
        ] {
            assert_eq!(
                valider(&invalide).unwrap_err().0,
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }
    }

    #[test]
    fn erreur_interne_ne_divulgue_pas_le_detail_sql() {
        let (statut, message) = erreur_interne(
            "test",
            "duplicate key value violates constraint research_plans_pkey",
        );
        assert_eq!(statut, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!message.contains("research_plans"));
    }

    #[test]
    fn estimation_arrondit_au_centime() {
        assert_eq!(estimation(3, 0.015), 0.05);
        assert_eq!(estimation(100, 0.5), 50.0);
    }

    const MIGRATION: &str = include_str!("../../rgaa-storage/migrations/016_research.sql");

    /// Sans base de données dans la CI unitaire, on vérifie au moins que chaque
    /// colonne lue ou écrite existe dans la migration `research_plans`.
    #[test]
    fn colonnes_sql_existent_dans_la_migration() {
        let table = MIGRATION
            .split("CREATE TABLE research_plans")
            .nth(1)
            .and_then(|reste| reste.split(");").next())
            .expect("table research_plans");
        let lues = colonnes!().replace('\\', "");
        let ecrites = "org_id compte_id statut description marche langue concurrents seeds pages_cibles requetes estimation_cout id";
        let noms = lues
            .split(',')
            .map(|c| {
                c.split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .split("::")
                    .next()
                    .unwrap_or_default()
            })
            .chain(ecrites.split_whitespace());
        for nom in noms {
            assert!(
                table
                    .lines()
                    .any(|l| l.trim_start().starts_with(&format!("{nom} "))),
                "colonne {nom} absente de research_plans"
            );
        }
        assert!(colonnes!().contains("estimation_cout::float8"));
    }

    fn export_gsc_json(tronque: bool) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "dimensions": ["query"],
            "rapport": {
                "lignes": [{
                    "cles": ["requete privee"],
                    "clicks": 0.0,
                    "impressions": 120.0,
                    "ctr": 0.0,
                    "position": 2.0
                }],
                "preuve_sha256": "source-fingerprint",
                "nombre_lignes": 1,
                "nombre_appels": 1,
                "tronque": tronque
            }
        }))
        .expect("fixture JSON sérialisable")
    }

    fn export_gsc_page_json() -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "dimensions": ["query", "page"],
            "rapport": {
                "lignes": [{
                    "cles": ["requete privee", "https://example.test/page"],
                    "clicks": 0.0,
                    "impressions": 120.0,
                    "ctr": 0.0,
                    "position": 2.0
                }],
                "preuve_sha256": "source-fingerprint",
                "nombre_lignes": 1,
                "nombre_appels": 1,
                "tronque": false
            }
        }))
        .expect("fixture JSON sérialisable")
    }

    #[test]
    fn import_gsc_response_pseudonymise_et_hash_le_fichier() {
        let bytes = export_gsc_json(false);
        let export = rgaa_research::importer_json(&bytes).expect("export valide");
        let response = serde_json::to_value(import_gsc_response(export)).expect("réponse JSON");
        let serialized = response.to_string();

        assert!(!serialized.contains("requete privee"));
        assert_eq!(
            response["empreinte_sha256"],
            format!("{:x}", sha2::Sha256::digest(&bytes))
        );
        assert_eq!(
            response["lignes"][0]["requete_sha256"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
        assert_eq!(response["complet"], true);
        assert!(response["constats"].is_array());
    }

    #[test]
    fn empreinte_detail_ignore_l_ordre_des_cles_jsonb_y_compris_nestee() {
        let capture =
            serde_json::json!({"outer": {"z": 1, "a": [2, {"y": true, "b": null}]}, "first": "x"});
        let relue =
            serde_json::json!({"first": "x", "outer": {"a": [2, {"b": null, "y": true}], "z": 1}});

        assert_eq!(empreinte_detail(&capture), empreinte_detail(&relue));
    }

    #[test]
    fn anciennes_empreintes_status_et_robots_survivent_a_la_relecture_jsonb() {
        let url = "https://example.test/page";
        let captured_status = serde_json::from_str::<serde_json::Value>(&format!(
            r#"{{"start_url":"{url}","final_url":null,"http_status":410,"redirect_chain":[],"sitemap_url":null}}"#
        ))
        .unwrap();
        let legacy_status_hash = format!(
            "{:x}",
            Sha256::digest(captured_status.to_string().as_bytes())
        );
        let reloaded_status = serde_json::from_str::<serde_json::Value>(&format!(
            r#"{{"final_url":null,"http_status":410,"redirect_chain":[],"sitemap_url":null,"start_url":"{url}"}}"#
        ))
        .unwrap();
        let status = DomainObservation {
            domain: AuditDomain::Seo,
            subject_url: url.into(),
            source: "audit page HEAD".into(),
            state: DomainObservationState::Issue,
            detail: reloaded_status,
            observed_at: "2026-12-13T00:00:00Z".into(),
            complete: true,
            evidence_sha256: Some(legacy_status_hash),
        };
        assert!(empreinte_detail_valide(&status));

        let captured_robot = serde_json::from_str::<serde_json::Value>(&format!(
            r#"{{"page_url":"{url}","robot":"GPTBot","control":"gptbot","access":"autorise","rule":"Allow: /","robots_url":"https://example.test/robots.txt","http_status":200,"truncated":false,"collection_sha256":"{}"}}"#,
            "a".repeat(64)
        ))
        .unwrap();
        let legacy_robot_hash = format!(
            "{:x}",
            Sha256::digest(captured_robot.to_string().as_bytes())
        );
        let reloaded_robot = serde_json::from_str::<serde_json::Value>(&format!(
            r#"{{"access":"autorise","collection_sha256":"{}","control":"gptbot","http_status":200,"page_url":"{url}","robot":"GPTBot","robots_url":"https://example.test/robots.txt","rule":"Allow: /","truncated":false}}"#,
            "a".repeat(64)
        ))
        .unwrap();
        let robot = DomainObservation {
            domain: AuditDomain::Seo,
            subject_url: url.into(),
            source: "robots.txt / GPTBot".into(),
            state: DomainObservationState::Observed,
            detail: reloaded_robot,
            observed_at: "2026-12-13T00:00:00Z".into(),
            complete: true,
            evidence_sha256: Some(legacy_robot_hash),
        };
        assert!(empreinte_detail_valide(&robot));
    }

    #[test]
    fn import_gsc_tronque_ne_publie_aucun_constat() {
        let export = rgaa_research::importer_json(&export_gsc_json(true)).expect("export valide");
        let response = serde_json::to_value(import_gsc_response(export)).expect("réponse JSON");

        assert_eq!(response["complet"], false);
        assert!(response["constats"].is_null());
    }

    #[test]
    fn cross_check_requires_matching_page_status_and_allowed_robot_proof() {
        let export = rgaa_research::importer_json(&export_gsc_page_json()).unwrap();
        let url = "https://example.test/page";
        let observations = vec![
            DomainObservation {
                domain: AuditDomain::Seo,
                subject_url: url.into(),
                source: "audit page HEAD".into(),
                state: DomainObservationState::Issue,
                detail: serde_json::json!({"start_url": url, "http_status": 404, "final_url": null}),
                observed_at: "2026-12-12T00:00:00Z".into(),
                complete: true,
                evidence_sha256: Some(empreinte_detail(
                    &serde_json::json!({"start_url": url, "http_status": 404, "final_url": null}),
                )),
            },
            DomainObservation {
                domain: AuditDomain::Seo,
                subject_url: url.into(),
                source: "robots.txt / GPTBot".into(),
                state: DomainObservationState::Observed,
                detail: serde_json::json!({"page_url": url, "robot": "GPTBot", "access": "autorise", "collection_sha256": "a".repeat(64)}),
                observed_at: "2026-12-12T00:00:00Z".into(),
                complete: true,
                evidence_sha256: Some(empreinte_detail(
                    &serde_json::json!({"page_url": url, "robot": "GPTBot", "access": "autorise", "collection_sha256": "a".repeat(64)}),
                )),
            },
        ];
        let (candidats, review) = candidats_seo(&export, &observations);
        let gaps =
            rgaa_research::confirmer_gaps(&export, &candidats, &rgaa_research::Seuils::default())
                .unwrap();

        assert_eq!(review, 0);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].url, url);
        assert_eq!(gaps[0].robot_cible, "GPTBot");
        assert_eq!(gaps[0].source_seo, "audit page HEAD");

        let redirect_detail = serde_json::json!({
            "start_url": url,
            "http_status": 302,
            "final_url": "https://example.test/destination",
        });
        let mut redirected_status = observations.clone();
        redirected_status[0].detail = redirect_detail.clone();
        redirected_status[0].evidence_sha256 = Some(empreinte_detail(&redirect_detail));
        let (candidats, review) = candidats_seo(&export, &redirected_status);
        let gaps =
            rgaa_research::confirmer_gaps(&export, &candidats, &rgaa_research::Seuils::default())
                .unwrap();
        assert_eq!(review, 0);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].statut_http, Some(302));
        assert_eq!(
            gaps[0].url_finale.as_deref(),
            Some("https://example.test/destination")
        );

        let mut normalized_urls = observations.clone();
        let explicit_default_port = "https://example.test:443/page";
        let status_detail = serde_json::json!({
            "start_url": explicit_default_port,
            "http_status": 404,
            "final_url": null,
        });
        normalized_urls[0].subject_url = explicit_default_port.into();
        normalized_urls[0].detail = status_detail.clone();
        normalized_urls[0].evidence_sha256 = Some(empreinte_detail(&status_detail));
        let robot_detail = serde_json::json!({
            "page_url": explicit_default_port,
            "robot": "GPTBot",
            "access": "autorise",
            "collection_sha256": "a".repeat(64),
        });
        normalized_urls[1].subject_url = explicit_default_port.into();
        normalized_urls[1].detail = robot_detail.clone();
        normalized_urls[1].evidence_sha256 = Some(empreinte_detail(&robot_detail));
        let (candidats, review) = candidats_seo(&export, &normalized_urls);
        assert_eq!(review, 0);
        assert_eq!(candidats.len(), 1);

        let mut unresolved_status = observations.clone();
        let unavailable_detail = serde_json::json!({
            "start_url": url,
            "http_status": 503,
            "final_url": null,
        });
        unresolved_status[0].state = DomainObservationState::NeedsReview;
        unresolved_status[0].detail = unavailable_detail.clone();
        unresolved_status[0].evidence_sha256 = Some(empreinte_detail(&unavailable_detail));
        let (candidats, review) = candidats_seo(&export, &unresolved_status);
        assert!(candidats.is_empty());
        assert_eq!(review, 1);

        let mut usable_after_unresolved = unresolved_status.clone();
        usable_after_unresolved.push(observations[0].clone());
        let (candidats, review) = candidats_seo(&export, &usable_after_unresolved);
        assert_eq!(review, 0);
        assert_eq!(candidats.len(), 1);
        assert_eq!(candidats[0].source_preuve, "audit page HEAD");

        let mut changed_robot_detail = observations.clone();
        changed_robot_detail[1].detail["rule"] = serde_json::json!("Disallow: /");
        let (candidats, _) = candidats_seo(&export, &changed_robot_detail);
        assert!(rgaa_research::confirmer_gaps(
            &export,
            &candidats,
            &rgaa_research::Seuils::default(),
        )
        .unwrap()
        .is_empty());

        let mut relabeled_robot = observations.clone();
        relabeled_robot[1].source = "robots.txt / ClaudeBot".into();
        let (candidats, review) = candidats_seo(&export, &relabeled_robot);
        assert!(candidats.is_empty());
        assert_eq!(review, 1);

        let mut transplanted_robot_page = observations.clone();
        transplanted_robot_page[1].detail["page_url"] =
            serde_json::json!("https://other.test/page");
        let (candidats, review) = candidats_seo(&export, &transplanted_robot_page);
        assert!(candidats.is_empty());
        assert_eq!(review, 1);

        let mut transplanted_status_url = observations.clone();
        transplanted_status_url[0].detail["start_url"] =
            serde_json::json!("https://other.test/page");
        let transplanted_status_detail = serde_json::json!({"start_url": "https://other.test/page", "http_status": 404, "final_url": null});
        transplanted_status_url[0].evidence_sha256 =
            Some(empreinte_detail(&transplanted_status_detail));
        let (candidats, review) = candidats_seo(&export, &transplanted_status_url);
        assert!(candidats.is_empty());
        assert_eq!(review, 1);

        let blocked_robot = DomainObservation {
            state: DomainObservationState::Issue,
            detail: serde_json::json!({"access": "bloque"}),
            ..observations[1].clone()
        };
        let (candidats, _) = candidats_seo(&export, &[observations[0].clone(), blocked_robot]);
        assert!(rgaa_research::confirmer_gaps(
            &export,
            &candidats,
            &rgaa_research::Seuils::default(),
        )
        .unwrap()
        .is_empty());

        let mut without_status_hash = observations.clone();
        without_status_hash[0].evidence_sha256 = None;
        let (candidats, review) = candidats_seo(&export, &without_status_hash);
        assert!(candidats.is_empty());
        assert_eq!(review, 1);

        let mut unknown_robot = observations.clone();
        unknown_robot[1].source = "robots.txt / UncataloguedBot".into();
        let (candidats, review) = candidats_seo(&export, &unknown_robot);
        assert!(candidats.is_empty());
        assert_eq!(review, 1);
    }

    #[test]
    fn query_only_gsc_rows_require_review_without_a_page_association() {
        let export = rgaa_research::importer_json(&export_gsc_json(false)).unwrap();
        let (candidats, review) = candidats_seo(&export, &[]);
        assert!(candidats.is_empty());
        assert_eq!(review, 1);
        assert!(rgaa_research::confirmer_gaps(
            &export,
            &candidats,
            &rgaa_research::Seuils::default(),
        )
        .unwrap()
        .is_empty());
    }
}
