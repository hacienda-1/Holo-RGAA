#![cfg(feature = "dev-explore")]

use std::process::Command;

#[test]
fn explore_ignores_dotenv_when_selecting_obscura() {
    let temp = tempfile::tempdir().expect("create isolated test directory");
    let project = temp.path().join("project");
    let config = temp.path().join("config");
    std::fs::create_dir(&project).unwrap();
    std::fs::create_dir_all(config.join("rgaa")).unwrap();
    std::fs::write(project.join(".env"), "RGAA_OBSCURA_BIN=./missing-obscura\n").unwrap();
    std::fs::write(
        config.join("rgaa/.env"),
        "RGAA_OBSCURA_BIN=./missing-obscura\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_rgaa-cli"))
        .args(["explore", "https://example.com"])
        .env_clear()
        .env("HOME", temp.path())
        .env("XDG_CONFIG_HOME", &config)
        .current_dir(&project)
        .output()
        .expect("run rgaa-cli");

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("pass --executable-path"),
        "{output:?}"
    );
}
