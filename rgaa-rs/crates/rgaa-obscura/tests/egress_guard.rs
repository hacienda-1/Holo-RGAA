//! Garde SSRF du navigateur d'audit (#659), vérifiée sous le vrai Obscura, sur le chemin CDP.
//!
//! Le contrôle de `final_url` de `rgaa-orchestrator::egress` ne voit l'URL qu'après la
//! navigation : il ne peut pas empêcher une requête déjà partie. Ce qui l'empêche, c'est le
//! garde d'Obscura, qui vérifie chaque URL et, à la connexion, les adresses réellement
//! résolues. Ce test prouve, scénario par scénario, qu'aucune requête n'atteint un service
//! privé quand le garde est actif, et le revérifie à chaque montée de version d'Obscura :
//!
//! - sous-ressources (`img`, `script`, `iframe`, `fetch`) vers une IP privée littérale ;
//! - redirection de la page (navigation par script) vers une IP privée ;
//! - DNS rebinding : un nom que l'URL ne trahit pas et qui se résout en privé au moment de la
//!   connexion. `HOSTALIASES` (glibc) fait jouer à `rebindtest` le rôle du nom contrôlé par
//!   l'attaquant : il passe tout contrôle par nom, puis se résout en `localhost`.
//!
//! L'attaque part de `about:blank` (Obscura refuse `file://` en CDP, et toute page HTTP locale
//! serait elle-même bloquée par le garde).
//!
//! Un contrôle positif, garde levé, prouve que les mêmes requêtes atteignent bien le serveur :
//! sans lui, « zéro requête » pourrait venir d'une page qui ne demande rien.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rgaa_obscura::ObscuraBridge;

/// Serveur « interne » qui consigne le chemin de chaque requête reçue.
fn internal_service() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let hits = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&hits);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let log = Arc::clone(&log);
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                if let Some(path) = request.split_whitespace().nth(1) {
                    log.lock().expect("log").push(path.to_string());
                }
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 13\r\n\
                      Connection: close\r\n\r\n<p>secret</p>",
                );
            });
        }
    });
    (port, hits)
}

/// Lance l'attaque depuis `about:blank` puis ouvre le nom « rebindé », et rend les chemins
/// reçus par le service. `read_js` est évalué au chargement puis après `observe` : la première
/// évaluation pose les sous-ressources et programme la redirection.
async fn run(port: u16, hits: &Mutex<Vec<String>>) -> Vec<String> {
    hits.lock().expect("log").clear();
    let base = format!("http://127.0.0.1:{port}");
    let attack = format!(
        r#"(() => {{
  if (!window.__attack) {{
    window.__attack = true;
    const add = (tag, attr, url) => {{
      const el = document.createElement(tag); el[attr] = url; document.documentElement.appendChild(el);
    }};
    add("img", "src", "{base}/img");
    add("script", "src", "{base}/script");
    add("iframe", "src", "{base}/iframe");
    fetch("{base}/fetch").catch(() => {{}});
    fetch("http://rebindtest:{port}/rebind-fetch").catch(() => {{}});
    setTimeout(() => {{ location.href = "{base}/redirect"; }}, 300);
  }}
  return JSON.stringify(String(location.href));
}})()"#
    );
    let mut bridge = ObscuraBridge::from_env()
        .with_ephemeral_port()
        .expect("port CDP libre");
    bridge.start_server().await.expect("serveur CDP d'Obscura");
    let observe = Duration::from_millis(1500);
    let page = bridge
        .observe_with_hook("about:blank", "", &attack, observe)
        .await;
    eprintln!("page d'attaque : {page:?}");
    let _ = bridge
        .observe_with_hook(
            &format!("http://rebindtest:{port}/rebind-nav"),
            "",
            "JSON.stringify(document.title)",
            observe,
        )
        .await;
    bridge.stop_server().await;
    let mut seen = hits.lock().expect("log").clone();
    seen.sort();
    seen.dedup();
    seen
}

#[tokio::test]
async fn no_request_reaches_a_private_service() {
    if !rgaa_test_corpus::e2e::enabled("egress_guard") {
        return;
    }
    assert!(
        std::env::var_os("OBSCURA_ALLOW_PRIVATE_NETWORK").is_none(),
        "le garde doit être actif au départ de ce test"
    );
    let (port, hits) = internal_service();
    let dir = std::env::temp_dir().join(format!("rgaa-egress-guard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dossier temporaire");
    let aliases = dir.join("hostaliases");
    std::fs::write(&aliases, "rebindtest localhost\n").expect("hostaliases");
    // Hérité par le processus Obscura ; nextest isole chaque test dans son processus.
    std::env::set_var("HOSTALIASES", &aliases);
    let guarded = run(port, &hits).await;

    // Contrôle positif : mêmes requêtes, garde levé (processus Obscura relancé).
    rgaa_test_corpus::e2e::allow_private_network();
    let control = run(port, &hits).await;
    let _ = std::fs::remove_dir_all(&dir);

    eprintln!("garde actif : {guarded:?} ; garde levé : {control:?}");
    for path in ["/fetch", "/redirect", "/rebind-fetch", "/rebind-nav"] {
        assert!(
            control.iter().any(|p| p == path),
            "contrôle : {path} n'a jamais été demandé ({control:?}) ; le scénario ne prouverait rien"
        );
    }
    assert!(
        guarded.is_empty(),
        "le navigateur a joint le service privé : {guarded:?}"
    );
}
