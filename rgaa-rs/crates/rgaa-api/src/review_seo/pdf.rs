//! Le serveur choisit les octets à approuver. Le navigateur ne fournit jamais le PDF à signer.
use super::{
    points, verified, AppState, Extension, Json, Path, Point, Reviewer, State, StatusCode,
};
use axum::{
    http::header,
    response::{IntoResponse, Response},
};
use chrono::Utc;
use rgaa_core::DomainObservation;
use rgaa_remediation::{deliverable_hash, ApprovalKey, DeliverableApproval, DeliverableDecision};
use rgaa_report::{declaration::echappe, CabinetBrand};
use rgaa_seo::{missions::Missions, referentiel, Affichage, Nature, Resultat, Verdict};
use std::{
    collections::BTreeMap,
    env, fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

type Failure = (StatusCode, &'static str);
const CONFIG: Failure = (
    StatusCode::SERVICE_UNAVAILABLE,
    "Configuration de marque, missions ou clés de revue indisponible.",
);
const BLOCK: Failure = (
    StatusCode::CONFLICT,
    "Une non-conformité reste sans décision ou la collecte est incomplète.",
);
const STALE: Failure = (
    StatusCode::CONFLICT,
    "Aperçu expiré ou modifié. Générez un nouveau PDF.",
);

struct Preview {
    audit: String,
    digest: String,
    source: String,
    expires: Instant,
}

#[derive(Clone, Default)]
pub(crate) struct Previews(Arc<Mutex<BTreeMap<Uuid, Preview>>>);

fn key(id: Uuid) -> Result<ApprovalKey, Failure> {
    let path = env::var_os(format!("RGAA_SEO_APPROVAL_KEY_FILE_{id}")).ok_or(CONFIG)?;
    let meta = fs::symlink_metadata(&path).map_err(|_| CONFIG)?;
    if !meta.is_file() || !(32..=4096).contains(&meta.len()) {
        return Err(CONFIG);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(CONFIG);
        }
    }
    Ok(ApprovalKey::new(fs::read(path).map_err(|_| CONFIG)?))
}

fn summary(
    observations: &[DomainObservation],
    file: &BTreeMap<String, Point>,
) -> Result<(usize, usize), Failure> {
    let mut ok = 0;
    let mut failures = 0;
    let mut review = 0;
    for o in observations.iter().filter(|o| o.est_controle_seo()) {
        if !o.complete {
            return Err(BLOCK);
        }
        let results = o.detail["resultats"].as_array().ok_or(BLOCK)?;
        for r in results {
            match r["verdict"].as_str() {
                Some("conforme") => ok += 1,
                Some("non_conforme") => failures += 1,
                Some("a_revoir") => review += 1,
                Some("rien_a_signaler" | "non_applicable" | "non_evalue") => (),
                _ => return Err(BLOCK),
            }
        }
    }
    if review + failures != file.len()
        || failures
            != file
                .values()
                .filter(|p| p.verdict == Verdict::NonConforme && p.reprise.is_some())
                .count()
    {
        return Err(BLOCK);
    }
    Ok((
        ok,
        file.values()
            .filter(|p| p.verdict == Verdict::ARevoir && p.reprise.is_none())
            .count(),
    ))
}

async fn document(
    state: &AppState,
    actor: &Reviewer,
    audit: &str,
) -> Result<(String, usize, ApprovalKey), Failure> {
    let bundle = state
        .storage
        .get_bundle_for_org(actor.org_id, audit)
        .await
        .map_err(|_| CONFIG)?
        .ok_or((StatusCode::NOT_FOUND, "Audit introuvable."))?;
    let obs = &bundle.domain_observations;
    let (file, decisions) = verified(state, actor, points(obs))
        .await
        .map_err(|_| CONFIG)?;
    let (ok, excluded) = summary(obs, &file)?;
    let key = key(actor.id)?;
    let registry = referentiel();
    let day = Utc::now().date_naive();
    let results: Vec<_> = file
        .into_iter()
        .map(|(empreinte, p)| Resultat {
            controle: p.controle,
            verdict: p.verdict,
            sujet: p.page,
            valeurs: p.valeurs,
            empreinte,
        })
        .collect();
    let config = |name: &str| {
        env::var_os(format!("{name}_{}", actor.org_id))
            .map(PathBuf::from)
            .ok_or(CONFIG)
    };
    let missions =
        Missions::charger(Some(&config("RGAA_SEO_MISSIONS")?), registry).map_err(|_| CONFIG)?;
    let brand = CabinetBrand::charger(&config("RGAA_SEO_BRAND")?).map_err(|_| CONFIG)?;
    let groups = missions
        .regrouper(registry, &results, &decisions)
        .map_err(|_| CONFIG)?;
    if !groups.non_rattaches.is_empty() {
        return Err((
            StatusCode::CONFLICT,
            "Un résultat retenu reste sans mission.",
        ));
    }
    let mut html = format!(
        r#"<!doctype html><html lang="fr"><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:"><title>Rapport de visibilité</title>
<style>@page{{size:A4;margin:17mm}}body{{font:12pt/1.5 sans-serif;color:#172537;overflow-wrap:anywhere}}header{{padding:1em}}h1{{font-size:20pt}}h2{{break-after:avoid}}article{{border-top:1px solid #546474;break-inside:avoid;display:grid;grid-template-columns:3fr 2fr;gap:1em}}aside{{font-size:11pt}}.brand-logo{{max-width:38mm;max-height:16mm}}</style>{}
<header>{}<h1>Rapport de visibilité</h1></header><main><p>{} · {day}</p><p>Audit technique, données structurées et lisibilité par les moteurs IA</p><p>Résultats conformes relevés sur le périmètre audité : {ok}.</p>"#,
        brand.style_html(),
        brand.identity_html(),
        echappe(&bundle.url)
    );
    let mut included = 0;
    for group in groups.missions {
        let mut section = String::new();
        for r in group.resultats {
            let c = registry
                .controles
                .iter()
                .find(|c| c.id == r.controle)
                .ok_or(CONFIG)?;
            let Affichage::Texte(e) = c.affichage(&key, day) else {
                continue;
            };
            let label = if c.nature == Nature::Exigence {
                "À corriger"
            } else {
                "À améliorer"
            };
            let mut text = String::new();
            for line in [&e.mesure, &e.utilite, &e.correction, &e.source_adresse]
                .into_iter()
                .flatten()
            {
                text.push_str(&format!("<p>{}</p>", echappe(line)));
            }
            section.push_str(&format!(
                "<article><div><h3>{label} · {}</h3><p>{}</p></div><aside>{text}</aside></article>",
                echappe(&c.intitule),
                echappe(&r.sujet)
            ));
            included += 1;
        }
        if !section.is_empty() {
            html.push_str(&format!("<h2>{}</h2>{section}", echappe(&group.intitule)));
        }
    }
    if included == 0 {
        return Err((
            StatusCode::CONFLICT,
            "Aucun point retenu avec une explication signée et à jour.",
        ));
    }
    html.push_str("</main></html>");
    Ok((html, excluded, key))
}

fn filename() -> String {
    format!("rapport-seo-{}.pdf", Utc::now().format("%Y-%m"))
}

fn render(html: String) -> Result<Vec<u8>, Failure> {
    let error = (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Échec de la production du PDF balisé.",
    );
    let dir = tempfile::tempdir().map_err(|_| error)?;
    let source = dir.path().join("rapport.html");
    let output = dir.path().join("rapport.pdf");
    fs::write(&source, html).map_err(|_| error)?;
    let bin = env::var("RGAA_CHROMIUM_BIN").unwrap_or_else(|_| "chromium".into());
    rgaa_report::pdf::print_to_pdf_chromium(&bin, &source, &output).map_err(|_| error)?;
    let bytes = fs::read(output).map_err(|_| error)?;
    if !bytes.starts_with(b"%PDF-") || !bytes.windows(15).any(|s| s == b"/StructTreeRoot") {
        return Err(error);
    }
    Ok(bytes)
}

pub(crate) async fn preview(
    State(state): State<AppState>,
    Extension(actor): Extension<Reviewer>,
    Extension(cache): Extension<Previews>,
    Path(audit): Path<String>,
) -> Result<Response, Failure> {
    let (html, count, _) = document(&state, &actor, &audit).await?;
    let source = deliverable_hash(format!("{count}:{html}").as_bytes());
    let bytes = tokio::task::spawn_blocking(move || render(html))
        .await
        .map_err(|_| CONFIG)??;
    let digest = deliverable_hash(&bytes);
    cache.0.lock().map_err(|_| CONFIG)?.insert(
        actor.id,
        Preview {
            audit,
            digest: digest.clone(),
            source,
            expires: Instant::now() + Duration::from_secs(900),
        },
    );
    Ok((
        [
            (header::CONTENT_TYPE.as_str(), "application/pdf".to_owned()),
            ("x-pdf-name", filename()),
            ("x-pdf-hash", digest),
            ("x-unreviewed", count.to_string()),
        ],
        bytes,
    )
        .into_response())
}

pub(crate) async fn approve(
    State(state): State<AppState>,
    Extension(actor): Extension<Reviewer>,
    Extension(cache): Extension<Previews>,
    Path(audit): Path<String>,
    Json(digest): Json<String>,
) -> Result<Json<DeliverableApproval>, Failure> {
    let (html, count, key) = document(&state, &actor, &audit).await?;
    let mut previews = cache.0.lock().map_err(|_| CONFIG)?;
    let preview = previews.get(&actor.id).ok_or(STALE)?;
    if preview.audit != audit
        || preview.digest != digest
        || preview.expires <= Instant::now()
        || preview.source != deliverable_hash(format!("{count}:{html}").as_bytes())
    {
        return Err(STALE);
    }
    previews.remove(&actor.id);
    DeliverableApproval::sign(
        &filename(),
        &digest,
        &actor.email,
        DeliverableDecision::Approved,
        &key,
    )
    .map(Json)
    .map_err(|_| CONFIG)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_core::{AuditDomain, DomainObservationState, Geste, SOURCE_CONTROLE_SEO};
    use serde_json::json;

    #[test]
    fn pending_failure_blocks_and_unreviewed_advice_is_counted() {
        let c = referentiel()
            .controles
            .iter()
            .find(|c| c.id == "O01")
            .unwrap();
        let obs = vec![DomainObservation {
            domain: AuditDomain::Seo,
            subject_url: "https://ex.test/".into(),
            source: format!("{SOURCE_CONTROLE_SEO}O01"),
            state: DomainObservationState::Issue,
            observed_at: String::new(),
            complete: true,
            evidence_sha256: None,
            detail: json!({"controle":"O01","version_controle":c.version,"resultats":[
                {"verdict":"non_conforme","valeurs":{"title":""}},
                {"verdict":"a_revoir","valeurs":{"title":"à revoir"}},
                {"verdict":"conforme","valeurs":{}}
            ]}),
        }];
        let mut file = points(&obs);
        assert_eq!(summary(&obs, &file), Err(BLOCK));
        let failure = file
            .values_mut()
            .find(|p| p.verdict == Verdict::NonConforme)
            .unwrap();
        failure.reprise = Some((Geste::Ecarter, "relecteur".into(), "2026-12-17".into()));
        assert_eq!(summary(&obs, &file), Ok((1, 1)));
    }
}
