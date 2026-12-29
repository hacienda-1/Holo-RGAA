//! #429-1, évaluation unique des blocs transverses, en vrai navigateur.
//!
//! L'orchestrateur calcule, avant l'audit, la signature `kind:hash` de chaque
//! bloc répété (sonde de contexte), puis la passe à axe (`exclude`) ; la mesure
//! déterministe de contraste qui suit sur la même page ignore les mêmes racines.
//! Jusqu'ici, ce trajet n'était couvert que par des tests de chaîne JS.
//!
//! La page porte un `<header>` (image sans `alt`, lien « Accueil ») et un
//! `<main>` correct. **Témoin** sans exclusion : axe cite `logo.png` et la mesure
//! de contraste cite le lien. **Avec** la signature de l'en-tête calculée par la
//! sonde de contexte, ni l'un ni l'autre. Si la signature JS divergeait du hash
//! Rust de l'orchestrateur, ou si l'exclusion ne résolvait pas la racine, la
//! seconde moitié échouerait.
//!
//! Le gap-fix suit la même signature : la règle locale 1.1 cesse de voir
//! l'image de l'en-tête, tandis que 12.7, qui lit toute la page, trouve toujours
//! le lien d'évitement placé dans l'en-tête exclu (rien n'est retiré du DOM).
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

/// (axe voit l'image sans alt de l'en-tête, la mesure de contraste voit son lien).
async fn sees_header(
    bridge: &Arc<ObscuraBridge>,
    url: &str,
    exclusions: &HashMap<String, Vec<String>>,
) -> (bool, bool) {
    let axe = Arc::clone(bridge)
        .run_axe_batch_excluding(vec![url.to_string()], 1, exclusions)
        .await
        .expect("run_axe_batch_excluding");
    let run: serde_json::Value =
        serde_json::from_str(axe.get(url).expect("résultat axe")).expect("JSON axe");
    eprintln!("axe + contraste : {run}");
    let contrast = run["violations"]
        .as_array()
        .into_iter()
        .chain(run["incomplete"].as_array())
        .flatten()
        .filter(|rule| rule["id"] == "color-contrast")
        .any(|rule| rule.to_string().contains("Accueil"));
    (run["violations"].to_string().contains("logo.png"), contrast)
}

/// (issue de la règle locale 1.1, `pass` de la règle de page 12.7).
async fn gap_fix(bridge: &ObscuraBridge, url: &str, excluded: &[String]) -> (String, bool) {
    let snippets: HashMap<String, String> = GapFixRules::snippets()
        .iter()
        .filter(|(id, _)| ["1.1", "12.7"].contains(&id.as_str()))
        .map(|(id, s)| (id.clone(), (*s).to_string()))
        .collect();
    let mut probes = ObscuraBridge::run_gap_fix_batch_excluding(
        bridge.binary_path().to_string(),
        vec![url.to_string()],
        snippets,
        1,
        excluded,
    )
    .await
    .expect("run_gap_fix_batch_excluding");
    let raw = probes.remove(url).expect("résultat gap-fix");
    eprintln!("gap-fix : {raw:?}");
    (
        raw["1.1"]["outcome"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        raw["12.7"]["pass"] == serde_json::json!(true),
    )
}

#[tokio::test]
async fn transverse_header_is_left_out_of_axe_contrast_and_local_gap_fix() {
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
        sees_header(&bridge, &url, &HashMap::new()).await,
        (true, true),
        "le témoin doit voir l'en-tête (image sans alt pour axe, lien pour le contraste)"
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
        gap_fix(&bridge, &url, &[]).await,
        ("fail".to_owned(), true),
        "le témoin gap-fix doit voir l'image sans alt de l'en-tête"
    );
    assert_eq!(
        gap_fix(&bridge, &url, &exclusions[&url]).await,
        ("review".to_owned(), true),
        "1.1 ignore l'en-tête exclu ; 12.7 voit toujours son lien d'évitement"
    );

    assert_eq!(
        sees_header(&bridge, &url, &exclusions).await,
        (false, false),
        "l'en-tête exclu ne doit plus être évalué (axe, contraste)"
    );
}
