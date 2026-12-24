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
//! - nom privé résolu à la connexion (le ressort du DNS rebinding) : `HOSTALIASES` (glibc) fait
//!   jouer à `rebindtest` le rôle du nom contrôlé par l'attaquant ; l'URL ne le trahit pas et il
//!   se résout en `localhost`. Obscura ne résout pas les noms à la validation (`validate_url`
//!   n'écarte que les IP littérales et `localhost`) : la seule résolution est celle de la
//!   connexion, si bien que ce blocage ne peut venir que du contrôle à la connexion. C'est lui
//!   qui ferme le rebinding, quoi qu'ait répondu une résolution antérieure (celle de
//!   `validate_audit_url`, faite dans un autre processus). Un vrai changement de réponse DNS
//!   entre deux résolutions n'est pas simulé.
//!
//! Non couvert : la redirection HTTP 3xx, faute d'origine publique joignable garde actif.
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

/// Ce que le service « interne » a reçu : connexions acceptées et chemins demandés.
#[derive(Default)]
struct Hits {
    connections: usize,
    paths: Vec<String>,
}

/// Serveur « interne ». Une connexion est comptée dès l'`accept`, avant toute lecture : la
/// connexion elle-même est la fuite, que la requête soit lisible ou non.
fn internal_service() -> (u16, Arc<Mutex<Hits>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let hits = Arc::new(Mutex::new(Hits::default()));
    let log = Arc::clone(&hits);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            log.lock().expect("log").connections += 1;
            let log = Arc::clone(&log);
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 2048];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&buf);
                if let Some(path) = request.split_whitespace().nth(1) {
                    log.lock().expect("log").paths.push(path.to_string());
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

/// Lance l'attaque depuis `about:blank` puis ouvre le nom privé, et rend ce que le service a
/// reçu, avec le résultat de l'observation de la page d'attaque. `read_js` est évalué au chargement puis après `observe` : la première
/// évaluation pose les sous-ressources et programme la redirection.
async fn run(port: u16, hits: &Mutex<Hits>) -> (Hits, Result<serde_json::Value, String>) {
    *hits.lock().expect("log") = Hits::default();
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
    // Échec attendu garde actif : la navigation vers le nom privé est refusée.
    let _ = bridge
        .observe_with_hook(
            &format!("http://rebindtest:{port}/rebind-nav"),
            "",
            "JSON.stringify(document.title)",
            observe,
        )
        .await;
    bridge.stop_server().await;
    // Laisse les connexions déjà en file se faire accepter et lire avant le relevé.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut seen = std::mem::take(&mut *hits.lock().expect("log"));
    seen.paths.sort();
    seen.paths.dedup();
    (seen, page)
}

/// L'attaque a bien été évaluée : `read_js` rend `location.href`, `about:blank` au chargement.
/// Sans cela, un échec CDP ou de mise en place passerait pour un blocage.
fn assert_attack_ran(run: &str, page: &Result<serde_json::Value, String>) {
    let page = page
        .as_ref()
        .unwrap_or_else(|e| panic!("{run} : la page d'attaque n'a pas été observée : {e}"));
    assert_eq!(
        page["at_load"].as_str(),
        Some("about:blank"),
        "{run} : le script d'attaque n'a pas été évalué : {page}"
    );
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
    let (guarded, guarded_page) = run(port, &hits).await;

    // Contrôle positif : mêmes requêtes, garde levé (processus Obscura relancé).
    rgaa_test_corpus::e2e::allow_private_network();
    let (control, control_page) = run(port, &hits).await;
    let _ = std::fs::remove_dir_all(&dir);

    eprintln!(
        "garde actif : {} connexion(s) {:?} ; garde levé : {} connexion(s) {:?}",
        guarded.connections, guarded.paths, control.connections, control.paths
    );
    assert_attack_ran("garde actif", &guarded_page);
    assert_attack_ran("garde levé", &control_page);
    for path in [
        "/img",
        "/script",
        "/iframe",
        "/fetch",
        "/redirect",
        "/rebind-fetch",
        "/rebind-nav",
    ] {
        assert!(
            control.paths.iter().any(|p| p == path),
            "contrôle : {path} n'a jamais été demandé ({:?}) ; le scénario ne prouverait rien",
            control.paths
        );
    }
    assert_eq!(
        (guarded.connections, guarded.paths.len()),
        (0, 0),
        "le navigateur a joint le service privé : {:?}",
        guarded.paths
    );
}
