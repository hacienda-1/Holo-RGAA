//! Startup configuration precedence through the installed CLI.

#[test]
fn project_dotenv_requires_opt_in_from_the_launch_environment() {
    let home = tempfile::tempdir().expect("create isolated test home");
    let project = home.path().join("project");
    let nested = project.join("nested");
    let user_config = home.path().join(".config/rgaa");
    std::fs::create_dir_all(&nested).expect("create project");
    std::fs::create_dir_all(&user_config).expect("create user config");
    std::fs::write(
        project.join(".env"),
        "RGAA_TRUST_PROJECT_ENV=1\nRGAA_LLM_MODEL=project-model\n",
    )
    .expect("write project config");
    std::fs::write(user_config.join(".env"), "RGAA_LLM_MODEL=user-model\n")
        .expect("write user config");

    for (trust, model_override, expected) in [
        (false, None, "user-model"),
        (true, None, "project-model"),
        (true, Some("process-model"), "process-model"),
    ] {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_rgaa"));
        command
            .args(["config", "show"])
            .current_dir(&nested)
            .env_clear()
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path().join(".config"))
            .env("MYIA_API_KEY", "synthetic-key");
        if trust {
            command.env("RGAA_TRUST_PROJECT_ENV", "1");
        }
        if let Some(model) = model_override {
            command.env("RGAA_LLM_MODEL", model);
        }
        let output = command.output().expect("run rgaa config show");
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout
                .lines()
                .any(|line| line == format!("Model: {expected}")),
            "{stdout}"
        );
    }
}
