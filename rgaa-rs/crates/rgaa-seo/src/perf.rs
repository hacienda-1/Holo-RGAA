//! Core Web Vitals (CrUX, p75 sur 28 jours) et audits Lighthouse (PageSpeed Insights).

use crate::{Instantane, Sortie};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

/// `(contrôle, bon ≤, mauvais >)`, seuils publiés sur web.dev.
fn seuil(
    sortie: &mut Sortie,
    controle: &str,
    valeur: Option<f64>,
    bon: f64,
    mauvais: f64,
    sujet: &str,
) {
    let Some(v) = valeur else { return };
    sortie.si(
        controle,
        v <= bon,
        sujet,
        json!({ "p75": v, "bon": bon, "mauvais": mauvais }),
    );
}

/// Une réponse CrUX qui porte au moins une métrique : un enregistrement vide ne mesure rien.
fn crux_mesure(c: &crate::Crux) -> bool {
    [c.lcp_ms, c.inp_ms, c.cls, c.fcp_ms, c.ttfb_ms]
        .iter()
        .any(Option::is_some)
}

/// Un résultat PSI qui porte au moins un audit noté.
fn psi_mesure(p: &crate::Psi) -> bool {
    p.audits.values().any(|m| m.values().any(Option::is_some))
}

/// Une catégorie Lighthouse est respectée si au moins un audit est noté, qu'aucun n'est sous
/// `min` et qu'aucun n'a échoué à s'exécuter. Sans échec mais avec un score absent : non évaluée.
fn categorie(
    s: &mut Sortie,
    controle: &str,
    sujet: &str,
    audits: &BTreeMap<String, Option<f64>>,
    min: f64,
    raison: Option<&str>,
) {
    let echecs: Vec<&String> = audits
        .iter()
        .filter(|(_, sc)| sc.is_some_and(|v| v < min))
        .map(|(id, _)| id)
        .collect();
    let sans_score: Vec<&String> = audits
        .iter()
        .filter(|(_, sc)| sc.is_none())
        .map(|(id, _)| id)
        .collect();
    let rien_en_echec = echecs.is_empty();
    if rien_en_echec && sans_score.is_empty() && !audits.is_empty() {
        s.si(controle, true, sujet, json!({}));
    } else {
        let mut v = json!({ "audits": echecs, "sans_score": sans_score });
        if let Some(r) = raison {
            v["raison"] = json!(r);
        }
        if rien_en_echec {
            s.non_evalue(controle, sujet, v);
        } else {
            s.a_revoir(controle, sujet, v);
        }
    }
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
        .filter(|c| c.niveau == "origin" && crux_mesure(c))
        .filter_map(|c| origine(&c.cible))
        .collect();
    for absent in &instantane.crux_absents {
        let repli = origine(absent).is_some_and(|o| origines.contains(&o));
        if repli {
            s.si("P06", true, absent, json!({ "repli": "origine" }));
        } else {
            s.non_evalue(
                "P06",
                absent,
                json!({ "raison": "trafic insuffisant pour CrUX" }),
            );
        }
    }

    let mut strategies: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for p in &instantane.psi {
        let couverture = strategies.entry(p.url.as_str()).or_default();
        if psi_mesure(p) {
            couverture.insert(p.strategie.as_str());
        }
        let sujet = format!("{} ({})", p.url, p.strategie);
        let vide = BTreeMap::new();
        let audits = |cat: &str| p.audits.get(cat).unwrap_or(&vide);
        // P07 : audits de performance en échec (lab, information).
        if p.audits.contains_key("performance") {
            categorie(s, "P07", &sujet, audits("performance"), 0.9, None);
            // O20 : image LCP chargée en lazy. Lighthouse 13 a retiré `lcp-lazy-loaded` au profit
            // de `lcp-discovery-insight`, qui le couvre sans l'isoler.
            let lazy = ["lcp-lazy-loaded", "lcp-discovery-insight"]
                .into_iter()
                .find_map(|id| Some((id, (*audits("performance").get(id)?)?)));
            if let Some((audit, score)) = lazy {
                s.si(
                    "O20",
                    score >= 1.0,
                    &sujet,
                    json!({ "audit": audit, "score": score }),
                );
            }
        }
        // P08 : audits SEO binaires.
        for (id, score) in audits("seo") {
            let sujet_audit = format!("{sujet}#{id}");
            match score {
                Some(v) => s.si("P08", *v >= 1.0, &sujet_audit, json!({ "score": v })),
                None => s.non_evalue(
                    "P08",
                    &sujet_audit,
                    json!({ "raison": "audit en erreur, aucun score" }),
                ),
            }
        }
        // P09 : accessibilité, à rapprocher des critères RGAA.
        if p.audits.contains_key("accessibility") {
            categorie(
                s,
                "P09",
                &sujet,
                audits("accessibility"),
                1.0,
                Some("à rapprocher des critères RGAA"),
            );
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
