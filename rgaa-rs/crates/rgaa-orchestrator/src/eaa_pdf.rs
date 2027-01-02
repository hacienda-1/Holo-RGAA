//! Bounded capture and local probing of PDFs linked from sampled public pages.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

use rgaa_obscura::{EvidenceArtifact, EvidenceRef, EvidenceStore, ObscuraError};
use rgaa_report::{
    eaa::{
        hashed_evidence_reference, EaaArtifact, EaaArtifactInventory, EaaArtifactKind,
        EaaArtifactStatus,
    },
    EaaDocumentObservation,
};
use rgaa_spider::{download_public_bytes_accounting, public_http_url, PageSummary};
use serde_json::Value;
use thiserror::Error;
use tokio::process::Command;

const MAX_PDF_CANDIDATES: usize = 100;
const MAX_PDF_CANDIDATE_SENTINEL: usize = MAX_PDF_CANDIDATES + 1;
const MAX_PDF_DOWNLOADS: usize = 10;
const MAX_TOTAL_PDF_BYTES: usize = 64 * 1024 * 1024;
pub(super) const MAX_JOURNEY_DOCUMENTS: usize = 100;
pub(super) const MAX_TOTAL_JOURNEY_DOCUMENT_BYTES: usize = 64 * 1024 * 1024;
const PDF_PROBE_TIMEOUT: Duration = Duration::from_secs(30);
const PDF_PROBE_SCRIPT: &str = include_str!("../../../tools/eaa_pdf_probe.py");

#[derive(Debug, Error)]
pub enum EaaPdfCaptureError {
    #[error("failed to write sampled-page or PDF evidence: {0}")]
    Evidence(#[from] ObscuraError),
    #[error("failed to serialize local PDF observation: {0}")]
    Json(#[from] serde_json::Error),
    #[error("PDF evidence write task failed: {0}")]
    EvidenceTask(#[from] tokio::task::JoinError),
}

/// Downloads and locally probes PDF links found on already-sampled public pages.
/// Download and probe failures are retained as review observations, not verdicts.
pub async fn capture_and_probe_public_documents(
    pages: &[PageSummary],
    inventory: &mut EaaArtifactInventory,
    evidence_store: &EvidenceStore,
) -> Result<Vec<EaaDocumentObservation>, EaaPdfCaptureError> {
    let candidates = public_pdf_candidates(pages);
    let mut observations = Vec::with_capacity(candidates.len());
    let mut downloaded_bytes = 0usize;
    let mut source_page_evidence: BTreeMap<String, EvidenceRef> = BTreeMap::new();

    for (index, (source_url, page)) in candidates.into_iter().enumerate() {
        let page_ref = if let Some(reference) = source_page_evidence.get(&page.url) {
            reference.clone()
        } else {
            let reference = write_evidence(
                evidence_store,
                EvidenceArtifact::new("eaa_pdf_source_page", page.html.as_bytes().to_vec()),
            )
            .await?;
            source_page_evidence.insert(page.url.clone(), reference.clone());
            reference
        };
        let mut observation = EaaDocumentObservation {
            source_url_sha256: hashed_evidence_reference("source-url", source_url.as_bytes())
                .strip_prefix("sha256:")
                .and_then(|reference| reference.split_once(':'))
                .map(|(digest, _)| digest.to_owned())
                .unwrap_or_default(),
            source_page_evidence: evidence_reference(&page_ref),
            source_page_truncated: page.truncated,
            document_evidence: None,
            probe_evidence: None,
            inspection_error: None,
        };

        if index == MAX_PDF_CANDIDATES {
            observation.inspection_error =
                Some("PDF candidate limit reached; this and any further links were skipped".into());
            record_public_artifact(inventory, &observation, EaaArtifactStatus::RequiresReview);
            observations.push(observation);
            continue;
        }
        if index >= MAX_PDF_DOWNLOADS {
            observation.inspection_error = Some("PDF download count limit reached".into());
            record_public_artifact(inventory, &observation, EaaArtifactStatus::RequiresReview);
            observations.push(observation);
            continue;
        }
        let (bytes, observed_url) = match download_public_bytes_accounting(
            &source_url,
            MAX_TOTAL_PDF_BYTES,
            &mut downloaded_bytes,
        )
        .await
        {
            Ok(bytes) => bytes,
            Err(error) => {
                let error = error.to_string();
                observation.inspection_error = Some(error.clone());
                let status = if error.contains("not a PDF") {
                    EaaArtifactStatus::Unsupported
                } else {
                    EaaArtifactStatus::InspectionFailed
                };
                record_public_artifact(inventory, &observation, status);
                observations.push(observation);
                continue;
            }
        };
        if !bytes[..bytes.len().min(1024)]
            .windows(5)
            .any(|window| window == b"%PDF-")
        {
            let document_ref =
                write_evidence(evidence_store, EvidenceArtifact::new("eaa_document", bytes))
                    .await?;
            observation.document_evidence = Some(evidence_reference(&document_ref));
            observation.inspection_error = Some("linked resource is not a PDF".into());
            record_public_artifact(inventory, &observation, EaaArtifactStatus::Unsupported);
            observations.push(observation);
            continue;
        }
        let pdf_ref =
            write_evidence(evidence_store, EvidenceArtifact::new("eaa_pdf", bytes)).await?;
        observation.document_evidence = Some(evidence_reference(&pdf_ref));

        match run_local_pdf_probe(Path::new(&pdf_ref.path)).await {
            Ok(mut report) => {
                if let Some(fields) = report.as_object_mut() {
                    fields.insert(
                        "source_url_sha256".into(),
                        Value::String(observation.source_url_sha256.clone()),
                    );
                    fields.insert(
                        "source_page_evidence".into(),
                        Value::String(observation.source_page_evidence.clone()),
                    );
                    fields.insert(
                        "document_evidence".into(),
                        Value::String(evidence_reference(&pdf_ref)),
                    );
                    fields.insert(
                        "observed_url_sha256".into(),
                        Value::String(
                            hashed_evidence_reference("observed-url", observed_url.as_bytes())
                                .strip_prefix("sha256:")
                                .and_then(|reference| reference.split_once(':'))
                                .map(|(digest, _)| digest.to_owned())
                                .unwrap_or_default(),
                        ),
                    );
                }
                let bytes = serde_json::to_vec(&report)?;
                let report_ref = write_evidence(
                    evidence_store,
                    EvidenceArtifact::new("eaa_pdf_probe", bytes),
                )
                .await?;
                observation.probe_evidence = Some(evidence_reference(&report_ref));
                record_public_artifact(inventory, &observation, EaaArtifactStatus::Inspected);
            }
            Err(error) => {
                observation.inspection_error = Some(error);
                record_public_artifact(
                    inventory,
                    &observation,
                    EaaArtifactStatus::InspectionFailed,
                );
            }
        }
        observations.push(observation);
    }
    Ok(observations)
}

/// Probe document evidence already captured by a journey without performing network I/O.
/// Unsupported bytes and probe failures remain explicit inventory states requiring review.
pub async fn inspect_journey_documents(
    inventory: &mut EaaArtifactInventory,
    evidence_store: &EvidenceStore,
) -> Result<(), EaaPdfCaptureError> {
    let mut inspected = 0;
    for index in 0..inventory.artifacts.len() {
        let (was_requires_review, evidence) = {
            let artifact = &inventory.artifacts[index];
            if artifact.kind != EaaArtifactKind::DigitalDocument
                || !matches!(
                    artifact.status,
                    EaaArtifactStatus::Declared
                        | EaaArtifactStatus::Observed
                        | EaaArtifactStatus::RequiresReview
                )
            {
                continue;
            }
            (
                artifact.status == EaaArtifactStatus::RequiresReview,
                artifact.evidence.clone(),
            )
        };
        if inspected >= MAX_JOURNEY_DOCUMENTS {
            inventory.artifacts[index].status = EaaArtifactStatus::RequiresReview;
            inventory.artifacts[index]
                .limitations
                .push("journey document artifact limit reached".into());
            continue;
        }
        inspected += 1;
        let mut document_reference = None;
        let mut read_error = None;
        for reference in &evidence {
            match read_evidence(evidence_store, reference).await {
                Ok(bytes) if bytes.starts_with(b"%PDF-") => {
                    document_reference = Some(reference.clone());
                    break;
                }
                Ok(_) => {}
                Err(error) => read_error = Some(error.to_string()),
            }
        }
        let Some(document_reference) = document_reference else {
            let has_evidence = !evidence.is_empty();
            let target = &mut inventory.artifacts[index];
            target.status = if was_requires_review || read_error.is_some() {
                EaaArtifactStatus::RequiresReview
            } else if has_evidence {
                EaaArtifactStatus::Unsupported
            } else {
                EaaArtifactStatus::RequiresReview
            };
            target.limitations.push(if let Some(error) = read_error {
                format!("document evidence could not be read: {error}")
            } else if has_evidence {
                "document format is unsupported by the local PDF probe".into()
            } else {
                "document evidence is missing; human review required".into()
            });
            continue;
        };
        let bytes = read_evidence(evidence_store, &document_reference).await?;
        let input = TemporaryProbeInput::create(&bytes)?;
        match run_local_pdf_probe(&input.0).await {
            Ok(mut report) => {
                if let Some(fields) = report.as_object_mut() {
                    fields.insert(
                        "document_evidence".into(),
                        Value::String(document_reference.clone()),
                    );
                }
                let report_ref = write_evidence(
                    evidence_store,
                    EvidenceArtifact::new("eaa_pdf_probe", serde_json::to_vec(&report)?),
                )
                .await?;
                let target = &mut inventory.artifacts[index];
                if !target.evidence.contains(&evidence_reference(&report_ref)) {
                    target.evidence.push(evidence_reference(&report_ref));
                }
                if !was_requires_review {
                    target.status = EaaArtifactStatus::Inspected;
                }
            }
            Err(error) => {
                let target = &mut inventory.artifacts[index];
                target.status = if was_requires_review {
                    EaaArtifactStatus::RequiresReview
                } else {
                    EaaArtifactStatus::InspectionFailed
                };
                target.limitations.push(error);
            }
        }
    }
    Ok(())
}

fn record_public_artifact(
    inventory: &mut EaaArtifactInventory,
    observation: &EaaDocumentObservation,
    status: EaaArtifactStatus,
) {
    let id = format!("pdf-{}", observation.source_url_sha256);
    let mut evidence = vec![observation.source_page_evidence.clone()];
    if let Some(reference) = &observation.document_evidence {
        evidence.push(reference.clone());
    }
    if let Some(reference) = &observation.probe_evidence {
        evidence.push(reference.clone());
    }
    let limitations = observation
        .inspection_error
        .iter()
        .cloned()
        .collect::<Vec<_>>();
    if let Some(existing) = inventory
        .artifacts
        .iter_mut()
        .find(|artifact| artifact.id == id)
    {
        existing.status = status;
        existing.evidence = evidence;
        existing.limitations = limitations;
        return;
    }
    inventory.artifacts.push(EaaArtifact {
        id,
        kind: EaaArtifactKind::DigitalDocument,
        status,
        applicability: rgaa_core::EaaApplicabilityStatus::ToEstablish,
        source: format!("sha256:{}", observation.source_url_sha256),
        context: "document linked from a sampled public page".into(),
        owner: None,
        version: None,
        observed_at: None,
        requirement_ids: Vec::new(),
        control_ids: Vec::new(),
        evidence,
        limitations,
    });
}

fn public_pdf_candidates(pages: &[PageSummary]) -> Vec<(String, &PageSummary)> {
    let mut candidates = BTreeMap::new();
    for page in pages
        .iter()
        .filter(|page| (200..300).contains(&page.status_code))
    {
        let Ok(base) = url::Url::parse(&page.url) else {
            continue;
        };
        for link in &page.links {
            let Ok(mut url) = base.join(link) else {
                continue;
            };
            if is_public_document_link(url.as_str()) {
                url.set_fragment(None);
                let url = url.to_string();
                if candidates.contains_key(&url) {
                    candidates
                        .entry(url)
                        .and_modify(|existing: &mut &PageSummary| {
                            if (&page.url, &page.html) < (&existing.url, &existing.html) {
                                *existing = page;
                            }
                        });
                } else if candidates.len() < MAX_PDF_CANDIDATE_SENTINEL {
                    candidates.insert(url, page);
                } else if candidates
                    .last_key_value()
                    .is_some_and(|(last_url, _)| url.as_str() < last_url.as_str())
                {
                    candidates.pop_last();
                    candidates.insert(url, page);
                }
            }
        }
    }
    candidates.into_iter().collect()
}

fn is_public_document_link(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    let path = url.path().to_ascii_lowercase();
    [
        ".pdf", ".html", ".htm", ".txt", ".csv", ".doc", ".docx", ".xls", ".xlsx", ".odt", ".rtf",
        ".png", ".jpg", ".jpeg", ".gif",
    ]
    .iter()
    .any(|extension| path.ends_with(extension))
        && public_http_url(raw)
}

async fn write_evidence(
    store: &EvidenceStore,
    artifact: EvidenceArtifact,
) -> Result<EvidenceRef, EaaPdfCaptureError> {
    let store = store.clone();
    Ok(tokio::task::spawn_blocking(move || store.write(artifact)).await??)
}

async fn read_evidence(
    store: &EvidenceStore,
    reference: &str,
) -> Result<Vec<u8>, EaaPdfCaptureError> {
    let store = store.clone();
    let reference = reference.to_owned();
    Ok(tokio::task::spawn_blocking(move || store.read_hashed_reference(&reference)).await??)
}

struct TemporaryProbeScript(PathBuf);

struct TemporaryProbeInput(PathBuf);

impl TemporaryProbeInput {
    fn create(bytes: &[u8]) -> Result<Self, EaaPdfCaptureError> {
        let path = std::env::temp_dir().join(format!("eaa-pdf-input-{}.pdf", uuid::Uuid::new_v4()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&path).map_err(|error| {
            EaaPdfCaptureError::Evidence(ObscuraError::Evidence(format!(
                "could not materialize journey document: {error}"
            )))
        })?;
        if let Err(error) = file.write_all(bytes) {
            let _ = std::fs::remove_file(&path);
            return Err(EaaPdfCaptureError::Evidence(ObscuraError::Evidence(
                format!("could not materialize journey document: {error}"),
            )));
        }
        Ok(Self(path))
    }
}

impl Drop for TemporaryProbeInput {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl TemporaryProbeScript {
    fn create() -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!("eaa-pdf-probe-{}.py", uuid::Uuid::new_v4()));
        let script = Self(path);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&script.0)
            .map_err(|_| "local PDF probe script could not be materialized".to_string())?;
        file.write_all(PDF_PROBE_SCRIPT.as_bytes())
            .map_err(|_| "local PDF probe script could not be written".to_string())?;
        Ok(script)
    }
}

impl Drop for TemporaryProbeScript {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn run_local_pdf_probe(pdf: &Path) -> Result<Value, String> {
    let script = TemporaryProbeScript::create()?;
    let output = tokio::time::timeout(
        PDF_PROBE_TIMEOUT,
        // The timeout drops this future, so the child must not outlive the request.
        Command::new("python3")
            .kill_on_drop(true)
            .arg(&script.0)
            .arg(pdf)
            .output(),
    )
    .await
    .map_err(|_| "local PDF probe exceeded its time limit".to_string())?
    .map_err(|_| "local PDF probe could not be started".to_string())?;
    if !output.status.success() {
        return Err("local PDF probe failed; human review required".into());
    }
    let report: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "local PDF probe returned invalid JSON".to_string())?;
    let network_access = report
        .get("network_access")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let interpretation = report
        .get("interpretation")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !network_access.starts_with("none;")
        || !interpretation
            .contains("observations only; human review required; no accessibility or EAA verdict")
        || !report.is_object()
    {
        return Err("local PDF probe did not satisfy the observation-only contract".into());
    }
    Ok(report)
}

fn evidence_reference(reference: &EvidenceRef) -> String {
    let artifact = Path::new(&reference.path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("artifact");
    format!("{}:{artifact}", reference.sha256)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_are_public_pdf_links_deduplicated_and_sorted() {
        let pages = [
            PageSummary {
                url: "https://shop.example.test/help".into(),
                html: "help capture".into(),
                links: vec!["https://shop.example.test/terms.PDF?version=1".into()],
                status_code: 200,
                truncated: false,
                headers: Default::default(),
                redirected_to: None,
            },
            PageSummary {
                url: "https://shop.example.test/checkout".into(),
                html: "checkout capture".into(),
                links: vec![
                    "../terms.PDF?version=1".into(),
                    "../terms.PDF?version=1#page=2".into(),
                    "https://127.0.0.1/private.pdf".into(),
                    "mailto:support@example.test".into(),
                ],
                status_code: 200,
                truncated: false,
                headers: Default::default(),
                redirected_to: None,
            },
        ];

        let candidates = public_pdf_candidates(&pages);
        assert_eq!(candidates.len(), 1);
        assert_eq!(
            candidates[0].0,
            "https://shop.example.test/terms.PDF?version=1"
        );
        assert_eq!(candidates[0].1.url, "https://shop.example.test/checkout");
    }

    #[test]
    fn candidate_collection_is_bounded_and_keeps_a_limit_sentinel() {
        let page = PageSummary {
            url: "https://shop.example.test/".into(),
            html: "sample".into(),
            links: (0..150)
                .rev()
                .map(|index| format!("https://shop.example.test/{index:03}.pdf"))
                .collect(),
            status_code: 200,
            truncated: false,
            headers: Default::default(),
            redirected_to: None,
        };

        let pages = [page];
        let candidates = public_pdf_candidates(&pages);
        assert_eq!(candidates.len(), MAX_PDF_CANDIDATE_SENTINEL);
        assert!(candidates[0].0.ends_with("/000.pdf"));
        assert!(candidates[MAX_PDF_CANDIDATES].0.ends_with("/100.pdf"));
    }

    #[test]
    fn candidates_include_public_unsupported_document_formats() {
        let page = PageSummary {
            url: "https://shop.example.test/".into(),
            html: "sample".into(),
            links: vec!["/terms.html".into(), "/manual.docx".into()],
            status_code: 200,
            truncated: false,
            headers: Default::default(),
            redirected_to: None,
        };
        let pages = [page];
        let candidates = public_pdf_candidates(&pages);
        assert_eq!(
            candidates
                .iter()
                .map(|(url, _)| url.as_str())
                .collect::<Vec<_>>(),
            vec![
                "https://shop.example.test/manual.docx",
                "https://shop.example.test/terms.html"
            ]
        );
    }

    #[tokio::test]
    async fn sidecar_runner_accepts_only_observation_only_json() {
        let pdf = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../rgaa-test-corpus/eaa-ecommerce/invoice-tagged.pdf");
        if std::process::Command::new("pdfinfo")
            .arg("-v")
            .output()
            .is_err()
            || std::process::Command::new("pdftotext")
                .arg("-v")
                .output()
                .is_err()
        {
            return;
        }
        let root = std::env::temp_dir().join(format!("eaa-pdf-evidence-{}", uuid::Uuid::new_v4()));
        let store = EvidenceStore::new(&root);
        let evidence = store
            .write(EvidenceArtifact::new(
                "eaa_pdf",
                std::fs::read(&pdf).expect("read local PDF fixture"),
            ))
            .expect("store local PDF fixture");
        let report = run_local_pdf_probe(Path::new(&evidence.path))
            .await
            .expect("local fixture is probed successfully");
        assert_eq!(
            report["network_access"].as_str(),
            Some("none; input is read from a local file and only local Poppler processes run")
        );
        assert!(report["interpretation"]
            .as_str()
            .unwrap_or_default()
            .contains("no accessibility or EAA verdict"));
        std::fs::remove_dir_all(root).expect("remove local evidence fixture");
    }

    #[tokio::test]
    async fn journey_documents_keep_explicit_deterministic_states() {
        if std::process::Command::new("pdfinfo")
            .arg("-v")
            .output()
            .is_err()
            || std::process::Command::new("pdftotext")
                .arg("-v")
                .output()
                .is_err()
        {
            return;
        }
        let root = std::env::temp_dir().join(format!("eaa-journey-pdf-{}", uuid::Uuid::new_v4()));
        let store = EvidenceStore::new(&root);
        let fixture_root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../rgaa-test-corpus/eaa-ecommerce");
        let entries = [
            ("tagged", "invoice-tagged.pdf", EaaArtifactStatus::Declared),
            (
                "untagged",
                "invoice-untagged.pdf",
                EaaArtifactStatus::Declared,
            ),
            (
                "scanned",
                "invoice-scanned.pdf",
                EaaArtifactStatus::Declared,
            ),
            (
                "invalid",
                "invoice-invalid.pdf",
                EaaArtifactStatus::Declared,
            ),
            (
                "unsupported",
                "invoice-unsupported.html",
                EaaArtifactStatus::Declared,
            ),
        ];
        let mut inventory = EaaArtifactInventory::default();
        for (id, name, status) in entries {
            let bytes = std::fs::read(fixture_root.join(name)).expect("local journey fixture");
            let evidence = store
                .write(EvidenceArtifact::new("journey_document", bytes))
                .expect("store journey document");
            inventory.artifacts.push(EaaArtifact {
                id: id.into(),
                kind: EaaArtifactKind::DigitalDocument,
                status,
                applicability: rgaa_core::EaaApplicabilityStatus::ToEstablish,
                source: format!("journey:{id}"),
                context: "document supplied by local journey fixture".into(),
                owner: None,
                version: None,
                observed_at: None,
                requirement_ids: Vec::new(),
                control_ids: Vec::new(),
                evidence: vec![evidence_reference(&evidence)],
                limitations: Vec::new(),
            });
        }
        inventory.artifacts.push(EaaArtifact {
            id: "missing".into(),
            kind: EaaArtifactKind::DigitalDocument,
            status: EaaArtifactStatus::Declared,
            applicability: rgaa_core::EaaApplicabilityStatus::ToEstablish,
            source: "journey:missing".into(),
            context: "document evidence intentionally absent".into(),
            owner: None,
            version: None,
            observed_at: None,
            requirement_ids: Vec::new(),
            control_ids: Vec::new(),
            evidence: Vec::new(),
            limitations: Vec::new(),
        });
        inspect_journey_documents(&mut inventory, &store)
            .await
            .expect("inspect local journey documents");
        assert_eq!(inventory.artifacts[0].status, EaaArtifactStatus::Inspected);
        assert_eq!(inventory.artifacts[1].status, EaaArtifactStatus::Inspected);
        assert_eq!(inventory.artifacts[2].status, EaaArtifactStatus::Inspected);
        assert_eq!(
            inventory.artifacts[3].status,
            EaaArtifactStatus::InspectionFailed
        );
        assert_eq!(
            inventory.artifacts[4].status,
            EaaArtifactStatus::Unsupported
        );
        assert!(inventory.artifacts[..3]
            .iter()
            .all(|artifact| artifact.evidence.len() >= 2));
        for artifact in &inventory.artifacts[..3] {
            let report = store
                .read_hashed_reference(&artifact.evidence[1])
                .expect("probe evidence remains readable");
            let report: Value = serde_json::from_slice(&report).expect("probe report is JSON");
            assert_eq!(
                report["document_evidence"].as_str(),
                Some(artifact.evidence[0].as_str())
            );
        }
        assert_eq!(inventory.artifacts[4].evidence.len(), 1);
        assert_eq!(
            inventory.artifacts[5].status,
            EaaArtifactStatus::RequiresReview
        );
        std::fs::remove_dir_all(root).expect("remove journey PDF evidence");
    }
}
