//! 4.12 — le balayage clavier relève un piège dans un média non temporel.
//!
//! Un parcours propre reste `review` : l'épreuve synthétique ne prouve pas que toutes les
//! fonctions du média sont accessibles et n'observe pas les pièges par refocus asynchrone.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::time::Duration;

use rgaa_obscura::ObscuraBridge;
use rgaa_rules::gap_fix::GapFixRules;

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
                let name = String::from_utf8_lossy(&buf[..n])
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .trim_start_matches('/')
                    .to_string();
                let body = if name.contains("..") || name.contains('/') {
                    None
                } else {
                    std::fs::read(dir.join(name)).ok()
                };
                let _ = match body {
                    Some(body) => {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                             Content-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        stream
                            .write_all(head.as_bytes())
                            .and_then(|()| stream.write_all(&body))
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
async fn media_keyboard_trap_fails_and_clean_sweep_stays_review() {
    if !rgaa_test_corpus::e2e::enabled("criterion_4_12_keyboard_coverage") {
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

    let probe = GapFixRules::snippets()
        .get("4.12")
        .expect("sonde 4.12 enregistrée");
    for (fixture, expected) in [
        ("4.12-media-no-trap-pass", "review"),
        ("4.12-media-keydown-trap-fail", "fail"),
    ] {
        let url = format!("http://127.0.0.1:{port}/{fixture}.html");
        let observation = bridge
            .observe_with_hook(&url, "", probe, Duration::from_millis(100))
            .await
            .unwrap_or_else(|e| panic!("{fixture}: {e}"));
        assert_eq!(observation["after"]["outcome"], expected, "{fixture}");
    }
    bridge.stop_server().await;
}
