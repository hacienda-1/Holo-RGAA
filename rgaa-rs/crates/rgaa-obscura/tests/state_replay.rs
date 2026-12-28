//! Rejeu d'un état de page par Obscura (#514).
//!
//! L'image sans alternative n'existe qu'après un clic : une simple réanalyse de
//! l'URL ne la voit jamais. Le test prouve que `replay_state` rejoue l'action
//! dans la même session, relance axe-core sur l'état atteint, et retrouve la
//! cible : défaut présent sur la page cassée, absent sur la page corrigée.
//!
//! Câblé dans le job CI `E2E (navigateur)`, qui pose `RUN_E2E=1`. En local :
//! `RUN_E2E=1 cargo nextest run -p rgaa-obscura --test state_replay`
//! (binaire Obscura 0.2.4 sur le PATH).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use rgaa_obscura::{GuidedStep, ObscuraBridge, StateReplay, StateReplayRequest, TerminationReason};

fn serve(dir: PathBuf) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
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
        }
    });
    Ok(port)
}

fn request(url: &str, click: bool) -> StateReplayRequest {
    let mut steps = vec![
        GuidedStep::Navigate { url: url.into() },
        GuidedStep::AccessibilityTree,
    ];
    if click {
        steps.push(GuidedStep::ClickRef {
            reference: "ax-role=button;name=Ouvrir".into(),
        });
        steps.push(GuidedStep::AccessibilityTree);
    }
    StateReplayRequest {
        steps,
        viewport: Some((1280, 800)),
        target_selector: Some("#logo".into()),
        target_role: None,
        target_name: None,
        auth_origins: Vec::new(),
        auth_headers: Default::default(),
        timeout: Some(std::time::Duration::from_secs(60)),
    }
}

fn has_image_alt_on_target(replay: &StateReplay) -> bool {
    replay
        .findings
        .iter()
        .any(|f| f.rule == "image-alt" && f.target == "#logo")
}

#[tokio::test]
async fn replay_reproduces_the_clicked_state_and_reruns_axe_on_it() {
    if !rgaa_test_corpus::e2e::enabled("state_replay") {
        return;
    }
    rgaa_test_corpus::e2e::allow_private_network();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let port = serve(dir).expect("fixture server");
    let mut bridge = ObscuraBridge::new()
        .with_ephemeral_port()
        .expect("port CDP libre");
    bridge
        .start_server()
        .await
        .expect("démarrage du serveur CDP d'Obscura");

    let broken = format!("http://127.0.0.1:{port}/state-replay-broken.html");
    let fixed = format!("http://127.0.0.1:{port}/state-replay-fixed.html");

    let without_click = bridge.replay_state(&request(&broken, false)).await;
    let replayed_broken = bridge.replay_state(&request(&broken, true)).await;
    let replayed_fixed = bridge.replay_state(&request(&fixed, true)).await;
    bridge.stop_server().await;

    // Témoin : sans l'action, la cible n'existe pas dans l'état atteint.
    let without_click = without_click.expect("rejeu sans clic");
    assert_eq!(
        without_click.run.terminated_reason,
        TerminationReason::Completed
    );
    assert_eq!(without_click.target_matches, 0, "{without_click:?}");
    assert!(!has_image_alt_on_target(&without_click));

    let broken_state = replayed_broken.expect("rejeu de la page cassée");
    assert_eq!(
        broken_state.run.terminated_reason,
        TerminationReason::Completed,
        "{broken_state:?}"
    );
    assert_eq!(broken_state.final_url.as_deref(), Some(broken.as_str()));
    assert_eq!(broken_state.target_matches, 1);
    assert!(
        has_image_alt_on_target(&broken_state),
        "axe doit voir l'image sans alt de l'état rejoué : {:?}",
        broken_state.findings
    );

    let fixed_state = replayed_fixed.expect("rejeu de la page corrigée");
    assert_eq!(
        fixed_state.run.terminated_reason,
        TerminationReason::Completed
    );
    assert_eq!(fixed_state.target_matches, 1);
    assert!(
        !has_image_alt_on_target(&fixed_state),
        "{:?}",
        fixed_state.findings
    );
}
