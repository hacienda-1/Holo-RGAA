//! Quotas par organisation (#1051, décision 35) : URL par mois et batches
//! simultanés. Un dépassement refuse le *nouveau* batch en 429 ; un batch en
//! cours n'est jamais coupé.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Utc};
use serde_json::json;
use uuid::Uuid;

/// Limites d'une organisation, fixées par son plan. `None` = illimité.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QuotaLimits {
    pub urls_mensuel: Option<u64>,
    pub batches_simultanes: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaKind {
    UrlsMensuel,
    BatchesSimultanes,
}

impl QuotaKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UrlsMensuel => "urls_mensuel",
            Self::BatchesSimultanes => "batches_simultanes",
        }
    }
}

/// Consommation d'une organisation, pour les métriques.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrgQuotaUsage {
    pub org_id: Uuid,
    pub urls_used: u64,
    pub limits: QuotaLimits,
}

/// Une mesure `used / limit` exposée sur `/metrics`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaSample {
    pub org_id: Uuid,
    pub kind: QuotaKind,
    pub used: u64,
    pub limit: u64,
}

/// Refus d'admission d'un batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaDenial {
    pub kind: QuotaKind,
    pub limit: u64,
    pub used: u64,
    pub requested: u64,
    pub now: DateTime<Utc>,
}

/// Premier jour du mois civil UTC de `now` : la clé du compteur mensuel.
#[must_use]
pub fn month_start(now: DateTime<Utc>) -> NaiveDate {
    NaiveDate::from_ymd_opt(now.year(), now.month(), 1).expect("first day of a month")
}

/// Instant où le compteur mensuel repart de zéro.
#[must_use]
pub fn next_month_start(now: DateTime<Utc>) -> DateTime<Utc> {
    let (year, month) = if now.month() == 12 {
        (now.year() + 1, 1)
    } else {
        (now.year(), now.month() + 1)
    };
    Utc.with_ymd_and_hms(year, month, 1, 0, 0, 0)
        .single()
        .expect("first day of a month")
}

impl IntoResponse for QuotaDenial {
    /// 429 sur le modèle des refus de licence : corps `{error, code, ...}`,
    /// `Retry-After` seulement quand attendre règle le problème.
    fn into_response(self) -> Response {
        let (message, reset) = match self.kind {
            QuotaKind::UrlsMensuel => (
                format!(
                    "monthly URL quota exceeded: {} of {} used, {} requested",
                    self.used, self.limit, self.requested
                ),
                Some(next_month_start(self.now)),
            ),
            QuotaKind::BatchesSimultanes => (
                format!(
                    "simultaneous batch quota exceeded: {} of {} running; wait for one to finish",
                    self.used, self.limit
                ),
                None,
            ),
        };
        let mut body = json!({
            "error": message,
            "code": "quota_exceeded",
            "quota": self.kind.as_str(),
            "limit": self.limit,
            "used": self.used,
            "requested": self.requested,
        });
        let mut response = StatusCode::TOO_MANY_REQUESTS.into_response();
        if let Some(reset) = reset {
            let secs = (reset - self.now).num_seconds().max(1);
            body["reset_at"] = json!(reset);
            body["retry_after"] = json!(secs);
            if let Ok(value) = HeaderValue::from_str(&secs.to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
        }
        *response.body_mut() = Json(body).into_response().into_body();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn the_monthly_counter_resets_on_the_first_of_the_next_month() {
        assert_eq!(
            month_start(at("2026-12-23T10:00:00Z")),
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
        );
        assert_eq!(
            next_month_start(at("2026-12-23T10:00:00Z")),
            at("2027-01-01T00:00:00Z")
        );
        assert_eq!(
            next_month_start(at("2026-02-28T23:59:59Z")),
            at("2026-03-01T00:00:00Z")
        );
    }

    #[tokio::test]
    async fn a_monthly_denial_names_the_quota_and_says_when_to_retry() {
        let denial = QuotaDenial {
            kind: QuotaKind::UrlsMensuel,
            limit: 100,
            used: 95,
            requested: 10,
            now: at("2026-12-31T23:00:00Z"),
        };
        let response = denial.into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[header::RETRY_AFTER], "3600");
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["code"], "quota_exceeded");
        assert_eq!(body["quota"], "urls_mensuel");
        assert_eq!(body["limit"], 100);
        assert_eq!(body["used"], 95);
        assert_eq!(body["requested"], 10);
        assert_eq!(body["retry_after"], 3600);
    }

    #[tokio::test]
    async fn a_simultaneous_batch_denial_has_no_retry_after() {
        let denial = QuotaDenial {
            kind: QuotaKind::BatchesSimultanes,
            limit: 1,
            used: 1,
            requested: 1,
            now: at("2026-12-23T10:00:00Z"),
        };
        let response = denial.into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(response.headers().get(header::RETRY_AFTER).is_none());
    }
}
