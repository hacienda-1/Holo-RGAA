//! L'empreinte d'un résultat ne porte que sur sa preuve.

use rgaa_seo::{evaluer, lire, Rapport};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn page(url: &str, titre: &str) -> Value {
    json!({ "url": url, "statut": 200, "html": format!(
        r#"<html lang="fr"><head><title>{titre}</title></head><body><main><h1>{titre}</h1></main></body></html>"#) })
}

fn rapport(date: &str, pages: Vec<Value>) -> Rapport {
    let i = json!({ "date": date, "site": "https://ex.fr/", "pages": pages });
    evaluer(&lire(&serde_json::to_vec(&i).unwrap()).unwrap())
}

fn par_cle(r: &Rapport, sujet: &str) -> BTreeMap<String, String> {
    r.resultats
        .iter()
        .filter(|x| x.sujet == sujet)
        .map(|x| (format!("{}|{}", x.controle, x.valeurs), x.empreinte.clone()))
        .collect()
}

#[test]
fn changer_une_page_ne_change_pas_les_autres() {
    let a = rapport(
        "2026-12-10",
        vec![
            page("https://ex.fr/a", "Titre A"),
            page("https://ex.fr/b", "Titre B"),
        ],
    );
    let b = rapport(
        "2026-12-10",
        vec![
            page("https://ex.fr/a", "Titre A"),
            page("https://ex.fr/b", "Titre B modifié"),
        ],
    );
    let (pa, pb) = (
        par_cle(&a, "https://ex.fr/a"),
        par_cle(&b, "https://ex.fr/a"),
    );
    assert!(!pa.is_empty());
    // Hors contrôles qui comparent des pages (doublons de titre…), tout est identique.
    let communs = pa.iter().filter(|(k, v)| pb.get(*k) == Some(v)).count();
    assert!(communs * 2 > pa.len(), "{communs}/{} inchangés", pa.len());
    assert_ne!(
        par_cle(&a, "https://ex.fr/b"),
        par_cle(&b, "https://ex.fr/b")
    );
}

#[test]
fn meme_preuve_meme_empreinte_quelle_que_soit_la_date() {
    let pages = || vec![page("https://ex.fr/a", "Titre A")];
    let a = rapport("2026-12-10", pages());
    let b = rapport("2027-03-01", pages());
    assert_ne!(a.empreinte_instantane, b.empreinte_instantane);
    let e = |r: &Rapport| {
        r.resultats
            .iter()
            .map(|x| x.empreinte.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(e(&a), e(&b));
    assert!(e(&a).iter().all(|h| h.len() == 64));
}

/// Un contrôle qui ne relève aucune valeur (O05) doit quand même changer d'empreinte avec son
/// verdict, sinon une décision de revue lui survivrait.
#[test]
fn un_nouveau_verdict_change_l_empreinte() {
    let url = "https://ex.fr/a";
    let avec_description = json!({ "url": url, "statut": 200, "html":
        r#"<html lang="fr"><head><title>A</title><meta name="description" content="Texte"></head><body></body></html>"# });
    let o05 = |p: Value| {
        rapport("2026-12-10", vec![p])
            .resultats
            .into_iter()
            .find(|x| x.controle == "O05" && x.sujet == url)
            .expect("O05 évalué")
    };
    let (sans, avec) = (o05(page(url, "A")), o05(avec_description));
    assert_eq!(sans.valeurs, avec.valeurs);
    assert_ne!(sans.verdict, avec.verdict);
    assert_ne!(sans.empreinte, avec.empreinte);
}
