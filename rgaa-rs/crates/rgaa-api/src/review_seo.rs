//! Revue des seules preuves SEO conservées dans le bundle de l’agence.
pub(crate) mod pdf;

use crate::{
    review::review_key,
    reviewer::{accounts, Reviewer},
    AppState,
};
use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    Json,
};
use chrono::Utc;
use rgaa_core::{
    AuditDomain, CriterionStatus, DomainObservation, Geste, ReviewDecision, ReviewEvent,
    ReviewTarget, SOURCE_CONTROLE_SEO,
};
use rgaa_seo::Verdict;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize)]
pub(crate) struct Point {
    controle: String,
    titre: String,
    page: String,
    version: String,
    verdict: Verdict,
    valeurs: Value,
    reprise: Option<(Geste, String, String)>,
}

fn points(observations: &[DomainObservation]) -> BTreeMap<String, Point> {
    let mut file = BTreeMap::new();
    for o in observations
        .iter()
        .filter(|o| o.domain == AuditDomain::Seo && o.complete && !o.subject_url.trim().is_empty())
    {
        let Some(id) = o.source.strip_prefix(SOURCE_CONTROLE_SEO) else {
            continue;
        };
        let Some(c) = rgaa_seo::referentiel()
            .controles
            .iter()
            .find(|c| c.id == id)
        else {
            continue;
        };
        if o.detail["controle"] != id || o.detail["version_controle"] != c.version {
            continue;
        }
        let Some(resultats) = o.detail["resultats"].as_array() else {
            continue;
        };
        for resultat in resultats {
            let verdict = match resultat["verdict"].as_str() {
                Some("non_conforme") => Verdict::NonConforme,
                Some("a_revoir") => Verdict::ARevoir,
                _ => continue,
            };
            let Some(valeurs) = resultat.get("valeurs") else {
                continue;
            };
            let empreinte =
                rgaa_seo::empreinte_preuve(id, c.version, verdict, &o.subject_url, valeurs);
            file.insert(
                empreinte,
                Point {
                    controle: id.to_owned(),
                    titre: c.intitule.clone(),
                    page: o.subject_url.clone(),
                    version: c.version.to_string(),
                    verdict,
                    valeurs: valeurs.clone(),
                    reprise: None,
                },
            );
        }
    }
    file
}

async fn load(
    state: &AppState,
    actor: &Reviewer,
    audit: &str,
) -> Result<BTreeMap<String, Point>, StatusCode> {
    let bundle = state
        .storage
        .get_bundle_for_org(actor.org_id, audit)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(points(&bundle.domain_observations))
}

pub(crate) async fn queue(
    State(state): State<AppState>,
    Extension(actor): Extension<Reviewer>,
    Path(audit): Path<String>,
) -> Result<Json<BTreeMap<String, Point>>, StatusCode> {
    let file = load(&state, &actor, &audit).await?;
    Ok(Json(verified(&state, &actor, file).await?.0))
}

async fn verified(
    state: &AppState,
    actor: &Reviewer,
    mut file: BTreeMap<String, Point>,
) -> Result<(BTreeMap<String, Point>, Vec<ReviewDecision>), StatusCode> {
    let mut retained = Vec::new();
    let digests: Vec<_> = file.keys().cloned().collect();
    let decisions = state
        .storage
        .page_reviews(actor.org_id, &digests)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let keys: BTreeMap<_, _> = accounts()?
        .into_iter()
        .filter(|r| r.org_id == actor.org_id)
        .filter_map(|r| Some((r.email, review_key(r.id)?)))
        .collect();
    for d in decisions {
        let (
            Some(digest),
            Some(geste),
            ReviewTarget::Control {
                control_id,
                page: Some(page),
            },
        ) = (&d.evidence_digest, d.geste, &d.target)
        else {
            continue;
        };
        let Some(p) = file.get_mut(digest) else {
            continue;
        };
        if p.reprise.is_none()
            && control_id == &p.controle
            && page == &p.page
            && d.carry_forward(digest, &p.version).is_some()
            && d.account.as_ref() == Some(&d.event.author)
            && keys
                .get(&d.event.author)
                .is_some_and(|key| d.verify_signature(key))
        {
            p.reprise = Some((geste, d.event.author.clone(), d.event.reviewed_at.clone()));
            retained.push(d);
        }
    }
    Ok((file, retained))
}

#[derive(Deserialize)]
pub(crate) struct Selection {
    preuves: BTreeSet<String>,
    geste: Geste,
    motif: String,
}

pub(crate) async fn decide(
    State(state): State<AppState>,
    Extension(actor): Extension<Reviewer>,
    Path(audit): Path<String>,
    Json(input): Json<Selection>,
) -> Result<StatusCode, StatusCode> {
    if input.preuves.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let file = load(&state, &actor, &audit).await?;
    let key = review_key(actor.id).ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let mut decisions = Vec::new();
    let date = Utc::now().to_rfc3339();
    for digest in input.preuves {
        let p = file.get(&digest).ok_or(StatusCode::CONFLICT)?;
        let event = ReviewEvent {
            author: actor.email.clone(),
            reviewed_at: date.clone(),
            reason: input.motif.clone(),
            evidence: vec![],
            status: if p.verdict == Verdict::NonConforme {
                CriterionStatus::Fail
            } else {
                CriterionStatus::NeedsReview
            },
            qualification: None,
        };
        let d = ReviewDecision::sur_page(
            p.controle.clone(),
            p.page.clone(),
            input.geste,
            digest,
            p.version.clone(),
            event,
        )
        .ok_or(StatusCode::BAD_REQUEST)?;
        decisions.push(d.sign(&key));
    }
    state
        .storage
        .save_page_reviews(actor.org_id, &decisions)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::CREATED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::DomainObservationState;
    use serde_json::json;

    #[test]
    fn proof_is_local_to_one_page_and_requires_a_current_complete_control() {
        let c = rgaa_seo::referentiel()
            .controles
            .iter()
            .find(|c| c.id == "O01")
            .unwrap();
        let mut o = DomainObservation {
            domain: AuditDomain::Seo,
            subject_url: "https://example.test/a".into(),
            source: format!("{SOURCE_CONTROLE_SEO}O01"),
            state: DomainObservationState::Issue,
            detail: json!({"controle":"O01","version_controle":c.version,"resultats":[
                {"verdict":"non_conforme","valeurs":{"title":""}},
                {"verdict":"conforme","valeurs":{"title":"Test"}}]}),
            observed_at: String::new(),
            complete: true,
            evidence_sha256: Some("snapshot".into()),
        };
        let first = points(&[o.clone()]);
        assert_eq!(first.len(), 1);
        o.evidence_sha256 = Some("other snapshot".into());
        assert!(points(&[o.clone()]).keys().eq(first.keys()));
        o.subject_url.push('b');
        assert!(!points(&[o.clone()]).keys().eq(first.keys()));
        o.complete = false;
        assert!(points(&[o.clone()]).is_empty());
        o.complete = true;
        o.detail["version_controle"] = json!(0);
        assert!(points(&[o]).is_empty());
    }
}
