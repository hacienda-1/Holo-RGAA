//! Runs the P-00 analysis plugins requested in `CrawlConfig::plugins` on one
//! audited page (P-00 §7, « Orchestrateur »).
//!
//! A proof never decides a status here: a plugin that fails (missing model,
//! sidecar timeout, invalid output) only puts the criteria it serves in
//! review « preuve manquante », and the audit goes on. Turning a measured
//! proof into `fail` is tracked separately.

use rgaa_analysis::{AnalysisPlugin, PageCapture, Registry};
use rgaa_core::{AuditType, CriterionResult, CriterionStatus};

/// Plugins run concurrently on one page (P-00 §7).
const PLUGINS_EN_PARALLELE: usize = 2;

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
    for id in demandes {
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

/// Every plugin that would have run is reported missing for `raison`, used
/// when the page could not even be captured.
#[must_use]
pub fn toutes_manquantes(
    registry: &Registry,
    demandes: &[String],
    audit_type: AuditType,
    raison: &str,
) -> ResultatPlugins {
    ResultatPlugins {
        preuves: Vec::new(),
        manquantes: plugins_a_lancer(registry, demandes, audit_type)
            .into_iter()
            .map(|plugin| PreuveManquante {
                plugin: plugin.id().to_owned(),
                tests: tests_rgaa(plugin),
                raison: raison.to_owned(),
            })
            .collect(),
    }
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
    resultat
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

/// Captures `url` once in the audit's browser and runs the requested plugins
/// on it. A failed capture is a missing proof for every plugin that would run.
pub async fn lancer_sur_la_page(
    bridge: &rgaa_obscura::ObscuraBridge,
    url: &str,
    demandes: &[String],
    audit_type: AuditType,
) -> ResultatPlugins {
    let registry = match rgaa_plugins::default_registry() {
        Ok(registry) => registry,
        Err(error) => {
            tracing::error!(error = %error, "registre des plugins d'analyse indisponible");
            return ResultatPlugins::default();
        }
    };
    let capture = match bridge.capture_analysis_page(url).await {
        Ok(capture) => capture,
        Err(error) => {
            let raison = format!("capture de la page impossible : {error}");
            return toutes_manquantes(&registry, demandes, audit_type, &raison);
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
    let fetcher = rgaa_obscura::SameOriginResourceFetcher::new(url);
    let noop = rgaa_analysis::NoopResourceFetcher;
    let resources: &dyn rgaa_analysis::ResourceFetcher = match &fetcher {
        Ok(fetcher) => fetcher,
        Err(_) => &noop,
    };
    lancer(&registry, demandes, audit_type, |id| PageCapture {
        url,
        dom_snapshot: match (&dom_images, id) {
            (Some(dom), "images") => dom,
            _ => &capture.dom_snapshot,
        },
        ax_tree: Some(&capture.ax_tree),
        screenshot: Some(&capture.screenshot),
        dpr: capture.dpr,
        resources,
        lang_declared: capture.lang_declared.as_deref(),
    })
    .await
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
        })
        .await;

        assert!(!resultat.preuves.is_empty(), "the echo proof is stored");
        assert!(resultat.preuves.iter().all(|p| p["plugin"] == "echo"));
        let echo = &resultat.preuves[0];
        assert!(echo["empreinte_entree"]
            .as_str()
            .is_some_and(|h| !h.is_empty()));
        assert!(echo["artefacts"][0]["sha256"].is_string(), "{echo}");
        assert_eq!(resultat.manquantes.len(), 1);
        let manquante = &resultat.manquantes[0];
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

    #[test]
    fn unknown_and_out_of_scope_plugins_are_not_run() {
        let registry = registre();
        let demandes = vec!["echo".to_owned(), "nope".to_owned()];
        assert_eq!(
            plugins_inconnus(&registry, &demandes),
            vec!["nope".to_owned()]
        );
        let toutes = toutes_manquantes(&registry, &demandes, AuditType::Complet, "capture");
        assert_eq!(toutes.manquantes.len(), 1);
        assert_eq!(toutes.manquantes[0].plugin, "echo");
    }
}
