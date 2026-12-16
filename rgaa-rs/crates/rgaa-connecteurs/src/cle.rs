//! Connecteurs à clé d'API d'agence : PageSpeed Insights et CrUX.
//!
//! La clé n'identifie que l'agence et ne lit aucune donnée privée du client.
//! Elle passe dans l'en-tête `X-goog-api-key`, jamais dans l'URL, pour ne pas
//! finir dans un journal d'accès.

use crate::connecteur::sous;
use crate::{Catalogue, Erreur};
use serde_json::{json, Value};
use std::time::Duration;
use url::Url;

/// Nom du credential systemd, de la variable d'environnement et de l'élément du trousseau.
pub const CLE_CREDENTIAL: &str = "google_api_key";
pub const CLE_ENV: &str = "RGAA_GOOGLE_API_KEY";
const TROUSSEAU_SERVICE: &str = "rgaa";

/// Une clé d'API, jamais affichée.
pub struct CleApi(String);

impl CleApi {
    /// # Errors
    /// Clé vide ou porteuse d'espaces.
    pub fn new(valeur: impl Into<String>) -> Result<Self, Erreur> {
        let valeur = valeur.into();
        let valeur = valeur.trim();
        if valeur.is_empty() || valeur.contains(char::is_whitespace) {
            return Err(Erreur::Demande("clé d'API vide ou invalide"));
        }
        Ok(Self(valeur.to_owned()))
    }

    /// Où la clé a été trouvée, dans l'ordre de `rgaa-mcp/src/secrets.rs` :
    /// credential systemd, variable d'environnement, trousseau du système, puis le fichier
    /// `~/.rgaa/google_api_key` (0600).
    #[must_use]
    pub fn charger() -> Option<(Self, &'static str)> {
        if let Some(dossier) = std::env::var_os("CREDENTIALS_DIRECTORY") {
            let chemin = std::path::Path::new(&dossier).join(CLE_CREDENTIAL);
            if let Some(cle) = std::fs::read_to_string(chemin)
                .ok()
                .and_then(|v| Self::new(v).ok())
            {
                return Some((cle, "credential systemd"));
            }
        }
        if let Some(cle) = std::env::var(CLE_ENV).ok().and_then(|v| Self::new(v).ok()) {
            return Some((cle, "variable d'environnement"));
        }
        keyring::Entry::new(TROUSSEAU_SERVICE, CLE_CREDENTIAL)
            .and_then(|e| e.get_password())
            .ok()
            .and_then(|v| Self::new(v).ok())
            .map(|cle| (cle, "trousseau du système"))
            .or_else(|| {
                let chemin = fichier_cle()?;
                lire_fichier_prive(&chemin)
                    .and_then(|v| Self::new(v).ok())
                    .map(|cle| (cle, "fichier ~/.rgaa/google_api_key"))
            })
    }

    /// Range la clé dans le trousseau du système.
    ///
    /// # Errors
    /// Trousseau indisponible.
    pub fn enregistrer(&self) -> Result<&'static str, Erreur> {
        // Sous Linux, le trousseau `linux-native` (keyutils) s'efface au redémarrage : la clé va
        // dans un fichier privé, que `charger` lit en dernier.
        if cfg!(target_os = "linux") {
            let chemin =
                fichier_cle().ok_or(Erreur::Demande("HOME absent : fichier de clé introuvable"))?;
            ecrire_fichier_prive(&chemin, &self.0)
                .map_err(|_| Erreur::Demande("écriture de ~/.rgaa/google_api_key impossible"))?;
            return Ok("fichier ~/.rgaa/google_api_key (0600)");
        }
        keyring::Entry::new(TROUSSEAU_SERVICE, CLE_CREDENTIAL)
            .and_then(|e| e.set_password(&self.0))
            .map_err(|_| Erreur::Demande("trousseau du système indisponible"))?;
        Ok("trousseau du système (service rgaa, élément google_api_key)")
    }
}

fn fichier_cle() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        std::path::Path::new(&home)
            .join(".rgaa")
            .join(CLE_CREDENTIAL),
    )
}

/// Contenu d'un fichier de secret, s'il n'est lisible que par son propriétaire.
fn lire_fichier_prive(chemin: &std::path::Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(chemin).ok()?;
    if !meta.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return None;
        }
    }
    std::fs::read_to_string(chemin).ok()
}

/// Écrit le secret dans un fichier 0600 (dossier 0700), par renommage atomique.
fn ecrire_fichier_prive(chemin: &std::path::Path, valeur: &str) -> std::io::Result<()> {
    use std::io::Write;
    let dossier = chemin
        .parent()
        .ok_or_else(|| std::io::Error::other("chemin sans dossier"))?;
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dossier)?;
    let temporaire = chemin.with_extension("tmp");
    // `create_new` : un reste d'écriture interrompue ne doit pas imposer ses permissions.
    match std::fs::remove_file(&temporaire) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options.open(&temporaire)?;
    f.write_all(valeur.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&temporaire, chemin)
}

impl std::fmt::Debug for CleApi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CleApi(***)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategie {
    Mobile,
    Desktop,
}

impl Strategie {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mobile => "mobile",
            Self::Desktop => "desktop",
        }
    }
}

/// Ce que CrUX doit agréger.
#[derive(Debug, Clone)]
pub enum CibleCrux {
    Url(Url),
    Origine(Url),
}

pub struct ClientCle {
    pagespeed: Url,
    crux: Url,
    cle: CleApi,
    http: reqwest::Client,
}

impl ClientCle {
    /// # Errors
    /// Connecteur `pagespeed` ou `crux` absent ou désactivé dans le catalogue.
    pub fn new(catalogue: &Catalogue, cle: CleApi) -> Result<Self, Erreur> {
        let api = |id: &str| -> Result<Url, Erreur> {
            let d = catalogue.actif(id)?;
            if !d.cle_api {
                return Err(Erreur::Catalogue(format!(
                    "{id} n'est pas un connecteur à clé"
                )));
            }
            d.api.clone().ok_or(Erreur::Desactive)
        };
        let http = reqwest::Client::builder()
            // Lighthouse met souvent plus de 30 secondes.
            .timeout(Duration::from_secs(90))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| Erreur::Reseau)?;
        Ok(Self {
            pagespeed: api("pagespeed")?,
            crux: api("crux")?,
            cle,
            http,
        })
    }

    /// `runPagespeed` sur une URL publique, catégories performance, SEO et accessibilité.
    ///
    /// # Errors
    /// URL non HTTP(S), réseau, ou statut d'erreur du fournisseur.
    pub async fn pagespeed(&self, url: &Url, strategie: Strategie) -> Result<Value, Erreur> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(Erreur::Demande("PageSpeed : URL http ou https"));
        }
        let mut adresse = sous(&self.pagespeed, &["runPagespeed"])?;
        adresse
            .query_pairs_mut()
            .append_pair("url", url.as_str())
            .append_pair("strategy", &strategie.as_str().to_uppercase())
            .append_pair("category", "PERFORMANCE")
            .append_pair("category", "SEO")
            .append_pair("category", "ACCESSIBILITY");
        let reponse = self
            .http
            .get(adresse)
            .header("X-goog-api-key", &self.cle.0)
            .send()
            .await
            .map_err(|_| Erreur::Reseau)?;
        if !reponse.status().is_success() {
            return Err(Erreur::Http(reponse.status().as_u16()));
        }
        reponse.json().await.map_err(|_| Erreur::Reponse)
    }

    /// `records:queryRecord` ; `None` quand CrUX n'a pas assez de trafic (404).
    ///
    /// # Errors
    /// Réseau ou statut d'erreur autre que 404.
    pub async fn crux(&self, cible: &CibleCrux) -> Result<Option<Value>, Erreur> {
        let corps = match cible {
            CibleCrux::Url(u) => json!({ "url": u }),
            CibleCrux::Origine(u) => json!({ "origin": u.origin().ascii_serialization() }),
        };
        let reponse = self
            .http
            .post(sous(&self.crux, &["records:queryRecord"])?)
            .header("X-goog-api-key", &self.cle.0)
            .json(&corps)
            .send()
            .await
            .map_err(|_| Erreur::Reseau)?;
        match reponse.status().as_u16() {
            404 => Ok(None),
            s if (200..300).contains(&s) => {
                reponse.json().await.map(Some).map_err(|_| Erreur::Reponse)
            }
            s => Err(Erreur::Http(s)),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn le_fichier_de_cle_est_prive_et_refuse_s_il_ne_l_est_plus() {
        let racine = tempfile::tempdir().unwrap();
        let chemin = racine.path().join(".rgaa").join(CLE_CREDENTIAL);
        // Un reste d'écriture lisible par tous ne transmet pas ses permissions.
        std::fs::create_dir_all(chemin.parent().unwrap()).unwrap();
        std::fs::write(chemin.with_extension("tmp"), "vieux").unwrap();
        std::fs::set_permissions(
            chemin.with_extension("tmp"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();

        ecrire_fichier_prive(&chemin, "AIza-cle").unwrap();
        let mode = std::fs::metadata(&chemin).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(lire_fichier_prive(&chemin).as_deref(), Some("AIza-cle"));

        std::fs::set_permissions(&chemin, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(lire_fichier_prive(&chemin), None);
    }
}
