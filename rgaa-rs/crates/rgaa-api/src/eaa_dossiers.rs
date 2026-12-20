use axum::{
    body::Bytes,
    extract::{Extension, Path, State},
    http::{header, HeaderValue, StatusCode},
    response::Response,
};
use chrono::{Duration, Utc};
use rgaa_core::EaaProfile;
use rgaa_report::eaa::{render_eaa_dossier_html, EaaDossier, EaaReadinessGate};
use rgaa_storage::StorageError;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use uuid::Uuid;
use zip::{CompressionMethod, ZipArchive};

use rgaa_core::autorisation::Action;

use crate::autorisation::ensure_compte_autorise;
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
    let id = state
        .storage
        .save_eaa_dossier(auth.org_id, compte_id, &dossier_json, &body, expires_at)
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
    if serde_json::from_slice::<serde_json::Value>(dossier_bytes).map_err(|_| ())?
        != serde_json::to_value(&dossier).map_err(|_| ())?
    {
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
        validate_archive, validate_archive_entry_count_from_eocd, MAX_EAA_DOSSIER_ARCHIVE_ENTRIES,
        ZIP_EOCD_FIXED_BYTES,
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
