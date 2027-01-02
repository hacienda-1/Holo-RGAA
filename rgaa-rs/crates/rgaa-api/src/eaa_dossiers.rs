use axum::{
    body::Bytes,
    extract::{Extension, Path, State},
    http::{header, HeaderValue, StatusCode},
    response::Response,
};
use chrono::{Duration, Utc};
use rgaa_core::eaa_approbation::{
    verifier_decision, ConclusionProposee, Empreinte, EtatDossier, EvenementEaa, RefusDecision,
    StatutConclusion, JURIDICTION_V1,
};
use rgaa_core::EaaProfile;
use rgaa_report::eaa::{render_eaa_dossier_html, EaaDossier, EaaReadinessGate};
use rgaa_storage::StorageError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use uuid::Uuid;
use zip::{CompressionMethod, ZipArchive};

use rgaa_core::autorisation::Action;

use crate::autorisation::{ensure_compte_autorise, ensure_signataire_eaa, identite_depuis_auth};
use crate::{routes::AuthContext, AppState};

const MAX_EAA_DOSSIER_ARCHIVE_ENTRIES: usize = 4096;
const ZIP_EOCD_FIXED_BYTES: usize = 22;
const ZIP_EOCD_MAX_COMMENT_BYTES: usize = u16::MAX as usize;

#[derive(Debug, Serialize)]
pub struct EaaDossierCreated {
    pub id: Uuid,
    pub created_at: chrono::DateTime<Utc>,
    pub expires_at: chrono::DateTime<Utc>,
}

pub async fn create(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(compte_id): Path<Uuid>,
    body: Bytes,
) -> Result<axum::Json<EaaDossierCreated>, StatusCode> {
    ensure_compte_autorise(&auth, compte_id, Action::GererCompte)?;
    let retention_days = state
        .eaa_retention_days
        .filter(|days| *days > 0)
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    if body.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    if body.len() as u64 > rgaa_orchestrator::eaa_dossier::MAX_EAA_DOSSIER_ARCHIVE_BYTES {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let dossier = validate_archive(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
    let created_at = Utc::now();
    let retention =
        Duration::try_days(i64::from(retention_days)).ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let expires_at = created_at
        .checked_add_signed(retention)
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let dossier_json =
        serde_json::to_value(&dossier).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let profile = EaaProfile::embedded().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let propose = EvenementEaa {
        seq: 1,
        etat: EtatDossier::Propose,
        acteur: identite_depuis_auth(&auth),
        horodatage: created_at,
        dossier_hash: format!("{:x}", Sha256::digest(&body)),
        empreinte: empreinte(&profile, &dossier)?,
        motif: None,
    };
    let id = state
        .storage
        .save_eaa_dossier(
            auth.org_id,
            compte_id,
            &dossier_json,
            &body,
            expires_at,
            &propose,
        )
        .await
        .map_err(map_storage_error)?;
    Ok(axum::Json(EaaDossierCreated {
        id,
        created_at,
        expires_at,
    }))
}

pub async fn download(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path((compte_id, dossier_id)): Path<(Uuid, Uuid)>,
) -> Result<Response, StatusCode> {
    ensure_compte_autorise(&auth, compte_id, Action::Lire)?;
    let stored = state
        .storage
        .get_eaa_dossier(auth.org_id, compte_id, dossier_id)
        .await
        .map_err(map_storage_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let mut response = Response::new(axum::body::Body::from(stored.archive));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!(
            "attachment; filename=\"eaa-dossier-{}.zip\"",
            stored.id
        ))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
    );
    Ok(response)
}

/// State of a stored dossier: its proposed conclusion and full journal.
#[derive(Debug, Serialize)]
pub struct EaaDossierJournal {
    pub etat: EtatDossier,
    /// Hash the signatory must send back with a decision.
    pub dossier_hash: String,
    /// Always false: opposable publication is disabled (#811).
    pub opposable: bool,
    pub conclusion: ConclusionProposee,
    pub evenements: Vec<EvenementEaa>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EaaDecision {
    /// `approuve` or `rejete`.
    pub decision: EtatDossier,
    pub dossier_hash: String,
    pub motif: Option<String>,
}

pub async fn journal(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path((compte_id, dossier_id)): Path<(Uuid, Uuid)>,
) -> Result<axum::Json<EaaDossierJournal>, StatusCode> {
    ensure_compte_autorise(&auth, compte_id, Action::Lire)?;
    Ok(axum::Json(
        current_journal(&state, auth.org_id, compte_id, dossier_id)
            .await?
            .0,
    ))
}

/// A signatory approves or rejects. Approval never makes the conclusion
/// opposable.
pub async fn decide(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path((compte_id, dossier_id)): Path<(Uuid, Uuid)>,
    axum::Json(input): axum::Json<EaaDecision>,
) -> Result<axum::Json<EaaDossierJournal>, (StatusCode, String)> {
    let status = |code: StatusCode| (code, String::new());
    ensure_signataire_eaa(&auth, compte_id).map_err(status)?;
    let (mut journal, courante, remplace) =
        current_journal(&state, auth.org_id, compte_id, dossier_id)
            .await
            .map_err(status)?;
    if input.dossier_hash != journal.dossier_hash {
        return Err((
            StatusCode::CONFLICT,
            RefusDecision::HashDifferent.to_string(),
        ));
    }
    let profile = EaaProfile::embedded().map_err(|_| status(StatusCode::INTERNAL_SERVER_ERROR))?;
    // Recomputed now: the stored one may rest on a source since withdrawn.
    let statut = match journal.conclusion.statut {
        StatutConclusion::NonEvalue => StatutConclusion::NonEvalue,
        StatutConclusion::Proposee => {
            profile
                .conclusion_proposee(JURIDICTION_V1, &Utc::now().to_rfc3339(), [])
                .statut
        }
    };
    verifier_decision(
        journal.etat,
        input.decision,
        input.motif.as_deref(),
        statut,
        remplace,
    )
    .map_err(|refus| {
        let code = match refus {
            RefusDecision::DecisionInvalide | RefusDecision::MotifManquant => {
                StatusCode::BAD_REQUEST
            }
            _ => StatusCode::CONFLICT,
        };
        (code, refus.to_string())
    })?;
    let event = EvenementEaa {
        seq: journal.evenements.last().map_or(1, |event| event.seq + 1),
        etat: input.decision,
        acteur: identite_depuis_auth(&auth),
        horodatage: Utc::now(),
        dossier_hash: input.dossier_hash,
        empreinte: courante,
        motif: input.motif,
    };
    if !state
        .storage
        .append_eaa_dossier_event(auth.org_id, compte_id, dossier_id, &event)
        .await
        .map_err(|error| status(map_storage_error(error)))?
    {
        return Err(status(StatusCode::CONFLICT));
    }
    journal.etat = event.etat;
    journal.evenements.push(event);
    Ok(axum::Json(journal))
}

/// Reads a dossier's journal, first journaling the reopening owed when a
/// source, the mapping or the evidence changed. Also returns the current
/// fingerprint and whether a newer dossier replaced this one's evidence.
async fn current_journal(
    state: &AppState,
    org_id: Uuid,
    compte_id: Uuid,
    dossier_id: Uuid,
) -> Result<(EaaDossierJournal, Empreinte, bool), StatusCode> {
    let stored = state
        .storage
        .get_eaa_dossier(org_id, compte_id, dossier_id)
        .await
        .map_err(map_storage_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let parse = |value| {
        serde_json::from_value::<EaaDossier>(value).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
    };
    let dossier = parse(stored.dossier)?;
    let latest = state
        .storage
        .latest_eaa_dossier(org_id, compte_id, &dossier.service_id)
        .await
        .map_err(map_storage_error)?
        .map(parse)
        .transpose()?;
    let profile = EaaProfile::embedded().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let courante = empreinte(&profile, latest.as_ref().unwrap_or(&dossier))?;
    let remplace = courante.preuves != empreinte(&profile, &dossier)?.preuves;
    let mut evenements = state
        .storage
        .eaa_dossier_events(org_id, compte_id, dossier_id)
        .await
        .map_err(map_storage_error)?;
    if let Some(reouvert) = evenements
        .last()
        .and_then(|last| last.reouverture(&courante, Utc::now()))
    {
        if !state
            .storage
            .append_eaa_dossier_event(org_id, compte_id, dossier_id, &reouvert)
            .await
            .map_err(map_storage_error)?
        {
            return Err(StatusCode::CONFLICT);
        }
        evenements.push(reouvert);
    }
    let journal = EaaDossierJournal {
        etat: evenements
            .last()
            .map_or(EtatDossier::Propose, |event| event.etat),
        dossier_hash: format!("{:x}", Sha256::digest(&stored.archive)),
        opposable: false,
        conclusion: dossier.conclusion,
        evenements,
    };
    Ok((journal, courante, remplace))
}

fn empreinte(profile: &EaaProfile, dossier: &EaaDossier) -> Result<Empreinte, StatusCode> {
    fn hash(value: &impl Serialize) -> Result<String, StatusCode> {
        let bytes = serde_json::to_vec(value).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok(format!("{:x}", Sha256::digest(bytes)))
    }
    let preuves: std::collections::BTreeSet<&str> = dossier_evidence(dossier).collect();
    Ok(Empreinte {
        sources: hash(&profile.sources)?,
        mapping: hash(&(&profile.requirement, &profile.technical_crosswalk))?,
        preuves: hash(&preuves)?,
    })
}

fn validate_archive(bytes: &[u8]) -> Result<EaaDossier, ()> {
    validate_archive_entry_count_from_eocd(bytes)?;
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| ())?;
    validate_archive_entry_count(archive.len())?;
    let mut entries = std::collections::BTreeMap::new();
    let mut uncompressed_total = 0usize;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(|_| ())?;
        if file.compression() != CompressionMethod::Stored || file.is_dir() {
            return Err(());
        }
        let name = file.name().map_err(|_| ())?.into_owned();
        let allowed = matches!(
            name.as_str(),
            "dossier.json" | "dossier.html" | "crosswalk.json"
        ) || name
            .strip_prefix("evidence/")
            .is_some_and(|artifact| !artifact.is_empty() && !artifact.contains('/'));
        if !allowed || entries.contains_key(&name) {
            return Err(());
        }
        uncompressed_total = uncompressed_total
            .checked_add(usize::try_from(file.size()).map_err(|_| ())?)
            .filter(|total| {
                *total as u64 <= rgaa_orchestrator::eaa_dossier::MAX_EAA_DOSSIER_ARCHIVE_BYTES
            })
            .ok_or(())?;
        let mut content = Vec::new();
        file.read_to_end(&mut content).map_err(|_| ())?;
        entries.insert(name, content);
    }

    let dossier_bytes = entries.get("dossier.json").ok_or(())?;
    let dossier: EaaDossier = serde_json::from_slice(dossier_bytes).map_err(|_| ())?;
    let raw_dossier = serde_json::from_slice::<serde_json::Value>(dossier_bytes).map_err(|_| ())?;
    if !matches_canonical_dossier_json(&raw_dossier, &dossier)? {
        return Err(());
    }
    let profile = EaaProfile::embedded().map_err(|_| ())?;
    EaaReadinessGate::check(&profile, &dossier).map_err(|_| ())?;
    let expected_html = render_eaa_dossier_html(&profile, &dossier).map_err(|_| ())?;
    if entries.get("dossier.html") != Some(&expected_html.into_bytes())
        || serde_json::from_slice::<serde_json::Value>(entries.get("crosswalk.json").ok_or(())?)
            .map_err(|_| ())?
            != serde_json::to_value(&profile.technical_crosswalk).map_err(|_| ())?
    {
        return Err(());
    }
    let mut expected_entries = std::collections::BTreeSet::from([
        "dossier.json".to_owned(),
        "dossier.html".to_owned(),
        "crosswalk.json".to_owned(),
    ]);
    for reference in dossier_evidence(&dossier) {
        let (digest, artifact_id) = reference
            .strip_prefix("sha256:")
            .and_then(|value| value.split_once(':'))
            .filter(|(digest, id)| {
                digest.len() == 64
                    && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
                    && !id.is_empty()
                    && !id.contains('/')
                    && !id.contains('\\')
                    && *id != "."
                    && *id != ".."
                    && !id.chars().any(char::is_control)
            })
            .ok_or(())?;
        let content = entries.get(&format!("evidence/{artifact_id}")).ok_or(())?;
        let actual = format!("{:x}", Sha256::digest(content));
        if actual != digest {
            return Err(());
        }
        expected_entries.insert(format!("evidence/{artifact_id}"));
    }
    if entries
        .keys()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        != expected_entries
    {
        return Err(());
    }
    Ok(dossier)
}

fn matches_canonical_dossier_json(
    raw_dossier: &serde_json::Value,
    dossier: &EaaDossier,
) -> Result<bool, ()> {
    let canonical = serde_json::to_value(dossier).map_err(|_| ())?;
    let mut normalized = raw_dossier.clone();
    let normalized_object = normalized.as_object_mut().ok_or(())?;
    let canonical_object = canonical.as_object().ok_or(())?;
    for field in [
        "public_information",
        "document_observations",
        "artifact_inventory",
        "product_inventory",
    ] {
        if !normalized_object.contains_key(field) {
            normalized_object.insert(
                field.to_owned(),
                canonical_object.get(field).cloned().ok_or(())?,
            );
        }
    }
    Ok(normalized == canonical)
}

fn validate_archive_entry_count(count: usize) -> Result<(), ()> {
    if count > MAX_EAA_DOSSIER_ARCHIVE_ENTRIES {
        return Err(());
    }
    Ok(())
}

fn validate_archive_entry_count_from_eocd(bytes: &[u8]) -> Result<(), ()> {
    if bytes.len() < ZIP_EOCD_FIXED_BYTES {
        return Err(());
    }
    let search_start = bytes
        .len()
        .saturating_sub(ZIP_EOCD_FIXED_BYTES + ZIP_EOCD_MAX_COMMENT_BYTES);
    let last_start = bytes.len() - ZIP_EOCD_FIXED_BYTES;
    let mut found_eocd = false;
    for start in (search_start..=last_start).rev() {
        if bytes.get(start..start + 4) != Some(b"PK\x05\x06") {
            continue;
        }
        let comment_len = usize::from(u16::from_le_bytes([bytes[start + 20], bytes[start + 21]]));
        if start + ZIP_EOCD_FIXED_BYTES + comment_len > bytes.len() {
            continue;
        }
        found_eocd = true;
        let disk_number = u16::from_le_bytes([bytes[start + 4], bytes[start + 5]]);
        let central_directory_disk = u16::from_le_bytes([bytes[start + 6], bytes[start + 7]]);
        // ZipArchive rejects multi-disk archives before allocating its entry table.
        if disk_number != central_directory_disk {
            continue;
        }
        let entries = usize::from(u16::from_le_bytes([bytes[start + 10], bytes[start + 11]]));
        validate_archive_entry_count(entries)?;
    }
    found_eocd.then_some(()).ok_or(())
}

fn dossier_evidence(dossier: &EaaDossier) -> impl Iterator<Item = &str> {
    dossier
        .applicability_review
        .iter()
        .flat_map(|review| review.evidence.iter())
        .chain(
            dossier
                .public_information
                .iter()
                .flat_map(|row| row.evidence.iter()),
        )
        .map(String::as_str)
        .chain(dossier.annex_v_information.iter().flat_map(|row| {
            row.source.split("; ").filter_map(|part| {
                part.strip_prefix("page=")
                    .or_else(|| part.strip_prefix("probe="))
                    .filter(|reference| reference.starts_with("sha256:"))
            })
        }))
        .chain(dossier.document_observations.iter().flat_map(|row| {
            std::iter::once(&row.source_page_evidence)
                .chain(row.document_evidence.iter())
                .chain(row.probe_evidence.iter())
                .map(String::as_str)
        }))
        .chain(dossier.requirements.iter().flat_map(|record| {
            record
                .applicability
                .iter()
                .flat_map(|review| review.evidence.iter())
                .chain(
                    record
                        .measurement
                        .iter()
                        .flat_map(|measurement| measurement.evidence.iter()),
                )
                .chain(
                    record
                        .exception
                        .iter()
                        .flat_map(|exception| exception.evidence.iter()),
                )
                .map(String::as_str)
        }))
        .chain(
            dossier
                .artifact_inventory
                .artifacts
                .iter()
                .flat_map(|artifact| artifact.evidence.iter())
                .map(String::as_str),
        )
        .chain(
            dossier
                .product_inventory
                .iter()
                .flat_map(|item| item.evidence.iter())
                .map(String::as_str),
        )
}

fn map_storage_error(error: StorageError) -> StatusCode {
    match error {
        StorageError::NotFound(_) => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        dossier_evidence, matches_canonical_dossier_json, validate_archive,
        validate_archive_entry_count_from_eocd, MAX_EAA_DOSSIER_ARCHIVE_ENTRIES,
        ZIP_EOCD_FIXED_BYTES,
    };
    use rgaa_core::{EaaApplicabilityStatus, EaaProfile};
    use rgaa_report::eaa::{
        conclusion_du_dossier, EaaArtifact, EaaArtifactInventory, EaaArtifactKind,
        EaaArtifactStatus, EaaDossier, EaaProductCategory, EaaProductInventoryItem,
        EaaProductReview,
    };
    use std::io::{Cursor, Write};
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn archive_with_entry(name: &str, bytes: &[u8]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file(name, SimpleFileOptions::default())
            .expect("start archive entry");
        writer.write_all(bytes).expect("write archive entry");
        writer.finish().expect("finish archive").into_inner()
    }

    fn archive_with_entry_count(count: usize) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for index in 0..count {
            writer
                .start_file(
                    format!("evidence/{index}"),
                    SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
                )
                .expect("start archive entry");
        }
        writer.finish().expect("finish archive").into_inner()
    }

    #[test]
    fn dossier_archive_manifest_includes_artifact_inventory_evidence() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let evidence = format!("sha256:{}:artifact.bin", "a".repeat(64));
        let product_evidence = format!("sha256:{}:product.bin", "b".repeat(64));
        let dossier = EaaDossier {
            conclusion: conclusion_du_dossier(&profile, "2026-12-31", &[]),
            service_id: "service-1".into(),
            profile_id: profile.profile.id.to_string(),
            profile_version: profile.profile.version.clone(),
            reference_version: "draft".into(),
            lever_reference: "eaa-2019-882".into(),
            lever_version: "synthetic-1".into(),
            lever_reviewed_at: "2026-12-31".into(),
            assessed_at: "2026-12-31".into(),
            limitations: vec!["technical draft".into()],
            applicability_review: None,
            requirements: vec![],
            annex_v_information: vec![],
            public_information: vec![],
            document_observations: vec![],
            artifact_inventory: EaaArtifactInventory {
                schema_version: "1".into(),
                artifacts: vec![EaaArtifact {
                    id: "artifact-1".into(),
                    kind: EaaArtifactKind::DigitalDocument,
                    status: EaaArtifactStatus::Observed,
                    applicability: EaaApplicabilityStatus::ToEstablish,
                    source: "operator-inventory".into(),
                    context: "public terms".into(),
                    owner: None,
                    version: None,
                    observed_at: None,
                    requirement_ids: vec![],
                    control_ids: vec![],
                    evidence: vec![evidence.clone()],
                    limitations: vec![],
                }],
            },
            product_inventory: vec![EaaProductInventoryItem {
                category: EaaProductCategory::Product,
                supplier: "supplier".into(),
                model_version: "v1".into(),
                version_observed_at: "2026-12-10".into(),
                role_functions: "checkout".into(),
                owner: "team".into(),
                provenance: "contract".into(),
                outcome: rgaa_core::EaaTechnicalOutcome::NoFindingObserved,
                review: Some(EaaProductReview {
                    model_version: "v1".into(),
                    reviewed_by: "reviewer".into(),
                    reviewed_at: "2026-12-31".into(),
                }),
                evidence: vec![product_evidence.clone()],
                linked_service_functions: vec!["checkout".into()],
                linked_artifacts: vec!["artifact-1".into()],
                linked_iiia_mappings: vec!["eaa:annex-i-iii-a".into()],
            }],
            retention_policies: vec![],
        };

        assert!(dossier_evidence(&dossier).any(|reference| reference == evidence));
        assert!(dossier_evidence(&dossier).any(|reference| reference == product_evidence));
    }

    #[test]
    fn legacy_dossier_json_allows_omitted_default_fields_but_rejects_unknown_fields() {
        let profile = EaaProfile::embedded().expect("embedded profile loads");
        let dossier = conclusion_du_dossier(&profile, "2026-12-31", &[]);
        let mut json = serde_json::json!({
            "service_id": "service-1",
            "profile_id": profile.profile.id.to_string(),
            "profile_version": profile.profile.version,
            "reference_version": "draft",
            "lever_reference": "eaa-2019-882",
            "lever_version": "synthetic-1",
            "lever_reviewed_at": "2026-12-31",
            "assessed_at": "2026-12-31",
            "limitations": ["technical draft"],
            "applicability_review": null,
            "requirements": [],
            "annex_v_information": [],
            "retention_policies": [],
            "conclusion": dossier,
        });
        let restored: EaaDossier =
            serde_json::from_value(json.clone()).expect("legacy dossier loads");
        assert!(matches_canonical_dossier_json(&json, &restored).expect("canonical comparison"));

        json["unexpected"] = serde_json::Value::Bool(true);
        assert!(!matches_canonical_dossier_json(&json, &restored).expect("canonical comparison"));
    }

    #[test]
    fn archive_import_fails_closed_for_non_zip_input() {
        assert!(validate_archive(b"not a zip archive").is_err());
        assert!(validate_archive(&[]).is_err());
        assert!(validate_archive(&archive_with_entry("dossier.json", b"{}")).is_err());
    }

    #[test]
    fn archive_entry_count_is_bounded_before_zip_parsing() {
        let archive = archive_with_entry_count(MAX_EAA_DOSSIER_ARCHIVE_ENTRIES + 1);
        assert!(validate_archive_entry_count_from_eocd(&archive).is_err());
    }

    #[test]
    fn eocd_magic_in_a_valid_comment_does_not_trigger_the_limit() {
        let mut archive = archive_with_entry("evidence/a", b"");
        let eocd = archive.len() - ZIP_EOCD_FIXED_BYTES;
        archive[eocd + 20..eocd + 22].copy_from_slice(&22u16.to_le_bytes());
        let mut comment = [0u8; ZIP_EOCD_FIXED_BYTES];
        comment[..4].copy_from_slice(b"PK\x05\x06");
        archive.extend_from_slice(&comment);

        assert!(validate_archive_entry_count_from_eocd(&archive).is_ok());
    }

    #[test]
    fn oversized_eocd_in_a_comment_is_rejected_before_zip_parsing() {
        let mut archive = archive_with_entry("evidence/a", b"");
        let eocd = archive.len() - ZIP_EOCD_FIXED_BYTES;
        archive[eocd + 20..eocd + 22].copy_from_slice(&22u16.to_le_bytes());
        let mut comment = [0u8; ZIP_EOCD_FIXED_BYTES];
        comment[..4].copy_from_slice(b"PK\x05\x06");
        comment[10..12].copy_from_slice(&u16::MAX.to_le_bytes());
        archive.extend_from_slice(&comment);

        assert!(validate_archive_entry_count_from_eocd(&archive).is_err());
    }

    #[test]
    fn truncated_eocd_fails_before_zip_parsing() {
        assert!(validate_archive_entry_count_from_eocd(b"PK\x05\x06").is_err());
    }

    #[test]
    fn zip64_entry_count_sentinel_is_rejected_before_zip_parsing() {
        let mut archive = archive_with_entry("evidence/a", b"");
        let eocd = archive.len() - ZIP_EOCD_FIXED_BYTES;
        archive[eocd + 10..eocd + 12].copy_from_slice(&u16::MAX.to_le_bytes());
        archive[eocd + 12..eocd + 16].copy_from_slice(&u32::MAX.to_le_bytes());

        assert!(validate_archive_entry_count_from_eocd(&archive).is_err());
    }

    #[test]
    fn multi_disk_archive_is_rejected_by_zip_parser_before_entry_allocation() {
        let mut archive = archive_with_entry("evidence/a", b"");
        let eocd = archive.len() - ZIP_EOCD_FIXED_BYTES;
        archive[eocd + 4..eocd + 6].copy_from_slice(&1u16.to_le_bytes());

        assert!(validate_archive_entry_count_from_eocd(&archive).is_ok());
        assert!(validate_archive(&archive).is_err());
    }
}
