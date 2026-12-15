//! `rgaa seo …` à travers le vrai binaire, avec une licence Professional signée par une clé de
//! test : l'évaluation est déterministe, et une URL privée est refusée avant tout appel à Google.
//! L'environnement n'est modifié que sur le processus enfant.

use chrono::{Duration, Utc};
use rgaa_license::{LicenseClaims, LicenseIssuer, Tier};
use std::path::Path;
use std::process::{Command, Output};

const INSTANTANE: &str = r#"{ "date": "2026-12-10", "site": "https://ex.fr/",
  "pages": [ { "url": "https://ex.fr/", "statut": 200,
    "html": "<html lang=\"fr\"><head><title>Accueil</title><link rel=\"canonical\" href=\"https://ex.fr/\"></head><body><main><h1>Bonjour</h1><p>Texte.</p></main></body></html>" } ] }"#;

fn rgaa(dossier: &Path, issuer: &LicenseIssuer, args: &[&str]) -> Output {
    let jeton = issuer
        .sign(&LicenseClaims {
            sub: "org-test".into(),
            tier: Tier::Professional,
            iat: Utc::now() - Duration::days(1),
            exp: Utc::now() + Duration::days(30),
            nbf: None,
            quota: None,
        })
        .unwrap();
    Command::new(env!("CARGO_BIN_EXE_rgaa-cli"))
        .args(args)
        .current_dir(dossier)
        .env("HOME", dossier)
        .env("XDG_CONFIG_HOME", dossier.join("config"))
        .env("RGAA_LICENSE_KEY", jeton)
        .env("RGAA_LICENSE_PUBLIC_KEYS", issuer.public_paserk())
        .env_remove("RGAA_LICENSE_SERVER")
        .env_remove("CREDENTIALS_DIRECTORY")
        .env("RGAA_GOOGLE_API_KEY", "cle-de-test")
        .output()
        .unwrap()
}

#[test]
fn evaluer_est_deterministe_et_collecter_refuse_une_url_privee() {
    let dossier = tempfile::tempdir().unwrap();
    let issuer = LicenseIssuer::generate().unwrap();
    let chemin = dossier.path().join("instantane.json");
    std::fs::write(&chemin, INSTANTANE).unwrap();
    let chemin = chemin.to_str().unwrap();

    let premier = rgaa(
        dossier.path(),
        &issuer,
        &["seo", "evaluer", "--json", chemin],
    );
    let stderr = String::from_utf8_lossy(&premier.stderr);
    let rapport: serde_json::Value = serde_json::from_slice(&premier.stdout)
        .unwrap_or_else(|e| panic!("{e} ; code {:?}, stderr : {stderr}", premier.status.code()));
    let resultats = rapport["resultats"].as_array().cloned().unwrap_or_default();
    assert!(!resultats.is_empty());
    // Code de sortie documenté : 1 s'il y a un `non_conforme`, sinon 0.
    let ecart = resultats.iter().any(|c| c["verdict"] == "non_conforme");
    assert_eq!(
        premier.status.code(),
        Some(i32::from(ecart)),
        "stderr: {stderr}"
    );
    let second = rgaa(
        dossier.path(),
        &issuer,
        &["seo", "evaluer", "--json", chemin],
    );
    assert_eq!(
        premier.stdout, second.stdout,
        "deux évaluations du même instantané diffèrent"
    );

    for url in ["http://127.0.0.1/", "https://u:p@example.com/"] {
        let refus = rgaa(dossier.path(), &issuer, &["seo", "collecter-perf", url]);
        let stderr = String::from_utf8_lossy(&refus.stderr);
        assert_ne!(refus.status.code(), Some(0), "{url} accepté");
        assert!(stderr.contains("publique"), "{url} : {stderr}");
        assert!(
            !stderr.contains("cle-de-test"),
            "la clé apparaît dans l'erreur"
        );
    }

    let refus = rgaa(
        dossier.path(),
        &issuer,
        &["seo", "verifier", "--url", "http://127.0.0.1/"],
    );
    let stderr = String::from_utf8_lossy(&refus.stderr);
    assert_ne!(refus.status.code(), Some(0));
    assert!(stderr.contains("publique"), "{stderr}");
}
