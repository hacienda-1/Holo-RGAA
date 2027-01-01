use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Version of the native Android/iOS observation contract.
pub const NATIVE_MOBILE_OBSERVATION_SCHEMA_VERSION: u16 = 1;

/// Platform whose system accessibility surface was observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NativeMobilePlatform {
    Android,
    Ios,
}

/// Collection status; `Collected` is reserved for a verified real-device collector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NativeMobileSupport {
    Unsupported,
    RequiresReview,
    Collected,
}

/// Journey state represented by a native observation fixture or collector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NativeJourneyState {
    Startup,
    Navigation,
    Forms,
    Errors,
    AuthenticatedTest,
    Security,
    SimulatedPayment,
}

/// Capability advertised by a platform adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NativeMobileCapability {
    pub platform: NativeMobilePlatform,
    pub support: NativeMobileSupport,
    pub collector: Option<String>,
    pub real_device_collection: bool,
    pub reason: String,
}

/// Inputs to a native collection request. Authenticated journeys must identify an explicit
/// mandate and use synthetic data; this contract never carries credentials or account data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NativeMobileCollectionRequest {
    pub platform: NativeMobilePlatform,
    pub app_id: String,
    pub app_version: String,
    pub os_version: String,
    pub locale: String,
    pub assistive_configuration: Vec<String>,
    pub journey_id: String,
    pub journey_state: NativeJourneyState,
    pub authenticated: bool,
    pub mandate_id: Option<String>,
    pub synthetic_data: bool,
}

/// One native accessibility element observed on a screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NativeMobileElement {
    pub id: String,
    pub role: String,
    pub name: Option<String>,
    pub states: Vec<String>,
}

/// A user action observed or replayed against a native element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NativeMobileAction {
    pub kind: String,
    pub target_id: Option<String>,
    pub outcome: Option<String>,
}

/// Accessibility tree availability for a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NativeAccessibilityTreeStatus {
    Present,
    Absent,
}

/// A native screen snapshot with focus order and available actions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NativeMobileScreen {
    pub id: String,
    pub title: Option<String>,
    pub accessibility_tree: NativeAccessibilityTreeStatus,
    pub elements: Vec<NativeMobileElement>,
    pub focus_order: Vec<String>,
    pub actions: Vec<NativeMobileAction>,
    pub evidence: Vec<NativeEvidenceRef>,
}

/// A screen change or user interaction event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NativeMobileEvent {
    pub sequence: u32,
    pub kind: String,
    pub screen_id: String,
    pub action: Option<NativeMobileAction>,
    pub evidence: Vec<NativeEvidenceRef>,
}

/// A local evidence artifact. The artifact ID is a store filename, never an arbitrary path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NativeEvidenceRef {
    pub kind: String,
    pub sha256: String,
    pub artifact_id: String,
}

impl NativeEvidenceRef {
    /// Return the compact reference accepted by the local evidence store.
    #[must_use]
    pub fn hashed_reference(&self) -> String {
        format!("{}:{}", self.sha256, self.artifact_id)
    }
}

/// Normalized native observation shared by Android and iOS adapters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NativeMobileObservation {
    pub schema_version: u16,
    pub capability: NativeMobileCapability,
    pub support: NativeMobileSupport,
    pub platform: NativeMobilePlatform,
    pub app_id: String,
    pub app_version: String,
    pub os_version: String,
    pub locale: String,
    pub assistive_configuration: Vec<String>,
    pub journey_id: String,
    pub journey_state: NativeJourneyState,
    pub screens: Vec<NativeMobileScreen>,
    pub events: Vec<NativeMobileEvent>,
    pub evidence: Vec<NativeEvidenceRef>,
    /// Profile requirements linked by the adapter; absent in pre-linking payloads.
    #[serde(default)]
    pub requirement_ids: Vec<String>,
    pub mapping_references: Vec<String>,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NativeMobileObservationError {
    #[error("native mobile observation uses unsupported schema version {0}")]
    UnsupportedSchemaVersion(u16),
    #[error("native mobile observation has no real-device collector")]
    CollectorUnavailable,
    #[error("authenticated native journey requires an explicit mandate")]
    MandateRequired,
    #[error("authenticated native journey requires synthetic data")]
    SyntheticDataRequired,
    #[error("native mobile observation has duplicate screen or element id {0}")]
    DuplicateId(String),
    #[error("native mobile observation references unknown screen or element id {0}")]
    UnknownId(String),
    #[error("native mobile observation contains an invalid local evidence reference")]
    InvalidEvidence,
}

/// Stateless adapter seam for native platform collection.
pub struct NativeMobileAdapter;

impl NativeMobileAdapter {
    /// Return the capability without pretending that a browser can collect native UI.
    pub fn capability(platform: NativeMobilePlatform) -> NativeMobileCapability {
        NativeMobileCapability {
            platform,
            support: NativeMobileSupport::RequiresReview,
            collector: None,
            real_device_collection: false,
            reason: "no Android/iOS real-device collector is configured".into(),
        }
    }

    /// Return both native capabilities. Chromium viewport emulation is intentionally absent.
    pub fn capabilities() -> [NativeMobileCapability; 2] {
        [
            Self::capability(NativeMobilePlatform::Android),
            Self::capability(NativeMobilePlatform::Ios),
        ]
    }

    /// Produce an explicit review-required observation until a real-device collector is available.
    pub fn collect(
        request: &NativeMobileCollectionRequest,
    ) -> Result<NativeMobileObservation, NativeMobileObservationError> {
        if request.authenticated && request.mandate_id.as_deref().is_none_or(str::is_empty) {
            return Err(NativeMobileObservationError::MandateRequired);
        }
        if request.authenticated && !request.synthetic_data {
            return Err(NativeMobileObservationError::SyntheticDataRequired);
        }

        let capability = Self::capability(request.platform);
        Ok(NativeMobileObservation {
            schema_version: NATIVE_MOBILE_OBSERVATION_SCHEMA_VERSION,
            capability,
            support: NativeMobileSupport::RequiresReview,
            platform: request.platform,
            app_id: request.app_id.clone(),
            app_version: request.app_version.clone(),
            os_version: request.os_version.clone(),
            locale: request.locale.clone(),
            assistive_configuration: request.assistive_configuration.clone(),
            journey_id: request.journey_id.clone(),
            journey_state: request.journey_state,
            screens: Vec::new(),
            events: Vec::new(),
            evidence: Vec::new(),
            requirement_ids: Vec::new(),
            mapping_references: Vec::new(),
            limitations: vec![
                "native UI was not collected; browser and Chromium mobile viewport evidence is not native evidence".into(),
            ],
        })
    }
}

impl NativeMobileObservation {
    /// Iterate over every evidence reference attached to the observation.
    pub fn evidence_refs(&self) -> impl Iterator<Item = &NativeEvidenceRef> {
        self.evidence
            .iter()
            .chain(
                self.screens
                    .iter()
                    .flat_map(|screen| screen.evidence.iter()),
            )
            .chain(self.events.iter().flat_map(|event| event.evidence.iter()))
    }

    /// Validate IDs, focus references, local evidence names, and collection claims.
    pub fn validate(&self) -> Result<(), NativeMobileObservationError> {
        if self.schema_version != NATIVE_MOBILE_OBSERVATION_SCHEMA_VERSION {
            return Err(NativeMobileObservationError::UnsupportedSchemaVersion(
                self.schema_version,
            ));
        }
        if self.support == NativeMobileSupport::Collected
            && (!self.capability.real_device_collection || self.capability.collector.is_none())
        {
            return Err(NativeMobileObservationError::CollectorUnavailable);
        }
        for evidence in self.evidence_refs() {
            let Some(digest) = evidence.sha256.strip_prefix("sha256:") else {
                return Err(NativeMobileObservationError::InvalidEvidence);
            };
            let valid_artifact = [".bin", ".json", ".png"]
                .iter()
                .any(|suffix| evidence.artifact_id == format!("{digest}{suffix}"));
            if digest.len() != 64
                || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
                || !valid_artifact
                || evidence.artifact_id.contains('/')
                || evidence.artifact_id.contains('\\')
            {
                return Err(NativeMobileObservationError::InvalidEvidence);
            }
        }

        let mut screen_ids = BTreeSet::new();
        for screen in &self.screens {
            if !screen_ids.insert(screen.id.as_str()) {
                return Err(NativeMobileObservationError::DuplicateId(screen.id.clone()));
            }
            let mut element_ids = BTreeSet::new();
            for element in &screen.elements {
                if !element_ids.insert(element.id.as_str()) {
                    return Err(NativeMobileObservationError::DuplicateId(
                        element.id.clone(),
                    ));
                }
            }
            for focus_id in &screen.focus_order {
                if !element_ids.contains(focus_id.as_str()) {
                    return Err(NativeMobileObservationError::UnknownId(focus_id.clone()));
                }
            }
            for action in &screen.actions {
                if let Some(target_id) = &action.target_id {
                    if !element_ids.contains(target_id.as_str()) {
                        return Err(NativeMobileObservationError::UnknownId(target_id.clone()));
                    }
                }
            }
        }
        for event in &self.events {
            if !screen_ids.contains(event.screen_id.as_str()) {
                return Err(NativeMobileObservationError::UnknownId(
                    event.screen_id.clone(),
                ));
            }
            if let Some(action) = &event.action {
                if let Some(target_id) = &action.target_id {
                    let known = self.screens.iter().any(|screen| {
                        screen
                            .elements
                            .iter()
                            .any(|element| element.id == *target_id)
                    });
                    if !known {
                        return Err(NativeMobileObservationError::UnknownId(target_id.clone()));
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(authenticated: bool) -> NativeMobileCollectionRequest {
        NativeMobileCollectionRequest {
            platform: NativeMobilePlatform::Android,
            app_id: "com.example.shop".into(),
            app_version: "1.2.3-test".into(),
            os_version: "14".into(),
            locale: "fr-FR".into(),
            assistive_configuration: vec!["talkback:enabled".into()],
            journey_id: "startup".into(),
            journey_state: NativeJourneyState::Startup,
            authenticated,
            mandate_id: authenticated.then(|| "mandate-test".into()),
            synthetic_data: authenticated,
        }
    }

    #[test]
    fn both_platforms_require_review_without_real_device_collectors() {
        let capabilities = NativeMobileAdapter::capabilities();
        assert_eq!(capabilities[0].support, NativeMobileSupport::RequiresReview);
        assert_eq!(capabilities[1].support, NativeMobileSupport::RequiresReview);
        assert!(capabilities.iter().all(|capability| {
            !capability.real_device_collection && capability.collector.is_none()
        }));
    }

    #[test]
    fn missing_collection_keeps_metadata_and_requires_review() {
        let observation =
            NativeMobileAdapter::collect(&request(false)).expect("review-required result");
        assert_eq!(observation.support, NativeMobileSupport::RequiresReview);
        assert_eq!(observation.locale, "fr-FR");
        assert!(observation.screens.is_empty());
        assert!(observation
            .limitations
            .iter()
            .any(|limitation| limitation.contains("Chromium mobile viewport")));
        observation
            .validate()
            .expect("unsupported observations validate");
    }

    #[test]
    fn authenticated_collection_requires_mandate_and_synthetic_data() {
        let mut missing_mandate = request(true);
        missing_mandate.mandate_id = None;
        assert_eq!(
            NativeMobileAdapter::collect(&missing_mandate),
            Err(NativeMobileObservationError::MandateRequired)
        );

        let mut real_data = request(true);
        real_data.synthetic_data = false;
        assert_eq!(
            NativeMobileAdapter::collect(&real_data),
            Err(NativeMobileObservationError::SyntheticDataRequired)
        );
    }
}
