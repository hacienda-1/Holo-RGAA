//! Verbose, queryable audit-progress logging.
//!
//! `rgaa-orchestrator` already emits rich `tracing::info!`/`warn!` spans for
//! every audit phase (axe-core, gap-fix, page-context extraction, agentic
//! evaluation, per-page pass/fail/NA/compliance) and every per-page failure,
//! but nothing in `rgaa-cli` ever installed a subscriber to consume them —
//! they were silently discarded. This module wires them up to a JSON-lines
//! file so progress can be watched live (`tail -f <path> | jq`) while a
//! long-running audit is in flight, instead of only after it finishes.
//!
//! Setting the standard OTLP variables also exports the per-criterion cost
//! spans (#122). For Langfuse:
//! `OTEL_EXPORTER_OTLP_ENDPOINT=https://cloud.langfuse.com/api/public/otel`
//! and `OTEL_EXPORTER_OTLP_HEADERS="Authorization=Basic <base64 pk:sk>"`.

use std::path::{Path, PathBuf};

use opentelemetry::trace::TracerProvider as _;
use opentelemetry_sdk::trace::SdkTracerProvider;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{Builder, Rotation};
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::Layer as _;

use crate::CliError;

/// Initializes process-wide structured logging to a JSON-lines file.
///
/// Returns the log file path actually used and a guard that must be kept
/// alive for the remainder of `main` — dropping it early can lose buffered
/// log lines that haven't been flushed to disk yet. Returns an error rather
/// than panicking if the log directory or file can't be created (e.g. an
/// unwritable `--log-file` destination) — the audit itself would otherwise
/// be aborted by a monitoring-only failure.
/// Keeps the log writer and the optional trace exporter alive; dropping it
/// flushes both.
pub struct MonitoringGuard {
    _log: WorkerGuard,
    traces: Option<SdkTracerProvider>,
}

impl Drop for MonitoringGuard {
    fn drop(&mut self) {
        if let Some(provider) = self.traces.take() {
            // An unreachable collector must not change the audit's exit code.
            let _ = provider.shutdown();
        }
    }
}

/// Spans exported to the OpenTelemetry backend (e.g. Langfuse): the
/// per-criterion cost span and rig's `gen_ai` model-call and tool spans,
/// which record no prompt or reply content (rig's content telemetry is off
/// by default and never enabled here). Every other target stays local, so no
/// page URL, HTTP error body or configuration value leaves the machine.
fn exported_targets() -> Targets {
    Targets::new()
        .with_target("rgaa_agent::metrics", LevelFilter::INFO)
        .with_target("rig_agent", LevelFilter::INFO)
        .with_target("rig_core", LevelFilter::INFO)
}

/// Builds the OTLP/HTTP trace exporter only when the standard
/// `OTEL_EXPORTER_OTLP_ENDPOINT` (or `..._TRACES_ENDPOINT`) is set; the
/// exporter itself reads the endpoint and `OTEL_EXPORTER_OTLP_HEADERS`, so
/// credentials go in a request header and never into a span. A bad endpoint
/// disables export with a warning: telemetry must never stop an audit.
fn trace_provider(endpoint_set: bool) -> Option<SdkTracerProvider> {
    if !endpoint_set {
        return None;
    }
    let exporter = match opentelemetry_otlp::SpanExporter::builder()
        .with_http()
        .build()
    {
        Ok(exporter) => exporter,
        Err(error) => {
            eprintln!("OTLP export disabled: {error}");
            return None;
        }
    };
    Some(
        SdkTracerProvider::builder()
            .with_batch_exporter(exporter)
            .with_resource(
                opentelemetry_sdk::Resource::builder()
                    .with_service_name("rgaa-cli")
                    .build(),
            )
            .build(),
    )
}

fn otlp_endpoint_set() -> bool {
    [
        "OTEL_EXPORTER_OTLP_ENDPOINT",
        "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

pub fn init(log_file: Option<&Path>) -> Result<(PathBuf, MonitoringGuard), CliError> {
    let path = log_file
        .map(Path::to_path_buf)
        .unwrap_or_else(default_log_path);

    let dir = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(|error| {
        CliError::execution(format!(
            "failed to create log directory {}: {error}",
            dir.display()
        ))
    })?;

    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "rgaa-audit.jsonl".to_string());
    let appender = Builder::new()
        .rotation(Rotation::NEVER)
        .filename_prefix(file_name)
        .build(dir)
        .map_err(|error| {
            CliError::execution(format!(
                "failed to open log file in {}: {error}",
                dir.display()
            ))
        })?;
    let (non_blocking, guard) = tracing_appender::non_blocking(appender);

    // Default: quiet on third-party crates (reqwest/hyper/datafusion/...),
    // verbose on the audit pipeline itself — precise, not noisy. Overridable
    // with RUST_LOG for one-off deeper digging.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new(
            "warn,rgaa_orchestrator=info,rgaa_agent=info,rgaa_holo=info,rgaa_spider=info,rgaa_browser_tools=info,rgaa_obscura=info",
        )
    });

    let traces = trace_provider(otlp_endpoint_set());
    let otel = traces.as_ref().map(|provider| {
        tracing_opentelemetry::layer()
            .with_tracer(provider.tracer("rgaa-cli"))
            .with_filter(exported_targets())
    });
    let _ = tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(non_blocking)
                .with_filter(filter),
        )
        .with(otel)
        // try_init (not init): a second call in the same process, e.g. from a
        // test harness, must not panic.
        .try_init();

    Ok((
        path,
        MonitoringGuard {
            _log: guard,
            traces,
        },
    ))
}

/// Includes the process id alongside the timestamp so two audits started
/// within the same second (e.g. launched by a script in a tight loop) get
/// distinct default log files instead of silently sharing one.
fn default_log_path() -> PathBuf {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let pid = std::process::id();
    PathBuf::from(format!("logs/rgaa-audit-{timestamp}-{pid}.jsonl"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing::Level;

    #[test]
    fn only_cost_and_gen_ai_spans_leave_the_machine() {
        let targets = exported_targets();
        assert!(targets.would_enable("rgaa_agent::metrics", &Level::INFO));
        assert!(targets.would_enable("rig_agent::agent::runner", &Level::INFO));
        assert!(targets.would_enable("rig_core::providers::openai", &Level::INFO));
        assert!(!targets.would_enable("rig_agent::agent::runner", &Level::DEBUG));
        for local in ["rgaa_agent", "rgaa_orchestrator", "rgaa_holo", "reqwest"] {
            assert!(!targets.would_enable(local, &Level::INFO), "{local}");
        }
    }

    #[test]
    fn no_endpoint_means_no_exporter() {
        assert!(trace_provider(false).is_none());
    }
}
