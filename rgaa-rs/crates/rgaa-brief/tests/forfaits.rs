//! #832 : le brief final intègre les forfaits dérivés d'opportunités Auto Research
//! via `rgaa-catalogue`, sans jamais calculer ni inventer de prix.

use chrono::{DateTime, NaiveDate, Utc};
use rgaa_brief::{assemble, Compte, Passage};
use rgaa_catalogue::{Catalogue, FourchettePrix, Offre, Validation};
use rgaa_opportunites::{
    forfait::{BaseCompetences, Competence, ErreurForfait, Forfaits},
    Opportunite,
};

fn validation() -> Validation {
    Validation {
        relecteur: "relectrice-fixture".into(),
        date: DateTime::<Utc>::from_timestamp(0, 0).expect("date fixture"),
    }
}

fn offre() -> Offre {
    Offre {
        id: "offre-fixture".into(),
        intitule: "Audit de référencement".into(),
        description: "Forfait validé".into(),
        unite: "forfait".into(),
        validation: Some(validation()),
        prix: Some(FourchettePrix {
            minimum: 1500,
            maximum: 2500,
            devise: "EUR".into(),
            validation: Some(validation()),
        }),
    }
}

fn opportunite(offre: Offre) -> Opportunite {
    Opportunite {
        regle_id: "seo-striking-distance".into(),
        offre: offre.clone(),
        actif: "https://client.test/".into(),
        levier_id: "levier-fixture".into(),
        pourquoi_maintenant: None,
        preuves: vec!["sha256:abcdef".into()],
        impact_relecteur: None,
        proposition_impact_machine: None,
        prix: offre.prix,
        blockers: Vec::new(),
    }
}

fn brief() -> rgaa_brief::Brief {
    assemble(
        &Compte {
            nom: "Client test".into(),
            prospect: false,
            mandat: true,
            actifs: vec!["https://client.test/".into()],
        },
        &Passage {
            date: NaiveDate::from_ymd_opt(2026, 12, 1).expect("date fixture"),
            constats: vec![],
        },
        None,
        &[],
        NaiveDate::from_ymd_opt(2026, 12, 10).expect("date fixture"),
    )
}

#[test]
fn brief_inclut_les_forfaits_du_catalogue_sans_prix_invente() {
    let catalogue = Catalogue {
        offres: vec![offre()],
    };
    let base = BaseCompetences {
        competences: vec![Competence {
            id: "seo-technique".into(),
            offres: vec!["offre-fixture".into()],
            disponibles: 2,
        }],
    };
    let opportunites = vec![opportunite(offre())];
    let forfaits = Forfaits::depuis_opportunites(&opportunites, &catalogue, Some(&base))
        .expect("forfaits du catalogue");
    assert_eq!(forfaits.len(), 1);

    let rendu = brief().avec_forfaits(forfaits).to_markdown();
    assert!(rendu.contains("## Forfaits proposés"), "{rendu}");
    assert!(rendu.contains("Audit de référencement"), "{rendu}");
    assert!(rendu.contains("offre-fixture"), "{rendu}");
    assert!(rendu.contains("1500–2500 EUR"), "{rendu}");
    assert!(rendu.contains("seo-technique"), "{rendu}");
    assert!(rendu.contains("sha256:abcdef"), "{rendu}");
}

#[test]
fn brief_sans_prix_valide_n_en_invente_pas() {
    let mut sans_prix = offre();
    sans_prix.prix = None;
    let catalogue = Catalogue {
        offres: vec![sans_prix.clone()],
    };
    let opportunites = vec![opportunite(sans_prix)];
    let forfaits = Forfaits::depuis_opportunites(&opportunites, &catalogue, None)
        .expect("forfaits du catalogue");
    assert_eq!(forfaits[0].prix, None);

    let rendu = brief().avec_forfaits(forfaits).to_markdown();
    assert!(rendu.contains("prix catalogue non validé"), "{rendu}");
    assert!(!rendu.contains("1500"), "{rendu}");
}

#[test]
fn brief_refuse_une_offre_non_citable() {
    let catalogue = Catalogue { offres: vec![] };
    let opportunites = vec![opportunite(offre())];
    let erreur = brief()
        .avec_forfaits_depuis_opportunites(&opportunites, &catalogue, None)
        .expect_err("offre absente du catalogue");
    assert_eq!(
        erreur,
        ErreurForfait::OffreNonCitable("offre-fixture".into())
    );
}
