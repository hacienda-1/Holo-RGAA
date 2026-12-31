//! Smoke de distribution (#1050) sur le binaire `rgaa-mcp` réel, en stdio :
//! démarrage sans licence ni secret → `tools/list` → audit statique →
//! résultat → refus de licence (l'« erreur auth » du stdio). Même parcours que
//! `scripts/smoke-mcpb.py` sur le paquet installé, mais à chaque CI.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{json, Value};

#[test]
fn stdio_defaults_to_minimal() {
    smoke(None);
}

#[test]
fn stdio_install_list_audit_result_then_auth_error() {
    smoke(Some("developer"));
}

fn smoke(profile: Option<&str>) {
    let home = tempfile::tempdir().expect("tempdir");
    let mut child = Command::new(env!("CARGO_BIN_EXE_rgaa-mcp"))
        // Environnement vide : ni clé de licence, ni clé LLM, ni configuration de l'hôte.
        .env_clear()
        .envs(profile.map(|name| ("RGAA_MCP_PROFILE", name)))
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("APPDATA", home.path())
        .env("RGAA_OUTPUT_DIR", home.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn rgaa-mcp");
    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel::<Value>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(msg) = serde_json::from_str(&line) {
                let _ = tx.send(msg);
            }
        }
    });
    let call =
        |stdin: &mut std::process::ChildStdin, id: u64, method: &str, params: Value| -> Value {
            let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            writeln!(stdin, "{msg}").expect("write");
            loop {
                let reply = rx
                    .recv_timeout(Duration::from_secs(60))
                    .expect("rgaa-mcp answered in time");
                if reply["id"] == id {
                    return reply;
                }
            }
        };

    let init = call(
        &mut stdin,
        1,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {},
               "clientInfo": {"name": "smoke", "version": "1"}}),
    );
    assert!(
        init["result"]["capabilities"]["tools"].is_object(),
        "{init}"
    );
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    )
    .expect("write");

    let list = call(&mut stdin, 2, "tools/list", json!({}));
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    if profile.is_none() {
        assert!(names.contains(&"catalog.search"), "{names:?}");
        assert!(!names.contains(&"a11y.lint_static"), "{names:?}");
        let refused = call(
            &mut stdin,
            3,
            "tools/call",
            json!({"name": "a11y.lint_static", "arguments": {
                "sources": [{"path": "index.html", "content": "<img>"}]}}),
        );
        assert_eq!(refused["error"]["code"], -32602, "{refused}");
        drop(stdin);
        let _ = child.kill();
        let _ = child.wait();
        return;
    }
    for expected in ["a11y.lint_static", "a11y.analyze"] {
        assert!(names.contains(&expected), "{expected} absent de {names:?}");
    }

    // Audit statique, ouvert au palier gratuit : un résultat, avec un constat.
    let audit = call(
        &mut stdin,
        3,
        "tools/call",
        json!({"name": "a11y.lint_static", "arguments": {
            "sources": [{"path": "index.html", "content": "<img src=\"logo.png\">"}]}}),
    );
    assert!(audit["error"].is_null(), "{audit}");
    assert_ne!(audit["result"]["isError"], true, "{audit}");
    assert!(
        audit["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|t| t.contains("img")),
        "{audit}"
    );

    // Audit complet sans licence : refus JSON-RPC typé, avant tout navigateur.
    let refused = call(
        &mut stdin,
        4,
        "tools/call",
        json!({"name": "a11y.analyze", "arguments": {"url": "http://127.0.0.1:9/"}}),
    );
    assert_eq!(
        refused["error"]["code"],
        rgaa_license::gate::JSONRPC_LICENSE_REQUIRED,
        "{refused}"
    );

    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
}
