use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use rgaa_obscura::{
    eaa_journeys::{
        ecommerce_checkout_journey, public_support_journey, EaaCheckoutJourneyUrls, WrittenMandate,
    },
    EvidenceStore, ObscuraBridge,
};
use tokio::time::{sleep, timeout};

const EAA_OBSERVATIONS: &str =
    include_str!("../../rgaa-test-corpus/eaa-ecommerce/observations-v1.json");

struct HeadlessChromium(Child);

impl Drop for HeadlessChromium {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct BrowserProfile(PathBuf);

impl Drop for BrowserProfile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
#[ignore = "requires Chromium; run explicitly in browser-enabled CI"]
async fn public_support_journey_captures_and_resolves_local_browser_evidence() {
    let corpus: serde_json::Value =
        serde_json::from_str(EAA_OBSERVATIONS).expect("EAA corpus manifest is valid JSON");
    let observations = corpus["observations"]
        .as_array()
        .expect("EAA corpus observations are an array");
    let expected_rules = observations
        .iter()
        .find(|row| row["id"] == "product-image-missing-alt")
        .map(|row| &row["expected_axe_rule_ids"])
        .expect("product probe expectation is versioned");
    let expected_label_candidates = observations
        .iter()
        .find(|row| row["id"] == "checkout-label-mismatch")
        .map(|row| &row["expected_visible_label_candidates"])
        .expect("checkout label expectation is versioned");
    assert!(expected_rules
        .as_array()
        .is_some_and(|rules| !rules.is_empty()));
    assert!(expected_label_candidates
        .as_array()
        .is_some_and(|candidates| !candidates.is_empty()));
    let binary = std::env::var_os("CHROMIUM_BIN").unwrap_or_else(|| "chromium".into());
    let user_data =
        BrowserProfile(std::env::temp_dir().join(format!("eaa-browser-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&user_data.0).expect("temporary Chromium profile is created");
    let child = Command::new(binary)
        .args([
            "--headless=new",
            "--no-sandbox",
            "--disable-gpu",
            "--disable-dev-shm-usage",
            "--remote-debugging-port=0",
            "--remote-debugging-address=127.0.0.1",
            "--no-first-run",
            "--no-default-browser-check",
        ])
        .arg(format!("--user-data-dir={}", user_data.0.display()))
        .arg("about:blank")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("Chromium is installed for the browser replay");
    let mut browser = HeadlessChromium(child);

    let active_port = user_data.0.join("DevToolsActivePort");
    let port = timeout(Duration::from_secs(20), async {
        loop {
            if let Ok(contents) = std::fs::read_to_string(&active_port) {
                if let Some(port) = contents
                    .lines()
                    .next()
                    .and_then(|line| line.parse::<u16>().ok())
                {
                    break port;
                }
            }
            if browser
                .0
                .try_wait()
                .expect("Chromium process can be polled")
                .is_some()
            {
                panic!("Chromium exited before opening its DevTools endpoint");
            }
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("Chromium exposes its DevTools endpoint within 20 seconds");

    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../rgaa-test-corpus/eaa-ecommerce/support.html")
        .canonicalize()
        .expect("local EAA support fixture exists");
    let fixture_url = format!("file://{}", fixture.display());
    let journey = public_support_journey(&fixture_url);
    let store_root = user_data.0.join("evidence");
    let store = EvidenceStore::new(&store_root);
    let bridge = ObscuraBridge::new().with_port(port);
    let run = journey
        .run_with_bridge(&bridge, None, &store)
        .await
        .expect("public support journey runs against the local fixture");

    assert_eq!(
        run.terminated_reason,
        rgaa_obscura::guided::TerminationReason::Completed
    );
    assert!(run.manual_review_required);
    assert_eq!(run.completed_steps, journey.guided_test().steps.len());
    assert!(
        run.evidence.iter().any(|reference| reference.kind == "axe"),
        "axe-core evidence missing: {:?}",
        run.notes
    );
    assert!(run
        .evidence
        .iter()
        .any(|reference| reference.kind == "screenshot"));
    let tree_contains_fixture_title = run
        .evidence
        .iter()
        .filter(|reference| reference.kind == "tree")
        .any(|reference| {
            let artifact_id = PathBuf::from(&reference.path)
                .file_name()
                .expect("stored evidence has a filename")
                .to_string_lossy()
                .into_owned();
            let compact_reference = format!("{}:{artifact_id}", reference.sha256);
            store
                .read_hashed_reference(&compact_reference)
                .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains("Help and support"))
        });
    assert!(
        tree_contains_fixture_title,
        "AX tree evidence must be retrievable by its compact hash"
    );

    let product = fixture
        .parent()
        .expect("fixture has a corpus directory")
        .join("product.html")
        .canonicalize()
        .expect("local product fixture exists");
    let product_journey = ecommerce_checkout_journey(&EaaCheckoutJourneyUrls {
        product: format!("file://{}", product.display()),
        ..Default::default()
    });
    let product_run = product_journey
        .run_with_bridge(&bridge, None, &store)
        .await
        .expect("public product observation runs against the local fixture");
    let axe_json = product_run
        .evidence
        .iter()
        .find(|reference| reference.kind == "axe")
        .map(|reference| {
            let artifact_id = PathBuf::from(&reference.path)
                .file_name()
                .expect("stored axe evidence has a filename")
                .to_string_lossy()
                .into_owned();
            let compact_reference = format!("{}:{artifact_id}", reference.sha256);
            store
                .read_hashed_reference(&compact_reference)
                .expect("axe evidence is retrievable from its hash")
        })
        .expect("product journey stores axe evidence");
    let axe_result: serde_json::Value =
        serde_json::from_slice(&axe_json).expect("axe evidence is a JSON result object");
    assert!(
        axe_result["violations"]
            .as_array()
            .is_some_and(|violations| {
                expected_rules.as_array().is_some_and(|expected| {
                    expected.iter().all(|rule| {
                        violations
                            .iter()
                            .any(|violation| violation["id"] == rule.as_str().unwrap_or_default())
                    })
                })
            }),
        "known missing image alternative was not detected: {axe_result}"
    );

    let checkout = fixture
        .parent()
        .expect("fixture has a corpus directory")
        .join("checkout.html")
        .canonicalize()
        .expect("local checkout fixture exists");
    let checkout_journey = ecommerce_checkout_journey(&EaaCheckoutJourneyUrls {
        payment: Some(format!("file://{}", checkout.display())),
        ..Default::default()
    });
    let mandate = WrittenMandate::new("synthetic local corpus replay");
    let checkout_run = checkout_journey
        .run_with_bridge(&bridge, Some(&mandate), &store)
        .await
        .expect("synthetic checkout observation runs with its test mandate");
    let label_review = checkout_run
        .evidence
        .iter()
        .find(|reference| reference.kind == "label-review")
        .map(|reference| {
            let artifact_id = PathBuf::from(&reference.path)
                .file_name()
                .expect("stored label-review evidence has a filename")
                .to_string_lossy()
                .into_owned();
            store
                .read_hashed_reference(&format!("{}:{artifact_id}", reference.sha256))
                .expect("label-review evidence is retrievable from its hash")
        })
        .expect("checkout journey stores visible-label review evidence");
    let label_candidates: serde_json::Value =
        serde_json::from_slice(&label_review).expect("visible-label review evidence is JSON");
    assert!(
        label_candidates.as_array().is_some_and(|candidates| {
            expected_label_candidates.as_array().is_some_and(|expected| {
                expected.iter().all(|expected_candidate| {
                    candidates.iter().any(|candidate| {
                        candidate["visible_label"] == expected_candidate["visible_label"]
                            && candidate["aria_label"] == expected_candidate["aria_label"]
                    })
                })
            })
        }),
        "known visible/accessible label mismatch was not reported for human review: {label_candidates}"
    );

    drop(browser);
    drop(user_data);
}
