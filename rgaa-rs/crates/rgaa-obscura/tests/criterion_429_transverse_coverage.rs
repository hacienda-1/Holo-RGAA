//! #429-1, évaluation unique des blocs transverses, en vrai navigateur.
//!
//! L'orchestrateur calcule, avant l'audit, la signature `kind:hash` de chaque
//! bloc répété (sonde de contexte), puis la passe à axe (`exclude`) et au
//! script gap-fix (détachement du DOM) sur les pages qui ne le portent pas.
//! Jusqu'ici, ce trajet n'était couvert que par des tests de chaîne JS.
//!
//! La page porte un `<header>` avec une image sans `alt` et un `<main>` correct.
//! **Témoin** sans exclusion : axe (`image-alt`) et le gap-fix 1.1 (`1.1.1`)
//! citent `logo.png`. **Avec** la signature de l'en-tête calculée par la sonde de
//! contexte, ni l'un ni l'autre ne la voient plus. Si la signature JS divergeait
//! du hash Rust de l'orchestrateur, ou si l'exclusion ne résolvait pas la
//! racine, la seconde moitié échouerait.
//!
//! Câblé dans le job CI `E2E (navigateur)` (filtre `criterion_*_coverage`).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rgaa_obscura::ObscuraBridge;
use rgaa_rules::GapFixRules;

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

/// Même forme canonique que `rgaa_orchestrator::transverse::normalized_subtree_hash`
/// (FNV-1a 64 sur `balise\trole\tlibellé\ttexte` joints par `\n`), recopiée
/// pour ne pas faire dépendre `rgaa-obscura` de l'orchestrateur.
fn signature(landmark: &serde_json::Value) -> String {
    let normalize = |v: &serde_json::Value| {
        v.as_str()
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let canonical = landmark["nodes"]
        .as_array()
        .expect("nœuds du landmark")
        .iter()
        .map(|n| {
            format!(
                "{}\t{}\t{}\t{}",
                normalize(&n["tag"]),
                normalize(&n["role"]),
                normalize(&n["label"]),
                normalize(&n["text"])
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in canonical.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!(
        "{}:fnv1a64:{hash:016x}",
        landmark["kind"].as_str().expect("kind")
    )
}

/// (axe voit l'image de l'en-tête, le gap-fix 1.1 la voit) pour la page.
async fn sees_header_image(
    bridge: &Arc<ObscuraBridge>,
    url: &str,
    exclusions: &HashMap<String, Vec<String>>,
) -> (bool, bool) {
    let axe = Arc::clone(bridge)
        .run_axe_batch_excluding(vec![url.to_string()], 1, exclusions)
        .await
        .expect("run_axe_batch_excluding");
    let violations = axe.get(url).expect("résultat axe");
    let snippets: HashMap<String, String> = GapFixRules::snippets()
        .iter()
        .filter(|(id, _)| id.as_str() == "1.1")
        .map(|(id, s)| (id.clone(), (*s).to_string()))
        .collect();
    let gap = ObscuraBridge::run_gap_fix_batch_excluding(
        bridge.binary_path().to_string(),
        vec![url.to_string()],
        snippets,
        1,
        exclusions,
    )
    .await
    .expect("run_gap_fix_batch_excluding");
    let probe = gap
        .get(url)
        .and_then(|m| m.get("1.1"))
        .expect("résultat gap-fix 1.1")
        .to_string();
    eprintln!("axe : {violations}\ngap-fix 1.1 : {probe}");
    (violations.contains("logo.png"), probe.contains("logo.png"))
}

#[tokio::test]
async fn transverse_header_is_left_out_of_axe_and_gap_fix() {
    if !rgaa_test_corpus::e2e::enabled("criterion_429_transverse_coverage") {
        return;
    }
    rgaa_test_corpus::e2e::allow_private_network();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let port = serve(dir).expect("fixture server");
    let url = format!("http://127.0.0.1:{port}/coverage-429-transverse-header.html");

    let mut server = ObscuraBridge::new()
        .with_ephemeral_port()
        .expect("port CDP libre");
    server
        .start_server()
        .await
        .expect("démarrage du serveur CDP d'Obscura");
    let bridge = Arc::new(server);

    // Témoin : sans exclusion, l'image sans alt de l'en-tête est vue des deux côtés.
    assert_eq!(
        sees_header_image(&bridge, &url, &HashMap::new()).await,
        (true, true),
        "le témoin doit voir l'image sans alt de l'en-tête (axe, gap-fix)"
    );

    // Signature de l'en-tête telle que l'orchestrateur la calcule depuis la sonde de contexte.
    let contexts = ObscuraBridge::extract_page_context_batch(
        bridge.binary_path().to_string(),
        vec![url.clone()],
        1,
    )
    .await
    .expect("contexte de page");
    let banner = contexts[&url]["transverse_landmarks"]
        .as_array()
        .expect("transverse_landmarks")
        .iter()
        .find(|l| l["kind"] == "banner")
        .expect("en-tête décrit par la sonde")
        .clone();
    let exclusions = HashMap::from([(url.clone(), vec![signature(&banner)])]);

    assert_eq!(
        sees_header_image(&bridge, &url, &exclusions).await,
        (false, false),
        "l'en-tête exclu ne doit plus être évalué (axe, gap-fix)"
    );
}
