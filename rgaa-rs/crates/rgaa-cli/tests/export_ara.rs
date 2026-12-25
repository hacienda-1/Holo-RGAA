//! `rgaa export ara` against a stub of Ara's REST API (#433).

use std::sync::{Arc, Mutex};

use rgaa_cli::commands::export::{self, AraArgs};
use rgaa_cli::commands::CommonArgs;
use rgaa_core::{
    AuditResult, Classification, CriterionResult, CriterionStatus, PageResult, ReviewEvent,
};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Serves canned Ara answers and records every `(request line, JSON body)`.
async fn stub_ara() -> (String, Arc<Mutex<Vec<(String, Value)>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buffer = Vec::new();
            let (head, body) = loop {
                let mut chunk = [0u8; 4096];
                let read = socket.read(&mut chunk).await.expect("read");
                buffer.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&buffer).into_owned();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length = head
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length: ")
                                .map(str::to_owned)
                        })
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if body.len() >= length {
                        break (head.to_owned(), body.to_owned());
                    }
                }
            };
            let line = head.lines().next().unwrap_or_default().to_owned();
            log.lock().expect("log").push((
                line.clone(),
                serde_json::from_str(&body).unwrap_or(Value::Null),
            ));
            let answer = if line.starts_with("POST /audits ") {
                json!({
                    "editUniqueId": "edit-1", "consultUniqueId": "consult-1",
                    "transverseElementsPageId": 100,
                    // Out of order on purpose: the client must sort by `order`.
                    "pages": [
                        {"id": 202, "order": 1, "name": "b", "url": "b"},
                        {"id": 201, "order": 0, "name": "a", "url": "a"}
                    ]
                })
                .to_string()
            } else {
                String::new()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
            socket.write_all(response.as_bytes()).await.expect("write");
        }
    });
    (base, seen)
}

fn decided(id: &str, verified: CriterionStatus) -> CriterionResult {
    CriterionResult {
        criterion_id: id.into(),
        title: "titre".into(),
        classification: Classification::Deterministe,
        status: CriterionStatus::Pass,
        violations: Vec::new(),
        confidence: None,
        raw_confidence: None,
        justification: None,
        source: "axe-core".into(),
        citations: Vec::new(),
        considered_sources: Vec::new(),
        tests: Vec::new(),
        automated_verdict: None,
        verdict_basis: Vec::new(),
        evidence: Vec::new(),
        confidence_calibration_version: None,
        review_required: false,
        review_reason: None,
        verified_status: Some(verified.clone()),
        review_events: vec![ReviewEvent {
            status: verified,
            author: "relecteur".into(),
            reviewed_at: "2026-12-24T10:00:00Z".into(),
            reason: "constaté".into(),
            evidence: vec![rgaa_core::EvidenceRef::new("dom", "sha256:abc")],
            qualification: None,
        }],
    }
}

fn audit_file(name: &str) -> std::path::PathBuf {
    let page = |url: &str, criteria| PageResult {
        url: url.into(),
        title: None,
        criteria,
        compliance_rate: 0.0,
        crawl_depth: 0,
    };
    let mut audit: AuditResult = serde_json::from_value(json!({
        "audit_id": "a", "url": "https://example.test", "pages": [],
        "total_criteria": 106, "passed": 0, "failed": 0, "na": 0,
        "overall_compliance": 0.0, "taux_global": 0.0, "coverage_percent": 0.0,
        "automatic_verdict_coverage_percent": 0.0, "test_evidence_coverage_percent": 0.0,
        "verified_compliance_percent": 0.0, "etat_conformite": "non conforme", "duration_ms": 0
    }))
    .expect("audit");
    audit.pages = vec![
        page("a", vec![decided("1.1", CriterionStatus::Fail)]),
        page("b", vec![decided("1.1", CriterionStatus::Pass)]),
        page("transverses", vec![decided("12.6", CriterionStatus::Pass)]),
    ];
    let path = std::env::temp_dir().join(format!(
        "rgaa-export-ara-{name}-{}.json",
        std::process::id()
    ));
    std::fs::write(&path, serde_json::to_string(&audit).expect("json")).expect("write");
    path
}

fn args(audit: std::path::PathBuf, instance: String, output: std::path::PathBuf) -> AraArgs {
    AraArgs {
        common: CommonArgs {
            config: None,
            output: Some(output),
            format: None,
            log_file: None,
        },
        audit,
        instance,
        procedure: "Procédure".into(),
        auditor_name: "Alice".into(),
        auditor_email: "alice@example.test".into(),
    }
}

#[tokio::test]
async fn creates_the_audit_then_patches_results_on_the_pages_ara_returned() {
    let (base, seen) = stub_ara().await;
    let output = std::env::temp_dir().join(format!("rgaa-export-ara-out-{}", std::process::id()));

    let code = export::run_ara(args(audit_file("ok"), base, output.clone()))
        .await
        .expect("export");

    assert_eq!(code, 0);
    let seen = seen.lock().expect("log");
    assert!(seen[0].0.starts_with("POST /audits "));
    assert!(seen[1].0.starts_with("PATCH /audits/edit-1/results "));
    let data = seen[1].1["data"].as_array().expect("data");
    let status = |page: i64| {
        data.iter()
            .find(|d| d["pageId"] == page && d["topic"] == 1)
            .map(|d| d["status"].clone())
    };
    assert_eq!(status(201), Some(json!("NOT_COMPLIANT")));
    assert_eq!(status(202), Some(json!("COMPLIANT")));
    assert_eq!(status(100), None);
    assert!(data
        .iter()
        .any(|d| d["pageId"] == 100 && d["topic"] == 12 && d["criterium"] == 6));
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(output).expect("out")).expect("json");
    assert_eq!(written["editUniqueId"], "edit-1");
}

#[tokio::test]
async fn the_public_instance_is_refused_before_any_request() {
    let output = std::env::temp_dir().join("rgaa-export-ara-never");
    let result = export::run_ara(args(
        audit_file("public"),
        "https://ara.numerique.gouv.fr".into(),
        output,
    ))
    .await;
    assert!(result.is_err());
}
