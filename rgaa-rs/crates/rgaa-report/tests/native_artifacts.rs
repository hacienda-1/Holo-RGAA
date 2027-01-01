use rgaa_report::EaaArtifactKind;

#[test]
fn native_and_web_artifact_kinds_remain_distinct_on_the_wire() {
    let kinds = [
        (EaaArtifactKind::NativeApp, "native_app"),
        (EaaArtifactKind::Browser, "browser"),
        (EaaArtifactKind::WebView, "web_view"),
        (EaaArtifactKind::VendorSdk, "vendor_sdk"),
    ];
    for (kind, expected) in kinds {
        assert_eq!(
            serde_json::to_string(&kind).expect("artifact kind serializes"),
            format!("\"{expected}\"")
        );
    }
}
