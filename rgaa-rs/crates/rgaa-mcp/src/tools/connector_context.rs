use chrono::NaiveDate;
use rgaa_connecteurs::{
    Application, Autorisation, Catalogue, Connecteurs, Consentement, DemandeGa4, DemandeRecherche,
    Ga4, JetonAcces, MagasinJetons, Observation, Periode, CATALOGUE,
};
use rgaa_local_store::{ConnectorObservation, Storage};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};
use uuid::Uuid;

type ConsentementEnAttente = (Consentement, Uuid, String, std::time::Instant);

// shortcut: pending PKCE state is process-local; persist it if the callback must survive an MCP restart.
static CONSENTEMENTS: OnceLock<Mutex<HashMap<String, ConsentementEnAttente>>> = OnceLock::new();

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectorConnectInput {
    pub compte_id: String,
    pub fournisseur: String,
    pub signataire: String,
    pub reference_document: String,
    pub date_autorisation: String,
    pub etat: Option<String>,
    pub code: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectorAccountInput {
    pub compte_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectorImportInput {
    pub compte_id: String,
    pub fournisseur: String,
    pub identifiant_externe: String,
    pub debut: String,
    pub fin: String,
    pub dimensions: Vec<String>,
    pub mesures: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectorInspectInput {
    pub compte_id: String,
    pub observation_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectorRevokeInput {
    pub compte_id: String,
    pub fournisseur: String,
}

fn compte_id(s: &str) -> Result<Uuid, String> {
    Uuid::parse_str(s).map_err(|_| "identifiant de compte invalide".into())
}

fn connecteurs() -> Result<Connecteurs, String> {
    let client_id = std::env::var("RGAA_CONNECTOR_CLIENT_ID")
        .map_err(|_| "RGAA_CONNECTOR_CLIENT_ID absent".to_owned())?;
    let client_secret = std::env::var("RGAA_CONNECTOR_CLIENT_SECRET")
        .ok()
        .map(JetonAcces::new)
        .transpose()
        .map_err(|e| e.to_string())?;
    let magasin = MagasinJetons::par_defaut().map_err(|e| e.to_string())?;
    Connecteurs::new(
        Catalogue::charger(CATALOGUE).map_err(|e| e.to_string())?,
        Application {
            client_id,
            client_secret,
            redirection: "http://127.0.0.1:9004".into(),
        },
        magasin,
    )
    .map_err(|e| e.to_string())
}

async fn connecteurs_async() -> Result<Connecteurs, String> {
    tokio::task::spawn_blocking(connecteurs)
        .await
        .map_err(|e| format!("tâche de connexion interrompue : {e}"))?
}

fn stockage() -> Result<Storage, String> {
    Storage::new(&rgaa_local_store::default_db_path().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

/// First call returns the Google consent URL; the callback call exchanges its code.
pub async fn connect(input: ConnectorConnectInput) -> Result<Value, String> {
    let compte = compte_id(&input.compte_id)?;
    let connectors = connecteurs_async().await?;
    let maintenant = std::time::Instant::now();
    CONSENTEMENTS
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "registre de consentement indisponible")?
        .retain(|_, (_, _, _, cree_le)| {
            maintenant.duration_since(*cree_le) < std::time::Duration::from_secs(600)
        });
    match (input.etat, input.code) {
        (None, None) => {
            let date = NaiveDate::parse_from_str(&input.date_autorisation, "%Y-%m-%d")
                .map_err(|_| "date d'autorisation invalide")?;
            let consent = connectors
                .demander_consentement(Autorisation {
                    compte,
                    connecteur: input.fournisseur.clone(),
                    signataire: input.signataire,
                    reference_document: input.reference_document,
                    date,
                })
                .map_err(|e| e.to_string())?;
            let etat = consent.etat().to_owned();
            let url = consent.url.to_string();
            let mut pending = CONSENTEMENTS
                .get_or_init(Default::default)
                .lock()
                .map_err(|_| "registre de consentement indisponible")?;
            if pending.len() >= 100 {
                return Err("trop de consentements en attente; réessayer plus tard".into());
            }
            pending.insert(
                etat.clone(),
                (consent, compte, input.fournisseur, maintenant),
            );
            Ok(json!({"etat":"consentement_requis", "url":url, "state":etat, "lecture_seule":true}))
        }
        (Some(etat), Some(code)) => {
            let (consent, compte_autorise, fournisseur_autorise, _) = CONSENTEMENTS
                .get_or_init(Default::default)
                .lock()
                .map_err(|_| "registre de consentement indisponible")?
                .remove(&etat)
                .ok_or("consentement absent ou expiré; relancer la connexion")?;
            if compte != compte_autorise || input.fournisseur != fournisseur_autorise {
                return Err("compte ou fournisseur différent du consentement".into());
            }
            connectors
                .conclure(consent, &etat, &code)
                .await
                .map_err(|e| e.to_string())?;
            Ok(
                json!({"etat":"connecte", "compte_id":compte, "fournisseur":input.fournisseur, "lecture_seule":true}),
            )
        }
        _ => Err("fournir ensemble etat et code au retour OAuth".into()),
    }
}

pub async fn list(input: ConnectorAccountInput) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let compte = compte_id(&input.compte_id)?;
        let providers = MagasinJetons::par_defaut()
            .map_err(|e| e.to_string())?
            .lister(compte)
            .map_err(|e| e.to_string())?;
        let observations = stockage()?
            .list_connector_observation_ids(&compte.to_string())
            .map_err(|e| e.to_string())?;
        Ok(json!({"compte_id":compte, "connexions":providers, "observations":observations}))
    })
    .await
    .map_err(|e| format!("tâche de stockage interrompue : {e}"))?
}

pub async fn import(input: ConnectorImportInput) -> Result<Value, String> {
    validate_import(&input)?;
    let observation = LiveProvider.collect(&input).await?;
    tokio::task::spawn_blocking(move || persist_observation(&stockage()?, &input, observation))
        .await
        .map_err(|e| format!("tâche de stockage interrompue : {e}"))?
}

#[async_trait::async_trait]
trait ContextProvider: Sync {
    async fn collect(&self, input: &ConnectorImportInput) -> Result<Observation<Value>, String>;
}

struct LiveProvider;

#[async_trait::async_trait]
impl ContextProvider for LiveProvider {
    async fn collect(&self, input: &ConnectorImportInput) -> Result<Observation<Value>, String> {
        let compte = compte_id(&input.compte_id)?;
        let debut = NaiveDate::parse_from_str(&input.debut, "%Y-%m-%d")
            .map_err(|_| "date de début invalide")?;
        let fin = NaiveDate::parse_from_str(&input.fin, "%Y-%m-%d")
            .map_err(|_| "date de fin invalide")?;
        let periode = Periode { debut, fin };
        let period = format!("{debut}/{fin}");
        let connectors = connecteurs_async().await?;
        match input.fournisseur.as_str() {
            "search-console" => {
                let observation = connectors
                    .importer_recherche(
                        compte,
                        &DemandeRecherche::new(
                            input.identifiant_externe.clone(),
                            periode,
                            input.dimensions.clone(),
                        ),
                        &input.identifiant_externe,
                        &period,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                observation_value(observation, &input.dimensions, &[])
            }
            "ga4" => {
                let mesures = input
                    .mesures
                    .clone()
                    .unwrap_or_else(|| vec!["sessions".into()]);
                let observation = connectors
                    .importer::<Ga4>(
                        compte,
                        &DemandeGa4 {
                            propriete: input.identifiant_externe.clone(),
                            periode,
                            dimensions: input.dimensions.clone(),
                            mesures: mesures.clone(),
                        },
                        &input.identifiant_externe,
                        &period,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                observation_value(observation, &input.dimensions, &mesures)
            }
            _ => return Err("fournisseur non pris en charge (search-console ou ga4)".into()),
        }
    }
}

fn observation_value<T: Serialize>(
    observation: Observation<T>,
    dimensions: &[String],
    mesures: &[String],
) -> Result<Observation<Value>, String> {
    Ok(Observation {
        compte_id: observation.compte_id,
        fournisseur: observation.fournisseur,
        identifiant_externe: observation.identifiant_externe,
        portee: observation.portee,
        periode: observation.periode,
        reference_autorisation: observation.reference_autorisation,
        collecte_le: observation.collecte_le,
        provenance_sha256: observation.provenance_sha256,
        donnees: json!({
            "dimensions": dimensions,
            "mesures": mesures,
            "rapport": serde_json::to_value(observation.donnees).map_err(|e| e.to_string())?,
        }),
    })
}

fn validate_import(input: &ConnectorImportInput) -> Result<(), String> {
    if input.identifiant_externe.trim().is_empty() || input.identifiant_externe.len() > 2048 {
        return Err("identifiant externe invalide".into());
    }
    Ok(())
}

fn persist_observation(
    store: &Storage,
    input: &ConnectorImportInput,
    observation: Observation<Value>,
) -> Result<Value, String> {
    let compte = compte_id(&input.compte_id)?;
    if observation.compte_id != compte {
        return Err("le fournisseur a renvoyé un autre compte".into());
    }
    let row = ConnectorObservation {
        id: Uuid::new_v4().to_string(),
        compte_id: compte.to_string(),
        fournisseur: observation.fournisseur,
        identifiant_externe: observation.identifiant_externe,
        portee: observation.portee,
        periode: observation.periode,
        reference_autorisation: observation.reference_autorisation,
        collecte_le: observation.collecte_le.to_rfc3339(),
        provenance_sha256: observation.provenance_sha256,
        donnees: serde_json::to_string(&observation.donnees).map_err(|e| e.to_string())?,
    };
    store
        .save_connector_observation(&row)
        .map_err(|e| e.to_string())?;
    serde_json::to_value(row).map_err(|e| e.to_string())
}

pub async fn inspect(input: ConnectorInspectInput) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let compte = compte_id(&input.compte_id)?;
        stockage()?
            .get_connector_observation(&compte.to_string(), &input.observation_id)
            .map_err(|e| e.to_string())?
            .map(serde_json::to_value)
            .transpose()
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "observation absente pour ce compte".into())
    })
    .await
    .map_err(|e| format!("tâche de stockage interrompue : {e}"))?
}

pub async fn revoke(input: ConnectorRevokeInput) -> Result<Value, String> {
    let compte = compte_id(&input.compte_id)?;
    connecteurs_async()
        .await?
        .revoquer(compte, &input.fournisseur)
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({"etat":"revoque", "compte_id":compte, "fournisseur":input.fournisseur}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct FauxFournisseur(AtomicBool);

    #[async_trait::async_trait]
    impl ContextProvider for FauxFournisseur {
        async fn collect(
            &self,
            input: &ConnectorImportInput,
        ) -> Result<Observation<Value>, String> {
            if self.0.load(Ordering::SeqCst) {
                return Err("autorisation révoquée".into());
            }
            Ok(Observation {
                compte_id: compte_id(&input.compte_id)?,
                fournisseur: input.fournisseur.clone(),
                identifiant_externe: input.identifiant_externe.clone(),
                portee: "https://www.googleapis.com/auth/analytics.readonly".into(),
                periode: format!("{}/{}", input.debut, input.fin),
                reference_autorisation: "FAUX-MANDAT".into(),
                collecte_le: chrono::Utc::now(),
                provenance_sha256: "d".repeat(64),
                donnees: json!({"sessions":7}),
            })
        }
    }

    fn input(compte_id: String) -> ConnectorImportInput {
        ConnectorImportInput {
            compte_id,
            fournisseur: "ga4".into(),
            identifiant_externe: "properties/77".into(),
            debut: "2026-11-01".into(),
            fin: "2026-11-30".into(),
            dimensions: vec!["country".into()],
            mesures: Some(vec!["sessions".into()]),
        }
    }

    #[test]
    fn imported_payload_keeps_requested_dimension_and_metric_names() {
        let observation = Observation {
            compte_id: Uuid::nil(),
            fournisseur: "ga4".into(),
            identifiant_externe: "properties/77".into(),
            portee: "analytics.readonly".into(),
            periode: "2026-11-01/2026-11-30".into(),
            reference_autorisation: "MANDAT".into(),
            collecte_le: chrono::Utc::now(),
            provenance_sha256: "d".repeat(64),
            donnees: json!({"rows": []}),
        };
        let stored =
            observation_value(observation, &["country".into()], &["sessions".into()]).unwrap();

        assert_eq!(stored.donnees["dimensions"][0], "country");
        assert_eq!(stored.donnees["mesures"][0], "sessions");
        assert_eq!(stored.donnees["rapport"]["rows"], json!([]));
    }

    #[tokio::test]
    async fn import_is_account_scoped_persistent_and_stops_when_revoked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agency.sqlite3");
        let store = Storage::new(&path).unwrap();
        let provider = FauxFournisseur(AtomicBool::new(false));
        let a = Uuid::new_v4().to_string();
        let b = Uuid::new_v4().to_string();
        let input_a = input(a.clone());
        let observation = provider.collect(&input_a).await.unwrap();
        let imported = persist_observation(&store, &input_a, observation).unwrap();
        let id = imported["id"].as_str().unwrap().to_owned();
        let input_b = input(b.clone());
        let observation = provider.collect(&input_b).await.unwrap();
        let imported = persist_observation(&store, &input_b, observation).unwrap();
        let id_b = imported["id"].as_str().unwrap().to_owned();
        drop(store);

        let restarted = Storage::new(&path).unwrap();
        assert!(restarted
            .get_connector_observation(&b, &id)
            .unwrap()
            .is_none());
        assert!(restarted
            .get_connector_observation(&a, &id_b)
            .unwrap()
            .is_none());
        assert!(restarted
            .get_connector_observation(&b, &id_b)
            .unwrap()
            .is_some());
        let persisted = restarted
            .get_connector_observation(&a, &id)
            .unwrap()
            .unwrap();
        assert_eq!(persisted.fournisseur, "ga4");
        assert_eq!(
            persisted.portee,
            "https://www.googleapis.com/auth/analytics.readonly"
        );
        assert_eq!(persisted.reference_autorisation, "FAUX-MANDAT");
        assert_eq!(persisted.periode, "2026-11-01/2026-11-30");
        assert_eq!(persisted.provenance_sha256, "d".repeat(64));
        provider.0.store(true, Ordering::SeqCst);
        let input_a = input(a.clone());
        assert!(provider.collect(&input_a).await.is_err());
        assert_eq!(restarted.list_connector_observations(&a).unwrap().len(), 1);
        assert_eq!(restarted.list_connector_observations(&b).unwrap().len(), 1);
    }
}
