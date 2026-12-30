//! 12.11 (#799) : la sonde comportementale `gapfix-12-11` tourne sous le vrai Obscura et son
//! verdict est celui du pipeline (`GapFixRules::parse_results`). `Pass` seulement quand
//! chaque contenu additionnel est atteignable au focus et se ferme à Échap ; un `:hover` CSS
//! ou un composant non focalisable ne passe jamais.
//!
//! Pris par le filtre `binary(/^criterion_.+_coverage$/)` du job `E2E (navigateur)`.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;

use rgaa_core::CriterionStatus;
use rgaa_obscura::ObscuraBridge;
use rgaa_rules::GapFixRules;

fn serve(dir: std::path::PathBuf) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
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

#[tokio::test]
async fn behavioural_12_11_probe_passes_fails_and_reviews_like_the_pipeline() {
    if !rgaa_test_corpus::e2e::enabled("criterion_12_11_coverage") {
        return;
    }
    rgaa_test_corpus::e2e::allow_private_network();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rgaa-test-corpus/criteria");
    let port = serve(dir).expect("fixture server");
    let binary = ObscuraBridge::from_env().binary_path().to_string();
    let snippets: HashMap<String, String> = GapFixRules::snippets()
        .iter()
        .filter(|(id, _)| id.as_str() == "12.11")
        .map(|(id, s)| (id.clone(), (*s).to_string()))
        .collect();

    for (fixture, expected) in [
        ("12.11-t1-disclosure-pass", CriterionStatus::Pass),
        ("12.11-t1-disclosure-fail", CriterionStatus::Fail),
        (
            "12.11-t1-disclosure-hover-css",
            CriterionStatus::NeedsReview,
        ),
        // Une infobulle native non observable, ou un `tabindex` négatif explicite, ne passent pas.
        (
            "12.11-t1-disclosure-title-review",
            CriterionStatus::NeedsReview,
        ),
        (
            "12.11-t1-disclosure-tabindex-review",
            CriterionStatus::NeedsReview,
        ),
        // Garde `:hover` : une propriété hors display/visibility/opacity/content (max-height…)
        // révèle aussi du contenu, et un `Pass` voisin ne doit pas le couvrir.
        (
            "12.11-t1-disclosure-hover-maxheight",
            CriterionStatus::NeedsReview,
        ),
        // Un conteneur partagé ne rend pas le contenu du focus équivalent à celui du survol.
        (
            "12.11-t1-disclosure-focus-other-content-review",
            CriterionStatus::NeedsReview,
        ),
        // Déclencheur non focalisable : son descendant focalisable ouvre le même contenu (Pass),
        // ou ne révèle rien de comparable (revue, jamais Fail).
        ("12.11-t1-disclosure-wrapper-pass", CriterionStatus::Pass),
        (
            "12.11-t1-disclosure-wrapper-review",
            CriterionStatus::NeedsReview,
        ),
        // Un contrôle cliquable non natif du contenu révélé est hors de portée du clavier.
        (
            "12.11-t1-disclosure-inner-control-fail",
            CriterionStatus::Fail,
        ),
        // Le scénario d'origine de #501 (écouteurs `addEventListener`, sans marqueur) reste lu.
        ("12.11-keyboard-access-pass", CriterionStatus::Pass),
        ("12.11-keyboard-access-fail", CriterionStatus::Fail),
    ] {
        let url = format!("http://127.0.0.1:{port}/{fixture}.html");
        let mut probes = ObscuraBridge::run_gap_fix_batch(
            binary.clone(),
            vec![url.clone()],
            snippets.clone(),
            1,
        )
        .await
        .expect("run_gap_fix_batch");
        let raw = probes
            .remove(&url)
            .unwrap_or_else(|| panic!("pas de résultat de sonde pour {fixture}"));
        let status = GapFixRules::parse_results(&raw)
            .get("12.11")
            .map(|r| r.status.clone());
        assert_eq!(status, Some(expected), "{fixture} : {raw:?}");
    }
}
