//! Captures service-information candidates for human review.

use std::{path::Path, process::Stdio, time::Duration};

use rgaa_obscura::{EvidenceArtifact, EvidenceStore};
use rgaa_report::eaa::{hashed_evidence_reference, AnnexVInformation};
use rgaa_spider::PageSummary;
use serde_json::{json, Value};
use thiserror::Error;
use tokio::{io::AsyncWriteExt, process::Command};

const MAX_SAMPLED_PAGES: usize = 5;
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const PROBE_SCRIPT: &str = include_str!("../../../tools/eaa_service_info_probe.py");

#[derive(Debug, Error)]
pub enum EaaServiceInfoError {
    #[error(transparent)]
    Evidence(#[from] rgaa_obscura::ObscuraError),
    #[error("service-information probe report could not be serialized")]
    Serialization(#[from] serde_json::Error),
    #[error("service-information evidence write task failed: {0}")]
    EvidenceTask(#[from] tokio::task::JoinError),
}

/// Store lexical candidates and their provenance; no candidate is an EAA verdict.
pub async fn capture_service_info_candidates(
    pages: &[PageSummary],
    assessed_at: &str,
    evidence_store: &EvidenceStore,
) -> Result<Vec<AnnexVInformation>, EaaServiceInfoError> {
    let mut information = Vec::new();
    for page in pages.iter().take(MAX_SAMPLED_PAGES) {
        let page_evidence = write_evidence(
            evidence_store,
            EvidenceArtifact::new("eaa_service_info_source", page.html.as_bytes().to_vec()),
        )
        .await?;
        let page_reference = evidence_reference(&page_evidence);
        let source_url_hash = hashed_evidence_reference("source-url", page.url.as_bytes());
        let artifact_id = Path::new(&page_evidence.path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("unknown.bin");
        let report = if (200..300).contains(&page.status_code) {
            run_probe(page.html.as_bytes(), artifact_id)
                .await
                .unwrap_or_else(|error| json!({"probe_error": error, "topics": {}}))
        } else {
            json!({
                "probe_error": format!("page response status {} is not successful", page.status_code),
                "topics": {}
            })
        };
        let mut report = report;
        if let Some(fields) = report.as_object_mut() {
            fields.insert(
                "source_page_evidence".into(),
                Value::String(page_reference.clone()),
            );
            fields.insert(
                "source_url_sha256".into(),
                Value::String(source_url_hash.clone()),
            );
            fields.insert("page_capture_truncated".into(), Value::Bool(page.truncated));
        }
        let report_bytes = serde_json::to_vec(&report)?;
        let report_evidence = write_evidence(
            evidence_store,
            EvidenceArtifact::new("eaa_service_info_probe", report_bytes),
        )
        .await?;
        let source = format!(
            "{source_url_hash}; page={page_reference}; probe={}",
            evidence_reference(&report_evidence)
        );

        if report.get("probe_error").is_some() {
            information.push(AnnexVInformation {
                topic: "Inventaire d’information du service indisponible".into(),
                content: "La capture n’a pas pu être analysée; revue humaine requise.".into(),
                source,
                recorded_at: assessed_at.to_owned(),
            });
        } else if let Some(topics) = report.get("topics").and_then(Value::as_object) {
            for (topic, observation) in topics {
                let state = observation
                    .get("candidate_state")
                    .and_then(Value::as_str)
                    .unwrap_or("probe_unavailable");
                let signals = observation
                    .get("matched_signal_ids")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                let snapshot_limit = if page.truncated {
                    " La capture de page était tronquée."
                } else {
                    ""
                };
                let scoped_absence = if state == "no_candidate_found_in_snapshot" {
                    " Aucun candidat lexical dans cette capture ne prouve l’absence de l’information sur le service."
                } else {
                    ""
                };
                information.push(AnnexVInformation {
                    topic: format!("Candidat d’information du service : {topic}"),
                    content: format!(
                        "État technique : {state}; signaux : {}. Revue humaine requise; aucune conclusion d’accessibilité ou EAA.{scoped_absence}{snapshot_limit}",
                        if signals.is_empty() { "aucun".into() } else { signals }
                    ),
                    source: source.clone(),
                    recorded_at: assessed_at.to_owned(),
                });
            }
            let channels = report
                .get("contact_channel_candidates")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            if !channels.is_empty() {
                information.push(AnnexVInformation {
                    topic: "Canaux de contact candidats (inventaire distinct)".into(),
                    content: format!(
                        "Canaux détectés : {channels}. Leur présence ne prouve ni l’accessibilité du support ni la conformité; revue humaine requise."
                    ),
                    source,
                    recorded_at: assessed_at.to_owned(),
                });
            }
        } else {
            information.push(AnnexVInformation {
                topic: "Inventaire d’information du service indisponible".into(),
                content: "La capture n’a pas pu être analysée; revue humaine requise.".into(),
                source,
                recorded_at: assessed_at.to_owned(),
            });
        }
    }
    if pages.len() > MAX_SAMPLED_PAGES {
        information.push(AnnexVInformation {
            topic: "Limite d’échantillonnage des pages".into(),
            content: format!(
                "{} page(s) n’ont pas été inventoriées; aucune absence d’information ne peut en être déduite.",
                pages.len() - MAX_SAMPLED_PAGES
            ),
            source: "limite technique du probe local".into(),
            recorded_at: assessed_at.to_owned(),
        });
    }
    Ok(information)
}

async fn write_evidence(
    store: &EvidenceStore,
    artifact: EvidenceArtifact,
) -> Result<rgaa_obscura::EvidenceRef, EaaServiceInfoError> {
    let store = store.clone();
    Ok(tokio::task::spawn_blocking(move || store.write(artifact)).await??)
}

async fn run_probe(html: &[u8], artifact_id: &str) -> Result<Value, String> {
    let result = tokio::time::timeout(PROBE_TIMEOUT, async {
        let mut child = Command::new("python3")
            // Timeout drops this future; the probe must not outlive the request.
            .kill_on_drop(true)
            .arg("-c")
            .arg(PROBE_SCRIPT)
            .arg("--stdin")
            .arg(artifact_id)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "service-information probe could not be started")?;
        child
            .stdin
            .take()
            .ok_or("service-information probe has no input pipe")?
            .write_all(html)
            .await
            .map_err(|_| "service-information snapshot could not be passed to the probe")?;
        let output = child
            .wait_with_output()
            .await
            .map_err(|_| "service-information probe did not return")?;
        if !output.status.success() {
            return Err("service-information probe rejected the snapshot");
        }
        let report: Value = serde_json::from_slice(&output.stdout)
            .map_err(|_| "service-information probe returned invalid JSON")?;
        if report.get("network_access").and_then(Value::as_str)
            != Some("none; reads only the supplied local HTML snapshot")
            || report
                .get("interpretation")
                .and_then(Value::as_str)
                != Some("phrase inventory only; human review required; no legal or accessibility verdict")
        {
            return Err("service-information probe did not satisfy its observation-only contract");
        }
        Ok(report)
    })
    .await
    .map_err(|_| "service-information probe timed out")?;
    result.map_err(str::to_owned)
}

fn evidence_reference(reference: &rgaa_obscura::EvidenceRef) -> String {
    let artifact = Path::new(&reference.path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("unknown.bin");
    format!("{}:{artifact}", reference.sha256)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn failed_page_probe_emits_an_unavailable_row_with_evidence_provenance() {
        let root = std::env::temp_dir().join(format!("eaa-service-info-{}", uuid::Uuid::new_v4()));
        let store = EvidenceStore::new(&root);
        let pages = [PageSummary {
            url: "https://shop.example/failed".into(),
            html: "unavailable snapshot".into(),
            links: vec![],
            status_code: 503,
            truncated: false,
            headers: Default::default(),
            redirected_to: None,
        }];
        let rows = capture_service_info_candidates(&pages, "2026-12-10T12:00:00Z", &store)
            .await
            .expect("failed probe remains reportable");

        assert_eq!(rows.len(), 1);
        assert!(rows[0].topic.contains("indisponible"));
        assert!(rows[0].source.contains("page=sha256:"));
        assert!(rows[0].source.contains("probe=sha256:"));
        std::fs::remove_dir_all(root).expect("temporary evidence is removed");
    }

    #[tokio::test]
    async fn sampled_page_candidates_are_hashed_and_never_claim_accessibility() {
        let root = std::env::temp_dir().join(format!("eaa-service-info-{}", uuid::Uuid::new_v4()));
        let store = EvidenceStore::new(&root);
        let pages = [PageSummary {
            url: "https://shop.example/accessibility".into(),
            html: "<main><h1>Accessibilité du service</h1><p>Lecteur d'écran</p><a href=\"mailto:help@example.test\">service client</a></main>".into(),
            links: vec![],
            status_code: 200,
            truncated: false,
            headers: Default::default(),
            redirected_to: None,
        }];

        let results = capture_service_info_candidates(&pages, "2026-12-10T12:00:00Z", &store)
            .await
            .expect("probe evidence is stored");

        assert!(results.iter().any(|item| {
            item.topic.contains("accessibility_information")
                && item.content.contains("candidate_found")
                && item
                    .content
                    .contains("aucune conclusion d’accessibilité ou EAA")
                && item.source.contains("sha256:")
        }));
        assert!(results.iter().any(|item| {
            item.topic.contains("Canaux de contact")
                && item.content.contains("ne prouve ni l’accessibilité")
        }));
        assert!(results
            .iter()
            .all(|item| !item.content.contains("conforme")));
        std::fs::remove_dir_all(root).expect("temporary evidence is removed");
    }
}
