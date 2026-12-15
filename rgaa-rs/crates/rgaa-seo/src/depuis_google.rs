//! Conversion des réponses brutes des API Google vers l'instantané.
//! Fonctions pures : la collecte réseau vit dans `rgaa-connecteurs`.

use crate::{Crux, Inspection, LigneGa4, LigneGsc, Psi, SitemapGsc};
use serde_json::Value;
use std::collections::BTreeMap;

fn nombre(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn chaine(v: &Value, cle: &str) -> Option<String> {
    v.get(cle).and_then(Value::as_str).map(str::to_owned)
}

/// Un enregistrement CrUX (`records:queryRecord`) ; `niveau` vaut `url` ou `origin`.
#[must_use]
pub fn crux(cible: &str, niveau: &str, reponse: &Value) -> Crux {
    let p75 = |metriques: &[&str]| {
        metriques
            .iter()
            .find_map(|m| nombre(reponse.pointer(&format!("/record/metrics/{m}/percentiles/p75"))?))
    };
    Crux {
        cible: cible.to_owned(),
        niveau: niveau.to_owned(),
        lcp_ms: p75(&["largest_contentful_paint"]),
        inp_ms: p75(&["interaction_to_next_paint"]),
        cls: p75(&["cumulative_layout_shift"]),
        fcp_ms: p75(&["first_contentful_paint"]),
        ttfb_ms: p75(&["experimental_time_to_first_byte", "time_to_first_byte"]),
    }
}

/// Un résultat `runPagespeed` : scores des audits par catégorie, hors audits
/// manuels, informatifs ou non applicables.
#[must_use]
pub fn psi(url: &str, strategie: &str, reponse: &Value) -> Psi {
    let mut audits = BTreeMap::new();
    let lh = reponse.get("lighthouseResult");
    let tous = lh.and_then(|l| l.get("audits"));
    if let Some(categories) = lh
        .and_then(|l| l.get("categories"))
        .and_then(Value::as_object)
    {
        for (cat, c) in categories {
            let mut m = BTreeMap::new();
            for r in c
                .get("auditRefs")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(id) = r.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let Some(a) = tous.and_then(|t| t.get(id)) else {
                    continue;
                };
                let mode = a
                    .get("scoreDisplayMode")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if matches!(mode, "manual" | "notApplicable" | "informative") {
                    continue;
                }
                // Un audit en erreur reste présent, sans score : il n'a rien mesuré, et les
                // contrôles ne doivent pas le confondre avec un audit réussi ou absent.
                let score = if mode == "error" {
                    None
                } else {
                    a.get("score").and_then(nombre)
                };
                m.insert(id.to_owned(), score);
            }
            audits.insert(cat.clone(), m);
        }
    }
    Psi {
        url: url.to_owned(),
        strategie: strategie.to_owned(),
        audits,
    }
}

/// Une réponse `urlInspection.index.inspect`.
#[must_use]
pub fn inspection(url: &str, reponse: &Value) -> Inspection {
    let r = reponse.get("inspectionResult").unwrap_or(&Value::Null);
    let i = r.get("indexStatusResult").unwrap_or(&Value::Null);
    let enrichis = r.get("richResultsResult");
    let verdict = enrichis
        .and_then(|e| chaine(e, "verdict"))
        .unwrap_or_default();
    let detectes: Vec<&Value> = enrichis
        .and_then(|e| e.get("detectedItems"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .collect();
    // Statut par type, d'après ses propres problèmes : le verdict de la page ne dit pas quel
    // type a échoué. Un avertissement n'est pas une erreur. Sans détail, le verdict de la page
    // ne vaut que pour un type seul.
    let statut = |d: &Value| match d.get("items").and_then(Value::as_array) {
        Some(items) => {
            let erreur = items
                .iter()
                .filter_map(|i| i.get("issues").and_then(Value::as_array))
                .flatten()
                .any(|p| chaine(p, "severity").as_deref() == Some("ERROR"));
            if erreur { "FAIL" } else { "PASS" }.to_owned()
        }
        None if detectes.len() == 1 => verdict.clone(),
        None => "INDETERMINE".to_owned(),
    };
    let resultats_enrichis = detectes
        .iter()
        .filter_map(|d| Some((chaine(d, "richResultType")?, statut(d))))
        .collect();
    Inspection {
        url: url.to_owned(),
        verdict: chaine(i, "verdict"),
        coverage_state: chaine(i, "coverageState"),
        indexing_state: chaine(i, "indexingState"),
        robots_txt_state: chaine(i, "robotsTxtState"),
        page_fetch_state: chaine(i, "pageFetchState"),
        google_canonical: chaine(i, "googleCanonical"),
        user_canonical: chaine(i, "userCanonical"),
        last_crawl_time: chaine(i, "lastCrawlTime"),
        resultats_enrichis,
    }
}

/// Une réponse `sitemaps.list`.
#[must_use]
pub fn sitemaps(reponse: &Value) -> Vec<SitemapGsc> {
    reponse
        .get("sitemap")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some(SitemapGsc {
                path: chaine(s, "path")?,
                errors: s.get("errors").and_then(nombre).unwrap_or(0.0) as u64,
                warnings: s.get("warnings").and_then(nombre).unwrap_or(0.0) as u64,
                is_pending: s.get("isPending").and_then(Value::as_bool).unwrap_or(false),
                last_downloaded: chaine(s, "lastDownloaded"),
            })
        })
        .collect()
}

/// Lignes `searchAnalytics.query`, `dimensions` dans l'ordre de la demande
/// (`query`, `page`, `device`).
#[must_use]
pub fn lignes_gsc(lignes: &[Value], dimensions: &[&str]) -> Vec<LigneGsc> {
    lignes
        .iter()
        .map(|l| {
            let cles: Vec<String> = l
                .get("keys")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|k| k.as_str().map(str::to_owned))
                .collect();
            let dim = |nom: &str| {
                dimensions
                    .iter()
                    .position(|d| *d == nom)
                    .and_then(|i| cles.get(i).cloned())
            };
            let n = |k: &str| l.get(k).and_then(nombre).unwrap_or(0.0);
            LigneGsc {
                requete: dim("query"),
                page: dim("page"),
                appareil: dim("device"),
                clics: n("clicks"),
                impressions: n("impressions"),
                position: n("position"),
            }
        })
        .collect()
}

/// Lignes `runReport` GA4. Dimensions reconnues : `landingPage`,
/// `landingPagePlusQueryString`, `sessionSource`, `sessionDefaultChannelGroup` ;
/// mesures : `sessions`, `engagementRate`, `keyEvents`.
#[must_use]
pub fn lignes_ga4(reponse: &Value) -> Vec<LigneGa4> {
    let noms = |cle: &str| -> Vec<String> {
        reponse
            .get(cle)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|h| chaine(h, "name"))
            .collect()
    };
    let (dims, mesures) = (noms("dimensionHeaders"), noms("metricHeaders"));
    reponse
        .get("rows")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let valeurs = |cle: &str| -> Vec<String> {
                r.get(cle)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|v| chaine(v, "value").unwrap_or_default())
                    .collect()
            };
            let (dv, mv) = (valeurs("dimensionValues"), valeurs("metricValues"));
            let dim = |n: &str| {
                dims.iter()
                    .position(|d| d == n)
                    .and_then(|i| dv.get(i).cloned())
            };
            let mes = |n: &str| {
                mesures
                    .iter()
                    .position(|d| d == n)
                    .and_then(|i| mv.get(i)?.parse::<f64>().ok())
            };
            Some(LigneGa4 {
                page_entree: dim("landingPage").or_else(|| dim("landingPagePlusQueryString"))?,
                source: dim("sessionSource").unwrap_or_default(),
                canal: dim("sessionDefaultChannelGroup").unwrap_or_default(),
                sessions: mes("sessions").unwrap_or(0.0),
                taux_engagement: mes("engagementRate"),
                evenements_cles: mes("keyEvents"),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lit_les_reponses_google() {
        let c = crux(
            "https://ex.fr/",
            "url",
            &json!({ "record": { "metrics": {
            "largest_contentful_paint": { "percentiles": { "p75": 2100 } },
            "cumulative_layout_shift": { "percentiles": { "p75": "0.12" } } } } }),
        );
        assert_eq!(c.lcp_ms, Some(2100.0));
        assert_eq!(c.cls, Some(0.12));
        assert_eq!(c.inp_ms, None);

        let p = psi(
            "u",
            "mobile",
            &json!({ "lighthouseResult": {
            "categories": { "seo": { "auditRefs": [ { "id": "document-title" }, { "id": "structured-data" } ] } },
            "audits": { "document-title": { "score": 1, "scoreDisplayMode": "binary" },
                        "structured-data": { "score": null, "scoreDisplayMode": "manual" } } } }),
        );
        assert_eq!(p.audits["seo"].len(), 1);

        let i = inspection(
            "u",
            &json!({ "inspectionResult": {
            "indexStatusResult": { "coverageState": "Submitted and indexed", "robotsTxtState": "ALLOWED" },
            "richResultsResult": { "verdict": "PASS", "detectedItems": [ { "richResultType": "FAQ" } ] } } }),
        );
        assert_eq!(
            i.resultats_enrichis,
            [("FAQ".to_owned(), "PASS".to_owned())]
        );
        let deux = inspection(
            "u",
            &json!({ "inspectionResult": { "richResultsResult": { "verdict": "FAIL", "detectedItems": [
                { "richResultType": "Product", "items": [ { "issues": [ { "severity": "WARNING" } ] } ] },
                { "richResultType": "Breadcrumbs", "items": [ { "issues": [ { "severity": "ERROR" } ] } ] },
                { "richResultType": "FAQ" } ] } } }),
        );
        assert_eq!(
            deux.resultats_enrichis,
            [
                ("Product".to_owned(), "PASS".to_owned()),
                ("Breadcrumbs".to_owned(), "FAIL".to_owned()),
                ("FAQ".to_owned(), "INDETERMINE".to_owned()),
            ]
        );

        let s = sitemaps(
            &json!({ "sitemap": [ { "path": "https://ex.fr/s.xml", "errors": "2", "isPending": true } ] }),
        );
        assert_eq!((s[0].errors, s[0].is_pending), (2, true));

        let g = lignes_gsc(
            &[
                json!({ "keys": ["crm", "https://ex.fr/"], "clicks": 3, "impressions": 9, "position": 4.2 }),
            ],
            &["query", "page"],
        );
        assert_eq!(g[0].requete.as_deref(), Some("crm"));

        let a = lignes_ga4(
            &json!({ "dimensionHeaders": [ { "name": "landingPage" }, { "name": "sessionSource" } ],
            "metricHeaders": [ { "name": "sessions" } ],
            "rows": [ { "dimensionValues": [ { "value": "/" }, { "value": "chatgpt.com" } ], "metricValues": [ { "value": "12" } ] } ] }),
        );
        assert_eq!((a[0].source.as_str(), a[0].sessions), ("chatgpt.com", 12.0));
    }
}
