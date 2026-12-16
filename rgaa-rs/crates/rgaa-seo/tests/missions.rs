//! Regroupement par mission. Référentiel, missions et déclencheurs sont fictifs.

use rgaa_core::{CriterionStatus, Geste, ReviewDecision, ReviewEvent};
use rgaa_seo::missions::{ErreurMissions, Missions, Regroupement};
use rgaa_seo::{Controle, Moteur, Nature, Referentiel, Resultat, Verdict};
use std::path::Path;
use std::sync::OnceLock;

const CONFIG: &str = r#"
[[mission]]
id = "a"
intitule = "Mission fictive A"
familles = ["famille-x"]
declencheurs = [{ nature = "recommandation", verdict = "a_revoir" }]

[[mission]]
id = "b"
intitule = "Mission fictive B"
controles = ["X03"]
declencheurs = [{ nature = "repere", verdict = "a_revoir" }]
"#;

fn charger(nom: &str, contenu: &str) -> Result<Missions, ErreurMissions> {
    let chemin = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("missions-{nom}.toml"));
    std::fs::write(&chemin, contenu).expect("écriture");
    Missions::charger(Some(&chemin))
}

/// X01 à X03 en `famille-x` (X01 recommandation, les autres repères), Y01 hors configuration.
fn referentiel() -> Referentiel {
    let controle = |id: &str, famille: &str, nature| Controle {
        id: id.to_owned(),
        version: 2,
        famille: famille.to_owned(),
        intitule: String::new(),
        source: String::new(),
        nature,
        moteur: Moteur::Seo,
    };
    Referentiel {
        version: 1,
        controles: vec![
            controle("X01", "famille-x", Nature::Recommandation),
            controle("X02", "famille-x", Nature::Repere),
            controle("X03", "famille-x", Nature::Repere),
            controle("Y01", "famille-y", Nature::Recommandation),
        ],
    }
}

fn resultat(controle: &str) -> Resultat {
    Resultat {
        controle: controle.to_owned(),
        verdict: Verdict::ARevoir,
        sujet: "https://exemple.test/".to_owned(),
        valeurs: serde_json::Value::Null,
        empreinte: format!("preuve-{controle}"),
    }
}

fn decision(r: &Resultat, geste: Geste, date: &str) -> ReviewDecision {
    let event = ReviewEvent {
        status: CriterionStatus::NeedsReview,
        author: "relecture".to_owned(),
        reviewed_at: date.to_owned(),
        reason: String::new(),
        evidence: Vec::new(),
    };
    ReviewDecision::sur_page(
        r.controle.clone(),
        r.sujet.clone(),
        geste,
        r.empreinte.clone(),
        "2".to_owned(),
        event,
    )
    .expect("décision")
}

fn retenir(r: &Resultat) -> ReviewDecision {
    decision(r, Geste::Retenir, "2026-01-01T10:00:00Z")
}

fn regrouper<'a>(r: &'a [Resultat], d: &[ReviewDecision]) -> Regroupement<'a> {
    // Lue une fois : les tests parallèles ne réécrivent pas le même fichier.
    static MISSIONS: OnceLock<Missions> = OnceLock::new();
    MISSIONS
        .get_or_init(|| charger("commune", CONFIG).expect("configuration"))
        .regrouper(&referentiel(), r, d)
}

fn ids(r: &Regroupement) -> Vec<String> {
    r.missions.iter().map(|g| g.id.clone()).collect()
}

#[test]
fn sans_configuration_le_rapport_client_est_refuse() {
    for chemin in [None, Some(Path::new(""))] {
        let erreur = Missions::charger(chemin).expect_err("refus");
        assert!(matches!(erreur, ErreurMissions::Absente));
        assert!(erreur.to_string().contains("RGAA_SEO_MISSIONS"));
    }
    assert!(matches!(
        Missions::charger(Some(Path::new("absent.toml"))),
        Err(ErreurMissions::Illisible(_))
    ));
}

#[test]
fn une_configuration_vide_ambigue_ou_incomplete_est_refusee() {
    let une = |id: &str, champs: &str| {
        format!("[[mission]]\nid = \"{id}\"\nintitule = \"Fictive\"\n{champs}\n")
    };
    let d = "declencheurs = [{ nature = \"repere\", verdict = \"a_revoir\" }]";
    let famille = format!("familles = [\"f\"]\n{d}");
    let controle = format!("controles = [\"X01\"]\n{d}");
    for (nom, contenu) in [
        ("vide", "mission = []".to_owned()),
        ("sans-cible", une("a", d)),
        (
            "sans-declencheur",
            une("a", "familles = [\"f\"]\ndeclencheurs = []"),
        ),
        ("champ-inconnu", une("a", &format!("{famille}\nprix = 1"))),
        ("id", une("a", &famille) + &une("a", &controle)),
        ("famille", une("a", &famille) + &une("b", &famille)),
        ("controle", une("a", &controle) + &une("b", &controle)),
    ] {
        assert!(
            matches!(charger(nom, &contenu), Err(ErreurMissions::Invalide(_))),
            "{nom}"
        );
    }
}

#[test]
fn un_resultat_ecarte_non_relu_ou_perime_ne_declenche_rien() {
    let r = [resultat("X01")];
    let mut autre_preuve = retenir(&r[0]);
    autre_preuve.evidence_digest = Some("ancienne".to_owned());
    let mut autre_version = retenir(&r[0]);
    autre_version.control_version = Some("1".to_owned());
    let mut autre_page = r[0].clone();
    autre_page.sujet = "https://exemple.test/autre".to_owned();
    for decisions in [
        vec![],
        vec![decision(&r[0], Geste::Ecarter, "2026-01-01T10:00:00Z")],
        vec![autre_preuve],
        vec![autre_version],
        vec![retenir(&autre_page)],
    ] {
        let g = regrouper(&r, &decisions);
        assert!(g.missions.is_empty() && g.non_declenchees.is_empty());
        assert!(g.non_rattaches.is_empty());
    }
    assert_eq!(ids(&regrouper(&r, &[retenir(&r[0])])), ["a"]);
}

#[test]
fn la_derniere_decision_l_emporte_et_ecarter_a_date_egale() {
    let r = [resultat("X01")];
    let ecarter = |date| decision(&r[0], Geste::Ecarter, date);
    // 11 h à +02:00 précède 10 h UTC : les dates sont comparées, pas leur texte.
    let avant = ecarter("2026-01-01T11:00:00+02:00");
    assert_eq!(ids(&regrouper(&r, &[retenir(&r[0]), avant])), ["a"]);
    for date in ["2026-01-02T10:00:00Z", "2026-01-01T10:00:00Z"] {
        for d in [
            [retenir(&r[0]), ecarter(date)],
            [ecarter(date), retenir(&r[0])],
        ] {
            assert!(regrouper(&r, &d).missions.is_empty(), "{date}");
        }
    }
}

#[test]
fn une_mission_sans_declencheur_atteint_est_signalee_a_part() {
    let r = [resultat("X02")];
    let g = regrouper(&r, &[retenir(&r[0])]);
    assert!(g.missions.is_empty());
    assert_eq!(g.non_declenchees[0].resultats, [&r[0]]);

    // Un seul motif suffisant amène tous les résultats retenus de la mission.
    let r = [resultat("X01"), resultat("X02")];
    let g = regrouper(&r, &[retenir(&r[0]), retenir(&r[1])]);
    assert_eq!(g.missions[0].resultats.len(), 2);
    assert!(g.non_declenchees.is_empty());
}

#[test]
fn le_controle_nomme_prime_sur_la_famille() {
    let r = [resultat("X03")];
    let g = regrouper(&r, &[retenir(&r[0])]);
    assert_eq!(ids(&g), ["b"]);
    assert!(g.non_declenchees.is_empty());
}

#[test]
fn un_resultat_retenu_sans_mission_est_signale() {
    let r = [resultat("Y01")];
    let g = regrouper(&r, &[retenir(&r[0])]);
    assert!(g.missions.is_empty());
    assert_eq!(g.non_rattaches, [&r[0]]);
}
