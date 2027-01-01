//! Runs the P-00 analysis plugins requested in `CrawlConfig::plugins` on one
//! audited page (P-00 §7, « Orchestrateur »).
//!
//! A plugin that fails (missing model,
//! sidecar timeout, invalid output) only puts the criteria it serves in
//! review « preuve manquante », and the audit goes on. A proof decides `fail`
//! only through [`appliquer_preuves`] (P-00 §5, #1175).

use rgaa_analysis::{AnalysisPlugin, PageCapture, Registry};
use rgaa_analysis::{Portee, Preuve};
use rgaa_core::{is_deterministic_source, AuditType, CriterionResult, CriterionStatus};
use rgaa_core::{EnginePlan, EvidenceRef, Violation};
use std::collections::HashMap;

/// Plugins run concurrently on one page (P-00 §7).
const PLUGINS_EN_PARALLELE: usize = 2;
const PLUGINS_RGAA_REQUIS: &[(&str, &str)] = &[("images", "1.8"), ("text", "11.12")];

pub(crate) fn plugins_requis_dans(audit_type: AuditType) -> bool {
    PLUGINS_RGAA_REQUIS
        .iter()
        .any(|(_, critere)| audit_type.contains(critere))
}

/// A plugin that ran without producing its proof.
#[derive(Debug, Clone, PartialEq)]
pub struct PreuveManquante {
    pub plugin: String,
    /// RGAA tests or criteria the plugin serves (`3.2.1`, `4.2`).
    pub tests: Vec<String>,
    pub raison: String,
}

impl PreuveManquante {
    fn motif(&self) -> String {
        // Sidecar failures already carry their label (`rgaa_analysis::missing_proof`).
        if self.raison.starts_with("preuve manquante") {
            return self.raison.clone();
        }
        format!("preuve manquante ({} : {})", self.plugin, self.raison)
    }
}

/// What the requested plugins produced on one page.
#[derive(Debug, Default)]
pub struct ResultatPlugins {
    /// `rgaa_analysis::Preuve` serialized, artefacts inline.
    pub preuves: Vec<serde_json::Value>,
    pub manquantes: Vec<PreuveManquante>,
}

/// Requested identifiers no linked plugin answers to, in request order.
#[must_use]
pub fn plugins_inconnus(registry: &Registry, demandes: &[String]) -> Vec<String> {
    demandes
        .iter()
        .filter(|id| registry.get(id).is_none())
        .cloned()
        .collect()
}

/// Refuses an audit request naming a plugin this binary does not link, so a
/// typo never silently drops the proofs that were asked for.
///
/// # Errors
///
/// Returns a message naming the unknown plugins, or the registry error.
pub fn verifier_demandes(demandes: &[String]) -> Result<(), String> {
    if demandes.is_empty() {
        return Ok(());
    }
    let registry = rgaa_plugins::default_registry().map_err(|error| error.to_string())?;
    let inconnus = plugins_inconnus(&registry, demandes);
    if inconnus.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "plugin d'analyse inconnu : {} (voir `rgaa plugins list`)",
            inconnus.join(", ")
        ))
    }
}

fn tests_rgaa(plugin: &dyn AnalysisPlugin) -> Vec<String> {
    plugin
        .tests()
        .iter()
        .filter(|test| test.referential() == "rgaa")
        .map(|test| test.id().to_owned())
        .collect()
}

/// `3.2.1` → `3.2`; a criterion id (`4.2`) is kept as is.
fn critere_du_test(test: &str) -> &str {
    match test.match_indices('.').nth(1) {
        Some((index, _)) => &test[..index],
        None => test,
    }
}

/// The requested plugins whose tests intersect the audit scope, in request order.
fn plugins_a_lancer<'r>(
    registry: &'r Registry,
    demandes: &[String],
    audit_type: AuditType,
) -> Vec<&'r dyn AnalysisPlugin> {
    let mut retenus: Vec<&dyn AnalysisPlugin> = Vec::new();
    let obligatoires = PLUGINS_RGAA_REQUIS
        .iter()
        .filter(|(_, critere)| audit_type.contains(critere))
        .map(|(id, _)| *id);
    for id in demandes.iter().map(String::as_str).chain(obligatoires) {
        let Some(plugin) = registry.get(id) else {
            tracing::warn!(plugin = %id, "plugin d'analyse demandé mais non compilé");
            continue;
        };
        let dans_le_perimetre = tests_rgaa(plugin)
            .iter()
            .any(|test| audit_type.contains(critere_du_test(test)));
        if dans_le_perimetre && !retenus.iter().any(|p| p.id() == plugin.id()) {
            retenus.push(plugin);
        }
    }
    retenus
}

/// The page is observed over time only for a requested `motion` plugin whose
/// tests (13.1, 13.7, 13.8) are in scope.
pub(crate) fn duree_observation(
    registry: &Registry,
    demandes: &[String],
    audit_type: AuditType,
) -> Option<std::time::Duration> {
    plugins_a_lancer(registry, demandes, audit_type)
        .iter()
        .any(|plugin| plugin.id() == "motion")
        .then_some(rgaa_obscura::DEFAULT_OBSERVATION)
}

/// Every plugin that would have run is reported missing for `raison`, used
/// when the page could not even be captured.
#[must_use]
pub fn toutes_manquantes(
    registry: &Registry,
    demandes: &[String],
    audit_type: AuditType,
    raison: &str,
) -> ResultatPlugins {
    let mut resultat = ResultatPlugins {
        preuves: Vec::new(),
        manquantes: plugins_a_lancer(registry, demandes, audit_type)
            .into_iter()
            .map(|plugin| PreuveManquante {
                plugin: plugin.id().to_owned(),
                tests: tests_rgaa(plugin),
                raison: raison.to_owned(),
            })
            .collect(),
    };
    limiter_preuves_implicites(&mut resultat, demandes, audit_type);
    marquer_plugins_requis_sans_preuve(&mut resultat, registry, audit_type);
    resultat
}

/// Runs the requested in-scope plugins on one capture, two at a time.
///
/// `capture_pour` gives each plugin its capture: the images plugin reads a
/// different DOM view than the others.
pub async fn lancer<'c, F>(
    registry: &Registry,
    demandes: &[String],
    audit_type: AuditType,
    capture_pour: F,
) -> ResultatPlugins
where
    F: Fn(&str) -> PageCapture<'c>,
{
    let plugins = plugins_a_lancer(registry, demandes, audit_type);
    let options = serde_json::json!({});
    let mut issues = Vec::with_capacity(plugins.len());
    for lot in plugins.chunks(PLUGINS_EN_PARALLELE) {
        let lot = lot
            .iter()
            .map(|&plugin| executer(plugin, capture_pour(plugin.id()), &options));
        issues.extend(futures::future::join_all(lot).await);
    }

    let mut resultat = ResultatPlugins::default();
    for (plugin, issue) in issues {
        let preuves = issue.and_then(|preuves| {
            preuves
                .into_iter()
                .map(serde_json::to_value)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| format!("preuve non sérialisable : {error}"))
        });
        match preuves {
            Ok(preuves) => resultat.preuves.extend(preuves),
            Err(raison) => {
                tracing::warn!(plugin = plugin.id(), raison = %raison, "preuve manquante");
                resultat.manquantes.push(PreuveManquante {
                    plugin: plugin.id().to_owned(),
                    tests: tests_rgaa(plugin),
                    raison,
                });
            }
        }
    }
    limiter_preuves_implicites(&mut resultat, demandes, audit_type);
    marquer_plugins_requis_sans_preuve(&mut resultat, registry, audit_type);
    resultat
}

fn limiter_preuves_implicites(
    resultat: &mut ResultatPlugins,
    demandes: &[String],
    audit_type: AuditType,
) {
    for &(id, critere) in PLUGINS_RGAA_REQUIS {
        if demandes.iter().any(|demande| demande == id) || !audit_type.contains(critere) {
            continue;
        }
        for preuve in resultat
            .preuves
            .iter_mut()
            .filter(|preuve| preuve["plugin"] == id)
        {
            if let Some(tests) = preuve["tests"].as_array_mut() {
                tests.retain(|test| {
                    test.as_str()
                        .is_some_and(|test| critere_du_test(test) == critere)
                });
            }
        }
        resultat.preuves.retain(|preuve| {
            preuve["plugin"] != id
                || preuve["tests"]
                    .as_array()
                    .is_some_and(|tests| !tests.is_empty())
        });
        for manquante in resultat
            .manquantes
            .iter_mut()
            .filter(|manquante| manquante.plugin == id)
        {
            manquante
                .tests
                .retain(|test| critere_du_test(test) == critere);
        }
    }
}

fn marquer_plugins_requis_sans_preuve(
    resultat: &mut ResultatPlugins,
    registry: &Registry,
    audit_type: AuditType,
) {
    for &(id, critere) in PLUGINS_RGAA_REQUIS {
        if !audit_type.contains(critere)
            || resultat
                .manquantes
                .iter()
                .any(|manquante| manquante.plugin == id)
            || resultat.preuves.iter().any(|preuve| {
                preuve["plugin"] == id
                    && preuve["tests"].as_array().is_some_and(|tests| {
                        tests.iter().any(|test| {
                            test.as_str()
                                .is_some_and(|test| critere_du_test(test) == critere)
                        })
                    })
            })
        {
            continue;
        }
        resultat.manquantes.push(PreuveManquante {
            plugin: id.to_owned(),
            tests: registry.get(id).map_or_else(
                || vec![format!("{critere}.1")],
                |plugin| {
                    tests_rgaa(plugin)
                        .into_iter()
                        .filter(|test| critere_du_test(test) == critere)
                        .collect()
                },
            ),
            raison: if registry.get(id).is_some() {
                "aucune preuve explicite produite".to_owned()
            } else {
                "plugin non compilé".to_owned()
            },
        });
    }
}

async fn executer<'a>(
    plugin: &'a dyn AnalysisPlugin,
    capture: PageCapture<'a>,
    options: &'a serde_json::Value,
) -> (
    &'a dyn AnalysisPlugin,
    Result<Vec<rgaa_analysis::Preuve>, String>,
) {
    let issue = rgaa_analysis::run_plugin_on_capture(plugin, &capture, options)
        .await
        .map_err(|error| match error {
            rgaa_analysis::RgaaError::Analysis { message, .. } => message,
            other => other.to_string(),
        });
    (plugin, issue)
}

/// Le champ `xpath` des nœuds capturés reprend le chemin CSS (`selectorOf`) : on
/// reconstruit un vrai XPath à partir de ce chemin (`tag:nth-of-type(n)` ou
/// `tag#id`, séparés par ` > `). Vide si un segment n'est pas de cette forme
/// (l'appelant retombe alors sur `#id`).
fn xpath_depuis_selecteur(selecteur: &str) -> String {
    let mut xpath = String::new();
    for (index, segment) in selecteur.split(" > ").enumerate() {
        let etape = if let Some((tag, id)) = segment.split_once('#') {
            if id.is_empty() || id.contains(['\'', '"']) {
                return String::new();
            }
            // Un `id` absolu ancre le chemin : le reste de la branche en dépend.
            if index == 0 {
                xpath.push('/');
            }
            format!("/{tag}[@id='{id}']")
        } else if let Some((tag, rang)) = segment
            .split_once(":nth-of-type(")
            .and_then(|(tag, reste)| Some((tag, reste.strip_suffix(')')?)))
        {
            if rang.is_empty() || !rang.bytes().all(|octet| octet.is_ascii_digit()) {
                return String::new();
            }
            format!("/{tag}[{rang}]")
        } else {
            return String::new();
        };
        xpath.push_str(&etape);
    }
    xpath
}

fn snapshot_textuel(
    dom: &rgaa_analysis::DomSnapshot,
    url: &str,
) -> Option<rgaa_analysis::DomSnapshot> {
    let mut root = serde_json::from_str::<serde_json::Value>(&dom.json).ok()?;
    let nodes = root.get("nodes")?.as_array()?.clone();
    let forms = root.get("forms")?.as_array()?.clone();
    let form_nodes: Vec<&serde_json::Value> = nodes
        .iter()
        .filter(|node| node["tag"].as_str() == Some("form"))
        .collect();
    let form_ids: Vec<String> = forms
        .iter()
        .enumerate()
        .map(|(index, form)| {
            form["id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .map_or_else(|| format!("form-{index}"), str::to_owned)
        })
        .collect();
    let nodes_by_id: HashMap<&str, &serde_json::Value> = nodes
        .iter()
        .filter_map(|node| node["id"].as_str().map(|id| (id, node)))
        .collect();
    let form_node_ids: HashMap<&str, String> = form_nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            node["id"]
                .as_str()
                .zip(form_ids.get(index))
                .map(|(id, form_id)| (id, form_id.clone()))
        })
        .collect();
    let form_for = |node: &serde_json::Value| {
        let explicit = node["attrs"]["form"].as_str().filter(|id| !id.is_empty());
        if let Some(id) = explicit {
            if form_ids.iter().any(|form_id| form_id == id) {
                return Some(id.to_owned());
            }
        }
        let mut current = node["parent"].as_str().and_then(|id| nodes_by_id.get(id));
        while let Some(parent) = current {
            if parent["tag"].as_str() == Some("form") {
                return parent["id"]
                    .as_str()
                    .and_then(|id| form_node_ids.get(id).cloned());
            }
            current = parent["parent"].as_str().and_then(|id| nodes_by_id.get(id));
        }
        None
    };
    // Accessible label and visible text/value are both kept: an `aria-label` must not hide a
    // sensitive visible action such as `<input type="submit" value="Payer" aria-label="Submit">`.
    let text_of = |node: &serde_json::Value| {
        let mut parts: Vec<&str> = Vec::new();
        for candidate in [
            node["ariaLabel"].as_str(),
            node["text"].as_str(),
            node["attrs"]["value"].as_str(),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        {
            if !parts.contains(&candidate) {
                parts.push(candidate);
            }
        }
        parts.join(" ")
    };

    let page = root.get_mut("page")?.as_object_mut()?;
    page.entry("url")
        .or_insert_with(|| serde_json::Value::String(url.to_owned()));
    if page
        .get("formulaires")
        .and_then(serde_json::Value::as_array)
        .is_none_or(Vec::is_empty)
    {
        page["formulaires"] = serde_json::Value::Array(
            forms
                .iter()
                .enumerate()
                .map(|(index, _form)| {
                    let node = form_nodes.get(index);
                    let extrait = node
                        .and_then(|node| node["text"].as_str())
                        .unwrap_or_default();
                    serde_json::json!({
                        "id": form_ids[index],
                        "selecteur": node.and_then(|node| node["selector"].as_str()).unwrap_or_default(),
                        "xpath": node
                            .and_then(|node| node["selector"].as_str())
                            .map_or_else(String::new, xpath_depuis_selecteur),
                        "intitule": extrait,
                        "messages_erreur": [],
                        "recapitulatif_detecte": null,
                        "titre_section": "",
                        "extrait": extrait,
                    })
                })
                .collect(),
        );
    }
    if page
        .get("boutons")
        .and_then(serde_json::Value::as_array)
        .is_none_or(Vec::is_empty)
    {
        page["boutons"] = serde_json::Value::Array(
            nodes
                .iter()
                .filter(|node| {
                    let tag = node["tag"].as_str().unwrap_or_default();
                    tag == "button"
                        || node["role"].as_str() == Some("button")
                        || (tag == "input"
                            && matches!(
                                node["attrs"]["type"].as_str(),
                                Some("submit" | "button" | "reset" | "image")
                            ))
                })
                .map(|node| {
                    let id = node["attrs"]["id"]
                        .as_str()
                        .or_else(|| node["id"].as_str())
                        .unwrap_or_default();
                    let nom = text_of(node);
                    serde_json::json!({
                        "id": id,
                        "selecteur": node["selector"].as_str().unwrap_or_default(),
                        "xpath": node["selector"]
                            .as_str()
                            .map_or_else(String::new, xpath_depuis_selecteur),
                        "nom": nom,
                        "icone_seule": false,
                        "texte_proche": node["parent_text"].as_str().unwrap_or_default(),
                        "formulaire": form_for(node),
                        "titre_section": "",
                        "extrait": node["text"].as_str().unwrap_or_default(),
                    })
                })
                .collect(),
        );
    }
    Some(rgaa_analysis::DomSnapshot::new(root.to_string()))
}

/// Captures `url` once in the audit's browser and runs the requested plugins
/// on it. A failed capture is a missing proof for every plugin that would run.
pub async fn lancer_sur_la_page(
    capture: Result<&rgaa_obscura::AnalysisPageCapture, &str>,
    url: &str,
    demandes: &[String],
    audit_type: AuditType,
) -> Result<ResultatPlugins, String> {
    let registry = rgaa_plugins::default_registry().map_err(|error| {
        tracing::error!(error = %error, "registre des plugins d'analyse indisponible");
        format!("registre des plugins d'analyse indisponible : {error}")
    })?;
    let capture = match capture {
        Ok(capture) => capture,
        Err(error) => {
            let raison = format!("capture de la page impossible : {error}");
            return Ok(toutes_manquantes(&registry, demandes, audit_type, &raison));
        }
    };
    // The images plugin reads the images list the capture prepares for it (as `run_analysis_plugin` does).
    let dom_images = serde_json::from_str::<serde_json::Value>(&capture.dom_snapshot.json)
        .ok()
        .and_then(|mut dom| {
            let images = dom.get("images_for_plugins")?.clone();
            dom["images"] = images;
            Some(rgaa_analysis::DomSnapshot::new(dom.to_string()))
        });
    let dom_text = snapshot_textuel(&capture.dom_snapshot, url);
    let fetcher = rgaa_obscura::SameOriginResourceFetcher::new(url);
    let noop = rgaa_analysis::NoopResourceFetcher;
    let resources: &dyn rgaa_analysis::ResourceFetcher = match &fetcher {
        Ok(fetcher) => fetcher,
        Err(_) => &noop,
    };
    let frames = capture.frames.as_deref().unwrap_or_default();
    let mut resultat = lancer(&registry, demandes, audit_type, |id| PageCapture {
        url,
        dom_snapshot: match (&dom_images, &dom_text, id) {
            (Some(dom), _, "images") => dom,
            (_, Some(dom), "text") => dom,
            _ => &capture.dom_snapshot,
        },
        ax_tree: Some(&capture.ax_tree),
        screenshot: Some(&capture.screenshot),
        dpr: capture.dpr,
        resources,
        lang_declared: capture.lang_declared.as_deref(),
        frames,
    })
    .await;
    // The plugin still ran on the DOM and media: only the live page is missing.
    if let (Err(raison), Some(plugin)) = (&capture.frames, registry.get("motion")) {
        resultat.manquantes.push(PreuveManquante {
            plugin: plugin.id().to_owned(),
            tests: tests_rgaa(plugin),
            raison: format!("observation de la page impossible : {raison}"),
        });
    }
    Ok(resultat)
}

/// The threshold a plugin declares in `mesures.seuil` (P-00 §5): the measured
/// `valeur` and the limit it must respect, `min` and/or `max`. The plugin
/// states the rule; only the orchestrator compares, so a proof never carries
/// a status (R-P1).
#[derive(Debug, serde::Deserialize)]
struct Seuil {
    valeur: f64,
    #[serde(default)]
    min: Option<f64>,
    #[serde(default)]
    max: Option<f64>,
}

impl Seuil {
    fn de(preuve: &Preuve) -> Option<Self> {
        serde_json::from_value(preuve.mesures.get("seuil")?.clone()).ok()
    }

    fn franchi(&self) -> bool {
        self.min.is_some_and(|min| self.valeur < min)
            || self.max.is_some_and(|max| self.valeur > max)
    }

    fn decrire(&self) -> String {
        match (self.min, self.max) {
            (Some(min), Some(max)) => format!("{} hors de [{min}, {max}]", self.valeur),
            (Some(min), None) => format!("{} < {min}", self.valeur),
            (None, Some(max)) => format!("{} > {max}", self.valeur),
            (None, None) => self.valeur.to_string(),
        }
    }
}

/// A catalog test (`3.2.1`) is Automatique when its `rgaa-core` test route
/// names a non-model mechanism; a bare criterion id (`4.2`) never is.
fn test_automatique(test: &str) -> bool {
    let critere = critere_du_test(test);
    test.len() > critere.len()
        && EnginePlan::route_test(critere, &test[critere.len() + 1..])
            .is_some_and(rgaa_core::TestRoute::has_mechanism)
}

/// The served tests on which this proof crosses its declared threshold.
/// `indice` is never read (R3).
fn tests_en_echec<'p>(preuve: &'p Preuve, criterion_id: &str) -> Vec<&'p str> {
    if preuve.portee != Portee::Mesuree || !Seuil::de(preuve).is_some_and(|s| s.franchi()) {
        return Vec::new();
    }
    preuve
        .tests
        .iter()
        .filter(|test| test.referential() == "rgaa")
        .map(|test| test.id())
        .filter(|test| critere_du_test(test) == criterion_id && test_automatique(test))
        .collect()
}

/// Turns the plugins' proofs into statuses (P-00 §5, #1175).
///
/// A `Mesuree` proof crossing its declared threshold on an Automatique test
/// gives `fail`, citing the proof. Any other proof (estimated, under the
/// threshold, on a test that is not Automatique) gives `review`, proof
/// attached. A deterministic verdict keeps precedence: a criterion that
/// already fails, is not applicable, or passes on a deterministic source is
/// never changed.
pub fn appliquer_preuves(criteria: &mut [CriterionResult], preuves: &[serde_json::Value]) {
    let preuves: Vec<Preuve> = preuves
        .iter()
        .filter_map(|preuve| serde_json::from_value(preuve.clone()).ok())
        .collect();
    for criterion in criteria.iter_mut() {
        let servies: Vec<&Preuve> = preuves
            .iter()
            .filter(|preuve| {
                preuve.tests.iter().any(|test| {
                    test.referential() == "rgaa"
                        && critere_du_test(test.id()) == criterion.criterion_id
                })
            })
            .collect();
        let deja_decide = match criterion.status {
            CriterionStatus::Fail | CriterionStatus::NotApplicable => true,
            CriterionStatus::Pass => is_deterministic_source(&criterion.source),
            _ => false,
        };
        if servies.is_empty() || deja_decide {
            continue;
        }
        let mut echec = false;
        for preuve in &servies {
            criterion.evidence.push(EvidenceRef {
                kind: format!("preuve:{}", preuve.plugin),
                hash: preuve.empreinte_entree.clone(),
                location: Some(
                    preuve
                        .tests
                        .iter()
                        .map(|test| test.id())
                        .collect::<Vec<_>>()
                        .join(","),
                ),
                provenance: None,
            });
            let tests = tests_en_echec(preuve, &criterion.criterion_id);
            if tests.is_empty() {
                continue;
            }
            echec = true;
            let seuil = Seuil::de(preuve).map(|s| s.decrire()).unwrap_or_default();
            criterion.violations.push(Violation {
                rule_id: format!("preuve:{}", preuve.plugin),
                impact: "serious".to_owned(),
                description: format!(
                    "{} {} : mesure {seuil} (seuil franchi, preuve {})",
                    preuve.plugin,
                    tests.join(", "),
                    preuve.empreinte_entree
                ),
                nodes_affected: 1,
                nodes: vec![serde_json::to_value(&preuve.sujet).unwrap_or_default()],
                targets: Vec::new(),
            });
        }
        if echec {
            criterion.status = CriterionStatus::Fail;
            criterion.source = "analysis-plugin".to_owned();
            if !criterion
                .considered_sources
                .iter()
                .any(|s| s == "analysis-plugin")
            {
                criterion
                    .considered_sources
                    .push("analysis-plugin".to_owned());
            }
        } else {
            criterion.status = CriterionStatus::NeedsReview;
            criterion.review_required = true;
            let motif = "preuve jointe (plugin d'analyse)";
            criterion.review_reason = Some(match criterion.review_reason.take() {
                Some(avant) if avant.contains(motif) => avant,
                Some(avant) => format!("{avant} ; {motif}"),
                None => motif.to_owned(),
            });
        }
    }
}

/// Puts the criteria served by a failed plugin in review « preuve manquante »,
/// unless they already fail (a missing proof never hides a found defect) or
/// were found not applicable (a missing proof cannot contradict that).
pub fn marquer_preuves_manquantes(
    criteria: &mut [CriterionResult],
    manquantes: &[PreuveManquante],
) {
    for manquante in manquantes {
        let motif = manquante.motif();
        for criterion in criteria.iter_mut() {
            let servi = manquante
                .tests
                .iter()
                .any(|test| critere_du_test(test) == criterion.criterion_id);
            if !servi
                || matches!(
                    criterion.status,
                    CriterionStatus::Fail | CriterionStatus::NotApplicable
                )
            {
                continue;
            }
            criterion.status = CriterionStatus::NeedsReview;
            criterion.review_required = true;
            criterion.review_reason = Some(match criterion.review_reason.take() {
                Some(avant) if avant.contains(&motif) => avant,
                Some(avant) => format!("{avant} ; {motif}"),
                None => motif.clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_analysis::{
        DomSnapshot, ModelSpec, NoopResourceFetcher, PluginOptions, Preuve, QualifiedId,
    };

    #[test]
    fn la_page_nest_observee_que_pour_motion_dans_le_perimetre() {
        let registry = rgaa_plugins::default_registry().expect("registre");
        let avec = |ids: &[&str], audit_type| {
            let demandes: Vec<String> = ids.iter().map(ToString::to_string).collect();
            duree_observation(&registry, &demandes, audit_type)
        };
        assert_eq!(
            avec(&["motion"], AuditType::Complet),
            Some(std::time::Duration::from_secs(10))
        );
        assert_eq!(avec(&[], AuditType::Complet), None);
        assert_eq!(avec(&["contrast"], AuditType::Complet), None);
        // L'audit rapide ne couvre aucun critère 13.x.
        assert_eq!(avec(&["motion"], AuditType::Rapide), None);
    }

    #[test]
    #[cfg(all(feature = "plugin-images", feature = "plugin-text"))]
    fn les_plugins_des_criteres_18_et_1112_sont_lances_sans_demande_explicite() {
        let registry = rgaa_plugins::default_registry().expect("registre");
        let plugins = plugins_a_lancer(&registry, &[], AuditType::Complet);
        let ids: Vec<_> = plugins.iter().map(|plugin| plugin.id()).collect();

        assert!(plugins_requis_dans(AuditType::Complet));
        assert!(ids.contains(&"images"));
        assert!(ids.contains(&"text"));
    }

    #[tokio::test]
    async fn une_preuve_requise_absente_met_le_critere_en_revue() {
        let registry = Registry::builder().build().expect("registre vide");
        let dom = DomSnapshot::default();
        let resources = NoopResourceFetcher;
        let resultat = lancer(&registry, &[], AuditType::Complet, |_| PageCapture {
            url: "https://example.test/",
            dom_snapshot: &dom,
            ax_tree: None,
            screenshot: None,
            dpr: 1.0,
            resources: &resources,
            lang_declared: None,
            frames: &[],
        })
        .await;
        let mut criteria = vec![
            critere("1.8", CriterionStatus::Pass),
            critere("11.12", CriterionStatus::Pass),
        ];

        marquer_preuves_manquantes(&mut criteria, &resultat.manquantes);

        assert!(criteria
            .iter()
            .all(|criterion| criterion.status == CriterionStatus::NeedsReview));
        assert_eq!(resultat.manquantes.len(), 2);
        assert!(resultat
            .manquantes
            .iter()
            .all(|manquante| manquante.raison == "plugin non compilé"));
    }

    #[test]
    fn les_plugins_automatiques_ne_modifient_que_leur_critere_requis() {
        let mut resultat = ResultatPlugins {
            preuves: vec![serde_json::json!({
                "plugin": "images",
                "tests": ["1.2.1", "1.3.1", "1.8.1"]
            })],
            manquantes: vec![PreuveManquante {
                plugin: "text".into(),
                tests: vec!["11.10.1".into(), "11.12.1".into()],
                raison: "capture impossible".into(),
            }],
        };

        limiter_preuves_implicites(&mut resultat, &[], AuditType::Complet);

        assert_eq!(resultat.preuves[0]["tests"], serde_json::json!(["1.8.1"]));
        assert_eq!(resultat.manquantes[0].tests, vec!["11.12.1".to_owned()]);
    }

    #[test]
    fn la_capture_navigateur_alimente_le_snapshot_textuel_des_formulaires() {
        let dom = DomSnapshot::new(
            serde_json::json!({
                "forms": [{"id": "commande", "inputs": []}],
                "nodes": [
                    {"id": "form-node", "tag": "form", "parent": null,
                     "text": "Payer la commande", "attrs": {"id": "commande"}},
                    {"id": "button-node", "tag": "button", "parent": "form-node",
                     "text": "Payer", "attrs": {"type": "submit"}}
                ],
                "page": {"formulaires": [], "champs": [], "boutons": []}
            })
            .to_string(),
        );

        let textuel = snapshot_textuel(&dom, "https://example.test/commande").expect("snapshot");
        let textuel: serde_json::Value = serde_json::from_str(&textuel.json).expect("json");

        assert_eq!(textuel["page"]["formulaires"][0]["id"], "commande");
        assert_eq!(textuel["page"]["boutons"][0]["nom"], "Payer");
        assert_eq!(textuel["page"]["boutons"][0]["formulaire"], "commande");
    }

    #[test]
    fn le_snapshot_textuel_porte_la_localisation_des_formulaires_et_boutons_sans_id_html() {
        let dom = DomSnapshot::new(
            serde_json::json!({
                "forms": [{"inputs": []}],
                "nodes": [
                    {"id": "3", "tag": "form", "parent": null, "text": "Payer",
                     "selector": "body:nth-of-type(1) > form:nth-of-type(1)",
                     "xpath": "body:nth-of-type(1) > form:nth-of-type(1)", "attrs": {}},
                    {"id": "4", "tag": "button", "parent": "3", "text": "Payer",
                     "selector": "body:nth-of-type(1) > form:nth-of-type(1) > button:nth-of-type(1)",
                     "xpath": "body:nth-of-type(1) > form:nth-of-type(1) > button:nth-of-type(1)",
                     "attrs": {"type": "submit"}}
                ],
                "page": {"formulaires": [], "champs": [], "boutons": []}
            })
            .to_string(),
        );

        let textuel = snapshot_textuel(&dom, "https://example.test/commande").expect("snapshot");
        let textuel: serde_json::Value = serde_json::from_str(&textuel.json).expect("json");

        assert_eq!(textuel["page"]["formulaires"][0]["id"], "form-0");
        assert_eq!(
            textuel["page"]["formulaires"][0]["selecteur"],
            "body:nth-of-type(1) > form:nth-of-type(1)"
        );
        assert_eq!(
            textuel["page"]["boutons"][0]["selecteur"],
            "body:nth-of-type(1) > form:nth-of-type(1) > button:nth-of-type(1)"
        );
        assert_eq!(textuel["page"]["boutons"][0]["formulaire"], "form-0");
        assert_eq!(
            textuel["page"]["formulaires"][0]["xpath"],
            "/body[1]/form[1]"
        );
        assert_eq!(
            textuel["page"]["boutons"][0]["xpath"],
            "/body[1]/form[1]/button[1]"
        );
    }

    #[test]
    fn le_xpath_est_reconstruit_depuis_le_chemin_css_capture() {
        assert_eq!(
            xpath_depuis_selecteur("div#main > form:nth-of-type(2) > button:nth-of-type(1)"),
            "//div[@id='main']/form[2]/button[1]"
        );
        assert_eq!(
            xpath_depuis_selecteur("form#commande"),
            "//form[@id='commande']"
        );
        assert_eq!(xpath_depuis_selecteur("form > button"), "");
        assert_eq!(xpath_depuis_selecteur(""), "");
    }

    #[test]
    fn le_nom_du_bouton_garde_la_valeur_visible_malgre_l_aria_label() {
        let dom = DomSnapshot::new(
            serde_json::json!({
                "forms": [{"id": "commande", "inputs": []}],
                "nodes": [
                    {"id": "form-node", "tag": "form", "parent": null,
                     "text": "", "attrs": {"id": "commande"}},
                    {"id": "button-node", "tag": "input", "parent": "form-node",
                     "ariaLabel": "Submit", "text": "",
                     "attrs": {"type": "submit", "value": "Payer"}}
                ],
                "page": {"formulaires": [], "champs": [], "boutons": []}
            })
            .to_string(),
        );

        let textuel = snapshot_textuel(&dom, "https://example.test/commande").expect("snapshot");
        let textuel: serde_json::Value = serde_json::from_str(&textuel.json).expect("json");

        assert_eq!(textuel["page"]["boutons"][0]["nom"], "Submit Payer");
    }

    struct SansModele;

    static MODELE: ModelSpec = ModelSpec {
        nom: "absent-417.onnx",
        url: "https://example.test/absent-417.onnx",
        sha256: "0000000000000000000000000000000000000000000000000000000000000000",
        taille_octets: 1,
        licence: "MIT",
    };

    #[async_trait::async_trait]
    impl AnalysisPlugin for SansModele {
        fn id(&self) -> &'static str {
            "sans-modele"
        }
        fn version(&self) -> &'static str {
            "0.0.0"
        }
        fn tests(&self) -> Vec<QualifiedId> {
            vec!["1.3.1".parse().expect("id")]
        }
        fn models(&self) -> &'static [ModelSpec] {
            std::slice::from_ref(&MODELE)
        }
        async fn analyze(
            &self,
            _page: &PageCapture<'_>,
            _options: &PluginOptions,
        ) -> rgaa_analysis::Result<Vec<Preuve>> {
            panic!("a plugin without its model must never run");
        }
    }

    fn registre() -> Registry {
        Registry::builder()
            .with(rgaa_analysis::echo_plugin())
            .with(Box::new(SansModele))
            .build()
            .expect("registry")
    }

    fn critere(id: &str, status: CriterionStatus) -> CriterionResult {
        let mut critere: CriterionResult = serde_json::from_value(serde_json::json!({
            "criterion_id": id, "title": id, "classification": "Deterministe",
            "status": "pass", "violations": [], "confidence": 1.0, "justification": null,
            "source": "axe-core", "citations": [], "considered_sources": [], "tests": []
        }))
        .expect("criterion");
        critere.status = status;
        critere
    }

    #[test]
    fn a_test_maps_to_its_criterion() {
        assert_eq!(critere_du_test("3.2.1"), "3.2");
        assert_eq!(critere_du_test("4.2"), "4.2");
        assert_eq!(critere_du_test("10.12.3"), "10.12");
    }

    #[tokio::test]
    async fn echo_proof_is_kept_and_a_missing_model_is_a_missing_proof() {
        let models = tempfile::tempdir().expect("tempdir");
        std::env::set_var("RGAA_MODELS_DIR", models.path());
        let registry = registre();
        let dom = DomSnapshot::default();
        let resources = NoopResourceFetcher;
        let demandes = vec!["echo".to_owned(), "sans-modele".to_owned()];

        let resultat = lancer(&registry, &demandes, AuditType::Complet, |_| PageCapture {
            url: "https://example.test/",
            dom_snapshot: &dom,
            ax_tree: None,
            screenshot: None,
            dpr: 1.0,
            resources: &resources,
            lang_declared: None,
            frames: &[],
        })
        .await;

        assert!(!resultat.preuves.is_empty(), "the echo proof is stored");
        assert!(resultat.preuves.iter().all(|p| p["plugin"] == "echo"));
        let echo = &resultat.preuves[0];
        assert!(echo["empreinte_entree"]
            .as_str()
            .is_some_and(|h| !h.is_empty()));
        assert!(echo["artefacts"][0]["sha256"].is_string(), "{echo}");
        let mut plugins_manquants: Vec<_> = resultat
            .manquantes
            .iter()
            .map(|manquante| manquante.plugin.as_str())
            .collect();
        plugins_manquants.sort_unstable();
        assert_eq!(plugins_manquants, vec!["images", "sans-modele", "text"]);
        let manquante = resultat
            .manquantes
            .iter()
            .find(|manquante| manquante.plugin == "sans-modele")
            .expect("le modèle du plugin de test manque");
        assert_eq!(manquante.plugin, "sans-modele");
        assert_eq!(manquante.tests, vec!["1.3.1".to_owned()]);
        assert!(
            manquante.raison.contains("rgaa models pull"),
            "{}",
            manquante.raison
        );
    }

    #[test]
    fn a_missing_proof_puts_served_criteria_in_review_but_keeps_fail_and_na() {
        let mut criteria = vec![
            critere("1.3", CriterionStatus::Pass),
            critere("3.2", CriterionStatus::Fail),
            critere("8.4", CriterionStatus::Pass),
            critere("1.2", CriterionStatus::NotApplicable),
        ];
        let manquantes = [PreuveManquante {
            plugin: "images".into(),
            tests: vec!["1.3.1".into(), "3.2.1".into(), "1.2.1".into()],
            raison: "modèle absent".into(),
        }];

        marquer_preuves_manquantes(&mut criteria, &manquantes);
        marquer_preuves_manquantes(&mut criteria, &manquantes);

        assert_eq!(criteria[0].status, CriterionStatus::NeedsReview);
        assert!(criteria[0].review_required);
        assert_eq!(
            criteria[0].review_reason.as_deref(),
            Some("preuve manquante (images : modèle absent)")
        );
        assert_eq!(criteria[1].status, CriterionStatus::Fail);
        let mut sidecar = vec![critere("1.3", CriterionStatus::Pass)];
        let label = "preuve manquante (sidecar ocr : timeout)".to_owned();
        marquer_preuves_manquantes(
            &mut sidecar,
            &[PreuveManquante {
                plugin: "ocr".into(),
                tests: vec!["1.3.1".into()],
                raison: label.clone(),
            }],
        );
        assert_eq!(sidecar[0].review_reason, Some(label));
        assert_eq!(criteria[2].status, CriterionStatus::Pass);
        assert_eq!(criteria[3].status, CriterionStatus::NotApplicable);
    }

    fn preuve(
        test: &str,
        portee: Portee,
        valeur: f64,
        indice: Option<rgaa_analysis::Indice>,
    ) -> serde_json::Value {
        serde_json::to_value(Preuve {
            plugin: "contrast".into(),
            version_plugin: "0.0.0".into(),
            version_modele: None,
            tests: vec![test.parse().expect("id")],
            sujet: rgaa_analysis::Subject::Page,
            portee,
            mesures: serde_json::json!({"seuil": {"valeur": valeur, "min": 4.5}}),
            indice,
            artefacts: Vec::new(),
            empreinte_entree: "sha-1175".into(),
        })
        .expect("proof")
    }

    fn agent(id: &str) -> CriterionResult {
        let mut c = critere(id, CriterionStatus::NeedsReview);
        c.source = "agent".into();
        c
    }

    #[test]
    fn a_measured_proof_over_threshold_on_an_automatic_test_fails_citing_it() {
        let mut criteria = vec![agent("3.2")];
        appliquer_preuves(
            &mut criteria,
            &[preuve("3.2.1", Portee::Mesuree, 3.1, None)],
        );

        let c = &criteria[0];
        assert_eq!(c.status, CriterionStatus::Fail);
        assert_eq!(c.source, "analysis-plugin");
        assert_eq!(c.violations[0].rule_id, "preuve:contrast");
        assert!(
            c.violations[0].description.contains("3.2.1"),
            "{}",
            c.violations[0].description
        );
        assert!(c.violations[0].description.contains("3.1 < 4.5"));
        assert_eq!(c.evidence[0].hash, "sha-1175");
    }

    #[test]
    fn an_estimate_a_non_automatic_test_or_an_unmet_threshold_only_reviews() {
        // 1.3.1 has no mechanism in the catalog's test routes: not Automatique.
        for (critere_id, preuve) in [
            ("3.2", preuve("3.2.1", Portee::Estimee, 3.1, None)),
            ("1.3", preuve("1.3.1", Portee::Mesuree, 3.1, None)),
            ("3.2", preuve("3.2.1", Portee::Mesuree, 7.0, None)),
            ("4.2", preuve("4.2", Portee::Mesuree, 3.1, None)),
        ] {
            let mut criteria = vec![agent(critere_id)];
            criteria[0].status = CriterionStatus::Pass;
            appliquer_preuves(&mut criteria, &[preuve]);
            let c = &criteria[0];
            assert_eq!(c.status, CriterionStatus::NeedsReview, "{critere_id}");
            assert!(c.review_required);
            assert!(c.violations.is_empty());
            assert_eq!(c.evidence.len(), 1, "the proof is attached");
            assert_eq!(
                c.review_reason.as_deref(),
                Some("preuve jointe (plugin d'analyse)")
            );
        }
    }

    #[test]
    fn image_plugin_proofs_attach_each_served_test_to_review() {
        let tests = ["1.2.1", "1.3.1", "1.7.1", "1.8.1"];
        let preuves: Vec<_> = tests
            .iter()
            .map(|test| {
                let mut preuve = preuve(test, Portee::Estimee, 0.5, None);
                preuve["plugin"] = serde_json::json!("images");
                preuve
            })
            .collect();
        let mut criteria = ["1.2", "1.3", "1.7", "1.8"]
            .into_iter()
            .map(agent)
            .collect::<Vec<_>>();

        appliquer_preuves(&mut criteria, &preuves);

        for (criterion, test) in criteria.iter().zip(tests) {
            assert_eq!(criterion.status, CriterionStatus::NeedsReview, "{test}");
            assert!(criterion.review_required, "{test}");
            assert_eq!(criterion.evidence.len(), 1, "{test}");
            assert_eq!(criterion.evidence[0].kind, "preuve:images", "{test}");
            assert_eq!(criterion.evidence[0].location.as_deref(), Some(test));
        }
    }

    #[test]
    fn indice_never_changes_a_status() {
        use rgaa_analysis::Indice;
        for (test, portee, valeur) in [
            ("3.2.1", Portee::Mesuree, 3.1),
            ("3.2.1", Portee::Mesuree, 7.0),
            ("3.2.1", Portee::Estimee, 3.1),
        ] {
            let statuts: Vec<_> = [
                None,
                Some(Indice::Neutre),
                Some(Indice::Suspect { raison: "x".into() }),
                Some(Indice::Rassurant { raison: "x".into() }),
            ]
            .into_iter()
            .map(|indice| {
                let mut criteria = vec![agent("3.2")];
                appliquer_preuves(&mut criteria, &[preuve(test, portee, valeur, indice)]);
                criteria[0].status.clone()
            })
            .collect();
            assert!(statuts.windows(2).all(|w| w[0] == w[1]), "{statuts:?}");
        }
    }

    #[test]
    fn a_proof_never_contradicts_a_deterministic_verdict() {
        let mut criteria = vec![
            critere("3.2", CriterionStatus::Pass),
            critere("3.3", CriterionStatus::Fail),
            critere("3.1", CriterionStatus::NotApplicable),
        ];
        let avant = format!("{criteria:?}");
        appliquer_preuves(
            &mut criteria,
            &[
                preuve("3.2.1", Portee::Mesuree, 3.1, None),
                preuve("3.3.1", Portee::Mesuree, 7.0, None),
                preuve("3.1.1", Portee::Mesuree, 3.1, None),
            ],
        );
        assert_eq!(format!("{criteria:?}"), avant);
    }

    #[test]
    fn unknown_and_out_of_scope_plugins_are_not_run() {
        let registry = registre();
        let demandes = vec!["echo".to_owned(), "nope".to_owned()];
        assert_eq!(
            plugins_inconnus(&registry, &demandes),
            vec!["nope".to_owned()]
        );
        let toutes = toutes_manquantes(&registry, &demandes, AuditType::Complet, "capture");
        let mut plugins_manquants: Vec<_> = toutes
            .manquantes
            .iter()
            .map(|manquante| manquante.plugin.as_str())
            .collect();
        plugins_manquants.sort_unstable();
        assert_eq!(plugins_manquants, vec!["echo", "images", "text"]);
    }
}
