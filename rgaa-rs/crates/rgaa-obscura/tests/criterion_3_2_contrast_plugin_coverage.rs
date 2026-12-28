//! #418, critère d'acceptation 1 : sur le corpus 3.2/3.3, tout `fail` d'axe reste `fail`
//! avec le plugin `contrast` (P-01).
//!
//! L'oracle est **externe** et codé en dur : axe-core 4.9.1 (`assets/axe-core-4.9.1.min.js`)
//! exécuté dans un Chromium 1259 headless normal, règle `color-contrast`, sur les quatre
//! fichiers `rgaa-test-corpus/criteria/3.{2,3}-*.html` (mesure du 2026-12-26). Il ne
//! peut pas être recalculé ici : dans Obscura, `color-contrast` ne se déclenche jamais
//! (#371). Résultat d'axe : une seule violation, `p` de `3.2-color-contrast-fail.html` ;
//! aucun nœud *incomplete* sur ce corpus (le critère 2 n'y est donc pas mesurable).
//!
//! Le statut n'est pas rendu par le plugin (R-P1) : on applique la règle de la spec §5,
//! « étape A + ratio < seuil → fail », à ses preuves.
//!
//! Câblé dans le job CI `E2E (navigateur)` par son nom (`criterion_*_coverage`).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use rgaa_analysis::{
    AnalysisPlugin, NoopResourceFetcher, PageCapture, PluginOptions, Preuve, Subject,
};
use rgaa_analysis_contrast::ContrastPlugin;
use rgaa_obscura::ObscuraBridge;

/// Violations `color-contrast` d'axe 4.9.1 dans Chromium, par page : (fichier, couleur du
/// texte fautif). Les pages absentes n'ont aucune violation.
const AXE_FAILS: &[(&str, &str)] = &[("3.2-color-contrast-fail.html", "#777777")];

const CORPUS: &[&str] = &[
    "3.2-color-contrast-fail.html",
    "3.2-color-contrast-pass.html",
    "3.3-graphic-contrast-fail.html",
    "3.3-graphic-contrast-pass.html",
];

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

/// Spec §5 : une mesure CSS (étape A) sous le seuil est un `fail`.
fn is_fail(proof: &Preuve) -> bool {
    proof.mesures["etape"] == "A"
        && proof.mesures["ratio"].as_f64().unwrap_or(f64::MAX)
            < proof.mesures["seuil"].as_f64().unwrap_or(0.0)
}

fn selector(proof: &Preuve) -> &str {
    match &proof.sujet {
        Subject::Element { selecteur, .. } => selecteur,
        _ => "",
    }
}

#[tokio::test]
async fn every_axe_contrast_fail_stays_fail_with_the_contrast_plugin() {
    if !rgaa_test_corpus::e2e::enabled("criterion_3_2_contrast_plugin_coverage") {
        return;
    }
    rgaa_test_corpus::e2e::allow_private_network();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rgaa-test-corpus/criteria");
    let port = serve(dir).expect("fixture server");
    let mut bridge = ObscuraBridge::new()
        .with_ephemeral_port()
        .expect("port CDP libre");
    bridge.start_server().await.expect("serveur Obscura");

    for page in CORPUS {
        let url = format!("http://127.0.0.1:{port}/{page}");
        let capture = bridge
            .capture_analysis_page(&url)
            .await
            .unwrap_or_else(|error| panic!("capture de {page} : {error}"));
        let resources = NoopResourceFetcher;
        let proofs = ContrastPlugin
            .analyze(
                &PageCapture {
                    url: &url,
                    dom_snapshot: &capture.dom_snapshot,
                    ax_tree: Some(&capture.ax_tree),
                    screenshot: Some(&capture.screenshot),
                    dpr: capture.dpr,
                    resources: &resources,
                    lang_declared: capture.lang_declared.as_deref(),
                    timed_images: &[],
                },
                &PluginOptions::default(),
            )
            .await
            .unwrap_or_else(|error| panic!("plugin contrast sur {page} : {error}"));
        let fails: Vec<_> = proofs.iter().filter(|proof| is_fail(proof)).collect();
        eprintln!(
            "{page} : {} preuves, fails {:?}",
            proofs.len(),
            fails.iter().map(|p| selector(p)).collect::<Vec<_>>()
        );

        for (_, colour) in AXE_FAILS.iter().filter(|(file, _)| file == page) {
            assert!(
                fails
                    .iter()
                    .any(|proof| proof.mesures["couleur_avant"] == *colour
                        && selector(proof)
                            .rsplit(['>', ' '])
                            .next()
                            .is_some_and(|last| last.trim_start().starts_with('p'))),
                "{page} : axe signale le `p` {colour} en violation, le plugin doit rendre \
                 une preuve A sous le seuil ; preuves : {proofs:#?}"
            );
        }
        if !AXE_FAILS.iter().any(|(file, _)| file == page) {
            assert!(
                fails.is_empty(),
                "{page} : axe n'y voit aucune violation de contraste texte, le plugin non plus ; \
                 obtenu : {fails:#?}"
            );
        }
    }
}
