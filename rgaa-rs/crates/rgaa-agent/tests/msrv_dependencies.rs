//! Guards for the coordinated MSRV / rig / LanceDB / Arrow upgrade (#380).
//!
//! Each test covers one acceptance criterion of the issue and the owner's
//! "stay on latest" decision, so a regression cannot silently reintroduce
//! the obsolete MSRV, pinned crate versions, or obsolete audit ignores.

use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .expect("repo root")
}

fn read(relative: &str) -> String {
    std::fs::read_to_string(repo_root().join(relative))
        .unwrap_or_else(|e| panic!("read {relative}: {e}"))
}

fn workspace_toml() -> String {
    read("rgaa-rs/Cargo.toml")
}

fn toml_value(manifest: &str, key: &str) -> String {
    manifest
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key} = ")))
        .unwrap_or_else(|| panic!("missing {key}"))
        .trim()
        // `{ version = "0.40", ... }` -> `0.40`; a plain `"0.40"` is unchanged.
        .trim_start_matches("{ version = ")
        .trim_start_matches('"')
        .split('"')
        .next()
        .unwrap_or_default()
        .to_string()
}

fn version_tuple(version: &str) -> Vec<u32> {
    version
        .split('.')
        .map(|part| {
            part.parse::<u32>()
                .unwrap_or_else(|e| panic!("version {version}: {e}"))
        })
        .collect()
}

fn at_least(version: &str, minimum: &str) -> bool {
    version_tuple(version) >= version_tuple(minimum)
}

#[test]
fn workspace_msrv_is_at_least_rig_045_requirement() {
    let msrv = toml_value(&workspace_toml(), "rust-version");
    assert!(
        at_least(&msrv, "1.97.1"),
        "workspace rust-version {msrv} is below rig 0.45's MSRV 1.97.1"
    );
}

#[test]
fn toolchain_is_pinned_to_an_exact_latest_stable() {
    let toolchain = read("rgaa-rs/rust-toolchain.toml");
    let channel = toml_value(&toolchain, "channel");
    assert!(
        channel.split('.').count() == 3,
        "toolchain channel must be an exact version, got {channel}"
    );
    assert!(
        at_least(&channel, "1.100.0"),
        "toolchain {channel} is below the latest stable installed (1.100.0)"
    );
}

#[test]
fn agents_and_ci_no_longer_reference_the_180_msrv() {
    let agents = read("AGENTS.md");
    assert!(
        !agents.contains("Rust 1.80+"),
        "AGENTS.md still advertises the obsolete Rust 1.80+ floor"
    );
    let ci = read(".github/workflows/ci.yml");
    assert!(
        !ci.contains("this workspace's 1.80"),
        "ci.yml still documents the obsolete 1.80 MSRV"
    );
}

#[test]
fn rig_lancedb_and_arrow_dependencies_are_aligned() {
    let root = workspace_toml();
    for package in ["rig-core", "rig-agent"] {
        let version = toml_value(&root, package);
        assert!(
            at_least(&version, "0.45"),
            "{package} = {version} is below 0.45"
        );
    }
    let lancedb = toml_value(&root, "lancedb");
    assert!(
        at_least(&lancedb, "0.40"),
        "lancedb = {lancedb} is below 0.40"
    );
    let arrow = toml_value(&root, "arrow");
    assert!(
        at_least(&arrow, "58.4.2"),
        "arrow = {arrow} is below 58.4.2"
    );
    // rig-lancedb 0.45 still pins lancedb ^0.30 / arrow ^58; our code does not
    // use it, so keeping it would force an old duplicate LanceDB tree.
    assert!(
        !root.contains("rig-lancedb"),
        "unused rig-lancedb pin remains"
    );
    assert!(
        !root.contains("rig-memory"),
        "unused rig-memory pin remains"
    );

    let agent = read("rgaa-rs/crates/rgaa-agent/Cargo.toml");
    assert!(
        agent.contains("arrow = { workspace = true, optional = true }"),
        "rgaa-agent must inherit the workspace arrow version"
    );
}

#[test]
fn security_audit_does_not_ignore_patched_zstd_and_lru_advisories() {
    let ci = read(".github/workflows/ci.yml");
    let audit = ci
        .lines()
        .find(|line| line.contains("cargo audit"))
        .expect("cargo audit step");
    for advisory in [
        "RUSTSEC-2026-0391",
        "RUSTSEC-2026-0398",
        "RUSTSEC-2026-0403",
        "RUSTSEC-2026-0253",
        "RUSTSEC-2026-0002",
    ] {
        assert!(
            !audit.contains(advisory),
            "obsolete ignore for {advisory} remains in the audit step"
        );
    }
}

#[test]
fn lockfile_contains_only_patched_zstd_and_lru_versions() {
    let lock = read("rgaa-rs/Cargo.lock");
    let mut packages = lock.split("[[package]]").skip(1);
    for block in &mut packages {
        let name = block
            .lines()
            .find_map(|line| line.strip_prefix("name = "))
            .unwrap_or("")
            .trim_matches('"');
        let version = block
            .lines()
            .find_map(|line| line.strip_prefix("version = "))
            .unwrap_or("")
            .trim_matches('"');
        match name {
            "zstd" if version.starts_with("0.13.") => assert!(
                at_least(version, "0.13.4"),
                "zstd {version} is vulnerable to RUSTSEC-2026-0391"
            ),
            "zstd-safe" if version.starts_with("7.") => assert!(
                at_least(version, "7.4.0"),
                "zstd-safe {version} is vulnerable to RUSTSEC-2026-0398/0403"
            ),
            "lru" => assert!(
                at_least(version, "0.18.2"),
                "lru {version} is vulnerable to RUSTSEC-2026-0253/0002"
            ),
            _ => {}
        }
    }
}
