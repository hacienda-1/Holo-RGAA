//! Adapter for the documented `mobile-agent` CLI JSON envelope.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use rgaa_core::{
    EaaProfile, NativeAccessibilityTreeStatus, NativeEvidenceRef, NativeJourneyState,
    NativeMobileAction, NativeMobileCollectionRequest, NativeMobileElement, NativeMobileEvent,
    NativeMobileObservation, NativeMobilePlatform, NativeMobileScreen, NativeMobileSupport,
};
use rgaa_obscura::{EvidenceArtifact, EvidenceStore};
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;

use crate::{
    eaa_dossier::{assemble_eaa_dossier, EaaDossierAssembly, EaaDossierContext},
    eaa_review_readiness::{EaaApplicabilityReview, EaaReviewReadinessError},
};

#[derive(Debug, Error)]
pub enum MobileAgentError {
    #[error("native mobile pilot only accepts public, unauthenticated startup/navigation/forms/errors journeys")]
    UnsafeJourney,
    #[error("mobile-agent command failed: {0}")]
    Command(String),
    #[error("mobile-agent returned an invalid JSON envelope: {0}")]
    Envelope(#[from] serde_json::Error),
    #[error("mobile-agent returned an unsuccessful response: {0}")]
    Rejected(String),
    #[error("mobile-agent response omitted {0}")]
    MissingField(&'static str),
    #[error("mobile-agent {command} target {actual:?} differs from open target {expected:?}")]
    TargetMismatch {
        command: &'static str,
        expected: String,
        actual: String,
    },
    #[error("mobile-agent screenshot could not be read: {0}")]
    Screenshot(#[from] std::io::Error),
    #[error("native mobile evidence write failed: {0}")]
    Evidence(#[from] rgaa_obscura::ObscuraError),
    #[error("native mobile dossier assembly failed: {0}")]
    Dossier(#[from] EaaReviewReadinessError),
}

#[derive(Deserialize)]
struct Envelope {
    success: bool,
    data: Option<Value>,
    error: Option<String>,
    warning: Option<String>,
}

/// Run the public, unauthenticated mobile-agent path and attach it to the EAA dossier.
///
/// The target must be a public or synthetic app in a logged-out state. This pilot only opens
/// that app, reads its accessibility snapshot and saves its current frame; it sends no input.
pub fn collect_mobile_agent_journey(
    profile: &EaaProfile,
    mut context: EaaDossierContext,
    service_review: Option<EaaApplicabilityReview>,
    request: &NativeMobileCollectionRequest,
    requirement_ids: &[String],
    evidence_store: &EvidenceStore,
    executable: impl AsRef<Path>,
) -> Result<EaaDossierAssembly, MobileAgentError> {
    if !is_safe_request(request) {
        return Err(MobileAgentError::UnsafeJourney);
    }

    let platform = match request.platform {
        NativeMobilePlatform::Android => "android",
        NativeMobilePlatform::Ios => "ios",
    };
    let open = run_json(
        executable.as_ref(),
        ["--platform", platform, "open", request.app_id.as_str()],
    )?;
    let target = response_target(&open, "open.data.target")?;
    let snapshot = run_json(
        executable.as_ref(),
        ["--device", target.as_str(), "snapshot", "-i"],
    )?;

    let screenshot_path = std::env::temp_dir().join(format!(
        "eaa-mobile-agent-{}-{}.jpg",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let screenshot_response = run_json(
        executable.as_ref(),
        [
            "--device",
            target.as_str(),
            "screenshot",
            screenshot_path.to_string_lossy().as_ref(),
        ],
    );
    let screenshot = screenshot_response.and_then(|response| {
        fs::read(&screenshot_path)
            .map(|capture| (response, capture))
            .map_err(MobileAgentError::from)
    });
    let _ = fs::remove_file(&screenshot_path);
    let (screenshot_response, capture) = screenshot?;

    let version = Command::new(executable.as_ref())
        .arg("--version")
        .output()
        .map_err(|error| MobileAgentError::Command(error.to_string()))?;
    if !version.status.success() {
        return Err(MobileAgentError::Command(
            String::from_utf8_lossy(&version.stderr).into_owned(),
        ));
    }
    let cli_version = String::from_utf8_lossy(&version.stdout).trim().to_owned();
    let observation = normalize_fixture(
        request,
        requirement_ids,
        MobileAgentEvidenceInput {
            target: &target,
            open: &open,
            snapshot: &snapshot,
            screenshot_response: &screenshot_response,
            capture: &capture,
            cli_version: &cli_version,
            fixture: false,
        },
        evidence_store,
    )?;
    rgaa_obscura::verify_native_mobile_observation(&observation, evidence_store)?;
    context.native_mobile_observations.push(observation);

    Ok(assemble_eaa_dossier(
        profile,
        context,
        service_review,
        std::iter::empty(),
    )?)
}

fn is_safe_request(request: &NativeMobileCollectionRequest) -> bool {
    !request.authenticated
        && request.synthetic_data
        && !request.app_id.trim().is_empty()
        && matches!(
            request.journey_state,
            NativeJourneyState::Startup
                | NativeJourneyState::Navigation
                | NativeJourneyState::Forms
                | NativeJourneyState::Errors
        )
}

fn run_json<const N: usize>(
    executable: &Path,
    args: [&str; N],
) -> Result<Vec<u8>, MobileAgentError> {
    let output = Command::new(executable)
        .args(args)
        .env("MOBILE_AGENT_JSON", "1")
        .output()
        .map_err(|error| MobileAgentError::Command(error.to_string()))?;
    if !output.status.success() {
        return Err(MobileAgentError::Command(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    validate_envelope(&output.stdout)?;
    Ok(output.stdout)
}

fn validate_envelope(bytes: &[u8]) -> Result<Envelope, MobileAgentError> {
    let envelope: Envelope = serde_json::from_slice(bytes)?;
    if !envelope.success {
        return Err(MobileAgentError::Rejected(
            envelope.error.unwrap_or_else(|| "unspecified error".into()),
        ));
    }
    Ok(envelope)
}

pub(crate) struct MobileAgentEvidenceInput<'a> {
    pub(crate) target: &'a str,
    pub(crate) open: &'a [u8],
    pub(crate) snapshot: &'a [u8],
    pub(crate) screenshot_response: &'a [u8],
    pub(crate) capture: &'a [u8],
    pub(crate) cli_version: &'a str,
    pub(crate) fixture: bool,
}

pub(crate) fn normalize_fixture(
    request: &NativeMobileCollectionRequest,
    requirement_ids: &[String],
    input: MobileAgentEvidenceInput<'_>,
    store: &EvidenceStore,
) -> Result<NativeMobileObservation, MobileAgentError> {
    if !is_safe_request(request) {
        return Err(MobileAgentError::UnsafeJourney);
    }
    let open_envelope = validate_envelope(input.open)?;
    let snapshot_envelope = validate_envelope(input.snapshot)?;
    let open_data = open_envelope
        .data
        .as_ref()
        .ok_or(MobileAgentError::MissingField("open.data"))?;
    let snapshot_data = snapshot_envelope
        .data
        .as_ref()
        .ok_or(MobileAgentError::MissingField("snapshot.data"))?;
    let target = response_target(input.open, "open.data.target")?;
    if target != input.target {
        return Err(MobileAgentError::TargetMismatch {
            command: "open",
            expected: input.target.to_owned(),
            actual: target.to_owned(),
        });
    }
    let snapshot_target = response_target(input.snapshot, "snapshot.data.target")?;
    if snapshot_target != input.target {
        return Err(MobileAgentError::TargetMismatch {
            command: "snapshot",
            expected: input.target.to_owned(),
            actual: snapshot_target.to_owned(),
        });
    }
    let screenshot_envelope = validate_envelope(input.screenshot_response)?;
    if let Some(screenshot_target) = screenshot_envelope
        .data
        .as_ref()
        .and_then(|data| data.get("target"))
        .and_then(Value::as_str)
    {
        if screenshot_target != input.target {
            return Err(MobileAgentError::TargetMismatch {
                command: "screenshot",
                expected: input.target.to_owned(),
                actual: screenshot_target.to_owned(),
            });
        }
    }
    snapshot_data
        .get("snapshot")
        .filter(|value| value.is_string())
        .ok_or(MobileAgentError::MissingField("snapshot.data.snapshot"))?;
    let refs = snapshot_data
        .get("refs")
        .and_then(Value::as_object)
        .ok_or(MobileAgentError::MissingField("snapshot.data.refs"))?;
    let elements = refs
        .iter()
        .map(|(id, value)| NativeMobileElement {
            id: id.clone(),
            role: value
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_owned(),
            name: value.get("name").and_then(Value::as_str).map(str::to_owned),
            states: Vec::new(),
        })
        .collect();

    let tree_ref = write_ref(store, "tree", input.snapshot.to_vec())?;
    let capture_ref = write_ref(store, "capture", input.capture.to_vec())?;
    let action_ref = write_ref(store, "mobile-action", input.open.to_vec())?;
    let screenshot_command_ref = write_ref(
        store,
        "mobile-screenshot-command",
        input.screenshot_response.to_vec(),
    )?;
    let mut limitations = Vec::new();
    append_review_limits("open", &open_envelope, Some(open_data), &mut limitations);
    append_review_limits(
        "snapshot",
        &snapshot_envelope,
        Some(snapshot_data),
        &mut limitations,
    );
    append_review_limits(
        "screenshot",
        &screenshot_envelope,
        screenshot_envelope.data.as_ref(),
        &mut limitations,
    );
    let provenance = serde_json::to_vec(&serde_json::json!({
        "collector": "mobile-agent CLI",
        "cli_version": input.cli_version,
        "target": input.target,
        "origin": snapshot_data.get("origin"),
        "open_response": open_data,
        "snapshot_response": snapshot_data,
        "screenshot_response": screenshot_envelope.data,
        "platform": request.platform,
        "journey_id": request.journey_id,
        "evidence_source": if input.fixture { "fixture" } else { "live" },
    }))?;
    let provenance_ref = write_ref(store, "provenance", provenance)?;
    let screen_id = "screen-1".to_owned();
    let origin = snapshot_data
        .get("origin")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let action = NativeMobileAction {
        kind: "open".into(),
        target_id: None,
        outcome: Some("mobile-agent reported success".into()),
    };

    let observation = NativeMobileObservation {
        schema_version: rgaa_core::NATIVE_MOBILE_OBSERVATION_SCHEMA_VERSION,
        capability: rgaa_core::NativeMobileCapability {
            platform: request.platform,
            support: NativeMobileSupport::RequiresReview,
            collector: Some("mobile-agent CLI".into()),
            real_device_collection: false,
            reason: "external mobile-agent evidence remains human-review only until device validation".into(),
        },
        support: NativeMobileSupport::RequiresReview,
        platform: request.platform,
        app_id: request.app_id.clone(),
        app_version: request.app_version.clone(),
        os_version: request.os_version.clone(),
        locale: request.locale.clone(),
        assistive_configuration: request.assistive_configuration.clone(),
        journey_id: request.journey_id.clone(),
        journey_state: request.journey_state,
        screens: vec![NativeMobileScreen {
            id: screen_id.clone(),
            title: origin,
            accessibility_tree: NativeAccessibilityTreeStatus::Present,
            elements,
            focus_order: Vec::new(),
            actions: vec![action.clone()],
            evidence: vec![tree_ref.clone(), capture_ref.clone()],
        }],
        events: vec![NativeMobileEvent {
            sequence: 1,
            kind: "open".into(),
            screen_id,
            action: Some(action),
            evidence: vec![action_ref, screenshot_command_ref, provenance_ref],
        }],
        evidence: vec![tree_ref, capture_ref],
        requirement_ids: requirement_ids.to_vec(),
        mapping_references: vec![format!("mobile-agent-cli:{}", input.cli_version)],
        limitations: [vec![
            "mobile-agent output is evidence only; a human must review the native journey".into(),
            "the pilot opens one public/synthetic screen and does not exercise multi-step workflows".into(),
            if input.fixture {
                "fixture output is not live device collection".into()
            } else {
                "live CLI output was not validated on physical hardware in this pilot".into()
            },
        ], limitations]
        .concat(),
    };
    observation.validate().map_err(|error| {
        MobileAgentError::Rejected(format!("normalized observation is invalid: {error}"))
    })?;
    Ok(observation)
}

fn response_target(bytes: &[u8], field: &'static str) -> Result<String, MobileAgentError> {
    let envelope = validate_envelope(bytes)?;
    envelope
        .data
        .as_ref()
        .and_then(|data| data.get("target"))
        .and_then(Value::as_str)
        .filter(|target| !target.is_empty())
        .map(str::to_owned)
        .ok_or(MobileAgentError::MissingField(field))
}

fn append_review_limits(
    command: &'static str,
    envelope: &Envelope,
    data: Option<&Value>,
    limitations: &mut Vec<String>,
) {
    if let Some(warning) = envelope
        .warning
        .as_deref()
        .filter(|warning| !warning.is_empty())
    {
        limitations.push(format!("mobile-agent {command} warning: {warning}"));
    }
    if let Some(data) = data {
        if data["verdict"]["degraded"] == Value::Bool(true) {
            limitations.push(format!(
                "mobile-agent {command} reported a degraded observation"
            ));
        }
        if data["settled"] == Value::Bool(false) {
            limitations.push(format!(
                "mobile-agent {command} reported an unsettled screen"
            ));
        }
    }
}

fn write_ref(
    store: &EvidenceStore,
    kind: &str,
    bytes: Vec<u8>,
) -> Result<NativeEvidenceRef, MobileAgentError> {
    let reference = store.write(EvidenceArtifact::new(kind, bytes))?;
    let artifact_id = PathBuf::from(reference.path)
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(MobileAgentError::MissingField("evidence artifact filename"))?
        .to_owned();
    Ok(NativeEvidenceRef {
        kind: reference.kind,
        sha256: reference.sha256,
        artifact_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> NativeMobileCollectionRequest {
        NativeMobileCollectionRequest {
            platform: NativeMobilePlatform::Android,
            app_id: "com.example.public-fixture".into(),
            app_version: "fixture".into(),
            os_version: "fixture".into(),
            locale: "fr-FR".into(),
            assistive_configuration: Vec::new(),
            journey_id: "public-startup".into(),
            journey_state: NativeJourneyState::Startup,
            authenticated: false,
            mandate_id: None,
            synthetic_data: true,
        }
    }

    #[test]
    fn only_public_synthetic_journeys_are_accepted() {
        let mut request = request();
        assert!(is_safe_request(&request));

        request.authenticated = true;
        assert!(!is_safe_request(&request));

        request.authenticated = false;
        request.journey_state = NativeJourneyState::SimulatedPayment;
        assert!(!is_safe_request(&request));

        request.journey_state = NativeJourneyState::Startup;
        request.synthetic_data = false;
        assert!(!is_safe_request(&request));
    }

    #[test]
    fn snapshot_and_screenshot_responses_must_match_the_open_target() {
        let request = request();
        let store_root = tempfile::tempdir().expect("temporary evidence directory");
        let store = EvidenceStore::new(store_root.path().join("evidence"));
        let open = br#"{"success":true,"data":{"target":"device-a"},"error":null}"#;
        let snapshot = br#"{"success":true,"data":{"target":"device-b","snapshot":"tree","refs":{}},"error":null}"#;
        let screenshot = br#"{"success":true,"data":{"target":"device-a"},"error":null}"#;
        let error = normalize_fixture(
            &request,
            &[],
            MobileAgentEvidenceInput {
                target: "device-a",
                open,
                snapshot,
                screenshot_response: screenshot,
                capture: b"fixture-capture",
                cli_version: "fixture",
                fixture: true,
            },
            &store,
        )
        .expect_err("snapshot from another target must be rejected");
        assert!(matches!(
            error,
            MobileAgentError::TargetMismatch {
                command: "snapshot",
                expected,
                actual,
            } if expected == "device-a" && actual == "device-b"
        ));

        let snapshot = br#"{"success":true,"data":{"target":"device-a","snapshot":"tree","refs":{}},"error":null}"#;
        let screenshot = br#"{"success":true,"data":{"target":"device-b"},"error":null}"#;
        let error = normalize_fixture(
            &request,
            &[],
            MobileAgentEvidenceInput {
                target: "device-a",
                open,
                snapshot,
                screenshot_response: screenshot,
                capture: b"fixture-capture",
                cli_version: "fixture",
                fixture: true,
            },
            &store,
        )
        .expect_err("screenshot from another target must be rejected");
        assert!(matches!(
            error,
            MobileAgentError::TargetMismatch {
                command: "screenshot",
                expected,
                actual,
            } if expected == "device-a" && actual == "device-b"
        ));
    }
}
