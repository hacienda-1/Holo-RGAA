//! 12.9 — pièges clavier par refocus asynchrone (#802), vérifiés sous le vrai Obscura.
//!
//! Classe les fixtures du mécanisme `probe-12-9-refocus-trap` : seul le champ qui reprend
//! le focus par `setTimeout` est un piège ; une modale fermée par Échap et une modale qui
//! fait circuler le focus en son sein ne le sont pas. Les pièges par `keydown` annulé
//! restent au balayage synchrone et ne sont pas vus ici.
//!
//! Pris par le filtre `binary(/^criterion_.+_coverage$/)` du job `E2E (navigateur)`.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::time::Duration;

use rgaa_core::CriterionStatus;
use rgaa_obscura::ObscuraBridge;
use rgaa_rules::gap_fix::GapFixRules;
use rgaa_rules::script_hooks::{
    parse_refocus_observation, PartialProbeStatus, REFOCUS_HOOK, REFOCUS_OBSERVATION_MS,
    REFOCUS_READ,
};

/// Serveur de fixtures : un fil par connexion, pour qu'une connexion ouverte et muette
/// (Obscura en garde) ne bloque jamais la suivante.
fn serve(dir: std::path::PathBuf) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let dir = dir.clone();
            std::thread::spawn(move || {
                let mut stream = stream;
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let name = request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .trim_start_matches('/')
                    .to_string();
                let body = if name.contains("..") || name.contains('/') {
                    None
                } else {
                    std::fs::read(dir.join(&name)).ok()
                };
                let _ = match body {
                    Some(b) => {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                             Content-Length: {}\r\nConnection: close\r\n\r\n",
                            b.len()
                        );
                        stream
                            .write_all(head.as_bytes())
                            .and_then(|()| stream.write_all(&b))
                    }
                    None => stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    ),
                };
            });
        }
    });
    Ok(port)
}

#[tokio::test]
async fn async_refocus_traps_fail_and_legitimate_modals_do_not() {
    if !rgaa_test_corpus::e2e::enabled("criterion_12_9_refocus_coverage") {
        return;
    }
    rgaa_test_corpus::e2e::allow_private_network();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rgaa-test-corpus/criteria");
    let port = serve(dir).expect("fixture server");

    let mut bridge = ObscuraBridge::from_env()
        .with_ephemeral_port()
        .expect("port CDP libre");
    bridge
        .start_server()
        .await
        .expect("démarrage du serveur CDP d'Obscura");

    let mut verdicts = Vec::new();
    for name in [
        "12.9-refocus-trap-fail",
        "12.9-refocus-modal-escape-pass",
        "12.9-refocus-cycle-pass",
        "12.9-refocus-hidden-neighbours-pass",
        "12.9-refocus-escape-releases-pass",
        "12.9-no-trap-pass",
    ] {
        let url = format!("http://127.0.0.1:{port}/{name}.html");
        let observation = bridge
            .observe_with_hook(
                &url,
                REFOCUS_HOOK,
                REFOCUS_READ,
                Duration::from_millis(REFOCUS_OBSERVATION_MS),
            )
            .await
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            observation["after"]["done"], true,
            "{name}: le balayage n'a pas fini dans la fenêtre: {observation}"
        );
        let finding = parse_refocus_observation(&observation);
        eprintln!("{name}: {finding:?}");
        verdicts.push((name, finding.map(|f| f.status)));
    }
    for (name, status) in &verdicts {
        let expected = name.ends_with("-fail").then_some(PartialProbeStatus::Fail);
        assert_eq!(*status, expected, "{name}: {verdicts:?}");
    }

    for (name, expected) in [
        ("12.9-modal-focus-cycle-pass", CriterionStatus::NeedsReview),
        ("12.9-keydown-trap-no-autofocus-fail", CriterionStatus::Fail),
    ] {
        let url = format!("http://127.0.0.1:{port}/{name}.html");
        let observation = bridge
            .observe_keyboard(&url)
            .await
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let rules = observation
            .keyboard
            .issues
            .iter()
            .map(|issue| issue.rule.clone())
            .collect::<Vec<_>>();
        let results = GapFixRules::parse_keyboard_observation(
            &observation.keyboard.status,
            &rules,
            observation.keyboard.igt_elements.len(),
        );
        assert_eq!(results["12.9"].status, expected, "{name}: {observation:?}");
    }
    bridge.stop_server().await;
}
