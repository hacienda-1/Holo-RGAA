//! Les sept porteurs d'alternative textuelle du critère RGAA 1.3 (tests 1.3.1 à 1.3.8).
//!
//! Prérequis de la calibration par famille de preuve (#354) : l'extraction et le rendu
//! diffèrent selon l'élément porteur, et c'est là que vivent les pannes silencieuses.
//! Un test à fixtures les attrape à chaque commit, là où une campagne d'étiquetage ne les
//! verrait qu'une fois — cf. le défaut des 64 octets de `rgaa-holo` (#353).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use rgaa_holo::HoloClient;
use rgaa_obscura::ObscuraBridge;
/// Sert le répertoire de fixtures en HTTP sur la boucle locale : Obscura refuse `file://`.
fn serve(dir: PathBuf) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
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
        }
    });
    Ok(port)
}

/// (test RGAA, porteur, valeur de `carrier` émise par le script, alternative attendue)
const CARRIERS: &[(&str, &str, &str, &str)] = &[
    ("1.3.1", "img", "img", "ALT-IMG"),
    ("1.3.2", "area (dans une map)", "area", "ALT-AREA"),
    (
        "1.3.3",
        "input type=image",
        "input[type=image]",
        "ALT-INPUT",
    ),
    ("1.3.4", "object type=image/*", "object", "ALT-OBJECT"),
    ("1.3.5", "embed type=image/*", "embed", "ALT-EMBED"),
    ("1.3.6", "svg (title/desc)", "svg", "ALT-SVG"),
    ("1.3.7", "canvas", "canvas", "ALT-CANVAS"),
];

#[tokio::test]
async fn page_context_extracts_every_alt_carrier_of_criterion_1_3() {
    // Même porte que `fixture_classification` : ce test a besoin du binaire Obscura.
    if !rgaa_test_corpus::e2e::enabled("alt_carriers") {
        return;
    }
    // Les fixtures sont servies sur 127.0.0.1, qu'Obscura bloque par défaut (garde SSRF) ;
    // sans cette variable la page se charge en document vide de 39 octets et le test
    // passerait pour de mauvaises raisons.
    rgaa_test_corpus::e2e::allow_private_network();

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let port = serve(dir).expect("fixture server");
    let url = format!("http://127.0.0.1:{port}/alt-carriers.html");

    let bridge = ObscuraBridge::new();
    let mut by_url = ObscuraBridge::extract_page_context_batch(
        bridge.binary_path().to_string(),
        vec![url.clone()],
        1,
    )
    .await
    .expect("extract_page_context_batch");
    let ctx = by_url.remove(&url).expect("context for the fixture URL");

    // Garde-fou : si la page n'a pas vraiment été chargée, tout le reste est sans valeur.
    assert_eq!(
        ctx.get("title").and_then(|t| t.as_str()),
        Some("Porteurs d'alternative — fixture 1.3.x"),
        "la fixture n'a pas été chargée ; vérifier le garde SSRF et le serveur local"
    );

    let haystack = serde_json::to_string(&ctx).expect("serialise context");
    let images = ctx
        .get("images")
        .and_then(|i| i.as_array())
        .unwrap_or_else(|| panic!("pas de `images` dans le contexte : {haystack}"));
    // porteur → (alternative lue, has_alt) de chaque entrée, dans l'ordre du document.
    let of = |carrier: &str| -> Vec<(Option<&str>, bool)> {
        images
            .iter()
            .filter(|i| i.get("carrier").and_then(|c| c.as_str()) == Some(carrier))
            .map(|i| {
                (
                    i.get("alt").and_then(|a| a.as_str()),
                    i.get("has_alt").and_then(|h| h.as_bool()).unwrap_or(true),
                )
            })
            .collect()
    };

    let mut failures = Vec::new();
    for (test, carrier, tag, alt) in CARRIERS {
        let entries = of(tag);
        // Alternative correctement extraite : portée par le bon porteur, pas seulement
        // présente quelque part dans le contexte.
        if !entries
            .iter()
            .any(|(a, has)| *has && a.is_some_and(|a| a.contains(alt)))
        {
            failures.push(format!(
                "{test} ({carrier}) : alternative {alt} non extraite"
            ));
        }
        // Absence d'alternative : exactement un homologue sans texte, signalé par
        // `has_alt: false` — distinct d'un échec d'extraction.
        let absent: Vec<_> = entries.iter().filter(|(_, has)| !*has).collect();
        if absent.len() != 1 || absent[0].0.is_some() {
            failures.push(format!(
                "{test} ({carrier}) : attendu 1 porteur sans alternative (has_alt=false, alt=null), obtenu {absent:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "porteurs d'alternative mal extraits : {failures:#?}\ncontexte extrait : {haystack}"
    );
}

/// Serveur de modèle factice : répond par un verdict valide et publie le corps reçu.
fn mock_model() -> std::io::Result<(u16, std::sync::mpsc::Receiver<String>)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut raw = Vec::new();
            let mut chunk = [0u8; 8192];
            // En-têtes, puis exactement `Content-Length` octets de corps.
            let (head_len, body_len) = loop {
                let n = stream.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break (raw.len(), 0);
                }
                raw.extend_from_slice(&chunk[..n]);
                if let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&raw[..end]).to_lowercase();
                    let len = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    break (end + 4, len);
                }
            };
            while raw.len() < head_len + body_len {
                let n = stream.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            let _ = tx.send(String::from_utf8_lossy(&raw[head_len..]).into_owned());
            let reply = r#"{"choices":[{"message":{"content":"{\"verdict\":\"pass\",\"confidence\":1.0,\"justification\":\"ok\"}"}}]}"#;
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .as_bytes(),
            );
        }
    });
    Ok((port, rx))
}

/// L'image rendue n'est ni vide ni uniforme, et c'est exactement elle qui part vers le modèle.
/// Une capture vide serait étiquetée « sans image » sans qu'aucune erreur ne remonte.
#[tokio::test]
async fn rendered_image_is_non_empty_and_reaches_the_model() {
    if !rgaa_test_corpus::e2e::enabled("alt_carriers_render") {
        return;
    }
    rgaa_test_corpus::e2e::allow_private_network();

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let port = serve(dir).expect("fixture server");
    let url = format!("http://127.0.0.1:{port}/alt-carriers.html");

    // `screenshot` passe par un serveur CDP : on lance le sien, sur un port éphémère, comme
    // les autres tests navigateur (jamais le 9222 fixe, qui n'existe pas en CI).
    let mut bridge = ObscuraBridge::new()
        .with_ephemeral_port()
        .expect("allocate a CDP port");
    bridge.start_server().await.expect("start Obscura");
    let shot = bridge.screenshot(&url).await;
    bridge.stop_server().await;
    let b64 = shot.expect("capture de la page");
    let png = base64::engine::general_purpose::STANDARD
        .decode(&b64)
        .expect("la capture est du base64 valide");
    let img = image::load_from_memory(&png)
        .expect("la capture est une image décodable")
        .to_rgba8();
    assert!(img.width() > 0 && img.height() > 0, "capture sans surface");
    let first = *img.get_pixel(0, 0);
    assert!(
        img.pixels().any(|p| *p != first),
        "capture uniforme ({}x{}) : rendu vide",
        img.width(),
        img.height()
    );

    let (model_port, received) = mock_model().expect("mock model");
    let client = HoloClient::new("test".into())
        .expect("client")
        .with_base_url(format!("http://127.0.0.1:{model_port}/v1/chat/completions"));
    client
        .evaluate_multimodal("pertinence de l'alternative", Some(&b64))
        .await
        .expect("appel multimodal");
    let body = received
        .recv_timeout(Duration::from_secs(5))
        .expect("le modèle n'a rien reçu");
    assert!(
        body.contains(&format!("data:image/png;base64,{b64}")),
        "l'image rendue n'a pas été transmise intacte au modèle"
    );
}
