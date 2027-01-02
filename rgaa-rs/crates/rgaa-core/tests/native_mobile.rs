use rgaa_core::{
    NativeAccessibilityTreeStatus, NativeJourneyState, NativeMobileObservation, NativeMobileSupport,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct FixtureCase {
    name: String,
    observation: NativeMobileObservation,
}

#[test]
fn native_fixture_covers_required_journeys_and_validates_contract() {
    let fixtures: Vec<FixtureCase> =
        serde_json::from_str(include_str!("fixtures/native-mobile-journeys.json"))
            .expect("native mobile fixtures parse");

    let names: Vec<_> = fixtures
        .iter()
        .map(|fixture| fixture.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "startup",
            "navigation",
            "forms",
            "authenticated-test",
            "security",
            "simulated-payment-and-absent-tree",
            "errors"
        ]
    );
    let states: Vec<_> = fixtures
        .iter()
        .map(|fixture| fixture.observation.journey_state)
        .collect();
    assert!(states.contains(&NativeJourneyState::Startup));
    assert!(states.contains(&NativeJourneyState::Navigation));
    assert!(states.contains(&NativeJourneyState::Forms));
    assert!(states.contains(&NativeJourneyState::Errors));
    assert!(states.contains(&NativeJourneyState::AuthenticatedTest));
    assert!(states.contains(&NativeJourneyState::Security));
    assert!(states.contains(&NativeJourneyState::SimulatedPayment));

    for fixture in &fixtures {
        assert_eq!(
            fixture.observation.support,
            NativeMobileSupport::RequiresReview
        );
        fixture
            .observation
            .validate()
            .unwrap_or_else(|error| panic!("{}: {error}", fixture.name));
    }
}

#[test]
fn native_fixture_covers_screen_changes_roles_focus_actions_and_absent_tree() {
    let fixtures: Vec<FixtureCase> =
        serde_json::from_str(include_str!("fixtures/native-mobile-journeys.json"))
            .expect("native mobile fixtures parse");
    let navigation = &fixtures[1].observation;
    assert_eq!(navigation.screens.len(), 2);
    assert!(navigation
        .events
        .iter()
        .any(|event| event.kind == "screen_change"));

    let forms = &fixtures[2].observation;
    let email = &forms.screens[0].elements[0];
    assert_eq!(email.role, "textbox");
    assert_eq!(email.name.as_deref(), Some("Adresse électronique"));
    assert_eq!(forms.screens[0].focus_order, ["email", "submit"]);
    assert!(forms.screens[0]
        .actions
        .iter()
        .any(|action| action.kind == "activate"));

    let payment = &fixtures[5].observation;
    assert_eq!(
        payment.screens[0].accessibility_tree,
        NativeAccessibilityTreeStatus::Absent
    );
    assert!(payment
        .limitations
        .iter()
        .any(|limitation| limitation.contains("vendor SDK")));
}

#[test]
fn native_evidence_requires_prefixed_digest_and_store_filename() {
    let fixtures: Vec<FixtureCase> =
        serde_json::from_str(include_str!("fixtures/native-mobile-journeys.json"))
            .expect("native mobile fixtures parse");
    let mut observation = fixtures[0].observation.clone();
    observation.evidence[0].sha256 = "a".repeat(64);
    assert!(matches!(
        observation.validate(),
        Err(rgaa_core::NativeMobileObservationError::InvalidEvidence)
    ));

    let mut observation = fixtures[0].observation.clone();
    observation.evidence[0].artifact_id = format!("nested/{}", "a".repeat(64));
    assert!(matches!(
        observation.validate(),
        Err(rgaa_core::NativeMobileObservationError::InvalidEvidence)
    ));
}
