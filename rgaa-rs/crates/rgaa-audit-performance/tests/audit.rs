use rgaa_audit_performance::{AuditeurPerformance, Seuils};
use rgaa_core::CriterionStatus;
use rgaa_obscura::{NetworkCapture, NetworkRequest};
use std::collections::HashMap;

/// Les seuils des fixtures sont fournis par le test, comme le ferait l'agence :
/// le code n'en invente aucun (#611).
const SEUILS_AGENCE: Seuils = Seuils {
    poids_max_octets: Some(2 * 1024 * 1024),
    requetes_max: Some(80),
};

fn req(bytes: u64, kind: &str, content_type: &str, status: Option<u16>) -> NetworkRequest {
    NetworkRequest {
        id: bytes.to_string(),
        url: "https://example.test/a".into(),
        status,
        resource_type: Some(kind.into()),
        transferred_bytes: None,
        decoded_bytes: Some(bytes),
        third_party: false,
        remote_ip: None,
        tls_protocol: None,
        response_headers: HashMap::from([(String::from("Content-Type"), content_type.into())]),
    }
}

fn sans_libelles_de_rendu(json: &str) {
    // R14 : aucune sortie ne présente les mesures comme des indicateurs de rendu.
    for forbidden in ["Core Web Vitals", "LCP", "INP", "CLS"] {
        assert!(
            !json.contains(forbidden),
            "libellé de rendu interdit dans la sortie : {forbidden}"
        );
    }
}

#[test]
fn fixture_legere_passe_et_expose_les_formats() {
    let capture = NetworkCapture {
        content_encoding_collecte: true,

        requests: vec![
            req(100, "Document", "text/html", Some(200)),
            req(200, "Image", "image/avif", Some(200)),
        ],
        cookies: None,
    };
    let rapport = AuditeurPerformance::auditer_avec_seuils(&capture, &SEUILS_AGENCE);
    assert_eq!(rapport.statut, CriterionStatus::Pass);
    assert_eq!(rapport.formats_images, ["image/avif"]);
    assert!(rapport.libelle.contains("octets décompressés"));
    assert!(rapport.libelle.contains("seuils appliqués"));
    sans_libelles_de_rendu(&serde_json::to_string(&rapport).unwrap());
}

#[test]
fn fixture_lourde_echoue_et_ne_revendiqe_pas_des_indicateurs_de_rendu() {
    let capture = NetworkCapture {
        content_encoding_collecte: true,

        requests: vec![
            req(2_000, "Document", "text/html", Some(200)),
            req(
                3 * 1024 * 1024,
                "Script",
                "application/javascript",
                Some(200),
            ),
        ],
        cookies: None,
    };
    let rapport = AuditeurPerformance::auditer_avec_seuils(&capture, &SEUILS_AGENCE);
    assert_eq!(rapport.statut, CriterionStatus::Fail);
    let json = serde_json::to_string(&rapport).unwrap();
    sans_libelles_de_rendu(&json);
}

#[test]
fn redirections_et_echecs_sont_hors_perimetre() {
    let capture = NetworkCapture {
        content_encoding_collecte: true,

        requests: vec![
            req(3 * 1024 * 1024, "Document", "text/html", Some(302)),
            req(
                3 * 1024 * 1024,
                "Script",
                "application/javascript",
                Some(503),
            ),
            req(100, "Document", "text/html", Some(200)),
        ],
        cookies: None,
    };
    let rapport = AuditeurPerformance::auditer_avec_seuils(&capture, &SEUILS_AGENCE);
    assert_eq!(rapport.nombre_requetes, 1);
    assert_eq!(rapport.poids_decompresse, 100);
    assert_eq!(rapport.statut, CriterionStatus::Pass);
}

// -------------------------------------------------------------- seuils (#611)

/// Sans seuil configuré — l'état par défaut du dépôt — le contrôle mesure et
/// reste « à revoir » ; il ne conclut ni conformité ni non-conformité.
#[test]
fn sans_seuils_la_mesure_est_emise_et_le_verdict_est_a_revoir() {
    let capture = NetworkCapture {
        content_encoding_collecte: true,

        requests: vec![
            req(100, "Document", "text/html", Some(200)),
            req(200, "Image", "image/avif", Some(200)),
        ],
        cookies: None,
    };
    let rapport = AuditeurPerformance::auditer(&capture);
    assert_eq!(rapport.statut, CriterionStatus::NeedsReview);
    assert_eq!(rapport.poids_decompresse, 300);
    assert_eq!(rapport.nombre_requetes, 2);
    assert!(rapport
        .libelle
        .contains("à revoir : seuil(s) non configuré(s)"));
    assert!(rapport.libelle.contains("aucun seuil configuré"));
    sans_libelles_de_rendu(&serde_json::to_string(&rapport).unwrap());
}

/// Un dépassement d'un seuil *configuré* est un manquement prouvé : il reste un
/// Fail même si l'autre seuil n'est pas fixé.
#[test]
fn un_seuil_partiel_depasse_echoue_quand_meme() {
    let capture = NetworkCapture {
        content_encoding_collecte: true,

        requests: vec![req(3 * 1024 * 1024, "Document", "text/html", Some(200))],
        cookies: None,
    };
    let poids_seul = Seuils {
        poids_max_octets: Some(2 * 1024 * 1024),
        requetes_max: None,
    };
    let rapport = AuditeurPerformance::auditer_avec_seuils(&capture, &poids_seul);
    assert_eq!(rapport.statut, CriterionStatus::Fail);
    assert!(rapport.libelle.contains("seuil de requêtes non configuré"));
    sans_libelles_de_rendu(&serde_json::to_string(&rapport).unwrap());
}

/// Des mesures dans les limites des seuls seuils configurés ne valident pas les
/// dimensions restées sans seuil : « à revoir », jamais Pass.
#[test]
fn des_seuils_partiels_respectes_ne_passent_pas() {
    let capture = NetworkCapture {
        content_encoding_collecte: true,

        requests: vec![req(100, "Document", "text/html", Some(200))],
        cookies: None,
    };
    let requetes_seules = Seuils {
        poids_max_octets: None,
        requetes_max: Some(80),
    };
    let rapport = AuditeurPerformance::auditer_avec_seuils(&capture, &requetes_seules);
    assert_eq!(rapport.statut, CriterionStatus::NeedsReview);
}

/// Une capture sans requête Document réussie ne prouve rien sur la page :
/// la mesure n'est pas exploitable, quel que soit le seuil.
#[test]
fn capture_sans_document_reussi_n_est_pas_exploitable() {
    let capture = NetworkCapture {
        content_encoding_collecte: true,

        requests: vec![req(100, "Script", "application/javascript", Some(200))],
        cookies: None,
    };
    let rapport = AuditeurPerformance::auditer_avec_seuils(&capture, &SEUILS_AGENCE);
    assert_eq!(rapport.statut, CriterionStatus::NotTested);
    assert!(rapport.libelle.contains("pas exploitable"));
    sans_libelles_de_rendu(&serde_json::to_string(&rapport).unwrap());

    // Et sans seuil du tout : même verdict, la cause est la capture.
    let rapport = AuditeurPerformance::auditer(&capture);
    assert_eq!(rapport.statut, CriterionStatus::NotTested);
}

/// Le fichier embarqué est vide de seuils : `Seuils::builtin()` n'invente rien.
/// Si quelqu'un y écrit une valeur, ce test échoue et la valeur doit être
/// validée comme un choix d'agence ou de référentiel confirmé (#611).
#[test]
fn le_fichier_embarque_n_invente_aucun_seuil() {
    let seuils = Seuils::builtin();
    assert_eq!(seuils, Seuils::default());
}

/// Un fichier d'agence bien formé se lit, valeurs incluses.
#[test]
fn les_seuils_se_lisent_depuis_le_toml_de_l_agence() {
    let seuils =
        Seuils::from_toml("schema_version = 1\npoids_max_octets = 1500000\nrequetes_max = 60\n")
            .expect("seuils bien formés");
    assert_eq!(seuils.poids_max_octets, Some(1_500_000));
    assert_eq!(seuils.requetes_max, Some(60));
}

#[test]
fn le_controle_est_declare_en_donnees() {
    let declaration: toml::Value =
        toml::from_str(include_str!("../controles.toml")).expect("controles.toml");
    let controle = &declaration["controles"][0];
    assert_eq!(controle["id"].as_str(), Some("perf.structure"));
    assert_eq!(controle["automatisation"].as_str(), Some("automatique"));
    assert!(controle["capture"].as_str().is_some_and(|s| !s.is_empty()));
    // Les seuils sont déclarés comme données, séparées du code (#611).
    assert_eq!(controle["seuils"].as_str(), Some("seuils.toml"));
}
