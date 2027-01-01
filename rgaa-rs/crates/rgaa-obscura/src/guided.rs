use crate::evidence::{EvidenceArtifact, EvidenceRef, EvidenceStore};
use crate::ObscuraError;
use base64::Engine;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use tokio::net::TcpStream;
use tokio_tungstenite::{tungstenite::Message, MaybeTlsStream, WebSocketStream};

const MAX_STEP_ATTEMPTS: usize = 3;
const CDP_COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const VISIBLE_LABEL_CANDIDATES_JS: &str = r#"(() => {
    const normalize = value => String(value).normalize('NFKC').replace(/\s+/g, ' ').trim().toLowerCase();
    return Array.from(document.querySelectorAll('input, textarea, select, button')).flatMap(element => {
        const visibleLabel = Array.from(element.labels || [])
            .filter(label => label.getClientRects().length > 0)
            .map(label => label.innerText || label.textContent || '')
            .join(' ').trim();
        const ariaLabel = element.getAttribute('aria-label') || '';
        if (!visibleLabel || !ariaLabel || normalize(ariaLabel).includes(normalize(visibleLabel))) return [];
        return [{
            tag: element.tagName.toLowerCase(),
            id: element.id || null,
            visible_label: visibleLabel,
            aria_label: ariaLabel,
            interpretation: 'candidate only; verify computed accessible name and human impact',
        }];
    });
})()"#;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GuidedTest {
    pub id: String,
    pub version: u32,
    #[serde(default)]
    pub preconditions: Vec<String>,
    pub steps: Vec<GuidedStep>,
    #[serde(default)]
    pub criterion_mapping: Vec<String>,
    #[serde(default)]
    pub evidence_requirements: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GuidedStep {
    Navigate { url: String },
    OpenWindow { url: String },
    ObserveRedirect,
    ObserveEmbedded { embedded_kind: String },
    SyntheticOtp { reference: String, value: String },
    RetryAfterError,
    AccessibilityTree,
    PressKey { key: String },
    ClickRef { reference: String },
    FillRef { reference: String, value: String },
    Screenshot,
    AssertState { expected: serde_json::Value },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum GuidedAction {
    Navigate { url: String },
    AccessibilityTree,
    PressKey { key: String },
    ClickRef { reference: String },
    FillRef { reference: String, value: String },
    Screenshot,
    AssertState { expected: serde_json::Value },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GuidedObservation {
    #[serde(default)]
    pub tree_refs: Vec<String>,
    #[serde(default)]
    pub state: Option<serde_json::Value>,
    #[serde(default)]
    pub evidence: Vec<EvidenceArtifact>,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub manual_review_required: bool,
}

impl GuidedObservation {
    pub fn tree(refs: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            tree_refs: refs.into_iter().map(Into::into).collect(),
            ..Default::default()
        }
    }
}

#[allow(async_fn_in_trait)]
pub trait GuidedExecutor {
    async fn execute(&mut self, action: &GuidedAction) -> Result<GuidedObservation, ObscuraError>;
}

pub fn is_stable_accessibility_reference(reference: &str) -> bool {
    reference
        .strip_prefix("ax:")
        .is_some_and(|value| value.parse::<u64>().is_ok())
        || (reference.starts_with("ax-role=") && reference.contains(";name="))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum TerminationReason {
    Completed,
    MissingReference,
    AssertionFailed,
    KeyboardTrap,
    Timeout,
    NavigationError,
    #[default]
    ExecutionError,
    InvalidOrdering,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GuidedRunResult {
    pub issues: Vec<String>,
    #[serde(default)]
    pub notes: Vec<String>,
    pub unanalyzed_elements: Vec<String>,
    pub terminated_reason: TerminationReason,
    pub completed_steps: usize,
    pub evidence: Vec<EvidenceRef>,
    #[serde(default)]
    pub step_evidence: Vec<Vec<EvidenceRef>>,
    pub manual_review_required: bool,
    pub action_trace: Vec<GuidedAction>,
    pub criterion_mapping: Vec<String>,
    #[serde(default)]
    pub evidence_requirements: Vec<String>,
}

fn state_matches(expected: &serde_json::Value, actual: &serde_json::Value) -> bool {
    match (expected, actual) {
        (serde_json::Value::Object(expected), serde_json::Value::Object(actual)) => {
            expected.iter().all(|(key, value)| {
                actual
                    .get(key)
                    .is_some_and(|candidate| state_matches(value, candidate))
            })
        }
        (serde_json::Value::Array(expected), serde_json::Value::Array(actual)) => {
            expected.len() == actual.len()
                && expected
                    .iter()
                    .zip(actual)
                    .all(|(expected, actual)| state_matches(expected, actual))
        }
        _ => expected == actual,
    }
}

impl GuidedRunResult {
    pub fn is_pass(&self) -> bool {
        self.terminated_reason == TerminationReason::Completed
            && self.issues.is_empty()
            && self.unanalyzed_elements.is_empty()
            && !self.manual_review_required
            && self.evidence_requirements.iter().all(|required| {
                self.evidence
                    .iter()
                    .any(|evidence| evidence.kind == *required)
            })
    }
}

impl GuidedTest {
    pub async fn run<E: GuidedExecutor>(
        &self,
        executor: &mut E,
        evidence_store: Option<&EvidenceStore>,
    ) -> Result<GuidedRunResult, ObscuraError> {
        let mut result = GuidedRunResult {
            criterion_mapping: self.criterion_mapping.clone(),
            evidence_requirements: self.evidence_requirements.clone(),
            ..Default::default()
        };
        let mut index = 0;
        while index < self.steps.len() {
            let step = &self.steps[index];
            let mut step_evidence = Vec::new();
            if is_mutating(step)
                && !self
                    .steps
                    .get(index + 1)
                    .is_some_and(is_observation_or_assertion)
            {
                result.terminated_reason = TerminationReason::InvalidOrdering;
                result
                    .issues
                    .push("mutating action must be followed by observation or assertion".into());
                result.manual_review_required = true;
                mark_unanalyzed(&mut result, &self.steps[index..]);
                break;
            }
            let action: GuidedAction = step.clone().into();
            result.action_trace.push(match &action {
                GuidedAction::FillRef { reference, .. } => GuidedAction::FillRef {
                    reference: reference.clone(),
                    value: "[REDACTED]".into(),
                },
                other => other.clone(),
            });
            match execute_bounded(executor, &action).await {
                Ok(observation) => {
                    result.completed_steps += 1;
                    result.notes.extend(observation.notes);
                    result.manual_review_required |= observation.manual_review_required;
                    if !observation.tree_refs.is_empty() {
                        let bytes = serde_json::to_vec(&observation.tree_refs)
                            .map_err(|error| ObscuraError::Json(error.to_string()))?;
                        if let Some(store) = evidence_store {
                            let reference = store.write(EvidenceArtifact::new("tree", bytes))?;
                            result.evidence.push(reference.clone());
                            step_evidence.push(reference);
                        }
                    }
                    for artifact in observation.evidence {
                        if let Some(store) = evidence_store {
                            let reference = store.write(artifact)?;
                            result.evidence.push(reference.clone());
                            step_evidence.push(reference);
                        }
                    }
                    if let GuidedStep::AssertState { expected } = step {
                        if !observation
                            .state
                            .as_ref()
                            .is_some_and(|actual| state_matches(expected, actual))
                        {
                            result.terminated_reason = TerminationReason::AssertionFailed;
                            result.issues.push("assertion failed".into());
                            result.manual_review_required = true;
                            mark_unanalyzed(&mut result, &self.steps[index + 1..]);
                            break;
                        }
                    }
                }
                Err(error) => {
                    result.step_evidence.push(step_evidence);
                    result.terminated_reason = reason_for(&error);
                    result.issues.push(error.to_string());
                    mark_unanalyzed(&mut result, &self.steps[index..]);
                    result.manual_review_required = true;
                    break;
                }
            }
            if result.step_evidence.len() == index {
                result.step_evidence.push(step_evidence);
            }
            index += 1;
        }
        if result.completed_steps == self.steps.len()
            && result.terminated_reason == TerminationReason::ExecutionError
        {
            result.terminated_reason = TerminationReason::Completed;
        }
        for required in &result.evidence_requirements {
            if !result
                .evidence
                .iter()
                .any(|evidence| evidence.kind == *required)
            {
                result
                    .issues
                    .push(format!("required evidence is missing: {required}"));
                result
                    .unanalyzed_elements
                    .push(format!("evidence:{required}"));
                result.manual_review_required = true;
            }
        }
        Ok(result)
    }
}

async fn execute_bounded<E: GuidedExecutor>(
    executor: &mut E,
    action: &GuidedAction,
) -> Result<GuidedObservation, ObscuraError> {
    let mut attempts = 0;
    loop {
        attempts += 1;
        match executor.execute(action).await {
            Ok(observation) => return Ok(observation),
            Err(error) if attempts < MAX_STEP_ATTEMPTS && is_retryable(&error) => continue,
            Err(error) => return Err(error),
        }
    }
}

fn is_retryable(error: &ObscuraError) -> bool {
    matches!(
        error,
        ObscuraError::Timeout(_) | ObscuraError::CdpTransport(_)
    )
}

impl From<GuidedStep> for GuidedAction {
    fn from(step: GuidedStep) -> Self {
        match step {
            GuidedStep::Navigate { url } => Self::Navigate { url },
            GuidedStep::OpenWindow { url } => Self::Navigate { url },
            GuidedStep::ObserveRedirect
            | GuidedStep::ObserveEmbedded { .. }
            | GuidedStep::RetryAfterError => Self::AccessibilityTree,
            GuidedStep::SyntheticOtp { reference, value } => Self::FillRef { reference, value },
            GuidedStep::AccessibilityTree => Self::AccessibilityTree,
            GuidedStep::PressKey { key } => Self::PressKey { key },
            GuidedStep::ClickRef { reference } => Self::ClickRef { reference },
            GuidedStep::FillRef { reference, value } => Self::FillRef { reference, value },
            GuidedStep::Screenshot => Self::Screenshot,
            GuidedStep::AssertState { expected } => Self::AssertState { expected },
        }
    }
}

fn is_mutating(step: &GuidedStep) -> bool {
    matches!(
        step,
        GuidedStep::Navigate { .. }
            | GuidedStep::OpenWindow { .. }
            | GuidedStep::PressKey { .. }
            | GuidedStep::ClickRef { .. }
            | GuidedStep::FillRef { .. }
            | GuidedStep::SyntheticOtp { .. }
    )
}

fn is_observation_or_assertion(step: &GuidedStep) -> bool {
    matches!(
        step,
        GuidedStep::AccessibilityTree
            | GuidedStep::ObserveRedirect
            | GuidedStep::ObserveEmbedded { .. }
            | GuidedStep::RetryAfterError
            | GuidedStep::Screenshot
            | GuidedStep::AssertState { .. }
    )
}

fn mark_unanalyzed(result: &mut GuidedRunResult, steps: &[GuidedStep]) {
    let mut seen: HashSet<_> = result.unanalyzed_elements.iter().cloned().collect();
    for step in steps {
        let target = match step {
            GuidedStep::Navigate { url } => format!("navigate:{url}"),
            GuidedStep::OpenWindow { url } => format!("open-window:{url}"),
            GuidedStep::ObserveRedirect => "redirects".into(),
            GuidedStep::ObserveEmbedded { embedded_kind } => format!("embedded:{embedded_kind}"),
            GuidedStep::SyntheticOtp { reference, .. } => format!("otp:{reference}"),
            GuidedStep::RetryAfterError => "retry-after-error".into(),
            GuidedStep::AccessibilityTree => "accessibility-tree".into(),
            GuidedStep::PressKey { key } => format!("key:{key}"),
            GuidedStep::ClickRef { reference } | GuidedStep::FillRef { reference, .. } => {
                reference.clone()
            }
            GuidedStep::Screenshot => "screenshot".into(),
            GuidedStep::AssertState { .. } => "assert-state".into(),
        };
        if seen.insert(target.clone()) {
            result.unanalyzed_elements.push(target);
        }
    }
}

fn reason_for(error: &ObscuraError) -> TerminationReason {
    let message = error.to_string().to_ascii_lowercase();
    if matches!(error, ObscuraError::Timeout(_)) {
        TerminationReason::Timeout
    } else if message.contains("keyboard trap") {
        TerminationReason::KeyboardTrap
    } else if message.contains("missing element reference") {
        TerminationReason::MissingReference
    } else if matches!(error, ObscuraError::Navigation(_)) {
        TerminationReason::NavigationError
    } else if message.contains("assertion") {
        TerminationReason::AssertionFailed
    } else {
        TerminationReason::ExecutionError
    }
}

fn url_origin(value: &str) -> Option<String> {
    url::Url::parse(value)
        .ok()
        .map(|url| url.origin().ascii_serialization())
}

fn same_origin(url: &str, expected: &str) -> bool {
    url_origin(url).as_deref() == Some(expected)
}

/// Rejeu d'un état de page (#514) : étapes guidées, puis axe-core sur l'état atteint.
#[derive(Clone, Default)]
pub struct StateReplayRequest {
    pub steps: Vec<GuidedStep>,
    /// Appliqué avant les étapes et de nouveau avant axe-core.
    pub viewport: Option<(u32, u32)>,
    /// Sélecteur de la cible, compté dans l'état rejoué.
    pub target_selector: Option<String>,
    /// Indices d'accessibilité utilisés si le sélecteur a changé.
    pub target_role: Option<String>,
    pub target_name: Option<String>,
    /// Request headers used only for requests to the reference origin.
    pub auth_origins: Vec<String>,
    pub auth_headers: HashMap<String, String>,
    /// Budget du rejeu, borné dans la session pour que l'onglet soit toujours
    /// fermé ; au-delà, le rejeu se termine en `Timeout`. `None` : sans borne.
    pub timeout: Option<std::time::Duration>,
}

/// Ce que le rejeu a produit. `findings` et `final_url` ne sont remplis que si
/// toutes les étapes ont abouti (`run.terminated_reason == Completed`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct StateReplay {
    pub run: GuidedRunResult,
    pub final_url: Option<String>,
    pub findings: Vec<rgaa_core::Finding>,
    /// Éléments de l'état rejoué qui répondent à `target_selector`.
    pub target_matches: usize,
    /// Candidats AX uniques, reliés à un sélecteur CSS dans l'état rejoué.
    pub target_elements: Vec<StateReplayTarget>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct StateReplayTarget {
    pub selector: String,
    pub role: Option<String>,
    pub name: Option<String>,
}

pub(crate) struct ObscuraGuidedExecutor<'a> {
    bridge: &'a crate::ObscuraBridge,
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    target_id: String,
    session_id: String,
    current_url: Option<String>,
    accessibility_refs: HashMap<String, u64>,
    eaa_probes: bool,
    auth_origins: Vec<String>,
    auth_headers: HashMap<String, String>,
}

impl<'a> ObscuraGuidedExecutor<'a> {
    /// Rejoue `request.steps` dans cette session, puis relance axe-core sur
    /// l'état atteint, sans renaviguer.
    pub(crate) async fn replay_state(
        &mut self,
        request: &StateReplayRequest,
    ) -> Result<StateReplay, ObscuraError> {
        self.auth_origins = request
            .auth_origins
            .iter()
            .filter_map(|url| url_origin(url))
            .collect();
        self.auth_headers.clone_from(&request.auth_headers);
        if !self.auth_headers.is_empty() {
            self.send(
                "Fetch.enable",
                serde_json::json!({"patterns": [{"urlPattern": "*", "requestStage": "Request"}]}),
            )
            .await?;
        }
        self.apply_viewport(request.viewport).await?;
        let test = GuidedTest {
            id: "state-replay".into(),
            version: 1,
            preconditions: Vec::new(),
            steps: request.steps.clone(),
            criterion_mapping: Vec::new(),
            evidence_requirements: Vec::new(),
        };
        let run = test.run(self, None).await?;
        if run.terminated_reason != TerminationReason::Completed {
            if !self.auth_headers.is_empty() {
                self.send("Fetch.disable", serde_json::json!({})).await?;
            }
            return Ok(StateReplay {
                run,
                ..Default::default()
            });
        }
        if !self.auth_headers.is_empty() {
            self.send("Fetch.disable", serde_json::json!({})).await?;
        }
        self.apply_viewport(request.viewport).await?;
        let final_url = self
            .observe_state()
            .await?
            .get("url")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| ObscuraError::Navigation("replayed state has no URL".into()))?;
        let raw = self
            .run_axe_evidence()
            .await
            .map_err(crate::ObscuraBridge::classify_error)?;
        let value = serde_json::from_str(&raw).map_err(|e| ObscuraError::Json(e.to_string()))?;
        let findings = crate::findings_from_axe(&final_url, &value, &[])?;
        let target_matches = match request.target_selector.as_deref() {
            Some(selector) => self.count_matches(selector).await?,
            None => 0,
        };
        let target_elements = self
            .target_elements(
                request.target_role.as_deref(),
                request.target_name.as_deref(),
            )
            .await?;
        Ok(StateReplay {
            run,
            final_url: Some(final_url),
            findings,
            target_matches,
            target_elements,
        })
    }

    async fn target_elements(
        &mut self,
        role: Option<&str>,
        name: Option<&str>,
    ) -> Result<Vec<StateReplayTarget>, ObscuraError> {
        if role.is_none_or(str::is_empty) && name.is_none_or(str::is_empty) {
            return Ok(Vec::new());
        }
        self.send("Accessibility.enable", serde_json::json!({}))
            .await?;
        self.send("DOM.enable", serde_json::json!({})).await?;
        let tree = self
            .send("Accessibility.getFullAXTree", serde_json::json!({}))
            .await?;
        let nodes = tree.get("nodes").and_then(serde_json::Value::as_array);
        let mut targets = Vec::new();
        for node in nodes.into_iter().flatten() {
            let node_role = node
                .pointer("/role/value")
                .and_then(serde_json::Value::as_str);
            let node_name = node
                .pointer("/name/value")
                .and_then(serde_json::Value::as_str);
            let matches = role.is_none_or(|wanted| {
                node_role.is_some_and(|value| value.trim().eq_ignore_ascii_case(wanted.trim()))
            }) && name.is_none_or(|wanted| {
                node_name.is_some_and(|value| value.trim().eq_ignore_ascii_case(wanted.trim()))
            });
            let Some(backend_id) = node
                .get("backendDOMNodeId")
                .and_then(serde_json::Value::as_u64)
                .filter(|_| matches)
            else {
                continue;
            };
            let resolved = self
                .send(
                    "DOM.resolveNode",
                    serde_json::json!({"backendNodeId": backend_id}),
                )
                .await?;
            let Some(object_id) = resolved
                .pointer("/object/objectId")
                .and_then(serde_json::Value::as_str)
            else {
                continue;
            };
            let result = self.send("Runtime.callFunctionOn", serde_json::json!({
                "objectId": object_id,
                "functionDeclaration": "function(){let e=this,p=[];while(e&&e.nodeType===1){let n=e.tagName.toLowerCase(),i=1;for(let s=e;s=s.previousElementSibling;)if(s.tagName===e.tagName)i++;p.unshift(n+':nth-of-type('+i+')');e=e.parentElement}let s=p.join(' > ');return document.querySelectorAll(s).length===1&&document.querySelector(s)===this?s:null}",
                "returnByValue": true
            })).await?;
            if let Some(selector) = result
                .pointer("/result/value")
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.is_empty())
            {
                targets.push(StateReplayTarget {
                    selector: selector.to_owned(),
                    role: node_role.map(str::to_owned),
                    name: node_name.map(str::to_owned),
                });
            }
        }
        Ok(targets)
    }

    async fn apply_viewport(&mut self, viewport: Option<(u32, u32)>) -> Result<(), ObscuraError> {
        if let Some((width, height)) = viewport {
            self.send(
                "Emulation.setDeviceMetricsOverride",
                serde_json::json!({"width": width, "height": height, "deviceScaleFactor": 1, "mobile": false}),
            )
            .await?;
        }
        Ok(())
    }

    /// Un sélecteur invalide (cible axe dans un iframe ou un shadow root,
    /// jointe par ` | `) compte zéro : la cible n'est alors pas retrouvée.
    async fn count_matches(&mut self, selector: &str) -> Result<usize, ObscuraError> {
        let literal =
            serde_json::to_string(selector).map_err(|e| ObscuraError::Json(e.to_string()))?;
        let result = self
            .send(
                "Runtime.evaluate",
                serde_json::json!({
                    "expression": format!("(() => {{ try {{ return document.querySelectorAll({literal}).length; }} catch (_) {{ return 0; }} }})()"),
                    "returnByValue": true,
                }),
            )
            .await?;
        result
            .pointer("/result/value")
            // Obscura renvoie les nombres en flottant (`0.0`).
            .and_then(serde_json::Value::as_f64)
            .map(|count| count as usize)
            .ok_or_else(|| ObscuraError::Evaluation("target count was not returned".into()))
    }

    pub(crate) async fn connect(
        bridge: &'a crate::ObscuraBridge,
    ) -> Result<ObscuraGuidedExecutor<'a>, ObscuraError> {
        Self::connect_with_eaa_probes(bridge, false).await
    }

    pub(crate) async fn connect_with_eaa_probes(
        bridge: &'a crate::ObscuraBridge,
        eaa_probes: bool,
    ) -> Result<ObscuraGuidedExecutor<'a>, ObscuraError> {
        let ws_url = bridge
            .get_browser_ws_url()
            .await
            .map_err(crate::ObscuraBridge::classify_error)?;
        let (mut ws, _) = tokio::time::timeout(
            CDP_COMMAND_TIMEOUT,
            tokio_tungstenite::connect_async(ws_url),
        )
        .await
        .map_err(|_| ObscuraError::Timeout("CDP WebSocket handshake timed out".into()))?
        .map_err(|error| ObscuraError::CdpTransport(error.to_string()))?;
        let target = crate::ObscuraBridge::cdp_send(
            &mut ws,
            "Target.createTarget",
            serde_json::json!({"url": "about:blank"}),
        )
        .await
        .map_err(crate::ObscuraBridge::classify_error)?;
        let target_id = target
            .get("targetId")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ObscuraError::CdpTransport("guided target id is missing".into()))?
            .to_owned();
        let session = crate::ObscuraBridge::cdp_send(
            &mut ws,
            "Target.attachToTarget",
            serde_json::json!({"targetId": target_id, "flatten": true}),
        )
        .await;
        let session_id = match session {
            Ok(value) => value
                .get("sessionId")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| ObscuraError::CdpTransport("guided session id is missing".into()))?,
            Err(error) => {
                let _ = crate::ObscuraBridge::cdp_send(
                    &mut ws,
                    "Target.closeTarget",
                    serde_json::json!({"targetId": target_id}),
                )
                .await;
                return Err(crate::ObscuraBridge::classify_error(error));
            }
        };
        Ok(Self {
            bridge,
            ws,
            target_id,
            session_id,
            current_url: None,
            accessibility_refs: HashMap::new(),
            eaa_probes,
            auth_origins: Vec::new(),
            auth_headers: HashMap::new(),
        })
    }

    pub(crate) async fn close(&mut self) -> Result<(), ObscuraError> {
        crate::ObscuraBridge::cleanup_target(&mut self.ws, &self.session_id, &self.target_id)
            .await
            .map_err(crate::ObscuraBridge::classify_error)
    }

    async fn send(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, ObscuraError> {
        if self.auth_headers.is_empty() {
            return tokio::time::timeout(
                CDP_COMMAND_TIMEOUT,
                crate::ObscuraBridge::cdp_send_session(
                    &mut self.ws,
                    &self.session_id,
                    method,
                    params,
                ),
            )
            .await
            .map_err(|_| ObscuraError::Timeout(format!("CDP command {method} timed out")))?
            .map_err(crate::ObscuraBridge::classify_error);
        }
        let id =
            crate::ObscuraBridge::cdp_issue(&mut self.ws, method, params, Some(&self.session_id))
                .await
                .map_err(crate::ObscuraBridge::classify_error)?;
        let deadline = tokio::time::Instant::now() + CDP_COMMAND_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(ObscuraError::Timeout(format!(
                    "CDP command {method} timed out"
                )));
            }
            let frame = tokio::time::timeout(remaining, self.ws.next())
                .await
                .map_err(|_| ObscuraError::Timeout(format!("CDP command {method} timed out")))?
                .ok_or_else(|| ObscuraError::CdpTransport("CDP WebSocket stream ended".into()))?
                .map_err(|error| ObscuraError::CdpTransport(error.to_string()))?;
            let Message::Text(text) = frame else { continue };
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            if value["method"] == "Fetch.requestPaused"
                && value["sessionId"].as_str() == Some(self.session_id.as_str())
            {
                let request_id = value["params"]["requestId"].as_str().unwrap_or_default();
                let url = value["params"]["request"]["url"]
                    .as_str()
                    .unwrap_or_default();
                let mut headers = value["params"]["request"]["headers"]
                    .as_object()
                    .map(|headers| {
                        headers
                            .iter()
                            .map(|(name, value)| serde_json::json!({"name": name, "value": value}))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if self
                    .auth_origins
                    .iter()
                    .any(|origin| same_origin(url, origin))
                {
                    for (name, value) in &self.auth_headers {
                        headers.retain(|header| {
                            !header["name"]
                                .as_str()
                                .is_some_and(|existing| existing.eq_ignore_ascii_case(name))
                        });
                        headers.push(serde_json::json!({"name": name, "value": value}));
                    }
                }
                let continue_id = crate::ObscuraBridge::cdp_issue(
                    &mut self.ws,
                    "Fetch.continueRequest",
                    serde_json::json!({"requestId": request_id, "headers": headers}),
                    Some(&self.session_id),
                )
                .await
                .map_err(crate::ObscuraBridge::classify_error)?;
                let _ = continue_id;
                continue;
            }
            if value["id"].as_u64() == Some(id) {
                if let Some(error) = value.get("error") {
                    return Err(crate::ObscuraBridge::classify_error(format!(
                        "CDP error: {error}"
                    )));
                }
                return Ok(value
                    .get("result")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null));
            }
        }
    }

    async fn run_axe_evidence(&mut self) -> Result<String, String> {
        tokio::time::timeout(CDP_COMMAND_TIMEOUT, async {
            let source = self.bridge.fetch_axe_source();
            crate::ObscuraBridge::wait_for_load(
                &mut self.ws,
                &self.session_id,
                CDP_COMMAND_TIMEOUT,
            )
            .await?;
            let injected = crate::ObscuraBridge::cdp_send_session(
                &mut self.ws,
                &self.session_id,
                "Runtime.evaluate",
                serde_json::json!({"expression": format!("(function() {{ {source} }})()")}),
            )
            .await?;
            if injected.get("exceptionDetails").is_some() {
                return Err("axe-core injection threw an exception".to_owned());
            }
            let result = crate::ObscuraBridge::cdp_send_session(
                &mut self.ws,
                &self.session_id,
                "Runtime.evaluate",
                serde_json::json!({
                    "expression": "axe.run()",
                    "awaitPromise": true,
                    "returnByValue": true,
                }),
            )
            .await?;
            crate::ObscuraBridge::validate_axe_result(&result)
        })
        .await
        .map_err(|_| "axe-core timed out".to_owned())?
    }

    async fn visible_label_candidates(&mut self) -> Result<Vec<serde_json::Value>, ObscuraError> {
        let result = self
            .send(
                "Runtime.evaluate",
                serde_json::json!({
                    "expression": VISIBLE_LABEL_CANDIDATES_JS,
                    "returnByValue": true,
                }),
            )
            .await?;
        result
            .get("result")
            .and_then(|result| result.get("value"))
            .and_then(serde_json::Value::as_array)
            .cloned()
            .ok_or_else(|| {
                ObscuraError::Evidence("CDP returned no visible-label candidate array".into())
            })
    }

    async fn observe_state(&mut self) -> Result<serde_json::Value, ObscuraError> {
        let result = self
            .send(
                "Runtime.evaluate",
                serde_json::json!({
                    "expression": "JSON.stringify({url: location.href, title: document.title, active_tag: document.activeElement && document.activeElement.tagName, values: Array.from(document.querySelectorAll('input,textarea,select')).map(e => ({name:e.name, id:e.id, value:e.value}))})",
                    "returnByValue": true
                }),
            )
            .await?;
        let value = result
            .get("result")
            .and_then(|value| value.get("value"))
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ObscuraError::Evaluation("browser state was not returned".into()))?;
        serde_json::from_str(value).map_err(|error| ObscuraError::Json(error.to_string()))
    }

    async fn active_element_signature(&mut self) -> Result<Option<String>, ObscuraError> {
        let result = self
            .send(
                "Runtime.evaluate",
                serde_json::json!({
                    "expression": "document.activeElement ? document.activeElement.outerHTML : null",
                    "returnByValue": true
                }),
            )
            .await?;
        Ok(result
            .get("result")
            .and_then(|value| value.get("value"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned))
    }

    async fn resolve_reference(&mut self, reference: &str) -> Result<String, ObscuraError> {
        let backend_node_id = reference
            .strip_prefix("ax:")
            .and_then(|value| value.parse::<u64>().ok())
            .or_else(|| self.accessibility_refs.get(reference).copied())
            .filter(|_| is_stable_accessibility_reference(reference))
            .ok_or_else(|| {
                ObscuraError::Evaluation(format!(
                    "missing element reference: {reference} (expected stable ax:<backendNodeId>)"
                ))
            })?;
        let result = self
            .send(
                "DOM.resolveNode",
                serde_json::json!({"backendNodeId": backend_node_id}),
            )
            .await?;
        result
            .get("object")
            .and_then(|object| object.get("objectId"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| {
                ObscuraError::Evaluation(format!("missing element reference: {reference}"))
            })
    }

    async fn click_or_fill(
        &mut self,
        reference: &str,
        value: Option<&str>,
    ) -> Result<(), ObscuraError> {
        let object_id = self.resolve_reference(reference).await?;
        let function = if value.is_some() {
            format!(
                "function(value) {{ const el = this; if ({}) return {}; this.focus(); this.value = value; this.dispatchEvent(new Event('input', {{bubbles:true}})); this.dispatchEvent(new Event('change', {{bubbles:true}})); return true; }}",
                crate::IS_FILE_INPUT_JS,
                serde_json::Value::from(crate::FILE_UPLOAD_REFUSED)
            )
        } else {
            "function() { this.click(); return true; }".to_owned()
        };
        let mut params = serde_json::json!({
            "objectId": object_id,
            "functionDeclaration": function,
            "returnByValue": true
        });
        if let Some(value) = value {
            params["arguments"] = serde_json::json!([{"value": value}]);
        }
        let response = self.send("Runtime.callFunctionOn", params).await?;
        if response.get("exceptionDetails").is_some() {
            return Err(ObscuraError::Evaluation(format!(
                "failed to operate on element reference: {reference}"
            )));
        }
        if crate::is_file_upload_refused(&response) {
            return Err(ObscuraError::Evaluation(crate::file_upload_refused(
                &format!("element reference {reference}"),
            )));
        }
        Ok(())
    }
}

impl GuidedExecutor for ObscuraGuidedExecutor<'_> {
    async fn execute(&mut self, action: &GuidedAction) -> Result<GuidedObservation, ObscuraError> {
        if !matches!(action, GuidedAction::Navigate { .. }) && self.current_url.is_none() {
            return Err(ObscuraError::Navigation(
                "guided test has no current URL".into(),
            ));
        }
        match action {
            GuidedAction::Navigate { url } => {
                let authorized_url = url::Url::parse(url);
                let result = self
                    .send("Page.navigate", serde_json::json!({"url": url}))
                    .await?;
                if result.get("errorText").is_some() {
                    return Err(ObscuraError::Navigation(result["errorText"].to_string()));
                }
                crate::ObscuraBridge::wait_for_load(
                    &mut self.ws,
                    &self.session_id,
                    std::time::Duration::from_secs(30),
                )
                .await
                .map_err(crate::ObscuraBridge::classify_error)?;
                let final_url = self
                    .send("Page.getFrameTree", serde_json::json!({}))
                    .await?
                    .pointer("/frameTree/frame/url")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
                self.current_url = final_url.clone();
                if self.current_url.is_none() {
                    return Err(ObscuraError::Navigation(
                        "browser did not report its final URL".into(),
                    ));
                }
                let final_url_in_scope = authorized_url
                    .as_ref()
                    .ok()
                    .zip(final_url.as_deref())
                    .is_some_and(|(authorized, observed)| {
                        same_navigation_url(authorized.as_str(), observed)
                    });
                if self.eaa_probes && !final_url_in_scope {
                    return Err(ObscuraError::Navigation(
                        "EAA journey redirect left the exact authorized URL".into(),
                    ));
                }
                if self.eaa_probes {
                    let observed = final_url.as_deref().ok_or_else(|| {
                        ObscuraError::Navigation("browser did not report its final URL".into())
                    })?;
                    let observed_url = url::Url::parse(observed)
                        .map_err(|error| ObscuraError::Navigation(error.to_string()))?;
                    let digest = |value: &str| format!("{:x}", Sha256::digest(value.as_bytes()));
                    let provenance = serde_json::json!({
                        "origin": observed_url.origin().ascii_serialization(),
                        "url_sha256": digest(observed),
                        "path_sha256": digest(observed_url.path()),
                        "query_sha256": observed_url.query().map(digest),
                        "fragment_sha256": observed_url.fragment().map(digest),
                    });
                    let bytes = serde_json::to_vec(&provenance)
                        .map_err(|error| ObscuraError::Json(error.to_string()))?;
                    Ok(GuidedObservation {
                        evidence: vec![EvidenceArtifact::new("page-url", bytes)],
                        ..Default::default()
                    })
                } else {
                    Ok(GuidedObservation::default())
                }
            }
            GuidedAction::AccessibilityTree => {
                self.send("Accessibility.enable", serde_json::json!({}))
                    .await?;
                let value = self
                    .send("Accessibility.getFullAXTree", serde_json::json!({}))
                    .await?;
                let refs = value
                    .get("nodes")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|node| {
                        let backend_id = node.get("backendDOMNodeId")?.as_u64()?;
                        let role = node.get("role")?.get("value")?.as_str()?;
                        let name = node.get("name")?.get("value")?.as_str()?;
                        if !role.is_empty() && !name.is_empty() {
                            self.accessibility_refs
                                .insert(format!("ax-role={role};name={name}"), backend_id);
                        }
                        Some(format!("ax:{backend_id}"))
                    });
                let tree_refs = refs.collect::<Vec<_>>();
                let evidence = serde_json::to_vec(&value)
                    .map_err(|error| ObscuraError::Json(error.to_string()))?;
                let mut notes = Vec::new();
                let axe_evidence = if self.eaa_probes {
                    match self.run_axe_evidence().await {
                        Ok(result) => {
                            let violation_count =
                                serde_json::from_str::<serde_json::Value>(&result)
                                    .ok()
                                    .and_then(|value| {
                                        value.get("violations")?.as_array().map(Vec::len)
                                    });
                            notes.push(violation_count.map_or_else(
                            || "Résultat axe-core joint; interprétation EAA à revue.".to_owned(),
                            |count| {
                                format!(
                                    "Axe-core a signalé {count} violation(s); leur portée EAA reste à interpréter."
                                )
                            },
                        ));
                            vec![EvidenceArtifact::new("axe", result.into_bytes())]
                        }
                        Err(error) => {
                            notes.push(format!("Échec de la sonde axe-core : {error}"));
                            Vec::new()
                        }
                    }
                } else {
                    Vec::new()
                };
                let label_evidence = if self.eaa_probes {
                    match self.visible_label_candidates().await {
                        Ok(candidates) if !candidates.is_empty() => {
                            let count = candidates.len();
                            match serde_json::to_vec(&candidates) {
                                Ok(bytes) => {
                                    notes.push(format!(
                                        "{count} divergence(s) candidate(s) entre libellés visibles et aria-label; revue humaine requise."
                                    ));
                                    vec![EvidenceArtifact::new("label-review", bytes)]
                                }
                                Err(error) => {
                                    notes.push(format!(
                                    "Sérialisation des candidats de libellé impossible : {error}"
                                ));
                                    Vec::new()
                                }
                            }
                        }
                        Ok(_) => Vec::new(),
                        Err(error) => {
                            notes.push(format!(
                                "Collecte des candidats de libellé incomplète : {error}"
                            ));
                            Vec::new()
                        }
                    }
                } else {
                    Vec::new()
                };
                let mut evidence = vec![EvidenceArtifact::new("tree", evidence)];
                evidence.extend(axe_evidence);
                evidence.extend(label_evidence);
                Ok(GuidedObservation {
                    tree_refs,
                    evidence,
                    notes,
                    manual_review_required: self.eaa_probes,
                    ..Default::default()
                })
            }
            GuidedAction::PressKey { key } => {
                let before = self.active_element_signature().await?;
                self.send(
                    "Input.dispatchKeyEvent",
                    serde_json::json!({"type":"keyDown", "key":key}),
                )
                .await?;
                self.send(
                    "Input.dispatchKeyEvent",
                    serde_json::json!({"type":"keyUp", "key":key}),
                )
                .await?;
                let after = self.active_element_signature().await?;
                if key == "Tab" && before.is_some() && before == after {
                    return Err(ObscuraError::Evaluation("keyboard trap detected".into()));
                }
                Ok(GuidedObservation::default())
            }
            GuidedAction::ClickRef { reference } => {
                self.click_or_fill(reference, None).await?;
                Ok(GuidedObservation::default())
            }
            GuidedAction::FillRef { reference, value } => {
                self.click_or_fill(reference, Some(value)).await?;
                Ok(GuidedObservation::default())
            }
            GuidedAction::Screenshot => {
                let value = self
                    .send(
                        "Page.captureScreenshot",
                        serde_json::json!({"format":"png"}),
                    )
                    .await?;
                let encoded = value
                    .get("data")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| {
                        ObscuraError::Evidence("CDP returned no screenshot data".into())
                    })?;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .map_err(|error| ObscuraError::Evidence(error.to_string()))?;
                if !bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]) {
                    return Err(ObscuraError::Evidence(
                        "CDP screenshot was not PNG data".into(),
                    ));
                }
                Ok(GuidedObservation {
                    evidence: vec![EvidenceArtifact::new("screenshot", bytes)],
                    ..Default::default()
                })
            }
            GuidedAction::AssertState { .. } => Ok(GuidedObservation {
                state: Some(self.observe_state().await?),
                ..Default::default()
            }),
        }
    }
}

fn same_navigation_url(expected: &str, observed: &str) -> bool {
    url::Url::parse(expected)
        .ok()
        .zip(url::Url::parse(observed).ok())
        .is_some_and(|(expected, observed)| {
            if expected.scheme() == "file" || observed.scheme() == "file" {
                expected.scheme() == "file"
                    && observed.scheme() == "file"
                    && expected.path() == observed.path()
                    && expected.query() == observed.query()
                    && expected.fragment() == observed.fragment()
            } else {
                matches!(expected.scheme(), "http" | "https") && expected == observed
            }
        })
}

#[cfg(test)]
mod navigation_scope_tests {
    use super::same_navigation_url;

    #[test]
    fn navigation_scope_includes_query_and_fragment() {
        assert!(same_navigation_url(
            "https://example.test/product?id=42#details",
            "https://example.test/product?id=42#details"
        ));
        assert!(!same_navigation_url(
            "https://example.test/product?id=42#details",
            "https://example.test/product?id=99#details"
        ));
        assert!(!same_navigation_url(
            "https://example.test/product?id=42#details",
            "https://example.test/product?id=42#reviews"
        ));
        assert!(same_navigation_url(
            "file:///tmp/eaa-fixture.html",
            "file:///tmp/eaa-fixture.html"
        ));
        assert!(!same_navigation_url(
            "file:///tmp/eaa-fixture.html",
            "file:///tmp/other-fixture.html"
        ));
        assert!(!same_navigation_url(
            "ftp://example.test/product",
            "ftp://example.test/product"
        ));
    }
}

#[cfg(test)]
mod secret_trace_tests {
    use super::*;

    struct Noop;

    impl GuidedExecutor for Noop {
        async fn execute(&mut self, _: &GuidedAction) -> Result<GuidedObservation, ObscuraError> {
            Ok(GuidedObservation::default())
        }
    }

    #[tokio::test]
    async fn filled_values_never_appear_in_the_serialized_trace() {
        let test = GuidedTest {
            id: "secret-replay".into(),
            version: 1,
            preconditions: Vec::new(),
            steps: vec![
                GuidedStep::FillRef {
                    reference: "ax-role=textbox;name=Password".into(),
                    value: "sensitive-value".into(),
                },
                GuidedStep::AccessibilityTree,
            ],
            criterion_mapping: Vec::new(),
            evidence_requirements: Vec::new(),
        };
        let result = test.run(&mut Noop, None).await.expect("guided test");
        let serialized = serde_json::to_string(&result).expect("serialize result");
        assert!(!serialized.contains("sensitive-value"));
        assert!(serialized.contains("[REDACTED]"));
    }

    #[test]
    fn authentication_headers_are_scoped_to_the_reference_origin() {
        assert!(same_origin(
            "https://example.test/next",
            "https://example.test"
        ));
        assert!(!same_origin(
            "https://third-party.test/pixel",
            "https://example.test"
        ));
        assert!(!same_origin(
            "http://example.test/next",
            "https://example.test"
        ));
    }
}
