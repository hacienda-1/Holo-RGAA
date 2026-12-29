use clap::Parser;
use rgaa_cli::commands::echantillon::{journal_par_defaut, lire_journal, run, EchantillonArgs};
use rgaa_core::{echantillon_retenu, AuditResult, EtatEchantillon, PageProposee};

#[derive(Parser)]
struct Cli {
    #[command(flatten)]
    args: EchantillonArgs,
}

fn audit_propose() -> AuditResult {
    let mut audit: AuditResult = serde_json::from_value(serde_json::json!({
        "audit_id": "a", "url": "https://e.test/", "pages": [{
            "url": "https://e.test/", "title": null, "criteria": [],
            "compliance_rate": 0.0, "crawl_depth": 0
        }],
        "total_criteria": 0, "passed": 0, "failed": 0, "na": 0,
        "overall_compliance": 0.0, "taux_global": 0.0, "coverage_percent": 0.0,
        "etat_conformite": "incomplet", "duration_ms": 0
    }))
    .expect("audit JSON");
    audit.echantillon_propose = vec![PageProposee {
        id: "P01".into(),
        page_type: "Page obligatoire".into(),
        url: "https://e.test/".into(),
        justification: "accueil".into(),
    }];
    audit
}

struct Dossier {
    _dir: tempfile::TempDir,
    audit: std::path::PathBuf,
    sortie: std::path::PathBuf,
}

fn dossier() -> Dossier {
    let dir = tempfile::tempdir().expect("tempdir");
    let audit = dir.path().join("audit.json");
    std::fs::write(&audit, serde_json::to_vec(&audit_propose()).unwrap()).unwrap();
    let sortie = dir.path().join("echantillon.json");
    Dossier {
        _dir: dir,
        audit,
        sortie,
    }
}

fn decide(d: &Dossier, extra: &[&str]) -> Result<serde_json::Value, String> {
    let mut argv = vec![
        "echantillon",
        "--input",
        d.audit.to_str().unwrap(),
        "--output",
        d.sortie.to_str().unwrap(),
        "--author",
        "Alice",
    ];
    argv.extend_from_slice(extra);
    let cli = Cli::try_parse_from(argv).map_err(|e| e.to_string())?;
    run(cli.args).map_err(|e| e.to_string())?;
    Ok(serde_json::from_slice(&std::fs::read(&d.sortie).unwrap()).unwrap())
}

#[test]
fn les_decisions_s_ajoutent_au_journal_sans_toucher_l_audit() {
    let d = dossier();
    let avant = std::fs::read(&d.audit).unwrap();
    let sortie = decide(
        &d,
        &[
            "--remplacer",
            "https://e.test/,https://e.test/panier",
            "--justification",
            "gabarit panier absent de l'exploration",
        ],
    )
    .unwrap();
    assert_eq!(sortie["etat"], "remplace");
    assert_eq!(sortie["pages"][1]["url"], "https://e.test/panier");

    let journal_path = journal_par_defaut(&d.audit);
    let journal = std::fs::read(&journal_path).unwrap();
    std::fs::write(&journal_path, journal.strip_suffix(b"\n").unwrap()).unwrap();
    assert_eq!(decide(&d, &["--accepter"]).unwrap()["etat"], "valide");
    assert_eq!(std::fs::read(&d.audit).unwrap(), avant, "audit immuable");
    let journal = lire_journal(&journal_par_defaut(&d.audit)).unwrap();
    assert_eq!(journal.len(), 2);
    assert_eq!(
        echantillon_retenu(&audit_propose(), &journal).etat,
        EtatEchantillon::Valide
    );
}

#[test]
fn les_chemins_aliases_sont_refuses_avant_toute_ecriture() {
    let d = dossier();
    let original = std::fs::read(&d.audit).unwrap();
    let cli = Cli::try_parse_from([
        "echantillon",
        "--input",
        d.audit.to_str().unwrap(),
        "--output",
        d.audit.to_str().unwrap(),
        "--author",
        "Alice",
        "--accepter",
    ])
    .unwrap();
    assert!(run(cli.args).is_err());
    assert_eq!(std::fs::read(&d.audit).unwrap(), original);

    let cli = Cli::try_parse_from([
        "echantillon",
        "--input",
        d.audit.to_str().unwrap(),
        "--decisions",
        d.audit.to_str().unwrap(),
        "--author",
        "Alice",
        "--accepter",
    ])
    .unwrap();
    assert!(run(cli.args).is_err());
    assert_eq!(std::fs::read(&d.audit).unwrap(), original);

    let cli = Cli::try_parse_from([
        "echantillon",
        "--input",
        d.audit.to_str().unwrap(),
        "--decisions",
        d.sortie.to_str().unwrap(),
        "--output",
        d.sortie.to_str().unwrap(),
        "--author",
        "Alice",
        "--accepter",
    ])
    .unwrap();
    assert!(run(cli.args).is_err());
    assert!(!d.sortie.exists());
}

#[test]
fn un_lien_physique_vers_l_audit_est_refuse_avant_ecriture() {
    let d = dossier();
    let original = std::fs::read(&d.audit).unwrap();
    std::fs::hard_link(&d.audit, &d.sortie).unwrap();

    assert!(decide(&d, &["--accepter"])
        .unwrap_err()
        .contains("distinct files"));
    assert_eq!(std::fs::read(&d.audit).unwrap(), original);
    assert!(!journal_par_defaut(&d.audit).exists());
}

#[cfg(unix)]
#[test]
fn les_alias_par_lien_symbolique_sont_refuses() {
    use std::os::unix::fs::symlink;

    let d = dossier();
    let original = std::fs::read(&d.audit).unwrap();
    let alias = d._dir.path().join("audit-alias.json");
    symlink(&d.audit, &alias).unwrap();
    let cli = Cli::try_parse_from([
        "echantillon",
        "--input",
        d.audit.to_str().unwrap(),
        "--output",
        alias.to_str().unwrap(),
        "--author",
        "Alice",
        "--accepter",
    ])
    .unwrap();
    assert!(run(cli.args).is_err());
    assert_eq!(std::fs::read(&d.audit).unwrap(), original);
}

#[cfg(unix)]
#[test]
fn une_sortie_en_lien_symbolique_vers_le_journal_absent_est_refusee() {
    let d = dossier();
    std::os::unix::fs::symlink(journal_par_defaut(&d.audit), &d.sortie).unwrap();

    assert!(decide(&d, &["--accepter"])
        .unwrap_err()
        .contains("symbolic link to a missing file"));
    assert!(!journal_par_defaut(&d.audit).exists());
}

#[test]
fn remplacer_sans_justification_ou_sans_decision_est_refuse() {
    let d = dossier();
    assert!(decide(&d, &["--remplacer", "https://e.test/a"]).is_err());
    assert!(decide(
        &d,
        &["--remplacer", "https://e.test/a", "--justification", " "]
    )
    .is_err());
    assert!(decide(&d, &[]).is_err());
    assert!(decide(&d, &["--accepter", "--remplacer", "https://e.test/a"]).is_err());
    assert!(lire_journal(&journal_par_defaut(&d.audit))
        .unwrap()
        .is_empty());
}
