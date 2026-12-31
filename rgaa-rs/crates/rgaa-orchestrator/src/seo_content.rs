//! Deterministic extraction of SEO evidence from already captured HTML.

use std::collections::HashSet;

use scraper::node::Node;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Heading {
    pub level: u8,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct PageContent {
    pub title: Option<String>,
    pub headings: Vec<Heading>,
    pub main_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HtmlFieldValue {
    Text(String),
    Headings(Vec<Heading>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HtmlFieldState {
    Identique,
    RenduSeulement,
    BrutSeulement,
    Different,
    NeedsReview,
    CaptureIncomplete,
    AbsentDesDeux,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct RenderedTruncation {
    pub title: bool,
    pub headings: bool,
    pub main_text: bool,
}

impl RenderedTruncation {
    fn any(self) -> bool {
        self.title || self.headings || self.main_text
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct HtmlFieldComparison {
    pub field: String,
    pub raw: Option<HtmlFieldValue>,
    pub rendered: Option<HtmlFieldValue>,
    pub state: HtmlFieldState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct HtmlComparison {
    pub fields: Vec<HtmlFieldComparison>,
    pub needs_review: bool,
    pub raw_truncated: bool,
    pub rendered_truncated: RenderedTruncation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct JsonLdBlock {
    /// One-based index in document order.
    pub index: usize,
    pub valid: bool,
    pub truncated: bool,
    pub types: Vec<String>,
    pub parse_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct JsonLdSummary {
    pub blocks: Vec<JsonLdBlock>,
    pub valid_blocks: usize,
    pub truncated_blocks: usize,
    pub types: Vec<String>,
}

pub(crate) fn extract_page_content(html: &str) -> PageContent {
    let document = Html::parse_document(html);
    let title = first_text(&document, "title");
    let heading_selector =
        Selector::parse("h1, h2, h3, h4, h5, h6").expect("static heading selector is valid");
    let headings: Vec<Heading> = document
        .select(&heading_selector)
        .filter_map(|element| {
            let level = element.value().name().as_bytes().get(1).copied()?;
            let level = level.checked_sub(b'0')?;
            let text = normalize_text(&descendant_text(&element));
            (!text.is_empty()).then_some(Heading { level, text })
        })
        .collect();
    let main_selector = Selector::parse("main").expect("static main selector is valid");
    let main_text = match document.select(&main_selector).next() {
        Some(main) => Some(normalize_text(&descendant_text(&main))).filter(|text| !text.is_empty()),
        None => first_text(&document, "article"),
    };
    PageContent {
        title,
        headings,
        main_text,
    }
}

fn first_text(document: &Html, selector: &str) -> Option<String> {
    let selector = Selector::parse(selector).expect("static content selector is valid");
    document
        .select(&selector)
        .next()
        .map(|element| normalize_text(&descendant_text(&element)))
        .filter(|text| !text.is_empty())
}

fn descendant_text(element: &scraper::ElementRef<'_>) -> String {
    element
        .descendants()
        .filter_map(|node| match node.value() {
            Node::Text(text)
                if !node.ancestors().any(|ancestor| {
                    matches!(ancestor.value(), Node::Element(element) if matches!(element.name(), "script" | "style" | "noscript" | "template"))
                }) =>
            {
                Some(text.text.as_ref())
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Texte du contenu d'une page HTML pour l'auditeur de contenu : le `main` ou le premier
/// `article`, sinon le document sans `header`, `nav`, `footer` ni `aside` (le pied de page
/// « © année courante » masquerait sinon une date périmée, et le gabarit commun fausserait les
/// doublons). Sans script, style ni gabarit, espaces normalisés.
// shortcut: pas de lecture des rôles ARIA (`contentinfo`), à ajouter si des gabarits sans balise
// sémantique faussent les constats.
pub(crate) fn texte_visible(html: &str) -> String {
    let document = Html::parse_document(html);
    let principal = ["main", "article"].iter().find_map(|selecteur| {
        let selecteur = Selector::parse(selecteur).expect("static content selector is valid");
        document.select(&selecteur).next()
    });
    let gabarit = if principal.is_some() {
        &["script", "style", "noscript", "template"][..]
    } else {
        &[
            "script", "style", "noscript", "template", "header", "nav", "footer", "aside",
        ][..]
    };
    let racine = principal.unwrap_or_else(|| document.root_element());
    let morceaux: Vec<&str> = racine
        .descendants()
        .filter_map(|node| match node.value() {
            Node::Text(text)
                if !node.ancestors().any(|ancetre| {
                    matches!(ancetre.value(), Node::Element(element) if gabarit.contains(&element.name()))
                }) =>
            {
                Some(text.text.as_ref())
            }
            _ => None,
        })
        .collect();
    normalize_text(&morceaux.join(" "))
}

fn normalize_text(value: &str) -> String {
    let nfc: String = value.nfc().collect();
    nfc.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn rendered_page_content(value: &Value) -> Option<PageContent> {
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .map(normalize_text)
        .filter(|text| !text.is_empty());
    let headings = value
        .get("headings")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|heading| {
            let level = heading.get("level")?.as_u64()?.try_into().ok()?;
            let text = normalize_text(heading.get("text")?.as_str()?);
            (!text.is_empty()).then_some(Heading { level, text })
        })
        .collect();
    let main_text = value
        .get("main_text")
        .and_then(Value::as_str)
        .map(normalize_text)
        .filter(|text| !text.is_empty());
    Some(PageContent {
        title,
        headings,
        main_text,
    })
}

pub(crate) fn rendered_truncation(value: &Value) -> RenderedTruncation {
    value
        .get("truncated")
        .and_then(|truncated| serde_json::from_value(truncated.clone()).ok())
        .unwrap_or_else(|| RenderedTruncation {
            main_text: value
                .get("main_text_truncated")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            ..RenderedTruncation::default()
        })
}

pub(crate) fn compare_page_content(
    raw: Option<PageContent>,
    raw_truncated: bool,
    rendered: Option<PageContent>,
    rendered_truncated: RenderedTruncation,
) -> HtmlComparison {
    let raw_capture_missing = raw.is_none();
    let rendered_capture_missing = rendered.is_none();
    let raw = raw.unwrap_or_default();
    let rendered = rendered.unwrap_or_default();
    let fields = [
        (
            "title",
            raw.title.map(HtmlFieldValue::Text),
            rendered.title.map(HtmlFieldValue::Text),
        ),
        (
            "headings",
            (!raw.headings.is_empty()).then_some(HtmlFieldValue::Headings(raw.headings)),
            (!rendered.headings.is_empty()).then_some(HtmlFieldValue::Headings(rendered.headings)),
        ),
        (
            "main_text",
            raw.main_text.map(HtmlFieldValue::Text),
            rendered.main_text.map(HtmlFieldValue::Text),
        ),
    ]
    .into_iter()
    .map(|(field, raw, rendered)| {
        let field_truncated = match field {
            "title" => rendered_truncated.title,
            "headings" => rendered_truncated.headings,
            "main_text" => rendered_truncated.main_text,
            _ => false,
        };
        let state = if field_truncated {
            HtmlFieldState::CaptureIncomplete
        } else if field == "main_text" && raw_truncated {
            HtmlFieldState::NeedsReview
        } else {
            match (&raw, &rendered) {
                (Some(raw), Some(rendered)) if raw == rendered => HtmlFieldState::Identique,
                (Some(_), Some(_)) => HtmlFieldState::Different,
                (None, Some(_)) => HtmlFieldState::RenduSeulement,
                (Some(_), None) => HtmlFieldState::BrutSeulement,
                (None, None) => HtmlFieldState::AbsentDesDeux,
            }
        };
        HtmlFieldComparison {
            field: field.into(),
            raw,
            rendered,
            state,
        }
    })
    .collect::<Vec<_>>();
    let all_absent = fields
        .iter()
        .all(|field| field.state == HtmlFieldState::AbsentDesDeux);
    HtmlComparison {
        fields,
        needs_review: raw_truncated
            || rendered_truncated.any()
            || all_absent
            || raw_capture_missing
            || rendered_capture_missing,
        raw_truncated,
        rendered_truncated,
    }
}

pub(crate) fn extract_json_ld_bodies(bodies: &[(String, bool)]) -> JsonLdSummary {
    let mut seen = HashSet::new();
    let mut all_types = Vec::new();
    let blocks: Vec<JsonLdBlock> = bodies
        .iter()
        .enumerate()
        .map(|(index, (element, truncated))| {
            match (!truncated).then(|| serde_json::from_str::<Value>(element)) {
                Some(Ok(value)) => {
                    let mut types = Vec::new();
                    collect_types(&value, &mut types, &mut HashSet::new());
                    JsonLdBlock {
                        index: index + 1,
                        valid: true,
                        truncated: false,
                        types,
                        parse_error: None,
                    }
                }
                None => JsonLdBlock {
                    index: index + 1,
                    valid: false,
                    truncated: true,
                    types: Vec::new(),
                    parse_error: None,
                },
                Some(Err(error)) => JsonLdBlock {
                    index: index + 1,
                    valid: false,
                    truncated: false,
                    types: Vec::new(),
                    parse_error: Some(error.to_string()),
                },
            }
        })
        .inspect(|block| {
            for kind in &block.types {
                if seen.insert(kind.clone()) {
                    all_types.push(kind.clone());
                }
            }
        })
        .collect();
    let valid_blocks = blocks.iter().filter(|block| block.valid).count();
    let truncated_blocks = blocks.iter().filter(|block| block.truncated).count();
    JsonLdSummary {
        blocks,
        valid_blocks,
        truncated_blocks,
        types: all_types,
    }
}

fn collect_types(value: &Value, output: &mut Vec<String>, seen: &mut HashSet<String>) {
    match value {
        Value::Array(values) => {
            for value in values {
                collect_types(value, output, seen);
            }
        }
        Value::Object(object) => {
            for (key, child) in object {
                if key == "@type" {
                    let values: Vec<&str> = match child {
                        Value::String(value) => vec![value],
                        Value::Array(values) => values.iter().filter_map(Value::as_str).collect(),
                        _ => Vec::new(),
                    };
                    for value in values {
                        if seen.insert(value.to_owned()) {
                            output.push(value.to_owned());
                        }
                    }
                } else {
                    collect_types(child, output, seen);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texte_visible_ecarte_le_gabarit_commun() {
        let avec_main = "<header>Menu 2026</header><main><p>Salon 2019</p><script>2030</script></main><footer>© 2026</footer>";
        assert_eq!(texte_visible(avec_main), "Salon 2019");
        let sans_main = "<nav>Accueil</nav><p>Tarifs 2019</p><footer>© 2026</footer>";
        assert_eq!(texte_visible(sans_main), "Tarifs 2019");
    }

    #[test]
    fn extrait_et_normalise_le_html_brut() {
        let page = extract_page_content(
            "<title> Cafe&#x301;  &amp; thé </title><main><h1> Titre </h1><p>un   deux</p></main>",
        );
        assert_eq!(page.title.as_deref(), Some("Café & thé"));
        assert_eq!(
            page.headings,
            [Heading {
                level: 1,
                text: "Titre".into()
            }]
        );
        assert_eq!(page.main_text.as_deref(), Some("Titre un deux"));
    }

    #[test]
    fn exclut_les_sous_arbres_non_visibles_du_contenu_brut() {
        let page = extract_page_content(
            "<main><p>contenu réel</p><script>faux contenu</script><style>faux style</style><noscript>faux noscript</noscript><template>faux modèle</template></main>",
        );
        assert_eq!(page.main_text.as_deref(), Some("contenu réel"));
    }

    #[test]
    fn compare_champs_brut_rendu_et_capture_incomplete() {
        let raw = PageContent {
            title: Some("Même".into()),
            headings: vec![],
            main_text: Some("Brut".into()),
        };
        let rendered = PageContent {
            title: Some("Même".into()),
            headings: vec![Heading {
                level: 1,
                text: "JS".into(),
            }],
            main_text: Some("Rendu".into()),
        };
        let comparison = compare_page_content(
            Some(raw),
            true,
            Some(rendered),
            RenderedTruncation::default(),
        );
        assert_eq!(comparison.fields[0].state, HtmlFieldState::Identique);
        assert_eq!(comparison.fields[1].state, HtmlFieldState::RenduSeulement);
        assert_eq!(comparison.fields[2].state, HtmlFieldState::NeedsReview);
        assert!(comparison.needs_review && comparison.raw_truncated);

        let missing = compare_page_content(None, false, None, RenderedTruncation::default());
        assert!(missing.needs_review);
        assert!(missing
            .fields
            .iter()
            .all(|field| field.state == HtmlFieldState::AbsentDesDeux));
    }

    #[test]
    fn rendered_truncation_never_becomes_a_definitive_content_difference() {
        let raw = PageContent {
            main_text: Some("x".repeat(16_001)),
            ..PageContent::default()
        };
        let rendered = PageContent {
            main_text: Some("x".repeat(16_000)),
            ..PageContent::default()
        };

        let comparison = compare_page_content(
            Some(raw),
            false,
            Some(rendered),
            RenderedTruncation {
                main_text: true,
                ..RenderedTruncation::default()
            },
        );

        assert_eq!(
            comparison.fields[2].state,
            HtmlFieldState::CaptureIncomplete
        );
        assert!(comparison.needs_review);
        assert!(comparison.rendered_truncated.main_text);
        assert!(!comparison.raw_truncated);
    }

    #[test]
    fn rendu_tronque_est_incomplet_et_ne_devient_pas_une_difference() {
        let content = PageContent {
            title: Some("Même titre".into()),
            headings: vec![],
            main_text: Some("préfixe".into()),
        };
        let comparison = compare_page_content(
            Some(content.clone()),
            false,
            Some(content),
            RenderedTruncation {
                main_text: true,
                ..RenderedTruncation::default()
            },
        );

        assert!(comparison.needs_review);
        assert_eq!(
            comparison.fields[2].state,
            HtmlFieldState::CaptureIncomplete
        );
    }

    #[test]
    fn parse_json_ld_recursif_et_conserve_erreurs_par_bloc() {
        let summary = extract_json_ld_bodies(&[
            (
                r#"{"@graph":[{"@type":"Organization"},{"@type":["WebSite","Organization"]}]}"#
                    .into(),
                false,
            ),
            ("{malformed".into(), false),
        ]);
        assert_eq!(summary.valid_blocks, 1);
        assert_eq!(summary.truncated_blocks, 0);
        assert_eq!(summary.types, ["Organization", "WebSite"]);
        assert!(summary.blocks[0].valid);
        assert!(!summary.blocks[1].valid);
        assert!(summary.blocks[1].parse_error.is_some());
    }

    #[test]
    fn json_ld_truncation_is_incomplete_not_a_source_parse_error() {
        let full = format!(r#"{{"description":"{}"}}"#, "x".repeat(8_001));
        let captured = full.chars().take(8_000).collect::<String>();
        let summary = extract_json_ld_bodies(&[(captured, true)]);

        assert_eq!(summary.valid_blocks, 0);
        assert_eq!(summary.truncated_blocks, 1);
        assert!(!summary.blocks[0].valid);
        assert!(summary.blocks[0].truncated);
        assert!(summary.blocks[0].parse_error.is_none());
    }

    #[test]
    fn un_prefixe_json_valide_tronque_ne_fournit_pas_de_type() {
        let summary = extract_json_ld_bodies(&[
            (r#"{"@type":"Product"}"#.into(), true),
            (r#"{"@type":"Article"}"#.into(), false),
        ]);
        assert_eq!(summary.types, ["Article"]);
        assert_eq!(summary.valid_blocks, 1);
        assert!(summary.blocks[0].types.is_empty());
        assert!(summary.blocks[0].parse_error.is_none());
    }

    #[test]
    fn json_ld_types_follow_document_member_order_and_deduplicate() {
        let summary = extract_json_ld_bodies(&[(
            r#"{"nested":{"@type":"Nested"},"@type":"Root","again":{"@type":"Nested"}}"#.into(),
            false,
        )]);
        assert_eq!(summary.types, ["Nested", "Root"]);
    }

    fn contenu(title: Option<&str>, h1: Option<&str>, main: Option<&str>) -> PageContent {
        PageContent {
            title: title.map(Into::into),
            headings: h1
                .map(|text| Heading {
                    level: 1,
                    text: text.into(),
                })
                .into_iter()
                .collect(),
            main_text: main.map(Into::into),
        }
    }

    fn etats(comparison: &HtmlComparison) -> Vec<HtmlFieldState> {
        comparison.fields.iter().map(|f| f.state.clone()).collect()
    }

    #[test]
    fn contenu_brut_identique_au_rendu_reste_observe() {
        let page = contenu(Some("T"), Some("H"), Some("M"));
        let comparison = compare_page_content(
            Some(page.clone()),
            false,
            Some(page),
            RenderedTruncation::default(),
        );
        assert_eq!(etats(&comparison), vec![HtmlFieldState::Identique; 3]);
        assert!(!comparison.needs_review);
    }

    #[test]
    fn ajout_uniquement_au_rendu_et_valeurs_differentes_ne_sont_pas_un_verdict() {
        let comparison = compare_page_content(
            Some(contenu(Some("Brut"), None, Some("seul brut"))),
            false,
            Some(contenu(Some("Rendu"), Some("JS"), None)),
            RenderedTruncation::default(),
        );
        assert_eq!(
            etats(&comparison),
            [
                HtmlFieldState::Different,
                HtmlFieldState::RenduSeulement,
                HtmlFieldState::BrutSeulement
            ]
        );
        assert!(!comparison.needs_review);
    }

    #[test]
    fn page_sans_contenu_comparable_est_a_revoir() {
        let vide = contenu(None, None, None);
        let comparison = compare_page_content(
            Some(vide.clone()),
            false,
            Some(vide),
            RenderedTruncation::default(),
        );
        assert_eq!(etats(&comparison), vec![HtmlFieldState::AbsentDesDeux; 3]);
        assert!(comparison.needs_review);
    }

    #[test]
    fn html_brut_tronque_garde_les_differences_mais_reste_a_revoir() {
        let comparison = compare_page_content(
            Some(contenu(Some("T"), None, Some("coupé"))),
            true,
            Some(contenu(Some("T"), Some("JS"), Some("coupé puis suite"))),
            RenderedTruncation::default(),
        );
        assert_eq!(comparison.fields[1].state, HtmlFieldState::RenduSeulement);
        assert_eq!(comparison.fields[2].state, HtmlFieldState::NeedsReview);
        assert!(comparison.needs_review);
    }

    #[test]
    fn json_ld_objet_racine_tableau_graph_et_json_valide_sans_type() {
        let summary = extract_json_ld_bodies(&[
            (
                r#"{"@context":"https://schema.org","@type":"Article"}"#.into(),
                false,
            ),
            (r#"[{"@type":"Person"},{"@type":"Article"}]"#.into(), false),
            (
                r#"{"@graph":[{"@type":"Product","offers":{"@type":"Offer"}}]}"#.into(),
                false,
            ),
            (r#"{"name":"sans type"}"#.into(), false),
            (r#"{"@type": "#.into(), false),
        ]);
        assert_eq!(summary.types, ["Article", "Person", "Product", "Offer"]);
        assert_eq!(summary.valid_blocks, 4);
        assert!(summary.blocks[3].valid && summary.blocks[3].types.is_empty());
        let invalide = &summary.blocks[4];
        assert_eq!(invalide.index, 5);
        assert!(!invalide.valid && invalide.parse_error.is_some());
        assert_eq!(
            summary.blocks.iter().map(|b| b.index).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5]
        );
    }
}
