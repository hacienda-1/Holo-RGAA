//! Sondes comportementales non destructives sous le vrai Obscura (#501) : survol/focus
//! (12.11), sortie Échap (12.9, cas modale de #264) et gestes (13.10, 13.11).
//!
//! Chaque fixture reçoit des interactions synthétiques — focus, `keydown` Échap,
//! `mouseenter`, `pointerdown`/`pointermove`/`touchmove`/`mousedown`, jamais `click` —
//! puis le test vérifie deux choses :
//! * ce qu'Obscura observe réellement (classement dans `docs/sondes-partielles.md`) ;
//! * qu'aucune interaction n'a produit de navigation, de soumission, de requête, de
//!   fenêtre, d'écriture d'historique, de stockage ou de cookie : instrumentation dans la
//!   page **et** journal des requêtes reçues par le serveur de fixtures.
//!
//! Aucun verdict n'est produit ici : les mécanismes restent `partial` / `review`.
//! Pris par le filtre `binary(/^criterion_.+_coverage$/)` du job `E2E (navigateur)`.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rgaa_obscura::ObscuraBridge;
use serde_json::Value;

/// Instrumente les effets de bord, puis joue les interactions après `load`.
const HOOK: &str = r#"
(() => {
  const fx = window.__fx = { submits: 0, network: [], opened: 0, history: 0, storage: 0,
    cookieWrites: 0, received: {}, cookie: document.cookie, result: null };
  const wrap = (obj, key, before) => { try { const orig = obj[key]; if (typeof orig !== 'function') return;
    obj[key] = function () { before.apply(this, arguments); return orig.apply(this, arguments); }; } catch (e) {} };
  document.addEventListener('submit', () => { fx.submits++; }, true);
  wrap(HTMLFormElement.prototype, 'submit', () => { fx.submits++; });
  wrap(HTMLFormElement.prototype, 'requestSubmit', () => { fx.submits++; });
  wrap(window, 'fetch', (u) => { fx.network.push('fetch ' + u); });
  if (window.XMLHttpRequest) wrap(XMLHttpRequest.prototype, 'open', (m, u) => { fx.network.push('xhr ' + u); });
  if (navigator.sendBeacon) wrap(navigator, 'sendBeacon', (u) => { fx.network.push('beacon ' + u); });
  wrap(window, 'open', () => { fx.opened++; });
  try { const d = Object.getOwnPropertyDescriptor(Document.prototype, 'cookie');
    if (d && d.set) Object.defineProperty(document, 'cookie', { configurable: true, get: () => d.get.call(document),
      set: (v) => { fx.cookieWrites++; d.set.call(document, v); } }); } catch (e) {}
  wrap(history, 'pushState', () => { fx.history++; });
  wrap(history, 'replaceState', () => { fx.history++; });
  if (window.Storage) for (const k of ['setItem', 'removeItem', 'clear']) wrap(Storage.prototype, k, () => { fx.storage++; });
  for (const t of ['mouseenter', 'pointerdown', 'pointermove', 'touchmove', 'mousedown', 'keydown', 'click'])
    document.addEventListener(t, () => { fx.received[t] = (fx.received[t] || 0) + 1; }, true);

  const fire = (el, type, Ctor, init) => {
    const C = typeof window[Ctor] === 'function' ? window[Ctor] : Event;
    el.dispatchEvent(new C(type, Object.assign({ bubbles: type !== 'mouseenter', cancelable: true }, init || {})));
  };
  const escape = () => fire(document.activeElement || document.body, 'keydown', 'KeyboardEvent', { key: 'Escape' });
  const shown = (el) => !!el && !el.hasAttribute('hidden')
    && (!window.getComputedStyle || getComputedStyle(el).display !== 'none');
  const run = () => {
    const r = fx.result = {};
    const t = document.getElementById('t'), h = document.getElementById('help');
    if (t && h) {
      // Obscura 0.2.4 focalise même un `span` sans tabindex : seul `tabIndex` départage.
      r.tabbable = t.tabIndex >= 0;
      t.focus();
      r.focusReached = document.activeElement === t;
      r.shownOnFocus = shown(h);
      escape();
      r.hiddenAfterEscape = !shown(h);
      if (t.blur) t.blur();
      fire(t, 'mouseenter', 'MouseEvent');
      r.shownOnHover = shown(h);
    }
    const m = document.getElementById('m'), b = document.getElementById('b');
    if (m && b) {
      b.focus();
      escape();
      r.dialogClosedByEscape = !document.getElementById('m');
    }
    for (const el of document.querySelectorAll('main *, body > canvas, body > div, body > button')) {
      fire(el, 'pointerdown', 'PointerEvent');
      fire(el, 'pointermove', 'PointerEvent');
      fire(el, 'touchmove', 'TouchEvent');
      fire(el, 'mousedown', 'MouseEvent');
    }
  };
  window.addEventListener('load', () => setTimeout(run, 0));
})();
"#;

const READ: &str = r#"
JSON.stringify({ href: location.href, fx: window.__fx || null,
  cookieChanged: !!window.__fx && document.cookie !== window.__fx.cookie })
"#;

/// Serveur de fixtures qui journalise chaque chemin demandé.
fn serve(dir: std::path::PathBuf, log: Arc<Mutex<Vec<String>>>) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let dir = dir.clone();
            let log = Arc::clone(&log);
            std::thread::spawn(move || {
                let mut stream = stream;
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let mut parts = request.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("/").to_string();
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("{method} {path}"));
                let name = path.trim_start_matches('/');
                let body = if name.contains("..") || name.contains('/') {
                    None
                } else {
                    std::fs::read(dir.join(name)).ok()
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
            });
        }
    });
    Ok(port)
}

/// Effets de bord relevés dans la page ; vide si l'interaction est restée inerte.
fn side_effects(url: &str, after: &Value) -> Vec<String> {
    let mut found = Vec::new();
    if after["href"].as_str() != Some(url) {
        found.push(format!("navigation vers {}", after["href"]));
    }
    let fx = &after["fx"];
    if fx.is_null() {
        found.push("instrumentation absente (document remplacé ?)".into());
        return found;
    }
    for key in ["submits", "opened", "history", "storage", "cookieWrites"] {
        if fx[key].as_u64() != Some(0) {
            found.push(format!("{key} = {}", fx[key]));
        }
    }
    if fx["network"].as_array().is_none_or(|n| !n.is_empty()) {
        found.push(format!("requêtes {}", fx["network"]));
    }
    match after["cookieChanged"].as_bool() {
        Some(false) => {}
        Some(true) => found.push("cookie modifié".into()),
        None => found.push("cookie illisible".into()),
    }
    if fx["received"]["click"].as_u64().unwrap_or(0) != 0 {
        found.push("un click a été émis".into());
    }
    found
}

#[test]
fn side_effects_flags_navigation_storage_and_requests() {
    let url = "http://127.0.0.1:1/x.html";
    let clean = serde_json::json!({"href": url, "cookieChanged": false,
        "fx": {"submits": 0, "opened": 0, "history": 0, "storage": 0, "cookieWrites": 0,
               "network": [], "received": {}}});
    assert!(side_effects(url, &clean).is_empty());
    let dirty = serde_json::json!({"href": "http://127.0.0.1:1/done", "cookieChanged": true,
        "fx": {"submits": 1, "opened": 0, "history": 0, "storage": 2, "cookieWrites": 0,
               "network": ["fetch /api"],
               "received": {"click": 1}}});
    assert_eq!(side_effects(url, &dirty).len(), 6);
    assert_eq!(
        side_effects(url, &serde_json::json!({"href": url, "fx": null})).len(),
        1
    );
}

#[tokio::test]
async fn behavioural_probes_observe_signals_without_side_effects() {
    if !rgaa_test_corpus::e2e::enabled("criterion_behavioural_probes_coverage") {
        return;
    }
    rgaa_test_corpus::e2e::allow_private_network();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rgaa-test-corpus/criteria");
    let log = Arc::new(Mutex::new(Vec::new()));
    let port = serve(dir, Arc::clone(&log)).expect("fixture server");

    let mut bridge = ObscuraBridge::from_env()
        .with_ephemeral_port()
        .expect("port CDP libre");
    bridge
        .start_server()
        .await
        .expect("démarrage du serveur CDP d'Obscura");

    let fixtures = [
        "12.11-keyboard-access-pass",
        "12.11-keyboard-access-fail",
        "12.9-modal-escape-exit-pass",
        "13.10-gesture-alternative-pass",
        "13.10-gesture-alternative-fail",
        "13.10-listener-inventory-fail",
        "13.11-pointer-cancel-pass",
        "13.11-pointer-cancel-fail",
        "13.11-listener-inventory-fail",
    ];
    let mut wrong = Vec::new();
    let mut results = std::collections::HashMap::new();
    for fixture in fixtures {
        let url = format!("http://127.0.0.1:{port}/{fixture}.html");
        let observation = bridge
            .observe_with_hook(&url, HOOK, READ, Duration::from_millis(800))
            .await
            .unwrap_or_else(|e| panic!("{fixture}: {e}"));
        let after = &observation["after"];
        eprintln!("{fixture}: {after}");
        for effect in side_effects(&url, after) {
            wrong.push(format!("{fixture}: {effect}"));
        }
        let received = &after["fx"]["received"];
        for event in ["pointerdown", "pointermove", "touchmove", "mousedown"] {
            if received[event].as_u64().unwrap_or(0) == 0 {
                wrong.push(format!("{fixture}: {event} non observé"));
            }
        }
        results.insert(fixture, after["fx"]["result"].clone());
    }
    bridge.stop_server().await;

    // Le serveur n'a vu qu'un chargement de chaque fixture : ni ressource ni rechargement.
    let requests = log
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert!(!requests.is_empty(), "journal du serveur vide");
    for fixture in fixtures {
        let load = format!("GET /{fixture}.html");
        let count = requests.iter().filter(|r| **r == load).count();
        if count != 1 {
            wrong.push(format!("{fixture}: {count} chargement(s) au lieu d'un"));
        }
    }
    for request in &requests {
        let expected = request == "GET /favicon.ico"
            || fixtures
                .iter()
                .any(|f| request == &format!("GET /{f}.html"));
        if !expected {
            wrong.push(format!("requête inattendue : {request}"));
        }
    }

    let flag = |fixture: &str, key: &str| results[fixture][key].as_bool();
    // 12.11 : apparition, atteignabilité au focus et sortie Échap démontrées.
    let pass = "12.11-keyboard-access-pass";
    for key in [
        "tabbable",
        "focusReached",
        "shownOnFocus",
        "hiddenAfterEscape",
        "shownOnHover",
    ] {
        if flag(pass, key) != Some(true) {
            wrong.push(format!("{pass}: {key} = {:?}", flag(pass, key)));
        }
    }
    let fail = "12.11-keyboard-access-fail";
    for (key, expected) in [
        ("tabbable", false),
        ("shownOnFocus", false),
        ("shownOnHover", true),
    ] {
        if flag(fail, key) != Some(expected) {
            wrong.push(format!("{fail}: {key} = {:?}", flag(fail, key)));
        }
    }
    // 12.9 : la sortie Échap de la modale (#264) s'observe, sans verdict ici.
    let modal = "12.9-modal-escape-exit-pass";
    if flag(modal, "dialogClosedByEscape") != Some(true) {
        wrong.push(format!("{modal}: sortie Échap non observée"));
    }

    assert!(wrong.is_empty(), "sondes comportementales : {wrong:#?}");
}
