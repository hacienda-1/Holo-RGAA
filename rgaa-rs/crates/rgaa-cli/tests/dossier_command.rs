//! `rgaa audit dossier` (#562) : même dossier et mêmes refus que les outils MCP.

use rgaa_cli::commands::dossier::{executer, DossierCommand};
use rgaa_cli::CliError;
use rgaa_core::{AuditResult, AuditType};
use rgaa_local_store::Storage;
use serde_json::Value;

fn audit(audit_id: &str) -> AuditResult {
    AuditResult {
        echantillon_propose: Vec::new(),
        cost: None,
        audit_run: None,
        audit_id: audit_id.to_owned(),
        navigateur_audit: None,
        url: "https://example.test/".to_owned(),
        pages: Vec::new(),
        site_criteria: Vec::new(),
        total_criteria: 0,
        passed: 0,
        failed: 0,
        na: 0,
        overall_compliance: 0.0,
        taux_global: 0.0,
        coverage_percent: 0.0,
        automatic_verdict_coverage_percent: 0.0,
        test_evidence_coverage_percent: 0.0,
        verified_compliance_percent: 0.0,
        etat_conformite: "partielle".to_owned(),
        duration_ms: 1,
        audit_complete: false,
        audit_type: AuditType::Complet,
        domain_observations: Vec::new(),
        preuves_plugins: Vec::new(),
    }
}

fn creer() -> DossierCommand {
    DossierCommand::Creer {
        client: "Mairie de Test".into(),
        site: "https://example.test/".into(),
        perimetre: "Pages publiques".into(),
        referentiel_version: None,
        moteur_version: None,
        declared_actor: Some("auditrice".into()),
    }
}

fn decider(dossier: &str, reason: &str, detail: Option<&str>) -> DossierCommand {
    DossierCommand::Decider {
        dossier: dossier.into(),
        declared_actor: "auditrice".into(),
        reason: reason.into(),
        evidence_ref: "audit-1#contraste".into(),
        detail: detail.map(str::to_owned),
    }
}

#[test]
fn the_cli_creates_links_decides_and_reads_the_same_dossier() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let store = Storage::new(&directory.path().join("audits.db")).expect("store");
    store.save_audit(&audit("audit-1")).expect("audit");

    let dossier = executer(&store, creer()).expect("create");
    let id = dossier["id"].as_str().expect("id").to_owned();
    assert!(dossier["moteur_version"]
        .as_str()
        .unwrap()
        .starts_with("rgaa-cli "));
    executer(
        &store,
        DossierCommand::Rattacher {
            dossier: id.clone(),
            audit: "audit-1".into(),
            source: None,
        },
    )
    .expect("link");
    executer(
        &store,
        DossierCommand::Etape {
            dossier: id.clone(),
            etape: "tests_guides".into(),
            declared_actor: Some("auditrice".into()),
            reason: Some("étape choisie manuellement".into()),
        },
    )
    .expect("change stage");
    executer(
        &store,
        decider(&id, "Contraste sous 4,5:1", Some(r#"{"critere":"3.2"}"#)),
    )
    .expect("decision");

    let journal = executer(
        &store,
        DossierCommand::Journal {
            dossier: id.clone(),
        },
    )
    .expect("journal");
    assert_eq!(journal["snapshots"][0]["source"], "cli");
    let kinds: Vec<&str> = journal["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["creation", "snapshot_lie", "etape_changee", "decision"]
    );
    assert_eq!(journal["dossier"]["etape"], "tests_guides");
    assert_eq!(journal["events"][2]["detail"]["avant"], "cadrage");
    assert_eq!(journal["events"][3]["detail"]["critere"], "3.2");

    let listed: Value = executer(&store, DossierCommand::Lister { limit: 10 }).expect("list");
    assert_eq!(listed[0]["id"], id.as_str());
}

#[test]
fn a_refused_decision_is_invalid_input_and_writes_nothing() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let store = Storage::new(&directory.path().join("audits.db")).expect("store");
    let id = executer(&store, creer()).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    for command in [
        DossierCommand::Etape {
            dossier: id.clone(),
            etape: "inconnue".into(),
            declared_actor: None,
            reason: None,
        },
        decider(&id, "  ", None),
        decider(&id, "motif", Some(r#"{"cookie":"abc"}"#)),
        decider(&id, "motif", Some("pas du json")),
        decider("absent", "motif", None),
    ] {
        match executer(&store, command) {
            Err(CliError::InvalidInput(_)) => {}
            other => panic!("expected invalid input, got {other:?}"),
        }
    }
    let journal = executer(&store, DossierCommand::Journal { dossier: id }).unwrap();
    assert_eq!(journal["events"].as_array().unwrap().len(), 1);
}
