//! Audit RGESN complet sur un jeu témoin local (ticket #612 AC, P2).
//!
//! Aucun réseau, aucun secret, aucun navigateur : la capture est un fichier
//! JSON du dépôt. Les défauts du service témoin sont connus et attendus ; un
//! changement de verdict est donc un échec de test, pas une surprise en prod.

use rgaa_audit_rgesn::rapport_markdown::rendre;
use rgaa_audit_rgesn::RapportRgesn;
use rgaa_obscura::NetworkCapture;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
struct Attendu {
    #[allow(dead_code)]
    commentaire: String,
    criteres: BTreeMap<String, AttenduCritere>,
}

#[derive(Debug, Deserialize)]
struct AttenduCritere {
    statut: String,
    motifs: Vec<String>,
}

fn capture_temoin() -> NetworkCapture {
    serde_json::from_str(include_str!("witness/capture.json"))
        .expect("jeu de preuves témoin valide")
}

#[test]
fn audit_complet_sur_le_jeu_temoin_sans_reseau() {
    let attendu: Attendu =
        serde_json::from_str(include_str!("witness/attendu.json")).expect("attendu valide");
    let rapport = RapportRgesn::auditer(Some(&capture_temoin()), None);

    assert_eq!(rapport.criteres.len(), 78);
    assert!(rapport
        .empreinte_capture
        .as_deref()
        .is_some_and(|empreinte| empreinte.starts_with("sha256:")));

    for (id, critere_attendu) in &attendu.criteres {
        let critere = rapport
            .criteres
            .iter()
            .find(|c| c.id == *id)
            .unwrap_or_else(|| panic!("{id} absent du rapport"));
        assert_eq!(
            serde_json::to_value(&critere.statut).unwrap().as_str(),
            Some(critere_attendu.statut.as_str()),
            "verdict inattendu pour {id}"
        );
        let codes: Vec<&str> = critere.motifs.iter().map(|motif| motif.code).collect();
        for code in &critere_attendu.motifs {
            assert!(
                codes.contains(&code.as_str()),
                "{id} : motif {code} attendu"
            );
        }
    }

    // Le rapport ne porte aucun secret de la capture témoin.
    let sortie = serde_json::to_string(&rapport).expect("rapport sérialisable");
    assert!(!sortie.contains("secret-ne-doit-pas-apparaitre"));
    assert!(!sortie.contains("\"score\""));
}

#[test]
fn le_rapport_markdown_du_jeu_temoin_est_lisible_sans_score() {
    let rapport = RapportRgesn::auditer(Some(&capture_temoin()), None);
    let markdown = rendre(&rapport);
    assert_eq!(markdown.matches("| `rgesn:").count(), 78);
    assert!(markdown.contains("non conforme"));
    assert!(markdown.contains("activer la compression"));
    assert!(!markdown.contains("secret-ne-doit-pas-apparaitre"));
    assert!(!markdown.contains("Core Web Vitals"));
}
