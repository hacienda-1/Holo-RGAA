use std::str::FromStr;

use rgaa_core::{AuditBundle, AuditConfig, Finding, QualifiedId};

#[test]
fn bundle_round_trips_an_eaa_finding() {
    let mut bundle = AuditBundle::new("audit-eaa", "https://example.test", AuditConfig::default());
    let mut finding = Finding::new("finding-eaa");
    finding.rule = "eaa-technical-check".into();
    finding.criterion_id = Some(QualifiedId::from_str("eaa:9.1.2").expect("valid EAA ID"));
    finding.url = "https://example.test".into();
    finding.target = "#main".into();
    bundle.findings.push(finding);
    bundle
        .validate()
        .expect("EAA criterion ID validates in a bundle");

    let json = serde_json::to_string(&bundle).expect("bundle serializes");
    assert!(json.contains(r#""criterion_id":"eaa:9.1.2""#));
    let decoded: AuditBundle = serde_json::from_str(&json).expect("bundle deserializes");

    assert_eq!(decoded, bundle);
    decoded.validate().expect("round-tripped bundle validates");
}
