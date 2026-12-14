//! Core Web Vitals (CrUX, p75 sur 28 jours) et audits Lighthouse (PageSpeed Insights).

use crate::{Instantane, Sortie, Verdict};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

/// `(règle, bon ≤, mauvais >)`, seuils publiés sur web.dev.
fn seuil(
    sortie: &mut Sortie,
    regle: &str,
    valeur: Option<f64>,
    bon: f64,
    mauvais: f64,
    sujet: &str,
) {
    let Some(v) = valeur else { return };
    let verdict = if v <= bon {
        Verdict::Conforme
    } else if v > mauvais {
        Verdict::NonConforme
    } else {
        Verdict::NeedsReview
    };
    sortie.ajouter(
        regle,
        verdict,
        sujet,
        json!({ "p75": v, "bon": bon, "mauvais": mauvais }),
    );
}

fn origine(u: &str) -> Option<String> {
    Url::parse(u).ok().map(|u| u.origin().ascii_serialization())
}

pub(crate) fn evaluer(instantane: &Instantane, s: &mut Sortie) {
    for c in &instantane.crux {
        let sujet = format!("{} ({})", c.cible, c.niveau);
        seuil(s, "P01", c.lcp_ms, 2500.0, 4000.0, &sujet);
        seuil(s, "P02", c.inp_ms, 200.0, 500.0, &sujet);
        seuil(s, "P03", c.cls, 0.1, 0.25, &sujet);
        seuil(s, "P04", c.fcp_ms, 1800.0, 3000.0, &sujet);
        seuil(s, "P05", c.ttfb_ms, 800.0, 1800.0, &sujet);
    }
    let origines: BTreeSet<String> = instantane
        .crux
        .iter()
        .filter(|c| c.niveau == "origin")
        .filter_map(|c| origine(&c.cible))
        .collect();
    for absent in &instantane.crux_absents {
        let repli = origine(absent).is_some_and(|o| origines.contains(&o));
        if repli {
            s.si("P06", true, absent, json!({ "repli": "origine" }));
        } else {
            s.ajouter(
                "P06",
                Verdict::NeedsReview,
                absent,
                json!({ "raison": "trafic insuffisant pour CrUX" }),
            );
        }
    }

    let mut strategies: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for p in &instantane.psi {
        strategies
            .entry(p.url.as_str())
            .or_default()
            .insert(p.strategie.as_str());
        let sujet = format!("{} ({})", p.url, p.strategie);
        let vide = BTreeMap::new();
        let audits = |cat: &str| p.audits.get(cat).unwrap_or(&vide);
        // P07 : audits de performance en échec (lab, information).
        if p.audits.contains_key("performance") {
            let echecs: Vec<&String> = audits("performance")
                .iter()
                .filter(|(_, sc)| sc.is_some_and(|v| v < 0.9))
                .map(|(id, _)| id)
                .collect();
            if echecs.is_empty() {
                s.si("P07", true, &sujet, json!({}));
            } else {
                s.ajouter(
                    "P07",
                    Verdict::NeedsReview,
                    &sujet,
                    json!({ "audits": echecs }),
                );
            }
            // O20 : image LCP chargée en lazy.
            if let Some(Some(score)) = audits("performance").get("lcp-lazy-loaded") {
                s.si("O20", *score >= 1.0, &sujet, json!({ "score": score }));
            }
        }
        // P08 : audits SEO binaires.
        for (id, score) in audits("seo") {
            if let Some(v) = score {
                s.si(
                    "P08",
                    *v >= 1.0,
                    &format!("{sujet}#{id}"),
                    json!({ "score": v }),
                );
            }
        }
        // P09 : accessibilité, à rapprocher des critères RGAA.
        if p.audits.contains_key("accessibility") {
            let echecs: Vec<&String> = audits("accessibility")
                .iter()
                .filter(|(_, sc)| sc.is_some_and(|v| v < 1.0))
                .map(|(id, _)| id)
                .collect();
            if echecs.is_empty() {
                s.si("P09", true, &sujet, json!({}));
            } else {
                s.ajouter(
                    "P09",
                    Verdict::NeedsReview,
                    &sujet,
                    json!({ "audits": echecs, "raison": "à rapprocher des critères RGAA" }),
                );
            }
        }
    }
    // P10 : mobile et desktop.
    for (url, st) in &strategies {
        s.si(
            "P10",
            st.contains("mobile") && st.contains("desktop"),
            url,
            json!({ "strategies": st }),
        );
    }
}
