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

#[test]
fn score_ia_pose_les_deux_scores_cote_a_cote() {
    let dossier = tempfile::tempdir().unwrap();
    let issuer = LicenseIssuer::generate().unwrap();
    let audit = dossier.path().join("audit.json");
    std::fs::write(
        &audit,
        r#"{"audit_id":"a","url":"https://ex.fr/","pages":[],"total_criteria":0,"passed":0,"failed":0,"na":0,"overall_compliance":0.0,"taux_global":0.0,"coverage_percent":0.0,"etat_conformite":"non conforme","duration_ms":0,
          "domain_observations":[{"domain":"seo","subject_url":"https://ex.fr/","source":"llms.txt","state":"observed","detail":{},"observed_at":"2026-12-01T00:00:00Z","complete":true,"evidence_sha256":null}]}"#,
    )
    .unwrap();
    let observations = dossier.path().join("obs.csv");
    std::fs::write(
        &observations,
        "assistant,date,prompt,reponse,urls_citees\nclaude,2026-12-01,audit,Voir ex.fr,https://ex.fr/a\n",
    )
    .unwrap();
    let sortie = rgaa(
        dossier.path(),
        &issuer,
        &[
            "seo",
            "score-ia",
            "--json",
            "--audit",
            audit.to_str().unwrap(),
            "--observations",
            observations.to_str().unwrap(),
        ],
    );
    let stderr = String::from_utf8_lossy(&sortie.stderr);
    assert_eq!(sortie.status.code(), Some(0), "{stderr}");
    let score: serde_json::Value = serde_json::from_slice(&sortie.stdout).unwrap();
    assert_eq!(score["technical_readiness"]["score"], 100.0);
    assert_eq!(score["observed_visibility"]["score"], 100.0);
    assert_eq!(
        score["observed_visibility"]["couverture"],
        "100/100 sur 1 assistants évalués sur 6"
    );
}

#[test]
fn le_rapport_html_client_affiche_les_scores_aeo_geo() {
    let dossier = tempfile::tempdir().unwrap();
    let issuer = LicenseIssuer::generate().unwrap();
    let audit = dossier.path().join("audit.json");
    std::fs::write(
        &audit,
        r#"{"audit_id":"a","url":"https://ex.fr/","pages":[],"total_criteria":0,"passed":0,"failed":0,"na":0,"overall_compliance":0.0,"taux_global":0.0,"coverage_percent":0.0,"etat_conformite":"non conforme","duration_ms":0,
          "domain_observations":[{"domain":"seo","subject_url":"https://ex.fr/","source":"llms.txt","state":"observed","detail":{},"observed_at":"2026-12-01T00:00:00Z","complete":true,"evidence_sha256":null}]}"#,
    )
    .unwrap();
    let observations = dossier.path().join("obs.csv");
    std::fs::write(
        &observations,
        "assistant,date,prompt,reponse,urls_citees\nclaude,2026-12-01,audit,Voir ex.fr,https://ex.fr/a\n",
    )
    .unwrap();
    let rapport = |extra: &[&str]| {
        let mut args = vec!["audit", "report", "--format", "html", "--input"];
        args.push(audit.to_str().unwrap());
        args.extend_from_slice(extra);
        let sortie = rgaa(dossier.path(), &issuer, &args);
        let stderr = String::from_utf8_lossy(&sortie.stderr).into_owned();
        assert_eq!(sortie.status.code(), Some(0), "{stderr}");
        String::from_utf8(sortie.stdout).unwrap()
    };
    let html = rapport(&["--aeo-observations", observations.to_str().unwrap()]);
    assert!(html.contains("<h2>Score AEO/GEO</h2>"), "{html}");
    assert!(html.contains("100/100 sur 1 assistants évalués sur 6"));
    assert!(html.contains("100/100 sur 1 axes évalués sur 5"));
    assert!(!rapport(&[]).contains("Score AEO/GEO"));

    let refus = rgaa(
        dossier.path(),
        &issuer,
        &[
            "audit",
            "report",
            "--format",
            "json",
            "--input",
            audit.to_str().unwrap(),
            "--aeo-observations",
            observations.to_str().unwrap(),
        ],
    );
    assert_ne!(refus.status.code(), Some(0));
}
