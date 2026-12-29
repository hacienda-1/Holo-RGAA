//! Exports déterministes de la section Auto Research du rapport.

use std::fmt::Write as FmtWrite;
use std::io::Write;

use serde::Serialize;

use crate::guard::RechercheAuto;
use crate::{ExportPack, ReportError};

const MAX_PAGE_SIZE: usize = 1_000;

#[derive(Debug, Serialize)]
struct AutoResearchSummary<'a> {
    plan_id: &'a str,
    statut: &'a str,
    clusters: usize,
    constats: usize,
    opportunites: usize,
}

#[derive(Debug, Serialize)]
struct AutoResearchJson<'a> {
    summary: AutoResearchSummary<'a>,
    page: usize,
    page_size: usize,
    total: usize,
    clusters: &'a [crate::guard::ClusterResume],
    constats: &'a [crate::guard::ConstatResume],
    opportunites: &'a [crate::guard::OpportuniteResume],
    brief_markdown: &'a Option<String>,
}

fn summary(recherche: &RechercheAuto) -> AutoResearchSummary<'_> {
    AutoResearchSummary {
        plan_id: &recherche.plan_id,
        statut: &recherche.statut,
        clusters: recherche.clusters.len(),
        constats: recherche.constats.len(),
        opportunites: recherche.opportunites.len(),
    }
}

fn page_slice<T>(items: &[T], start: usize, end: usize, offset: usize) -> &[T] {
    let from = start.saturating_sub(offset).min(items.len());
    let to = end.saturating_sub(offset).min(items.len());
    if from >= to {
        &[]
    } else {
        &items[from..to]
    }
}

/// Serializes the Auto Research section with a stable summary and paginated rows.
///
/// Page numbering starts at one. A zero page is treated as page one and the
/// page size is capped to keep a single export bounded.
pub fn render_auto_research_json(
    recherche: &RechercheAuto,
    page: usize,
    page_size: usize,
) -> Result<String, ReportError> {
    let page = page.max(1);
    let page_size = page_size.clamp(1, MAX_PAGE_SIZE);
    let total = recherche
        .clusters
        .len()
        .saturating_add(recherche.constats.len())
        .saturating_add(recherche.opportunites.len());
    let start = page.saturating_sub(1).saturating_mul(page_size).min(total);
    let end = start.saturating_add(page_size).min(total);
    let constats_offset = recherche.clusters.len();
    let opportunites_offset = constats_offset.saturating_add(recherche.constats.len());
    serde_json::to_string_pretty(&AutoResearchJson {
        summary: summary(recherche),
        page,
        page_size,
        total,
        clusters: page_slice(&recherche.clusters, start, end, 0),
        constats: page_slice(&recherche.constats, start, end, constats_offset),
        opportunites: page_slice(&recherche.opportunites, start, end, opportunites_offset),
        brief_markdown: &recherche.brief_markdown,
    })
    .map_err(|error| ReportError::execution(format!("export Auto Research JSON : {error}")))
}

/// Serializes an [`ExportPack`] while keeping Auto Research under its own section.
pub fn render_export_pack_json(pack: &ExportPack) -> Result<String, ReportError> {
    serde_json::to_string_pretty(pack)
        .map_err(|error| ReportError::execution(format!("export pack JSON : {error}")))
}

fn csv_field(value: &str) -> String {
    // Spreadsheet software evaluates formula prefixes even after leading
    // whitespace, control characters or a BOM, so `trim_start()` alone is not
    // enough: skip all of them before testing the first significant character.
    let formula_like = value.trim_start_matches(|character: char| {
        character.is_whitespace() || character.is_control() || character == '\u{feff}'
    });
    let value = if value.starts_with(['\t', '\r', '\n'])
        || formula_like.starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
    {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

fn csv_row(
    out: &mut impl Write,
    kind: &str,
    plan_id: &str,
    id: &str,
    asset: &str,
    evidence: &str,
) -> Result<(), ReportError> {
    writeln!(
        out,
        "{},{},{},{},{}",
        csv_field(kind),
        csv_field(plan_id),
        csv_field(id),
        csv_field(asset),
        csv_field(evidence),
    )
    .map_err(|error| ReportError::execution(format!("export Auto Research CSV : {error}")))
}

/// Writes Auto Research rows without requiring an intermediate collection.
pub fn write_auto_research_csv(
    recherche: &RechercheAuto,
    out: &mut impl Write,
) -> Result<(), ReportError> {
    writeln!(out, "type,plan_id,id,actif,preuve")
        .map_err(|error| ReportError::execution(format!("export Auto Research CSV : {error}")))?;
    for (index, cluster) in recherche.clusters.iter().enumerate() {
        csv_row(
            out,
            "cluster",
            &recherche.plan_id,
            &format!("cluster-{index}"),
            &cluster.requete_principale,
            &cluster.cible,
        )?;
    }
    for (index, constat) in recherche.constats.iter().enumerate() {
        csv_row(
            out,
            "constat",
            &recherche.plan_id,
            &format!("constat-{index}"),
            &constat.actif,
            &constat.empreinte_preuve,
        )?;
    }
    for opportunite in &recherche.opportunites {
        csv_row(
            out,
            "opportunite",
            &recherche.plan_id,
            &opportunite.regle_id,
            &opportunite.actif,
            &opportunite.levier_id,
        )?;
    }
    Ok(())
}

/// Convenience wrapper around [`write_auto_research_csv`].
pub fn render_auto_research_csv(recherche: &RechercheAuto) -> Result<String, ReportError> {
    let mut output = Vec::new();
    write_auto_research_csv(recherche, &mut output)?;
    String::from_utf8(output)
        .map_err(|error| ReportError::execution(format!("export Auto Research CSV : {error}")))
}

/// Renders the Auto Research section as accessible HTML suitable for PDF conversion.
pub fn render_auto_research_html(recherche: &RechercheAuto) -> String {
    let mut html = String::new();
    let _ = writeln!(html, "<section aria-labelledby=\"auto-research\">");
    let _ = writeln!(html, "<h2 id=\"auto-research\">Auto Research</h2>");
    let _ = writeln!(
        html,
        "<p>Plan <code>{}</code> — statut <strong>{}</strong></p>",
        escape_html(&recherche.plan_id),
        escape_html(&recherche.statut)
    );
    let _ = writeln!(
        html,
        "<p>{} clusters, {} constats, {} opportunités</p>",
        recherche.clusters.len(),
        recherche.constats.len(),
        recherche.opportunites.len()
    );
    let _ = writeln!(html, "<h3>Clusters</h3><ul>");
    for cluster in &recherche.clusters {
        let _ = writeln!(
            html,
            "<li><strong>{}</strong> — {} impressions, cible {}</li>",
            escape_html(&cluster.requete_principale),
            cluster.impressions,
            escape_html(&cluster.cible)
        );
    }
    html.push_str("</ul>");
    let _ = writeln!(html, "<h3>Constats</h3><ul>");
    for constat in &recherche.constats {
        let _ = writeln!(
            html,
            "<li><strong>{}</strong> — {} (<code>{}</code>)</li>",
            escape_html(&constat.mecanisme),
            escape_html(&constat.actif),
            escape_html(&constat.empreinte_preuve)
        );
    }
    html.push_str("</ul>");
    let _ = writeln!(html, "<table><caption>Opportunités Auto Research</caption><thead><tr><th>Règle</th><th>Actif</th><th>Levier</th></tr></thead><tbody>");
    for opportunite in &recherche.opportunites {
        let _ = writeln!(
            html,
            "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape_html(&opportunite.regle_id),
            escape_html(&opportunite.actif),
            escape_html(&opportunite.levier_id)
        );
    }
    html.push_str("</tbody></table>");
    if let Some(brief) = &recherche.brief_markdown {
        let _ = writeln!(html, "<h3>Brief</h3><pre>{}</pre>", escape_html(brief));
    }
    html.push_str("</section>");
    html
}

/// Escape text before inserting it into an HTML document.
pub fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::{ClusterResume, ConstatResume, OpportuniteResume};

    fn research() -> RechercheAuto {
        RechercheAuto {
            plan_id: "plan-1".into(),
            statut: "completed".into(),
            clusters: vec![ClusterResume {
                requete_principale: "=danger".into(),
                requetes: vec!["a".into()],
                pages_communes: vec!["https://example.test".into()],
                impressions: 12,
                cible: "maj_page".into(),
            }],
            constats: vec![ConstatResume {
                mecanisme: "gap".into(),
                actif: "https://example.test/page,1".into(),
                empreinte_preuve: "sha256:abc".into(),
            }],
            opportunites: vec![OpportuniteResume {
                regle_id: "rule-1".into(),
                actif: "<page>".into(),
                levier_id: "levier-1".into(),
                prix_min: None,
                prix_max: None,
                devise: None,
                blockers: Vec::new(),
            }],
            brief_markdown: Some("# brief".into()),
        }
    }

    #[test]
    fn json_expose_summary_and_page() {
        let value: serde_json::Value =
            serde_json::from_str(&render_auto_research_json(&research(), 1, 1).unwrap()).unwrap();
        assert_eq!(value["summary"]["opportunites"], 1);
        assert_eq!(value["page"], 1);
        assert_eq!(value["page_size"], 1);
        assert_eq!(value["total"], 3);
        assert_eq!(value["clusters"].as_array().unwrap().len(), 1);
        assert_eq!(value["constats"].as_array().unwrap().len(), 0);
        assert_eq!(value["opportunites"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn csv_writer_echappe_et_protege_les_valeurs() {
        let csv = render_auto_research_csv(&research()).unwrap();
        assert!(csv.contains("'=danger"));
        assert!(csv.contains("\"https://example.test/page,1\""));
        assert_eq!(csv_field("\t=malicious()"), "'\t=malicious()");
        assert_eq!(csv_field("\u{feff}=malicious()"), "'\u{feff}=malicious()");
        assert_eq!(csv_field("＝malicious()"), "'＝malicious()");
    }

    #[test]
    fn csv_writer_neutralise_formule_apres_espaces_et_caracteres_invisibles() {
        for input in [
            "   =danger",
            " \t+cmd",
            "  -1+1",
            "  \t@SUM(A1)",
            "\u{feff} \x01＝cmd",
        ] {
            let guarded = csv_field(input);
            assert!(
                guarded.starts_with('\''),
                "leading formula prefix must be escaped: {input:?} -> {guarded:?}"
            );
            assert!(
                guarded[1..].starts_with(input),
                "the apostrophe must come before leading whitespace: {input:?} -> {guarded:?}"
            );
        }
        assert_eq!(csv_field("\r =cmd"), "\"'\r =cmd\"");
        assert_eq!(csv_field("  innocuous"), "  innocuous");

        let mut data = research();
        data.clusters[0].requete_principale = "   =HYPERLINK(\"http://evil.test\")".into();
        data.constats[0].actif = " \t+cmd".into();
        data.constats[0].empreinte_preuve = "  @SUM(A1)".into();
        let csv = render_auto_research_csv(&data).unwrap();
        assert!(csv.contains("'   =HYPERLINK"));
        assert!(csv.contains("' \t+cmd"));
        assert!(csv.contains("'  @SUM(A1)"));
    }

    #[test]
    fn csv_writer_propage_les_erreurs_de_ligne() {
        struct FailAfterWrites {
            allowed: usize,
            writes: usize,
        }

        impl std::io::Write for FailAfterWrites {
            fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
                if self.writes < self.allowed {
                    self.writes += 1;
                    Ok(buffer.len())
                } else {
                    Err(std::io::Error::other("simulated writer failure"))
                }
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        // Header, cluster, constat and opportunite writes must each propagate
        // their error and stop before attempting another row.
        for allowed in 0..=3 {
            let mut out = FailAfterWrites { allowed, writes: 0 };
            assert!(
                write_auto_research_csv(&research(), &mut out).is_err(),
                "expected error after {allowed} successful writes"
            );
            assert_eq!(out.writes, allowed);
        }
    }

    #[test]
    fn export_pack_json_preserve_la_section_auto_research() {
        let pack = ExportPack {
            pages: Vec::new(),
            contact: None,
            derogations: Vec::new(),
            non_soumis: Vec::new(),
            site_petit_justification: None,
            conservation: None,
            presomption: None,
            extensions: serde_json::json!({}),
            recherche_auto: Some(research()),
        };

        let json = render_export_pack_json(&pack).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["recherche_auto"]["plan_id"], "plan-1");
        assert_eq!(value["recherche_auto"]["statut"], "completed");
        assert_eq!(
            value["recherche_auto"]["clusters"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            value["recherche_auto"]["constats"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            value["recherche_auto"]["opportunites"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let restored: ExportPack = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, pack);
    }

    #[test]
    fn html_echappe_le_contenu_audite() {
        let html = render_auto_research_html(&research());
        assert!(html.contains("&lt;page&gt;"));
        assert!(!html.contains("<page>"));
    }
}
