//! Connecteurs à clé d'API (PSI, CrUX) et lectures Search Console ajoutées pour
//! le domaine `seo`, contre un serveur local : aucun appel réel.

use axum::{extract::Request, http::StatusCode, response::IntoResponse, Json, Router};
use chrono::NaiveDate;
use rgaa_connecteurs::*;
use serde_json::json;
use std::sync::{Arc, Mutex};
use url::Url;
use uuid::Uuid;

const CLE: &str = "AIza-cle-tres-secrete";

type Recus = Arc<Mutex<Vec<(String, String, String)>>>;

async fn serveur() -> (String, Recus) {
    let recus = Recus::default();
    let partage = recus.clone();
    let routes = Router::new().fallback(move |requete: Request| {
        let recus = partage.clone();
        async move {
            let chemin = requete.uri().to_string();
            let cle = requete
                .headers()
                .get("x-goog-api-key")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            let corps = axum::body::to_bytes(requete.into_body(), 1 << 16)
                .await
                .unwrap();
            let corps = String::from_utf8(corps.to_vec()).unwrap();
            let introuvable = corps.contains("sans-trafic");
            recus.lock().unwrap().push((chemin.clone(), cle, corps));
            if introuvable {
                return StatusCode::NOT_FOUND.into_response();
            }
            if chemin.starts_with("/psi/runPagespeed") {
                Json(json!({ "lighthouseResult": { "categories": {}, "audits": {} } }))
                    .into_response()
            } else {
                Json(json!({ "record": { "metrics": {} } })).into_response()
            }
        }
    });
    let ecoute = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", ecoute.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(ecoute, routes).await.unwrap() });
    (base, recus)
}

fn catalogue(base: &str) -> Catalogue {
    Catalogue::charger(
        &CATALOGUE
            .replace(
                "https://www.googleapis.com/pagespeedonline/v5/",
                &format!("{base}/psi/"),
            )
            .replace(
                "https://chromeuxreport.googleapis.com/v1/",
                &format!("{base}/crux/"),
            ),
    )
    .unwrap()
}

#[tokio::test]
async fn pagespeed_et_crux_passent_la_cle_en_en_tete_jamais_dans_l_url() {
    let (base, recus) = serveur().await;
    let client = ClientCle::new(&catalogue(&base), CleApi::new(CLE).unwrap()).unwrap();
    let url = Url::parse("https://ex.fr/page").unwrap();

    client.pagespeed(&url, Strategie::Mobile).await.unwrap();
    assert!(client
        .crux(&CibleCrux::Origine(url.clone()))
        .await
        .unwrap()
        .is_some());
    let sans = Url::parse("https://sans-trafic.fr/").unwrap();
    assert!(client.crux(&CibleCrux::Url(sans)).await.unwrap().is_none());

    let recus = recus.lock().unwrap();
    assert_eq!(recus.len(), 3);
    for (chemin, cle, _) in recus.iter() {
        assert_eq!(cle, CLE);
        assert!(!chemin.contains(CLE), "clé dans l'URL : {chemin}");
    }
    assert!(recus[0].0.contains("strategy=MOBILE"));
    assert!(recus[0].0.contains("category=SEO"));
    assert_eq!(recus[1].0, "/crux/records:queryRecord");
    assert!(recus[1].2.contains("\"origin\":\"https://ex.fr\""));
}

#[tokio::test]
async fn pagespeed_refuse_une_url_hors_http() {
    let (base, _) = serveur().await;
    let client = ClientCle::new(&catalogue(&base), CleApi::new(CLE).unwrap()).unwrap();
    let fichier = Url::parse("file:///etc/passwd").unwrap();
    assert!(matches!(
        client.pagespeed(&fichier, Strategie::Desktop).await,
        Err(Erreur::Demande(_))
    ));
}

#[test]
fn la_cle_ne_s_affiche_jamais() {
    let cle = CleApi::new(format!("  {CLE}\n")).unwrap();
    assert_eq!(format!("{cle:?}"), "CleApi(***)");
    assert!(CleApi::new("   ").is_err());
    assert!(CleApi::new("a b").is_err());
}

#[test]
fn un_connecteur_a_cle_ne_porte_pas_de_scope_et_n_a_pas_de_consentement() {
    let avec_scope = CATALOGUE.replace(
        "id = \"pagespeed\"\nactif = true\ncle_api = true",
        "id = \"pagespeed\"\nactif = true\ncle_api = true\nscopes = [\"https://www.googleapis.com/auth/webmasters.readonly\"]",
    );
    let accord_inconnu = CATALOGUE.replace("accord = \"search-console\"", "accord = \"inconnu\"");
    assert_ne!(accord_inconnu, CATALOGUE);
    assert!(matches!(
        Catalogue::charger(&accord_inconnu),
        Err(Erreur::Catalogue(_))
    ));
    assert_ne!(avec_scope, CATALOGUE);
    assert!(matches!(
        Catalogue::charger(&avec_scope),
        Err(Erreur::Catalogue(_))
    ));

    let racine = tempfile::tempdir().unwrap();
    let connecteurs = Connecteurs::new(
        Catalogue::charger(CATALOGUE).unwrap(),
        Application {
            client_id: "client-test".into(),
            client_secret: None,
            redirection: "http://127.0.0.1:9004".into(),
        },
        MagasinJetons::new(racine.path()),
    )
    .unwrap();
    let autorisation = Autorisation {
        compte: Uuid::new_v4(),
        connecteur: "pagespeed".into(),
        signataire: "Direction du client".into(),
        reference_document: "MANDAT-7".into(),
        date: NaiveDate::from_ymd_opt(2026, 1, 15).unwrap(),
    };
    assert!(matches!(
        connecteurs.demander_consentement(autorisation.clone()),
        Err(Erreur::Demande(_))
    ));
    // L'inspection est lue sous l'accord `search-console` : un consentement rangé sous son
    // propre identifiant ne serait jamais relu.
    let inspection = Autorisation {
        connecteur: "search-console-inspection".into(),
        ..autorisation.clone()
    };
    assert!(matches!(
        connecteurs.demander_consentement(inspection),
        Err(Erreur::Demande(_))
    ));
    let gsc = Autorisation {
        connecteur: SearchConsole::ID.into(),
        ..autorisation
    };
    assert!(connecteurs.demander_consentement(gsc).is_ok());
}

#[test]
fn inspection_et_sitemaps_sous_l_accord_search_console() {
    assert_eq!(InspectionUrl::ACCORD, SearchConsole::ID);
    assert_eq!(SitemapsGsc::ACCORD, SearchConsole::ID);
    const { assert!(SitemapsGsc::GET && !InspectionUrl::GET) };

    let api = Url::parse("https://searchconsole.googleapis.com/v1/").unwrap();
    let demande = DemandeInspection {
        propriete: "sc-domain:ex.fr".into(),
        url: Url::parse("https://ex.fr/a").unwrap(),
    };
    let (url, corps) = InspectionUrl::appel(&api, &demande).unwrap();
    assert_eq!(
        url.as_str(),
        "https://searchconsole.googleapis.com/v1/urlInspection/index:inspect"
    );
    assert_eq!(corps["siteUrl"], "sc-domain:ex.fr");
    assert_eq!(corps["inspectionUrl"], "https://ex.fr/a");

    let gsc = Url::parse("https://www.googleapis.com/webmasters/v3/").unwrap();
    let (url, _) = SitemapsGsc::appel(&gsc, &"https://ex.fr/".to_owned()).unwrap();
    assert_eq!(
        url.as_str(),
        "https://www.googleapis.com/webmasters/v3/sites/https:%2F%2Fex.fr%2F/sitemaps"
    );
    assert!(SitemapsGsc::appel(&gsc, &"ex.fr".to_owned()).is_err());
}
