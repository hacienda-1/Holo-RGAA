//! #830 (F-AR-1) : propositions de seeds et d'axes par le modèle, reçues sous
//! forme structurée et rejouées depuis une cassette déterministe (sans horloge ni réseau).

use rgaa_research::propositions::{
    depuis_cassette, extraire_propositions, ErreurPropositions, MAX_CASSETTE_BYTES,
};

#[test]
fn propositions_structurees_sont_validees_et_dedupliquees() {
    let json = r#"{
        "seeds": ["livre audio", " livre audio ", "podcast français"],
        "axes": ["comparatif", "comparatif", "guide d'achat"]
    }"#;
    let propositions = extraire_propositions(json).expect("cassette valide");
    assert_eq!(propositions.seeds, ["livre audio", "podcast français"]);
    assert_eq!(propositions.axes, ["comparatif", "guide d'achat"]);
    assert_eq!(extraire_propositions(json).expect("rejeu"), propositions);
}

#[test]
fn propositions_refusent_champs_fabriques_et_valeurs_invalides() {
    for json in [
        r#"{"seeds":["a"],"axes":["b"],"prix":1}"#,
        r#"{"seeds":["a"],"axes":["b"],"statut":"approved"}"#,
        r#"{"seeds":["a"],"axes":["b"],"validation":true}"#,
        r#"{"seeds":["  "],"axes":["b"]}"#,
        r#"{"seeds":["a"],"axes":[]}"#,
        r#"{"seeds":[]}"#,
        r#"{"seeds":["a"],"axes":["b"]} trailing"#,
    ] {
        assert!(
            extraire_propositions(json).is_err(),
            "devrait refuser : {json}"
        );
    }
}

#[tokio::test]
async fn cassette_deterministe_bornee_et_sans_reseau() {
    let dir = tempfile::tempdir().expect("répertoire temporaire");
    let cassette = dir.path().join("propositions.json");
    std::fs::write(
        &cassette,
        r#"{"seeds":["livre audio"],"axes":["comparatif"]}"#,
    )
    .expect("écriture cassette");

    let propositions = depuis_cassette(&cassette).await.expect("cassette lue");
    assert_eq!(propositions.seeds, ["livre audio"]);
    assert_eq!(propositions.axes, ["comparatif"]);

    let trop_grosse = dir.path().join("trop-grosse.json");
    std::fs::write(&trop_grosse, vec![b' '; MAX_CASSETTE_BYTES + 1])
        .expect("écriture cassette trop grosse");
    assert!(matches!(
        depuis_cassette(&trop_grosse).await,
        Err(ErreurPropositions::TropVolumineuse)
    ));
    assert!(matches!(
        depuis_cassette(&dir.path().join("absente.json")).await,
        Err(ErreurPropositions::Lecture(_))
    ));
}
