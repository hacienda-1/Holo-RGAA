//! Reusable EAA e-commerce journey templates executed by the guided runner.
//!
//! These templates collect local observations only. They do not submit orders,
//! enter payment credentials, or infer that a partial journey is complete.

use crate::{
    EvidenceArtifact, EvidenceStore, GuidedExecutor, GuidedRunResult, GuidedStep, GuidedTest,
    ObscuraBridge, ObscuraError,
};
use rgaa_core::EaaResponsibilityEvidence;

pub const EAA_III_B: &str = "eaa:annex-i-iii-b";
pub const EAA_III_C: &str = "eaa:annex-i-iii-c";
pub const EAA_III_D: &str = "eaa:annex-i-iii-d";
pub const EAA_IV_G_I: &str = "eaa:annex-i-iv-g-i";
pub const EAA_IV_G_II: &str = "eaa:annex-i-iv-g-ii";
pub const EAA_IV_G_III: &str = "eaa:annex-i-iv-g-iii";

const EVIDENCE: &[&str] = &["tree", "screenshot"];

/// A fixed journey template with its profile requirement mapping.
#[derive(Debug, Clone, PartialEq)]
pub struct EaaJourneyPlan {
    test: GuidedTest,
    authenticated: bool,
    expected_stages: Vec<String>,
    configured_stages: Vec<String>,
    journey_documents: Vec<EaaJourneyDocument>,
    responsibilities: Vec<EaaResponsibilityEvidence>,
}

/// A document supplied as local evidence by a journey caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EaaJourneyDocument {
    pub id: String,
    pub source: String,
    pub context: String,
    pub evidence: Vec<EvidenceArtifact>,
}

/// URLs for the stages that exist in a merchant's checkout.
///
/// The plan only navigates to and observes these pages. It never clicks a
/// purchase control, enters credentials, confirms a signature, or submits an
/// order. Callers must only provide URLs they are authorized to inspect.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EaaCheckoutJourneyUrls {
    pub search: Option<String>,
    pub product: String,
    pub cart: Option<String>,
    pub identification: Option<String>,
    pub security: Option<String>,
    pub signature: Option<String>,
    pub payment: Option<String>,
}

/// Optional checkout observations that keep redirects, embedded providers and retry paths explicit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EaaCheckoutJourneyOptions {
    pub windows: Vec<String>,
    pub redirects: usize,
    pub embedded: Vec<String>,
    pub otp_reference: Option<String>,
    pub synthetic_otp: Option<String>,
    pub retry_after_error: bool,
}

/// Build an observation-only checkout plan for the stages present in a flow.
///
/// Missing stages remain listed as not configured, never as non-applicable.
/// Authentication-related stages require a written mandate at execution time.
pub fn ecommerce_checkout_journey(urls: &EaaCheckoutJourneyUrls) -> EaaJourneyPlan {
    let expected_stages = [
        "search",
        "product",
        "cart",
        "identification",
        "security",
        "signature",
        "payment",
    ];
    let mut stages = Vec::with_capacity(expected_stages.len());
    for (name, url, authenticated) in [
        ("search", urls.search.as_deref(), false),
        ("product", Some(urls.product.as_str()), false),
        ("cart", urls.cart.as_deref(), false),
        ("identification", urls.identification.as_deref(), true),
        ("security", urls.security.as_deref(), true),
        ("signature", urls.signature.as_deref(), true),
        ("payment", urls.payment.as_deref(), true),
    ] {
        if let Some(url) = url.filter(|url| !url.trim().is_empty()) {
            stages.push((name, url, authenticated));
        }
    }

    let configured_stages: Vec<_> = stages
        .iter()
        .map(|(name, _, _)| (*name).to_owned())
        .collect();
    let authenticated = stages.iter().any(|(_, _, authenticated)| *authenticated);
    let mut steps = Vec::with_capacity(stages.len() * 3);
    let mut preconditions = Vec::with_capacity(stages.len());
    let mut responsibilities = Vec::with_capacity(expected_stages.len());
    for (stage, url, _) in &stages {
        preconditions.push(format!("authorized {stage} stage; observe only"));
        responsibilities.push(EaaResponsibilityEvidence::unknown(*stage, *url));
        steps.extend([
            GuidedStep::Navigate {
                url: (*url).to_owned(),
            },
            GuidedStep::AccessibilityTree,
            GuidedStep::Screenshot,
        ]);
    }
    for stage in expected_stages.iter().filter(|stage| {
        !configured_stages
            .iter()
            .any(|configured| configured == **stage)
    }) {
        responsibilities.push(EaaResponsibilityEvidence::unknown(
            *stage,
            "stage-not-configured",
        ));
    }

    EaaJourneyPlan {
        test: GuidedTest {
            id: "eaa-ecommerce-checkout-v1".into(),
            version: 1,
            preconditions,
            steps,
            criterion_mapping: vec![
                EAA_III_B,
                EAA_III_C,
                EAA_III_D,
                EAA_IV_G_I,
                EAA_IV_G_II,
                EAA_IV_G_III,
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            evidence_requirements: EVIDENCE.iter().map(|value| (*value).into()).collect(),
        },
        authenticated,
        expected_stages: expected_stages
            .iter()
            .map(|stage| (*stage).into())
            .collect(),
        configured_stages,
        journey_documents: Vec::new(),
        responsibilities,
    }
}

impl EaaJourneyPlan {
    /// Add bounded, observation-only checkout paths for synthetic fixtures.
    #[must_use]
    pub fn with_checkout_options(mut self, options: &EaaCheckoutJourneyOptions) -> Self {
        for url in &options.windows {
            self.responsibilities
                .push(EaaResponsibilityEvidence::unknown("window", url));
            self.test.steps.extend([
                GuidedStep::OpenWindow { url: url.clone() },
                GuidedStep::AccessibilityTree,
                GuidedStep::Screenshot,
            ]);
        }
        for _ in 0..options.redirects {
            self.responsibilities
                .push(EaaResponsibilityEvidence::unknown(
                    "redirect",
                    "not-observed",
                ));
            self.test.steps.extend([
                GuidedStep::ObserveRedirect,
                GuidedStep::AccessibilityTree,
                GuidedStep::Screenshot,
            ]);
        }
        for kind in &options.embedded {
            self.responsibilities
                .push(EaaResponsibilityEvidence::unknown("embedded", kind));
            self.test.steps.extend([
                GuidedStep::ObserveEmbedded {
                    embedded_kind: kind.clone(),
                },
                GuidedStep::AccessibilityTree,
                GuidedStep::Screenshot,
            ]);
        }
        if let (Some(reference), Some(value)) = (&options.otp_reference, &options.synthetic_otp) {
            self.responsibilities
                .push(EaaResponsibilityEvidence::unknown("otp", reference));
            self.test.steps.extend([
                GuidedStep::SyntheticOtp {
                    reference: reference.clone(),
                    value: value.clone(),
                },
                GuidedStep::AccessibilityTree,
                GuidedStep::Screenshot,
            ]);
            self.authenticated = true;
            self.test
                .preconditions
                .push("synthetic OTP only; written mandate required; never use a real code".into());
        }
        if options.retry_after_error {
            self.responsibilities
                .push(EaaResponsibilityEvidence::unknown(
                    "retry",
                    "synthetic-fixture",
                ));
            self.test.steps.extend([
                GuidedStep::RetryAfterError,
                GuidedStep::AccessibilityTree,
                GuidedStep::Screenshot,
            ]);
            self.test
                .preconditions
                .push("retry path is synthetic and observation-only".into());
        }
        self
    }

    /// Replace the default unknown boundaries with operator-provided records.
    #[must_use]
    pub fn with_responsibilities(
        mut self,
        responsibilities: Vec<EaaResponsibilityEvidence>,
    ) -> Self {
        self.responsibilities = responsibilities;
        self
    }
}

impl EaaJourneyPlan {
    /// Return the underlying guided test for inspection or serialization.
    pub fn guided_test(&self) -> &GuidedTest {
        &self.test
    }

    /// Whether execution requires an explicit written mandate.
    pub fn requires_written_mandate(&self) -> bool {
        self.authenticated
    }

    /// Expected journey stages, including stages for which no URL was supplied.
    pub fn expected_stages(&self) -> &[String] {
        &self.expected_stages
    }

    /// Stages configured for observation by this plan.
    pub fn configured_stages(&self) -> &[String] {
        &self.configured_stages
    }

    /// Return documents supplied by the caller for local, observation-only inspection.
    pub fn journey_documents(&self) -> &[EaaJourneyDocument] {
        &self.journey_documents
    }

    pub fn responsibilities(&self) -> &[EaaResponsibilityEvidence] {
        &self.responsibilities
    }

    /// Attach local document evidence to this journey plan.
    pub fn with_documents(
        mut self,
        documents: impl IntoIterator<Item = EaaJourneyDocument>,
    ) -> Self {
        self.journey_documents = documents.into_iter().collect();
        self
    }

    /// Execute a public journey through the existing guided executor and evidence store.
    pub async fn run<E: GuidedExecutor>(
        &self,
        executor: &mut E,
        evidence_store: Option<&EvidenceStore>,
    ) -> Result<GuidedRunResult, EaaJourneyError> {
        if self.authenticated {
            return Err(EaaJourneyError::WrittenMandateRequired);
        }
        Ok(self.test.run(executor, evidence_store).await?)
    }

    /// Execute an authenticated journey only when a non-empty written mandate is supplied.
    ///
    /// The mandate is used only as an execution gate and is never sent to the executor.
    pub async fn run_under_mandate<E: GuidedExecutor>(
        &self,
        mandate: Option<&WrittenMandate>,
        executor: &mut E,
        evidence_store: Option<&EvidenceStore>,
    ) -> Result<GuidedRunResult, EaaJourneyError> {
        if !self.authenticated || !mandate.is_some_and(WrittenMandate::is_valid) {
            return Err(EaaJourneyError::WrittenMandateRequired);
        }
        Ok(self.test.run(executor, evidence_store).await?)
    }

    /// Execute this journey through the local Obscura browser bridge.
    ///
    /// Authenticated steps require a written mandate before the bridge is contacted.
    pub async fn run_with_bridge(
        &self,
        bridge: &ObscuraBridge,
        mandate: Option<&WrittenMandate>,
        evidence_store: &EvidenceStore,
    ) -> Result<GuidedRunResult, EaaJourneyError> {
        if self.requires_written_mandate() && !mandate.is_some_and(WrittenMandate::is_valid) {
            return Err(EaaJourneyError::WrittenMandateRequired);
        }
        let mut executor =
            crate::guided::ObscuraGuidedExecutor::connect_with_eaa_probes(bridge, true).await?;
        let result = self
            .test
            .run(&mut executor, Some(evidence_store))
            .await
            .map_err(EaaJourneyError::from);
        let cleanup = executor.close().await;
        match (result, cleanup) {
            (Ok(result), Ok(())) => Ok(result),
            (Ok(_), Err(error)) => Err(EaaJourneyError::from(error)),
            (Err(error), _) => Err(error),
        }
    }
}

/// Explicit local record that an authenticated journey is authorized in writing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenMandate {
    reference: String,
}

impl WrittenMandate {
    /// Create a mandate marker from a written authorization reference or description.
    pub fn new(reference: impl Into<String>) -> Self {
        Self {
            reference: reference.into(),
        }
    }

    fn is_valid(&self) -> bool {
        !self.reference.trim().is_empty()
    }
}

/// Failure while running an EAA journey plan.
#[derive(Debug, thiserror::Error)]
pub enum EaaJourneyError {
    #[error("a written mandate is required for this authenticated journey")]
    WrittenMandateRequired,
    #[error(transparent)]
    Guided(#[from] ObscuraError),
}

/// Public service information and product discovery, without account access.
pub fn information_product_journey(base_url: &str) -> EaaJourneyPlan {
    plan(
        "eaa-public-information-product-v1",
        base_url,
        &[EAA_III_B, EAA_III_C, EAA_IV_G_I],
        &[
            "product information",
            "accessibility information when provided",
        ],
    )
}

/// Public customer-support discovery and information journey.
pub fn public_support_journey(base_url: &str) -> EaaJourneyPlan {
    plan(
        "eaa-public-support-v1",
        base_url,
        &[EAA_III_B, EAA_III_C, EAA_III_D],
        &["support information", "available support channels"],
    )
}

/// Authenticated identification and security interface journey; gated by written mandate.
///
/// The plan observes authentication interfaces only. It does not encode a two-factor
/// requirement, enter credentials, or proceed to payment/order submission.
pub fn authenticated_identification_journey(base_url: &str) -> EaaJourneyPlan {
    let mut journey = plan(
        "eaa-authenticated-identification-v1",
        base_url,
        &[EAA_III_C, EAA_IV_G_II, EAA_IV_G_III],
        &["identification interface", "security interface"],
    );
    journey.authenticated = true;
    journey
}

fn plan(id: &str, base_url: &str, requirements: &[&str], preconditions: &[&str]) -> EaaJourneyPlan {
    // Forme sérialisée de l'URL : `https://a.test` et `https://a.test/` désignent la même page
    // racine, mais la barre finale d'un chemin (`/support/`) est conservée. Une URL illisible
    // passe telle quelle et sera refusée à la navigation.
    let url = url::Url::parse(base_url.trim()).map_or_else(|_| base_url.to_owned(), String::from);
    EaaJourneyPlan {
        test: GuidedTest {
            id: id.into(),
            version: 1,
            preconditions: preconditions.iter().map(|value| (*value).into()).collect(),
            steps: vec![
                GuidedStep::Navigate { url: url.clone() },
                GuidedStep::AccessibilityTree,
                GuidedStep::Screenshot,
            ],
            criterion_mapping: requirements.iter().map(|value| (*value).into()).collect(),
            evidence_requirements: EVIDENCE.iter().map(|value| (*value).into()).collect(),
        },
        authenticated: false,
        expected_stages: Vec::new(),
        configured_stages: vec!["page".into()],
        journey_documents: Vec::new(),
        responsibilities: vec![EaaResponsibilityEvidence::unknown("page", &url)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EvidenceArtifact, GuidedAction, GuidedObservation};
    use serde_json::Value;
    use std::cell::Cell;

    struct MockExecutor {
        calls: Cell<usize>,
        fail_on: Option<usize>,
    }

    impl MockExecutor {
        fn new(fail_on: Option<usize>) -> Self {
            Self {
                calls: Cell::new(0),
                fail_on,
            }
        }
    }

    impl GuidedExecutor for MockExecutor {
        async fn execute(
            &mut self,
            _action: &GuidedAction,
        ) -> Result<GuidedObservation, ObscuraError> {
            let call = self.calls.get() + 1;
            self.calls.set(call);
            if self.fail_on == Some(call) {
                return Err(ObscuraError::Navigation("mock failure".into()));
            }
            let evidence = if call == 2 {
                vec![EvidenceArtifact::new("tree", b"tree".to_vec())]
            } else if call == 3 {
                vec![EvidenceArtifact::new(
                    "screenshot",
                    [137, 80, 78, 71, 13, 10, 26, 10, 0].to_vec(),
                )]
            } else {
                Vec::new()
            };
            Ok(GuidedObservation {
                tree_refs: if call == 2 {
                    vec!["ax:1".into()]
                } else {
                    vec![]
                },
                evidence,
                ..Default::default()
            })
        }
    }

    fn evidence_store() -> (EvidenceStore, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("rgaa-eaa-{}", uuid::Uuid::new_v4()));
        (EvidenceStore::new(root.clone()), root)
    }

    #[tokio::test]
    async fn authenticated_flow_is_rejected_before_executor_without_mandate() {
        let plan = authenticated_identification_journey("https://shop.example");
        let mut executor = MockExecutor::new(None);
        assert!(matches!(
            plan.run_under_mandate(None, &mut executor, None).await,
            Err(EaaJourneyError::WrittenMandateRequired)
        ));
        assert_eq!(executor.calls.get(), 0);
        let bridge = ObscuraBridge::with_binary_path("/nonexistent/eaa-fixture".into());
        let (store, _) = evidence_store();
        assert!(matches!(
            plan.run_with_bridge(&bridge, None, &store).await,
            Err(EaaJourneyError::WrittenMandateRequired)
        ));
        let empty_mandate = WrittenMandate::new("  ");
        assert!(matches!(
            plan.run_under_mandate(Some(&empty_mandate), &mut executor, None)
                .await,
            Err(EaaJourneyError::WrittenMandateRequired)
        ));
        assert_eq!(executor.calls.get(), 0);
    }

    #[tokio::test]
    async fn partial_journey_is_not_complete() {
        let plan = information_product_journey("https://shop.example");
        let mut executor = MockExecutor::new(Some(2));
        let result = plan
            .run(&mut executor, None)
            .await
            .expect("execution envelope");
        assert_eq!(result.completed_steps, 1);
        assert_ne!(
            result.terminated_reason,
            crate::TerminationReason::Completed
        );
        assert!(!result.is_pass());
    }

    #[tokio::test]
    async fn run_maps_requirements_and_captures_evidence() {
        let (store, root) = evidence_store();
        let plan = information_product_journey("https://shop.example/");
        let mut executor = MockExecutor::new(None);
        let result = plan
            .run(&mut executor, Some(&store))
            .await
            .expect("execution envelope");
        assert_eq!(
            result.criterion_mapping,
            vec![EAA_III_B, EAA_III_C, EAA_IV_G_I]
        );
        assert!(result
            .evidence
            .iter()
            .any(|evidence| evidence.kind == "tree"));
        assert!(result
            .evidence
            .iter()
            .any(|evidence| evidence.kind == "screenshot"));
        assert!(result.is_pass());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn templates_are_deterministic_and_have_profile_requirement_ids() {
        let first = public_support_journey("https://shop.example/");
        let second = public_support_journey("https://shop.example");
        assert_eq!(first, second);
        assert_eq!(
            first.guided_test().criterion_mapping,
            vec![EAA_III_B, EAA_III_C, EAA_III_D]
        );
        assert!(first
            .guided_test()
            .steps
            .iter()
            .all(|step| !matches!(step, GuidedStep::FillRef { .. })));
    }

    #[test]
    fn checkout_provider_fixture_covers_synthetic_paths_and_unknown_review() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../rgaa-test-corpus/eaa-ecommerce/checkout-third-party-providers-v1.json"
        ))
        .expect("provider fixture is valid JSON");
        assert_eq!(fixture["synthetic_only"], true);
        assert_eq!(fixture["transactions_submitted"], false);
        assert_eq!(fixture["scenarios"].as_array().map(Vec::len), Some(6));
        assert_eq!(fixture["scenarios"][5]["boundary"], "unknown");
    }

    #[test]
    fn checkout_options_keep_redirect_embedded_otp_and_retry_steps_observable() {
        let plan = ecommerce_checkout_journey(&EaaCheckoutJourneyUrls {
            product: "https://shop.test/product".into(),
            ..Default::default()
        })
        .with_checkout_options(&EaaCheckoutJourneyOptions {
            windows: vec!["https://psp.test/window".into()],
            redirects: 1,
            embedded: vec!["iframe-sdk".into()],
            otp_reference: Some("ax-role=textbox;name=OTP".into()),
            synthetic_otp: Some("synthetic-000000".into()),
            retry_after_error: true,
        });
        let serialized = serde_json::to_string(&plan.guided_test().steps).expect("steps serialize");
        for marker in [
            "open_window",
            "observe_redirect",
            "observe_embedded",
            "synthetic_otp",
            "retry_after_error",
        ] {
            assert!(serialized.contains(marker), "missing step marker {marker}");
        }
        assert!(plan.requires_written_mandate());
    }

    #[test]
    fn checkout_plan_observes_only_present_stages_in_order() {
        let plan = ecommerce_checkout_journey(&EaaCheckoutJourneyUrls {
            product: "https://shop.test/product".into(),
            cart: Some("https://shop.test/cart".into()),
            identification: None,
            security: Some("https://shop.test/security".into()),
            signature: None,
            payment: Some("https://shop.test/payment".into()),
            ..Default::default()
        });

        let urls: Vec<_> = plan
            .guided_test()
            .steps
            .iter()
            .filter_map(|step| match step {
                GuidedStep::Navigate { url } => Some(url.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            urls,
            [
                "https://shop.test/product",
                "https://shop.test/cart",
                "https://shop.test/security",
                "https://shop.test/payment",
            ]
        );
        assert!(plan.requires_written_mandate());
        assert_eq!(plan.expected_stages().len(), 7);
        assert_eq!(
            plan.configured_stages(),
            ["product", "cart", "security", "payment"]
        );
        assert!(!plan.configured_stages().contains(&"search".into()));
        assert!(plan.guided_test().steps.iter().all(|step| matches!(
            step,
            GuidedStep::Navigate { .. } | GuidedStep::AccessibilityTree | GuidedStep::Screenshot
        )));
    }

    #[test]
    fn public_checkout_plan_does_not_require_a_mandate() {
        let plan = ecommerce_checkout_journey(&EaaCheckoutJourneyUrls {
            product: "https://shop.test/product".into(),
            cart: Some("https://shop.test/cart".into()),
            ..Default::default()
        });
        assert!(!plan.requires_written_mandate());
    }

    #[test]
    fn journey_plan_keeps_typed_local_documents() {
        let plan =
            public_support_journey("https://shop.test").with_documents([EaaJourneyDocument {
                id: "terms".into(),
                source: "journey-input".into(),
                context: "terms supplied by operator".into(),
                evidence: vec![EvidenceArtifact::new("journey_document", b"%PDF-".to_vec())],
            }]);
        assert_eq!(plan.journey_documents().len(), 1);
        assert_eq!(plan.journey_documents()[0].id, "terms");
    }

    #[test]
    fn journey_templates_preserve_page_path_trailing_slashes() {
        let journey = public_support_journey("https://example.test/support/");
        assert!(matches!(
            &journey.guided_test().steps[0],
            GuidedStep::Navigate { url } if url == "https://example.test/support/"
        ));
    }
}
