//! Lecture en lecture seule de `/llms.txt`, avec une borne sur le corps décodé.

use chrono::{DateTime, Utc};
use reqwest::header::LOCATION;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::{http, CollecteError};

pub const LIMITE_OCTETS_DECODED: usize = 256 * 1024;
const MAX_REDIRECTIONS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EtatLlmsTxt {
    /// Le corps complet a été lu et son empreinte calculée.
    Lu,
    /// La limite de taille a été dépassée; seul le préfixe est conservé.
    Incomplet,
    /// La ressource est absente ou sa lecture a échoué.
    Echec,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreuveLlmsTxt {
    /// URL `/llms.txt` construite depuis l'origine.
    pub url_demandee: String,
    /// URL finale après redirections autorisées.
    pub url_finale: Option<String>,
    /// Statut HTTP final, si reçu.
    pub statut_http: Option<u16>,
    /// En-tête HTTP `Content-Length`, s'il existe.
    pub content_length: Option<u64>,
    /// Taille exacte du corps décodé lorsque la lecture atteint EOF.
    pub taille_decodee_octets: Option<u64>,
    /// Borne inférieure de taille décodée lorsque le corps dépasse la limite.
    pub taille_decodee_minimale_octets: Option<u64>,
    /// Nombre d'octets conservés et hachés.
    pub octets_conserves: usize,
    /// SHA-256 des octets conservés.
    pub sha256: Option<String>,
    /// Indique si le corps complet a été lu.
    pub complete: bool,
    /// Résultat de la lecture bornée.
    pub etat: EtatLlmsTxt,
    /// Motif d'absence, d'échec ou d'incomplétude.
    pub raison: Option<String>,
    /// Horodatage UTC de la collecte.
    pub lue_le: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollecteLlmsTxt {
    /// Preuve de lecture de `/llms.txt`.
    pub preuve: PreuveLlmsTxt,
    /// Octets conservés (préfixe si incomplet), lus comme UTF-8 ; hors de la preuve.
    pub contenu: String,
    /// En-tête `Content-Type` de la réponse finale.
    pub type_contenu: Option<String>,
}

/// Lit l'URL racine `/llms.txt`, sans suivre les URL contenues dans le fichier.
///
/// Le flux est lu après décompression HTTP jusqu'à 262 145 octets au maximum.
/// Un dépassement conserve et hache uniquement le préfixe de 262 144 octets.
///
/// # Errors
///
/// Retourne une erreur si l'origine ou une redirection est refusée, ou si le transport échoue.
#[must_use = "les erreurs de collecte doivent être traitées"]
pub async fn collecter_llms_txt(origine: &str) -> Result<CollecteLlmsTxt, CollecteError> {
    let client = http::client_public_decoded()?;
    collecter_llms_txt_avec(origine, &client, rgaa_spider::public_http_url).await
}

async fn collecter_llms_txt_avec(
    origine: &str,
    client: &reqwest::Client,
    url_autorisee: fn(&str) -> bool,
) -> Result<CollecteLlmsTxt, CollecteError> {
    let base = Url::parse(origine).map_err(|_| CollecteError::UrlRefusee)?;
    if !url_autorisee(base.as_str()) {
        return Err(CollecteError::UrlRefusee);
    }
    let mut url = base
        .join("/llms.txt")
        .map_err(|_| CollecteError::UrlRefusee)?;
    let url_demandee = url.to_string();
    let mut redirections = 0;
    let mut reponse = None;
    let mut raison = None;

    loop {
        if !url_autorisee(url.as_str()) {
            raison = Some("redirection vers une URL refusée".to_string());
            break;
        }
        match client.get(url.clone()).send().await {
            Err(error) => {
                raison = Some(http::raison(&error));
                break;
            }
            Ok(response) if response.status().is_redirection() => {
                let next = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| url.join(value).ok());
                match next {
                    Some(next)
                        if redirections < MAX_REDIRECTIONS && url_autorisee(next.as_str()) =>
                    {
                        url = next;
                        redirections += 1;
                    }
                    _ => {
                        raison = Some("redirection refusée ou limite atteinte".to_string());
                        reponse = Some(response);
                        break;
                    }
                }
            }
            Ok(response) => {
                reponse = Some(response);
                break;
            }
        }
    }

    let lue_le = Utc::now();
    let Some(response) = reponse else {
        return Ok(CollecteLlmsTxt {
            preuve: PreuveLlmsTxt {
                url_demandee,
                url_finale: None,
                statut_http: None,
                content_length: None,
                taille_decodee_octets: None,
                taille_decodee_minimale_octets: None,
                octets_conserves: 0,
                sha256: None,
                complete: false,
                etat: EtatLlmsTxt::Echec,
                raison,
                lue_le,
            },
            contenu: String::new(),
            type_contenu: None,
        });
    };

    let statut_http = response.status().as_u16();
    let content_length = response.content_length();
    let type_contenu = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let url_finale = url.to_string();
    if !response.status().is_success() {
        return Ok(CollecteLlmsTxt {
            preuve: PreuveLlmsTxt {
                url_demandee,
                url_finale: Some(url_finale),
                statut_http: Some(statut_http),
                content_length,
                taille_decodee_octets: None,
                taille_decodee_minimale_octets: None,
                octets_conserves: 0,
                sha256: None,
                complete: false,
                etat: EtatLlmsTxt::Echec,
                raison: Some(format!("réponse HTTP non réussie ({statut_http})")),
                lue_le,
            },
            contenu: String::new(),
            type_contenu,
        });
    }

    let mut stream = response;
    let mut bytes = Vec::with_capacity(LIMITE_OCTETS_DECODED + 1);
    while bytes.len() <= LIMITE_OCTETS_DECODED {
        match stream.chunk().await {
            Ok(Some(chunk)) => {
                let remaining = LIMITE_OCTETS_DECODED + 1 - bytes.len();
                bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
                if bytes.len() > LIMITE_OCTETS_DECODED {
                    break;
                }
            }
            Ok(None) => break,
            Err(error) => {
                raison = Some(http::raison(&error));
                break;
            }
        }
    }

    let too_large = bytes.len() > LIMITE_OCTETS_DECODED;
    bytes.truncate(LIMITE_OCTETS_DECODED);
    if statut_http == 206 {
        raison.get_or_insert_with(|| "réponse HTTP partielle (206)".into());
    }
    let complete = raison.is_none() && !too_large;
    let sha256 = format!("{:x}", Sha256::digest(&bytes));
    Ok(CollecteLlmsTxt {
        preuve: PreuveLlmsTxt {
            url_demandee,
            url_finale: Some(url_finale),
            statut_http: Some(statut_http),
            content_length,
            taille_decodee_octets: complete.then_some(bytes.len() as u64),
            taille_decodee_minimale_octets: too_large.then_some((LIMITE_OCTETS_DECODED + 1) as u64),
            octets_conserves: bytes.len(),
            sha256: Some(sha256),
            complete,
            etat: if complete {
                EtatLlmsTxt::Lu
            } else {
                EtatLlmsTxt::Incomplet
            },
            raison: raison
                .or_else(|| too_large.then(|| "corps supérieur à 256 KiB décodés".into())),
            lue_le,
        },
        contenu: String::from_utf8_lossy(&bytes).into_owned(),
        type_contenu,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn serveur(reponses: Vec<String>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origine = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            for reponse in reponses {
                let Ok(Ok((mut socket, _))) =
                    tokio::time::timeout(std::time::Duration::from_secs(3), listener.accept())
                        .await
                else {
                    break;
                };
                let mut requete = [0; 2048];
                let _ = socket.read(&mut requete).await;
                let _ = socket.write_all(reponse.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        origine
    }

    fn client_local() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .gzip(true)
            .brotli(true)
            .deflate(true)
            .zstd(true)
            .build()
            .unwrap()
    }

    fn response(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    #[tokio::test]
    async fn conserve_le_fragment_206_sans_conclure() {
        let origin = serveur(vec![response(
            "206 Partial Content",
            "Content-Range: bytes 0-2/10\r\n",
            "abc",
        )])
        .await;
        let result = collecter_llms_txt_avec(&origin, &client_local(), |_| true)
            .await
            .unwrap();
        assert_eq!(result.preuve.etat, EtatLlmsTxt::Incomplet);
        assert!(!result.preuve.complete);
        assert_eq!(result.preuve.taille_decodee_octets, None);
        assert_eq!(result.contenu, "abc");
    }

    #[tokio::test]
    async fn lit_200_et_hash_le_contenu_conserve() {
        let origin = serveur(vec![response("200 OK", "", "abc")]).await;
        let result = collecter_llms_txt_avec(&origin, &client_local(), |_| true)
            .await
            .unwrap();
        let proof = result.preuve;
        assert_eq!(proof.etat, EtatLlmsTxt::Lu);
        assert!(proof.complete);
        assert_eq!(proof.taille_decodee_octets, Some(3));
        assert_eq!(proof.sha256, Some(format!("{:x}", Sha256::digest(b"abc"))));
        assert_eq!(result.contenu, "abc");
    }

    #[tokio::test]
    async fn signale_404_et_suit_une_redirection_autorisee() {
        let origin = serveur(vec![response("404 Not Found", "", "")]).await;
        let missing = collecter_llms_txt_avec(&origin, &client_local(), |_| true)
            .await
            .unwrap();
        assert_eq!(missing.preuve.etat, EtatLlmsTxt::Echec);
        assert_eq!(missing.preuve.statut_http, Some(404));

        let origin = serveur(vec![
            "HTTP/1.1 302 Found\r\nLocation: /target\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
            response("200 OK", "", "ok"),
        ]).await;
        let redirected = collecter_llms_txt_avec(&origin, &client_local(), |_| true)
            .await
            .unwrap();
        assert_eq!(redirected.preuve.etat, EtatLlmsTxt::Lu);
        assert!(redirected.preuve.url_finale.unwrap().ends_with("/target"));
    }

    #[tokio::test]
    async fn borne_la_taille_decodee_et_signale_le_reseau_indisponible() {
        let exact_body = "x".repeat(LIMITE_OCTETS_DECODED);
        let origin = serveur(vec![response("200 OK", "", &exact_body)]).await;
        let exact = collecter_llms_txt_avec(&origin, &client_local(), |_| true)
            .await
            .unwrap();
        assert_eq!(exact.preuve.etat, EtatLlmsTxt::Lu);
        assert!(exact.preuve.complete);
        assert_eq!(
            exact.preuve.taille_decodee_octets,
            Some(LIMITE_OCTETS_DECODED as u64)
        );

        let body = "x".repeat(LIMITE_OCTETS_DECODED + 1);
        let origin = serveur(vec![response("200 OK", "", &body)]).await;
        let oversized = collecter_llms_txt_avec(&origin, &client_local(), |_| true)
            .await
            .unwrap();
        assert_eq!(oversized.preuve.etat, EtatLlmsTxt::Incomplet);
        assert_eq!(oversized.preuve.octets_conserves, LIMITE_OCTETS_DECODED);
        assert_eq!(
            oversized.preuve.taille_decodee_minimale_octets,
            Some((LIMITE_OCTETS_DECODED + 1) as u64)
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        let failed = collecter_llms_txt_avec(&origin, &client_local(), |_| true)
            .await
            .unwrap();
        assert_eq!(failed.preuve.etat, EtatLlmsTxt::Echec);
        assert!(failed.preuve.raison.is_some());
    }
}
