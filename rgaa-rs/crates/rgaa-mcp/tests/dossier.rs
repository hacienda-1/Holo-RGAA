//! Dossier de mission (#562, tranche 2) : les outils `dossier.*` sur le stockage
//! Local, la reprise après redémarrage et le contrat de schéma versionné.

use std::collections::BTreeSet;
use std::sync::Arc;

use rgaa_core::{AuditResult, AuditType};
use rgaa_local_store::{Dossier, DossierEvent, DOSSIER_SCHEMA_VERSION};
use rgaa_mcp::registry::{self, CapabilityProfile};
use rgaa_mcp::server::{
    AuditStorageService, LocalAuditStorage, NoOpStorageService, OrchestrationService,
    RemediationServiceImpl,
};
use rgaa_mcp::{
    DossierCreerInput, DossierDecisionInput, DossierEtapeInput, DossierListerInput,
    DossierRattacherInput, DossierRefInput, LazyObscuraBridge, ObscuraAnalyzeService,
    ObscuraGuidedService, ToolServer,
};
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{json, Value};

fn server(storage: Arc<dyn AuditStorageService>) -> ToolServer {
    // Never started: no dossier tool touches the browser.
    let bridge = Arc::new(LazyObscuraBridge::new(
        rgaa_obscura::ObscuraBridge::with_binary_path("/nonexistent/obscura-binary".into()),
    ));
    ToolServer::new(
        Arc::new(ObscuraAnalyzeService::new(Arc::clone(&bridge))),
        Arc::new(RemediationServiceImpl::default()),
        Arc::new(ObscuraGuidedService::new(bridge)),
        Arc::new(OrchestrationService::new()),
        storage,
    )
    .with_license(Arc::new(rgaa_license::LicenseGate::unrestricted()))
}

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

fn creer() -> DossierCreerInput {
    DossierCreerInput {
        client: "Mairie de Test".into(),
        site: "https://example.test/".into(),
        perimetre: "Pages publiques".into(),
        referentiel_version: None,
        moteur_version: None,
        declared_actor: Some("auditrice".into()),
    }
}

fn decision(reason: &str, detail: Option<Value>) -> impl Fn(&str) -> DossierDecisionInput + '_ {
    move |dossier_id| DossierDecisionInput {
        dossier_id: dossier_id.to_owned(),
        declared_actor: "auditrice".into(),
        reason: reason.to_owned(),
        evidence_ref: "audit-1#contraste".into(),
        detail: detail.clone(),
    }
}

/// No MCP tool records a decision (owner decision, #562): the CLI does, through this same operation.
async fn decider(
    storage: &Arc<dyn AuditStorageService>,
    input: DossierDecisionInput,
) -> Result<Value, String> {
    storage
        .local_store(rgaa_mcp::tools::dossier::noter_arbitrage(input))
        .await
}

async fn journal(server: &ToolServer, dossier_id: &str) -> Value {
    server
        .dossier_journal(Parameters(DossierRefInput {
            dossier_id: dossier_id.to_owned(),
        }))
        .await
        .expect("journal")
        .0
}

#[tokio::test]
async fn a_dossier_is_resumed_after_a_restart_with_its_audit_and_decision() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("audits.db");
    let storage = Arc::new(LocalAuditStorage::new(path.clone()));
    storage.save_audit(&audit("audit-1")).await.expect("audit");
    let storage: Arc<dyn AuditStorageService> = storage;
    let first = server(Arc::clone(&storage));

    let dossier = first
        .dossier_creer(Parameters(creer()))
        .await
        .expect("create")
        .0;
    let id = dossier["id"].as_str().expect("id").to_owned();
    assert_eq!(dossier["etape"], "cadrage");
    assert_eq!(dossier["referentiel_version"], "RGAA 4.1.2");

    let linked = first
        .dossier_rattacher_audit(Parameters(DossierRattacherInput {
            dossier_id: id.clone(),
            audit_id: "audit-1".into(),
            source: None,
        }))
        .await
        .expect("link")
        .0;
    assert_eq!(linked["snapshots"][0]["audit_id"], "audit-1");
    assert_eq!(linked["snapshots"][0]["source"], "mcp");

    let recorded = decider(&storage, decision("Contraste sous 4,5:1", None)(&id))
        .await
        .expect("decision");
    assert_eq!(recorded["evenement"]["kind"], "decision");

    // A new process on the same file: the same dossier, snapshot and decision.
    let second = server(Arc::new(LocalAuditStorage::new(path)));
    let listed = second
        .dossier_lister(Parameters(DossierListerInput { limit: 10 }))
        .await
        .expect("list")
        .0;
    assert_eq!(listed[0]["id"], id.as_str());
    let resumed = journal(&second, &id).await;
    assert_eq!(resumed["dossier"]["id"], id.as_str());
    assert_eq!(resumed["snapshots"].as_array().unwrap().len(), 1);
    let kinds: Vec<&str> = resumed["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["creation", "snapshot_lie", "decision"]);
    let last = &resumed["events"][2];
    assert_eq!(last["declared_actor"], "auditrice");
    assert_eq!(last["reason"], "Contraste sous 4,5:1");
    assert_eq!(last["evidence_ref"], "audit-1#contraste");
}

#[tokio::test]
async fn a_decision_without_reason_or_with_a_secret_is_refused_and_leaves_no_event() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let storage: Arc<dyn AuditStorageService> =
        Arc::new(LocalAuditStorage::new(directory.path().join("audits.db")));
    let server = server(Arc::clone(&storage));
    let id = server
        .dossier_creer(Parameters(creer()))
        .await
        .expect("create")
        .0["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let no_reason = decider(&storage, decision("  ", None)(&id))
        .await
        .expect_err("a decision needs a justification");
    assert!(no_reason.contains("invalid dossier:"), "{no_reason}");
    let secret = decider(
        &storage,
        decision("motif", Some(json!({"session_cookie": "abc"})))(&id),
    )
    .await
    .expect_err("a secret never reaches the journal");
    assert!(secret.contains("invalid dossier:"), "{secret}");

    let events = journal(&server, &id).await["events"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(events, 1, "only the creation event");
}

#[tokio::test]
async fn unknown_dossier_or_audit_is_refused_and_other_backends_say_local_only() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let local = server(Arc::new(LocalAuditStorage::new(
        directory.path().join("audits.db"),
    )));
    let missing = local
        .dossier_journal(Parameters(DossierRefInput {
            dossier_id: "absent".into(),
        }))
        .await
        .err()
        .expect("unknown dossier");
    assert!(
        missing.message.starts_with("INVALID_INPUT: ") && missing.message.contains("not found"),
        "{}",
        missing.message
    );
    let id = local.dossier_creer(Parameters(creer())).await.unwrap().0["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let unknown_audit = local
        .dossier_rattacher_audit(Parameters(DossierRattacherInput {
            dossier_id: id,
            audit_id: "absent".into(),
            source: None,
        }))
        .await
        .err()
        .expect("unknown audit");
    assert!(
        unknown_audit.message.contains("not found"),
        "{}",
        unknown_audit.message
    );

    let without = server(Arc::new(NoOpStorageService));
    let refused = without
        .dossier_creer(Parameters(creer()))
        .await
        .err()
        .expect("no dossier outside the Local store");
    assert!(
        refused.message.contains("stockage Local"),
        "{}",
        refused.message
    );
}

fn shape(tool: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let schema = registry::entry(tool)
        .and_then(|entry| entry.route())
        .unwrap_or_else(|| panic!("{tool} is registered and routed"))
        .input_schema;
    let names = |key: &str| -> BTreeSet<String> {
        match schema.get(key) {
            Some(Value::Object(map)) => map.keys().cloned().collect(),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| item.as_str().unwrap().to_owned())
                .collect(),
            _ => BTreeSet::new(),
        }
    };
    (names("properties"), names("required"))
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// The schemas an agent already depends on are pinned: changing one is a
/// deliberate act (bump `DOSSIER_SCHEMA_VERSION` for the stored shape).
#[test]
fn the_dossier_tool_schemas_are_pinned() {
    assert_eq!(
        shape("dossier.creer"),
        (
            set(&[
                "client",
                "site",
                "perimetre",
                "referentiel_version",
                "moteur_version",
                "declared_actor"
            ]),
            set(&["client", "site", "perimetre"])
        )
    );
    assert_eq!(shape("dossier.lister"), (set(&["limit"]), set(&[])));
    assert_eq!(
        shape("dossier.rattacher_audit"),
        (
            set(&["dossier_id", "audit_id", "source"]),
            set(&["dossier_id", "audit_id"])
        )
    );
    // Owner decision (#562): no MCP tool records a dossier decision.
    assert!(!ToolServer::tool_names().contains(&"dossier.noter_arbitrage"));
    assert_eq!(
        shape("dossier.journal"),
        (set(&["dossier_id"]), set(&["dossier_id"]))
    );
    assert_eq!(
        shape("dossier.changer_etape"),
        (set(&["dossier_id", "etape"]), set(&["dossier_id", "etape"]))
    );
    assert_eq!(
        shape("dossier.lister_pieces"),
        (set(&["dossier_id"]), set(&["dossier_id"]))
    );
}

#[tokio::test]
async fn the_journal_replays_into_the_versioned_store_types() {
    assert_eq!(DOSSIER_SCHEMA_VERSION, 1, "a new version needs a migration");
    let directory = tempfile::tempdir().expect("temporary directory");
    let server = server(Arc::new(LocalAuditStorage::new(
        directory.path().join("audits.db"),
    )));
    let id = server.dossier_creer(Parameters(creer())).await.unwrap().0["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let read = journal(&server, &id).await;

    let keys = |value: &Value| -> BTreeSet<String> {
        value.as_object().unwrap().keys().cloned().collect()
    };
    assert_eq!(keys(&read), set(&["dossier", "snapshots", "events"]));
    assert_eq!(
        keys(&read["dossier"]),
        set(&[
            "id",
            "schema_version",
            "client",
            "site",
            "perimetre",
            "referentiel_version",
            "moteur_version",
            "etape",
            "created_at",
            "updated_at"
        ])
    );
    assert_eq!(
        keys(&read["events"][0]),
        set(&[
            "seq",
            "dossier_id",
            "kind",
            "declared_actor",
            "reason",
            "evidence_ref",
            "detail",
            "created_at"
        ])
    );
    let dossier: Dossier = serde_json::from_value(read["dossier"].clone()).expect("replay dossier");
    assert_eq!(dossier.schema_version, DOSSIER_SCHEMA_VERSION);
    let events: Vec<DossierEvent> =
        serde_json::from_value(read["events"].clone()).expect("replay events");
    assert_eq!(events.len(), 1);
    assert!(dossier.moteur_version.starts_with("rgaa-mcp "));
}

#[tokio::test]
async fn changing_a_stage_records_the_manual_choice_in_the_journal() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let server = server(Arc::new(LocalAuditStorage::new(
        directory.path().join("audits.db"),
    )));
    let id = server.dossier_creer(Parameters(creer())).await.unwrap().0["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let changed = server
        .dossier_changer_etape(Parameters(DossierEtapeInput {
            dossier_id: id.clone(),
            etape: "tests_guides".into(),
        }))
        .await
        .expect("change stage")
        .0;
    assert_eq!(changed["etape"], "tests_guides");
    let events = journal(&server, &id).await["events"].clone();
    assert_eq!(
        events[1]["detail"],
        json!({"avant": "cadrage", "apres": "tests_guides"})
    );
    assert!(events[1]["reason"].is_null());
}

#[tokio::test]
async fn an_unknown_stage_is_refused_and_names_every_accepted_value() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let server = server(Arc::new(LocalAuditStorage::new(
        directory.path().join("audits.db"),
    )));
    let id = server.dossier_creer(Parameters(creer())).await.unwrap().0["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let error = server
        .dossier_changer_etape(Parameters(DossierEtapeInput {
            dossier_id: id,
            etape: "inconnue".into(),
        }))
        .await
        .expect_err("unknown stage");
    for etape in rgaa_local_store::EtapeDossier::ALL {
        assert!(
            error.message.contains(etape.as_str()),
            "{etape:?} missing from: {}",
            error.message
        );
    }
}

/// `minimal` stays at its 8-tool target, like `a11y.valider_echantillon`.
#[test]
fn the_dossier_tools_are_in_the_a11y_profile_and_not_in_minimal() {
    for name in [
        "dossier.creer",
        "dossier.lister",
        "dossier.rattacher_audit",
        "dossier.journal",
        "dossier.changer_etape",
        "dossier.lister_pieces",
    ] {
        let entry = registry::entry(name).expect("registered");
        assert!(CapabilityProfile::A11y.includes(entry), "{name}");
        assert!(!CapabilityProfile::Minimal.includes(entry), "{name}");
        assert_eq!(
            CapabilityProfile::narrowest_for(entry),
            CapabilityProfile::A11y
        );
    }
}

/// #564 : les pièces d'un dossier sont relues avec leur empreinte et leur statut, jamais comptées
/// comme vérifiées sans analyse, et un dossier inconnu est refusé.
#[tokio::test]
async fn the_pieces_of_a_dossier_are_listed_and_never_counted_as_verified() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let base = directory.path().join("audits.db");
    let server = server(Arc::new(LocalAuditStorage::new(base.clone())));
    let id = server.dossier_creer(Parameters(creer())).await.unwrap().0["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let lister = |dossier_id: String| {
        server.dossier_lister_pieces(Parameters(DossierRefInput { dossier_id }))
    };

    let vide = lister(id.clone()).await.expect("dossier sans pièce").0;
    assert_eq!(vide["pieces"], json!([]));
    assert_eq!(vide["nombre_verifiees"], 0);

    let octets = b"%PDF-1.7\nv1\n%%EOF\n";
    let admise = rgaa_core::piece::admettre(
        "declaration.pdf",
        octets,
        &rgaa_core::piece::Limites::default(),
    )
    .expect("pdf admis");
    rgaa_local_store::Storage::new(&base)
        .expect("stockage")
        .ajouter_piece(&id, &admise, octets, "import_dir:test", Some("déclaration"))
        .expect("pièce ajoutée");

    let lues = lister(id).await.expect("pièces").0;
    assert_eq!(lues["nombre_verifiees"], 0);
    assert_eq!(lues["pieces"].as_array().unwrap().len(), 1);
    assert_eq!(lues["pieces"][0]["nom"], "declaration.pdf");
    assert_eq!(lues["pieces"][0]["sha256"].as_str().unwrap().len(), 64);
    assert_eq!(lues["pieces"][0]["description"], "déclaration");
    assert!(lues["pieces"][0].get("contenu").is_none());

    assert!(lister("inconnu".to_owned()).await.is_err());
}
