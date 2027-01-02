//! Authenticated review page (F-CTL-3, V-1 to V-6).
//!
//! The page is deliberately served by the instance API. MCP has no route to
//! this module and receives neither a signing key nor a decision writer.

use axum::{
    extract::{Extension, Form, Path, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
};
use chrono::Utc;
use rgaa_core::provider::ModeStatus;
use rgaa_core::{
    AuditBundle, BusinessImpact, CriterionStatus, ReviewDecision, ReviewEvent, ReviewSigningKey,
    ReviewTarget,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::reviewer::Reviewer;
use crate::AppState;

#[derive(Debug, Deserialize)]
pub struct ReviewSubmission {
    #[serde(default = "default_target_kind")]
    pub target_kind: String,
    #[serde(default)]
    pub target_id: String,
    pub decision: String,
    pub impact: Option<BusinessImpact>,
    pub reason: String,
    pub fingerprint: Option<String>,
    pub control_version: Option<String>,
    pub test_key: Option<String>,
    pub page: Option<String>,
    /// Signature of the decision this one contests (#447): a second reviewer's challenge.
    pub contests: Option<String>,
}

fn default_target_kind() -> String {
    "deliverable".to_owned()
}

/// Records an authenticated, HMAC-signed review decision. The signing key is
/// read only by the API process and is never placed in a response or tool DTO.
pub(crate) async fn submit(
    State(state): State<AppState>,
    Extension(auth): Extension<Reviewer>,
    Form(input): Form<ReviewSubmission>,
) -> Result<Response, StatusCode> {
    // ADR 0010: page decisions require the stored SEO evidence, never a free-form target.
    if input.page.is_some_and(|page| !page.trim().is_empty()) {
        return Err(StatusCode::FORBIDDEN);
    }
    let decision_status = match input.decision.as_str() {
        "conforme" | "approuve" => CriterionStatus::Pass,
        "non_conforme" | "refuse" => CriterionStatus::Fail,
        "non_applicable" => CriterionStatus::NotApplicable,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    if matches!(input.decision.as_str(), "refuse" | "non_conforme")
        && input.reason.trim().is_empty()
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let event = ReviewEvent {
        status: decision_status,
        author: auth.email.clone(),
        reviewed_at: Utc::now().to_rfc3339(),
        reason: input.reason,
        evidence: Vec::new(),
        qualification: None,
    };
    if let Some(signature) = input.contests.as_deref().filter(|v| !v.trim().is_empty()) {
        let contested = state
            .storage
            .review_decision_by_signature(auth.org_id, signature)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .ok_or(StatusCode::NOT_FOUND)?;
        let contesting = contester(&contested, &auth.email, event)?;
        let key = review_key(auth.id).ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
        let decision = contesting.sign(&key);
        return save(&state, auth.org_id, decision).await;
    }
    let target = match input.target_kind.as_str() {
        "rgaa_test" => ReviewTarget::RgaaTest {
            criterion_id: input.target_id.clone(),
            test_key: input.test_key.clone(),
        },
        "control" => ReviewTarget::Control {
            control_id: input.target_id.clone(),
            page: None,
        },
        "deliverable" => ReviewTarget::Deliverable {
            deliverable_id: input.target_id.clone(),
        },
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    if input.target_id.trim().is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let evidence_digest = input.fingerprint.filter(|v| !v.trim().is_empty());
    // An approval binds one fingerprint (see `carry_forward`): without it the signature vouches for nothing.
    if evidence_digest.is_none() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let is_control = matches!(target, ReviewTarget::Control { .. });
    let decision = ReviewDecision {
        target,
        account: Some(auth.email.clone()),
        evidence_digest,
        control_version: input.control_version.filter(|v| !v.trim().is_empty()),
        signature: None,
        // Documented as control-only; the page form always posts an impact.
        business_impact: input.impact.filter(|_| is_control),
        geste: None,
        carried_from: None,
        contests: None,
        event,
    };
    let key = review_key(auth.id).ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    save(&state, auth.org_id, decision.sign(&key)).await
}

/// A second reviewer's contestation (#447): only a personal account other than the contested
/// decision's author may contest it, and the contested decision stays in the journal.
fn contester(
    contested: &ReviewDecision,
    account: &str,
    event: ReviewEvent,
) -> Result<ReviewDecision, StatusCode> {
    let same = |other: &str| other.trim().eq_ignore_ascii_case(account.trim());
    if contested.account.as_deref().is_some_and(same) || same(&contested.event.author) {
        return Err(StatusCode::FORBIDDEN);
    }
    contested
        .contest(event, None)
        .ok_or(StatusCode::BAD_REQUEST)
}

async fn save(
    state: &AppState,
    org_id: Uuid,
    decision: ReviewDecision,
) -> Result<Response, StatusCode> {
    let id = state
        .storage
        .save_review_decision(org_id, &decision)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((
        StatusCode::CREATED,
        axum::Json(serde_json::json!({ "id": id, "decision": decision })),
    )
        .into_response())
}

pub(crate) fn review_key(key_id: Uuid) -> Option<ReviewSigningKey> {
    std::env::var(format!("RGAA_REVIEW_SIGNING_KEY_{key_id}"))
        .ok()
        .filter(|key| !key.is_empty())
        .map(ReviewSigningKey::new)
}

/// Audits read to compute the reopening rate: the team view is a pilot
/// indicator, not an archive scan.
const REOUVERTURE_MAX_AUDITS: usize = 500;

/// Reopening rate of the reviewer's organisation (#438): computed on demand
/// from the stored bundles, so a reviewer enters nothing. Team view only: the
/// client report never carries it.
pub(crate) async fn reouverture(
    State(state): State<AppState>,
    Extension(auth): Extension<Reviewer>,
) -> Result<axum::Json<rgaa_report::reouverture::ExportReouverture>, StatusCode> {
    let audits = state
        .storage
        .list_audits_for_org(auth.org_id, REOUVERTURE_MAX_AUDITS, 0)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut bundles = Vec::with_capacity(audits.len());
    for audit in audits {
        let bundle = state
            .storage
            .get_bundle_for_org(auth.org_id, &audit.id)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        bundles.extend(bundle);
    }
    let bundles: Vec<&AuditBundle> = bundles.iter().collect();
    Ok(axum::Json(rgaa_report::reouverture::compute_reouverture(
        &bundles,
    )))
}

/// Plugins whose proofs the review page renders (#426, P-09 §3).
const PLUGINS_REVUE: [&str; 2] = ["contrast", "images"];

/// Keeps the proofs the page knows how to show; any other plugin stays in the bundle only.
fn preuves_revue(preuves: Vec<serde_json::Value>) -> Vec<serde_json::Value> {
    preuves
        .into_iter()
        .filter(|p| {
            p["plugin"]
                .as_str()
                .is_some_and(|id| PLUGINS_REVUE.contains(&id))
        })
        .collect()
}

/// Contrast and image proofs of one audit of the reviewer's organisation (#426).
pub(crate) async fn preuves(
    State(state): State<AppState>,
    Extension(auth): Extension<Reviewer>,
    Path(audit): Path<String>,
) -> Result<axum::Json<Vec<serde_json::Value>>, StatusCode> {
    let bundle = state
        .storage
        .get_bundle_for_org(auth.org_id, &audit)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(axum::Json(preuves_revue(bundle.preuves_plugins)))
}

/// Active offer line of the review page (#440): same wording as `rgaa status`.
fn mode_line() -> String {
    let text = match ModeStatus::from_env() {
        Ok(status) => format!(
            "Mode : {} · IA : {} · Inférence : {} · Envoi externe : {}",
            status.mode.display_name(),
            status.mode.as_str(),
            status.inference_en_texte(),
            status.envoi_externe_en_texte(),
        ),
        Err(error) => format!("Mode : indéterminé — {error}"),
    };
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Renders the review surface for an authenticated personal account.
pub(crate) async fn page(Extension(_auth): Extension<Reviewer>) -> Html<String> {
    Html(
        r##"<!doctype html>
<html lang="fr">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Page de revue — Holo</title>
  <style>
    :root { color-scheme: light; --ink:#17202b; --muted:#52606d; --line:#c7d0d9; --brand:#075985; --focus:#b45309; --surface:#fff; --bg:#f5f7fa; }
    * { box-sizing:border-box } body { margin:0; background:var(--bg); color:var(--ink); font:1rem/1.5 system-ui,sans-serif }
    main { max-width:48rem; margin:auto; padding:1rem } header { border-bottom:1px solid var(--line); margin-bottom:1rem }
    form { background:var(--surface); border:1px solid var(--line); border-radius:.5rem; padding:1rem }
    label { display:block; font-weight:600; margin-top:.75rem }
    input,textarea,select,button { display:block; width:100%; max-width:40rem; border:1px solid var(--line); border-radius:.35rem; padding:.55rem; font:inherit; background:var(--surface) }
    button { margin-top:1rem; width:auto } button:focus-visible,input:focus-visible,textarea:focus-visible,select:focus-visible { outline:3px solid var(--focus); outline-offset:2px }
    .hint { color:var(--muted); background-color:inherit } [aria-live] { min-height:1.5rem; margin-top:.75rem }
    summary{cursor:pointer;font-weight:bold;padding:.6rem}fieldset{min-width:0;margin:.8rem 0;border:1px solid #52606d}legend,summary,pre,#queue p{overflow-wrap:anywhere}pre{white-space:pre-wrap}dl{display:grid;grid-template-columns:minmax(8rem,max-content) 1fr;gap:.2rem .8rem}dt{font-weight:600}dd{margin:0;overflow-wrap:anywhere}figure{margin:.6rem 0}figure img{max-width:100%;height:auto;border:1px solid var(--line)}.swatch{display:inline-block;width:1rem;height:1rem;border:1px solid var(--ink);vertical-align:middle;margin-right:.4rem}article{background:var(--surface);border:1px solid var(--line);border-radius:.5rem;padding:.8rem;margin:.6rem 0}input[type=checkbox]{display:inline;width:1.3rem;height:1.3rem}button{margin-top:.6rem}
  </style>
</head>
<body><a href="#contenu">Aller au contenu principal</a><main id="contenu">
  <header><p>Compte agence · relecture humaine</p><p id="mode" class="hint"><!--MODE--></p><h1>Nouvelle décision de revue</h1></header>
  <form action="/review/logout" method="post"><button>Se déconnecter</button></form>
  <section aria-labelledby="seo-title"><h2 id="seo-title">Revue SEO</h2>
  <form id="audit"><label for="audit-id">Identifiant de l’audit enregistré</label><input required id="audit-id"><button>Charger les contrôles</button></form>
  <p role="status" id="pending"></p><div id="queue"></div></section>
  <section aria-labelledby="preuves-title"><h2 id="preuves-title">Preuves des plugins contraste et images</h2>
  <p class="hint">Mesures de l'audit chargé ci-dessus. Le plugin ne pose aucun statut : la décision reste au relecteur.</p>
  <p role="status" id="preuves-status"></p><div id="preuves"></div></section>
  <section aria-labelledby="reo-title"><h2 id="reo-title">Taux de réouverture (équipe)</h2>
  <p class="hint">Rappel de l'outil : part des non-conformités posées par un relecteur là où l'outil n'avait rien signalé. Indicateur interne, absent du rapport client.</p>
  <p role="status" id="reo-status">Chargement…</p><div id="reo"></div></section>
  <h2>Autre décision</h2>
  <p class="hint">Saisissez l'identifiant de la cible et l'empreinte exacte de la preuve ou du livrable à examiner.</p>
  <form id="review-form" action="/review/decisions" method="post">
    <label for="target-kind">Type de cible</label><select id="target-kind" name="target_kind"><option value="rgaa_test">Test RGAA</option><option value="control">Contrôle</option><option value="deliverable">Livrable</option></select>
    <label for="target-id">Identifiant de la cible</label><input id="target-id" name="target_id" required>
    <label for="test-key">Clé du test RGAA (facultatif)</label><input id="test-key" name="test_key">
    <label for="decision">Décision</label><select id="decision" name="decision"><option value="conforme">Conforme</option><option value="non_conforme">Non conforme</option><option value="non_applicable">Non applicable</option><option value="approuve">Approuvé</option><option value="refuse">Refusé</option></select>
    <label for="impact">Impact métier (contrôles uniquement)</label><select id="impact" name="impact"><option value="mineur">Mineur</option><option value="majeur">Majeur</option><option value="bloquant">Bloquant</option></select>
    <label for="reason">Motif <span class="hint">(obligatoire pour un refus ou une non-conformité)</span></label><textarea id="reason" name="reason" aria-describedby="reason-error"></textarea><p id="reason-error" role="alert" aria-live="assertive"></p>
    <label for="fingerprint">Empreinte de la preuve ou du livrable</label><input id="fingerprint" name="fingerprint">
    <label for="control-version">Version du contrôle (facultatif)</label><input id="control-version" name="control_version">
    <button type="submit">Enregistrer la revue</button><p aria-live="polite" id="saved"></p>
  </form>
  <p class="hint">La signature HMAC est produite par l'API avec la clé personnelle du relecteur. Elle n'est jamais exposée à l'agent ni aux outils MCP.</p>
</main>
<script>
const form=document.getElementById('review-form'),kind=document.getElementById('target-kind'),decision=document.getElementById('decision'),fingerprint=document.getElementById('fingerprint'),reason=document.getElementById('reason');
function updateRequirements(){fingerprint.required=true;reason.required=['refuse','non_conforme'].includes(decision.value);}
kind.addEventListener('change',updateRequirements);decision.addEventListener('change',updateRequirements);updateRequirements();
form.addEventListener('submit',async event=>{event.preventDefault();const saved=document.getElementById('saved'),error=document.getElementById('reason-error');saved.textContent='';error.textContent='';try{const response=await fetch(form.action,{method:'POST',credentials:'same-origin',headers:{'Content-Type':'application/x-www-form-urlencoded'},body:new URLSearchParams(new FormData(form))});if(!response.ok){saved.textContent=`Échec de l'enregistrement (${response.status}).`;return;}const result=await response.json();saved.textContent=`Décision enregistrée : ${result.id}`;}catch{saved.textContent='Échec de connexion. La décision n’a pas été confirmée.';}});
</script></body></html>"##
            .replace("<!--MODE-->", &mode_line())
            .replace("</body>",concat!("<script>",include_str!("review_seo.js"),include_str!("review_reouverture.js"),include_str!("review_preuves.js"),"</script></body>")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reviewer::Reviewer;
    use axum::extract::Extension;
    use uuid::Uuid;

    #[tokio::test]
    async fn page_wires_accessible_form_to_signed_decision_endpoint() {
        let html = page(Extension(Reviewer {
            org_id: Uuid::nil(),
            id: Uuid::nil(),
            email: "reviewer@example.test".into(),
        }))
        .await
        .0;
        for marker in [
            "lang=\"fr\"",
            "href=\"#contenu\"",
            "action=\"/review/decisions\" method=\"post\"",
            "name=\"target_kind\"",
            "name=\"target_id\"",
            "aria-live",
            "role=\"alert\"",
            "credentials:'same-origin'",
            "empreinte exacte",
            "Mode : ",
            "Taux de réouverture",
            "/review/reouverture",
            "id=\"preuves\"",
            "/review/preuves/",
        ] {
            assert!(html.contains(marker), "missing {marker}");
        }
        assert!(!html.contains("Bearer"));
        assert!(!html.contains("sha256:exemple-a-remplacer"));
        assert!(!html.contains("ApprovalKey") && !html.contains("ReviewSigningKey"));
    }

    fn decision_de(compte: &str) -> ReviewDecision {
        let event = |author: &str, reason: &str| ReviewEvent {
            status: CriterionStatus::Pass,
            author: author.to_owned(),
            reviewed_at: "2027-01-01T10:00:00Z".to_owned(),
            reason: reason.to_owned(),
            evidence: Vec::new(),
            qualification: None,
        };
        let mut decision = ReviewDecision::from_legacy("1.1", event(compte, "vu"));
        decision.account = Some(compte.to_owned());
        decision.signature = Some("sig-1".to_owned());
        decision
    }

    #[test]
    fn only_another_account_can_contest_and_the_first_decision_is_kept() {
        let first = decision_de("premiere@agence.test");
        let event = |author: &str, reason: &str| ReviewEvent {
            status: CriterionStatus::Fail,
            author: author.to_owned(),
            reviewed_at: "2027-01-02T10:00:00Z".to_owned(),
            reason: reason.to_owned(),
            evidence: Vec::new(),
            qualification: None,
        };
        // Same account, whatever the case: refused.
        assert_eq!(
            contester(&first, "Premiere@agence.test", event("x", "motif")).unwrap_err(),
            StatusCode::FORBIDDEN
        );
        // No reason: refused.
        assert_eq!(
            contester(
                &first,
                "seconde@agence.test",
                event("seconde@agence.test", " ")
            )
            .unwrap_err(),
            StatusCode::BAD_REQUEST
        );
        let contesting = contester(
            &first,
            "seconde@agence.test",
            event("seconde@agence.test", "alternative absente"),
        )
        .expect("contested");
        assert_eq!(contesting.contests, first.signature);
        assert_eq!(contesting.account.as_deref(), Some("seconde@agence.test"));
        assert_eq!(first.event.author, "premiere@agence.test");
    }

    #[test]
    fn review_shows_only_contrast_and_image_proofs() {
        let kept = preuves_revue(vec![
            serde_json::json!({"plugin": "contrast"}),
            serde_json::json!({"plugin": "lang"}),
            serde_json::json!({"plugin": "images"}),
            serde_json::json!({"mesures": {}}),
        ]);
        let ids: Vec<_> = kept.iter().map(|p| p["plugin"].as_str()).collect();
        assert_eq!(ids, [Some("contrast"), Some("images")]);
    }
}
