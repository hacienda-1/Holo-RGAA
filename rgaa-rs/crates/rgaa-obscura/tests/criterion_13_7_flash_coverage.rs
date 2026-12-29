//! 13.7 — flashs dans les médias (#273), vérifiés sous le vrai Obscura.
//!
//! Classe les fixtures du mécanisme `media-13-7-flash` : le hook récupère les GIF/APNG de
//! la page, l'analyse hors rendu compte les flashs ; une animation CSS donne `review`,
//! jamais `fail` ; aucune fixture ne peut donner `pass` (mécanisme `partial`).
//!
//! Câblé dans le job CI `E2E (navigateur)` (`RUN_E2E=1`) ; en local, lancer à la main avec
//! `RUN_E2E=1` et le binaire Obscura épinglé (`RGAA_OBSCURA_BIN`).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::time::Duration;

use rgaa_obscura::flash_probe::{
    flash_finding, FLASH_HOOK, FLASH_OBSERVATION_MS, FLASH_READ, MAX_FLASH_SNAPSHOT_BYTES,
};
use rgaa_obscura::ObscuraBridge;
use rgaa_rules::script_hooks::PartialProbeStatus;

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
async fn media_flashes_fail_and_css_animation_is_review() {
    if !rgaa_test_corpus::e2e::enabled("criterion_13_7_flash_coverage") {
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

    let expected = [
        ("13.7-media-flash-fail", Some(PartialProbeStatus::Fail)),
        ("13.7-media-flash-apng-fail", Some(PartialProbeStatus::Fail)),
        ("13.7-media-flash-pass", None),
        ("13.7-media-flash-static-pass", None),
        ("13.7-flashes-pass", None),
        (
            "13.7-media-flash-css-review",
            Some(PartialProbeStatus::NeedsReview),
        ),
    ];
    let mut verdicts = Vec::new();
    for (name, _) in expected {
        let url = format!("http://127.0.0.1:{port}/{name}.html");
        let observation = bridge
            .observe_with_hook_snapshot_limit(
                &url,
                FLASH_HOOK,
                FLASH_READ,
                Duration::from_millis(FLASH_OBSERVATION_MS),
                Some(MAX_FLASH_SNAPSHOT_BYTES),
            )
            .await
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let finding = flash_finding(&observation);
        eprintln!("{name}: {finding:?}");
        verdicts.push((name, finding.map(|f| f.status)));
    }
    bridge.stop_server().await;

    let wanted: Vec<_> = expected.to_vec();
    assert_eq!(verdicts, wanted);
}
