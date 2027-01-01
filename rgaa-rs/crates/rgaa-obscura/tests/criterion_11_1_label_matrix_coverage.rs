//! #31 — matrice d'association étiquette/champ, sur fixtures locales (sans clé ni réseau).
//!
//! Le seul cas déjà couvert était l'étiquette englobante, sur une page tierce
//! (`integration_test.rs`, `#[ignore]`). Ici, chaque cas est une page servie en loopback et
//! audité par `ObscuraBridge::analyze` : la règle axe `label` doit se taire quand le champ a
//! un nom accessible, et **parler** quand il n'en a pas — sans les témoins négatifs, un
//! « aucun finding » ne prouverait rien.
//!
//! Hors périmètre, volontairement : le rejeu par `Orchestrator::run_batch` avec un agent
//! Holo3 (clé `HOLO3_API_KEY`) reste derrière sa variable d'activation existante.
//!
//! Câblé dans le job CI `E2E (navigateur)` par son nom (`criterion_*_coverage`).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;

use rgaa_obscura::{AnalyzeConfig, AnalyzeRequest, ObscuraBridge, PreScanAction};

/// Pages de la matrice : (nom, corps). Un champ, une seule façon de le nommer par page.
const PAGES: &[(&str, &str)] = &[
    (
        "for-id",
        r#"<label for="nom">Nom</label><input id="nom" type="text">"#,
    ),
    (
        "wrapping",
        r#"<label>Nom <input id="nom" type="text"></label>"#,
    ),
    (
        "aria-label",
        r#"<input id="nom" type="text" aria-label="Nom">"#,
    ),
    (
        "aria-labelledby",
        r#"<span id="lbl">Nom</span><input id="nom" type="text" aria-labelledby="lbl">"#,
    ),
    ("title", r#"<input id="nom" type="text" title="Nom">"#),
    ("unlabeled", r#"<input id="nom" type="text">"#),
    (
        "dangling-for",
        r#"<label for="fantome">Nom</label><input id="nom" type="text">"#,
    ),
];

fn serve() -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let pages: HashMap<String, String> = PAGES
        .iter()
        .map(|(name, body)| {
            (
                format!("/{name}.html"),
                format!(
                    "<!doctype html><html lang=\"fr\"><head><title>{name}</title></head>\
                     <body><main>{body}</main></body></html>"
                ),
            )
        })
        .collect();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]);
            let path = request.split_whitespace().nth(1).unwrap_or("/");
            let _ = match pages.get(path) {
                Some(body) => stream.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                ),
                None => stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                ),
            };
        }
    });
    Ok(port)
}

/// Nombre de findings `label` d'axe sur la page, après les actions de pré-scan données.
async fn label_findings(
    bridge: &ObscuraBridge,
    port: u16,
    page: &str,
    pre_scan_actions: Vec<PreScanAction>,
) -> usize {
    let request = AnalyzeRequest {
        url: format!("http://127.0.0.1:{port}/{page}.html"),
        config: AnalyzeConfig {
            pre_scan_actions,
            timeout_ms: 30_000,
            retry_limit: 1,
            ..Default::default()
        },
    };
    let result = bridge
        .analyze(&request)
        .await
        .unwrap_or_else(|error| panic!("{page} : analyse refusée : {error}"));
    assert!(result.completed, "{page} : analyse incomplète : {result:?}");
    assert!(
        result.errors.is_empty(),
        "{page} : erreurs d'analyse : {:?}",
        result.errors
    );
    result
        .findings
        .iter()
        .filter(|finding| finding.rule == "label")
        .count()
}

#[tokio::test]
async fn label_association_matrix_flags_only_unnamed_fields() {
    if !rgaa_test_corpus::e2e::enabled("criterion_11_1_label_matrix_coverage") {
        return;
    }
    rgaa_test_corpus::e2e::allow_private_network();
    let port = serve().expect("serveur de fixtures");
    let mut bridge = ObscuraBridge::new()
        .with_ephemeral_port()
        .expect("port CDP libre");
    bridge.start_server().await.expect("serveur Obscura");

    let mut mismatches = Vec::new();
    for (name, _) in PAGES {
        let expects_finding = matches!(*name, "unlabeled" | "dangling-for");
        let count = label_findings(&bridge, port, name, Vec::new()).await;
        eprintln!("{name} : {count} finding(s) label");
        if (count > 0) != expects_finding {
            mismatches.push(format!(
                "{name} (attendu finding : {expects_finding}, vu : {count})"
            ));
        }
    }
    bridge.stop_server().await;

    assert!(
        mismatches.is_empty(),
        "matrice d'association étiquette/champ en écart : {mismatches:?}"
    );
}

/// Le remplissage de pré-scan ne doit ni casser l'association `for`/`id` ni la masquer.
#[tokio::test]
async fn prescan_fill_keeps_for_id_association() {
    if !rgaa_test_corpus::e2e::enabled("criterion_11_1_label_matrix_coverage") {
        return;
    }
    rgaa_test_corpus::e2e::allow_private_network();
    let port = serve().expect("serveur de fixtures");
    let mut bridge = ObscuraBridge::new()
        .with_ephemeral_port()
        .expect("port CDP libre");
    bridge.start_server().await.expect("serveur Obscura");

    let fill = || {
        vec![PreScanAction::Fill {
            selector: "#nom".into(),
            value: "Ada \"Lovelace\"\nAnalytical Engine".into(),
        }]
    };
    let labeled = label_findings(&bridge, port, "for-id", fill()).await;
    // Témoin : le même remplissage sur le champ sans étiquette doit toujours lever `label`.
    let unlabeled = label_findings(&bridge, port, "unlabeled", fill()).await;
    bridge.stop_server().await;

    assert_eq!(
        labeled, 0,
        "for/id + fill ne doit pas lever de finding label"
    );
    assert!(
        unlabeled > 0,
        "le témoin sans étiquette doit lever un finding label"
    );
}
