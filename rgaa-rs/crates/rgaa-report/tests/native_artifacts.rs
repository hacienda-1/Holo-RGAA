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
        assert_eq!(
            serde_json::from_str::<EaaArtifactKind>(&format!("\"{expected}\""))
                .expect("artifact kind deserializes"),
            kind
        );
    }
}

#[test]
fn pre_native_artifact_kind_json_remains_compatible() {
    for (wire, expected) in [
        ("software", EaaArtifactKind::Software),
        ("digital_document", EaaArtifactKind::DigitalDocument),
        ("web_view", EaaArtifactKind::WebView),
    ] {
        assert_eq!(
            serde_json::from_str::<EaaArtifactKind>(&format!("\"{wire}\""))
                .expect("legacy artifact kind remains readable"),
            expected
        );
    }
}
