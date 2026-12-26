//! Manual comparison trial against a real API (issue #559).
//!
//! `cargo run -p rgaa-holo --example mistral_trial -- <plan.json> <out_dir>`
//!
//! Reads the baseline route from the environment (`RGAA_LLM_*`), replays the
//! plan, and writes `<out_dir>/records.jsonl` (audit results) and, only when
//! the plan captures thinking, `<out_dir>/thinking.jsonl` (diagnostics, whose
//! expired entries are purged first). Guide: docs/mistral-large-comparaison.md.

use rgaa_holo::trial::now_unix;
use rgaa_holo::{run_trial, ThinkingDiagnostic, TrialPlan};
use std::path::Path;

fn jsonl<T: serde::Serialize>(items: &[T]) -> Result<String, serde_json::Error> {
    items
        .iter()
        .map(|i| serde_json::to_string(i).map(|l| l + "\n"))
        .collect()
}

fn write_diagnostics(path: &Path, diagnostics: &[ThinkingDiagnostic]) -> std::io::Result<()> {
    if diagnostics.is_empty() {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        std::fs::write(path, jsonl(diagnostics)?)
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [plan_path, out_dir] = args.as_slice() else {
        return Err("usage: mistral_trial <plan.json> <out_dir>".into());
    };
    let plan = TrialPlan::from_json(&std::fs::read_to_string(plan_path)?)?;
    let out = Path::new(out_dir);
    std::fs::create_dir_all(out)?;
    // The plan sits next to its results, so the run can be replayed as is
    // (but never copied onto itself when replaying that saved copy).
    let saved_plan = out.join("plan.json");
    if std::fs::canonicalize(plan_path)? != std::fs::canonicalize(&saved_plan).unwrap_or_default() {
        std::fs::copy(plan_path, &saved_plan)?;
    }

    // Purged before any call, so retention never depends on the trial succeeding.
    let thinking_path = out.join("thinking.jsonl");
    let mut diagnostics: Vec<ThinkingDiagnostic> = match std::fs::read_to_string(&thinking_path) {
        Ok(text) => text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?,
        Err(_) => Vec::new(),
    };
    ThinkingDiagnostic::purge_expired(&mut diagnostics, now_unix());
    write_diagnostics(&thinking_path, &diagnostics)?;

    let report = run_trial(&plan, |k| std::env::var(k).ok()).await?;
    std::fs::write(out.join("records.jsonl"), jsonl(&report.records)?)?;
    diagnostics.extend(report.diagnostics);
    write_diagnostics(&thinking_path, &diagnostics)?;

    for r in &report.records {
        let verdict = r.verdict.as_ref().map_or("erreur", |v| v.verdict.as_str());
        let tokens = r.usage.and_then(|u| u.total_tokens);
        println!(
            "{}\t{}\t{verdict}\t{} ms\ttokens={tokens:?}",
            r.run, r.case_id, r.latency_ms
        );
    }
    Ok(())
}
