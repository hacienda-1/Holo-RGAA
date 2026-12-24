//! Métriques Prometheus (#1051, décision 36), au format texte d'exposition.
//!
//! shortcut: un registre global d'atomiques écrit à la main, sans dépendance
//! `prometheus` ; à remplacer par la crate si les histogrammes par phase
//! (navigateur, LLM) arrivent.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed};

use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use subtle::ConstantTimeEq;

use crate::batch::BatchService;
use crate::quota::QuotaSample;

#[derive(Default)]
pub struct Metrics {
    batches_created: AtomicU64,
    batches_queued: AtomicI64,
    batches_running: AtomicI64,
    batches_completed: AtomicU64,
    batches_failed: AtomicU64,
    batch_duration_ms: AtomicU64,
    urls_done: AtomicU64,
    urls_failed: AtomicU64,
    lease_renewals: AtomicU64,
    lease_failures: AtomicU64,
    quota_refused_urls: AtomicU64,
    quota_refused_batches: AtomicU64,
}

pub static METRICS: Metrics = Metrics {
    batches_created: AtomicU64::new(0),
    batches_queued: AtomicI64::new(0),
    batches_running: AtomicI64::new(0),
    batches_completed: AtomicU64::new(0),
    batches_failed: AtomicU64::new(0),
    batch_duration_ms: AtomicU64::new(0),
    urls_done: AtomicU64::new(0),
    urls_failed: AtomicU64::new(0),
    lease_renewals: AtomicU64::new(0),
    lease_failures: AtomicU64::new(0),
    quota_refused_urls: AtomicU64::new(0),
    quota_refused_batches: AtomicU64::new(0),
};

impl Metrics {
    pub fn batch_created(&self) {
        self.batches_created.fetch_add(1, Relaxed);
    }
    pub fn batch_queued(&self) {
        self.batches_queued.fetch_add(1, Relaxed);
    }
    /// Le batch quitte la file et démarre.
    pub fn batch_started(&self) {
        self.batches_queued.fetch_sub(1, Relaxed);
        self.batches_running.fetch_add(1, Relaxed);
    }
    pub fn batch_finished(&self, failed: bool, duration: std::time::Duration) {
        self.batches_running.fetch_sub(1, Relaxed);
        let counter = if failed {
            &self.batches_failed
        } else {
            &self.batches_completed
        };
        counter.fetch_add(1, Relaxed);
        let millis = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        self.batch_duration_ms.fetch_add(millis, Relaxed);
    }
    pub fn url_outcome(&self, ok: bool) {
        let counter = if ok {
            &self.urls_done
        } else {
            &self.urls_failed
        };
        counter.fetch_add(1, Relaxed);
    }
    pub fn lease_renewal(&self, ok: bool) {
        let counter = if ok {
            &self.lease_renewals
        } else {
            &self.lease_failures
        };
        counter.fetch_add(1, Relaxed);
    }
    pub fn quota_refused(&self, kind: crate::quota::QuotaKind) {
        let counter = match kind {
            crate::quota::QuotaKind::UrlsMensuel => &self.quota_refused_urls,
            crate::quota::QuotaKind::BatchesSimultanes => &self.quota_refused_batches,
        };
        counter.fetch_add(1, Relaxed);
    }

    /// Texte d'exposition Prometheus : compteurs du processus puis, par
    /// organisation, la consommation de chaque quota.
    #[must_use]
    pub fn render(&self, quotas: &[QuotaSample]) -> String {
        let mut out = String::new();
        let mut metric = |name: &str, kind: &str, help: &str, value: String| {
            out.push_str(&format!(
                "# HELP {name} {help}\n# TYPE {name} {kind}\n{name} {value}\n"
            ));
        };
        metric(
            "rgaa_batches_created_total",
            "counter",
            "Batches accepted.",
            self.batches_created.load(Relaxed).to_string(),
        );
        metric(
            "rgaa_batches_queued",
            "gauge",
            "Batches waiting for a run slot.",
            self.batches_queued.load(Relaxed).to_string(),
        );
        metric(
            "rgaa_batches_running",
            "gauge",
            "Batches being audited.",
            self.batches_running.load(Relaxed).to_string(),
        );
        metric(
            "rgaa_batches_completed_total",
            "counter",
            "Batches settled without infrastructure failure.",
            self.batches_completed.load(Relaxed).to_string(),
        );
        metric(
            "rgaa_batches_failed_total",
            "counter",
            "Batches settled as failed.",
            self.batches_failed.load(Relaxed).to_string(),
        );
        metric(
            "rgaa_batch_duration_seconds_sum",
            "counter",
            "Total run time of settled batches.",
            format!(
                "{:.3}",
                self.batch_duration_ms.load(Relaxed) as f64 / 1000.0
            ),
        );
        metric(
            "rgaa_urls_done_total",
            "counter",
            "URLs audited.",
            self.urls_done.load(Relaxed).to_string(),
        );
        metric(
            "rgaa_urls_failed_total",
            "counter",
            "URLs whose audit failed.",
            self.urls_failed.load(Relaxed).to_string(),
        );
        metric(
            "rgaa_batch_lease_renewals_total",
            "counter",
            "Runner lease renewals.",
            self.lease_renewals.load(Relaxed).to_string(),
        );
        metric(
            "rgaa_batch_lease_failures_total",
            "counter",
            "Runner lease renewals that failed.",
            self.lease_failures.load(Relaxed).to_string(),
        );
        out.push_str("# HELP rgaa_quota_refusals_total Batches refused for a quota.\n# TYPE rgaa_quota_refusals_total counter\n");
        out.push_str(&format!(
            "rgaa_quota_refusals_total{{quota=\"urls_mensuel\"}} {}\n",
            self.quota_refused_urls.load(Relaxed)
        ));
        out.push_str(&format!(
            "rgaa_quota_refusals_total{{quota=\"batches_simultanes\"}} {}\n",
            self.quota_refused_batches.load(Relaxed)
        ));
        out.push_str("# HELP rgaa_quota_used Current consumption of an organization's quota.\n# TYPE rgaa_quota_used gauge\n");
        for q in quotas {
            out.push_str(&format!(
                "rgaa_quota_used{{org_id=\"{}\",quota=\"{}\"}} {}\n",
                q.org_id,
                q.kind.as_str(),
                q.used
            ));
        }
        out.push_str("# HELP rgaa_quota_limit An organization's quota, from its plan.\n# TYPE rgaa_quota_limit gauge\n");
        for q in quotas {
            out.push_str(&format!(
                "rgaa_quota_limit{{org_id=\"{}\",quota=\"{}\"}} {}\n",
                q.org_id,
                q.kind.as_str(),
                q.limit
            ));
        }
        out
    }
}

/// État de la route `/metrics`. Sans jeton configuré la route n'existe pas :
/// elle expose des identifiants d'organisation.
#[derive(Clone)]
pub struct MetricsState {
    pub service: BatchService,
    pub token: Option<String>,
}

/// Jeton lu dans `RGAA_METRICS_TOKEN` ; vide ou absent = route désactivée.
#[must_use]
pub fn configured_metrics_token() -> Option<String> {
    std::env::var("RGAA_METRICS_TOKEN")
        .ok()
        .filter(|token| !token.trim().is_empty())
}

pub async fn metrics(State(state): State<MetricsState>, headers: HeaderMap) -> Response {
    let Some(expected) = state.token.as_deref() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let presented = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or("");
    if !bool::from(presented.as_bytes().ct_eq(expected.as_bytes())) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let quotas = match state.service.quota_samples().await {
        Ok(quotas) => quotas,
        Err(error) => {
            tracing::error!(%error, "quota metrics unavailable");
            Vec::new()
        }
    };
    let mut response = METRICS.render(&quotas).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quota::QuotaKind;

    #[test]
    fn render_exposes_counters_gauges_and_per_organization_quotas() {
        let metrics = Metrics::default();
        metrics.batch_created();
        metrics.batch_queued();
        metrics.batch_started();
        metrics.url_outcome(false);
        metrics.url_outcome(true);
        metrics.quota_refused(QuotaKind::UrlsMensuel);
        metrics.batch_finished(true, std::time::Duration::from_millis(1500));
        let org = uuid::Uuid::nil();
        let text = metrics.render(&[QuotaSample {
            org_id: org,
            kind: QuotaKind::UrlsMensuel,
            used: 85,
            limit: 100,
        }]);
        assert!(text.contains("rgaa_batches_created_total 1\n"));
        assert!(text.contains("rgaa_batches_queued 0\n"));
        assert!(text.contains("rgaa_batches_running 0\n"));
        assert!(text.contains("rgaa_batches_failed_total 1\n"));
        assert!(text.contains("rgaa_batch_duration_seconds_sum 1.500\n"));
        assert!(text.contains("rgaa_urls_failed_total 1\n"));
        assert!(text.contains("rgaa_quota_refusals_total{quota=\"urls_mensuel\"} 1\n"));
        assert!(text.contains(&format!(
            "rgaa_quota_used{{org_id=\"{org}\",quota=\"urls_mensuel\"}} 85\n"
        )));
        assert!(text.contains(&format!(
            "rgaa_quota_limit{{org_id=\"{org}\",quota=\"urls_mensuel\"}} 100\n"
        )));
    }
}
