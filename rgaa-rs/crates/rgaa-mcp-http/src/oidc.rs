//! OAuth 2.1 resource-server side of the hosted MCP endpoint (#1056).
//!
//! Holo runs no authorization server. An external OIDC provider hosted in the
//! EU (Keycloak, Zitadel) runs the OAuth 2.1 + PKCE flow with the client
//! (ChatGPT, Codex CLI) and issues JWT access tokens; this module only
//! verifies them: signature against the provider's JWKS, issuer, audience,
//! expiry, the organisation claim and the persona scope. Key rotation is
//! followed by periodically refetching the JWKS;
//! revocation is the provider's, bounded by the token lifetime it sets.

use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use rgaa_mcp::registry::{entry, CapabilityProfile};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Issuer URL of the OIDC provider. Its presence turns OIDC mode on.
pub const OIDC_ISSUER_ENV: &str = "RGAA_MCP_OIDC_ISSUER";
/// Audience the tokens must carry: the public URL of this `/mcp` endpoint.
pub const OIDC_AUDIENCE_ENV: &str = "RGAA_MCP_OIDC_AUDIENCE";
/// Organisation this instance serves; tokens of any other are refused.
pub const OIDC_ORGANISATION_ENV: &str = "RGAA_MCP_OIDC_ORGANISATION";
/// Claim holding the caller's organisation(s); defaults to `organization`.
pub const OIDC_CLAIM_ORGANISATION_ENV: &str = "RGAA_MCP_OIDC_CLAIM_ORGANISATION";

/// Scope granted to the developer persona. Never honoured in OIDC mode: the
/// unrestricted profile stays a local, fixed-token affair.
pub const SCOPE_DEVELOPPEUR: &str = "holo:developpeur";

/// Shortest wait after a JWKS fetch that did not yield the wanted key, so a
/// flood of tokens naming an unknown `kid` cannot turn this server into a
/// load generator for the IdP.
const REFETCH_MIN: Duration = Duration::from_secs(30);

/// Validated OIDC settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OidcConfig {
    pub issuer: String,
    pub audience: String,
    pub organisation: String,
    pub claim_organisation: String,
}

impl OidcConfig {
    /// Read the settings from the environment. `Ok(None)` when no issuer is
    /// configured; a half-configured mode is an error, never a fallback.
    pub fn from_env() -> Result<Option<Self>, String> {
        let var = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let Some(issuer) = var(OIDC_ISSUER_ENV) else {
            return Ok(None);
        };
        let audience = var(OIDC_AUDIENCE_ENV)
            .ok_or_else(|| format!("{OIDC_ISSUER_ENV} needs {OIDC_AUDIENCE_ENV}"))?;
        let organisation = var(OIDC_ORGANISATION_ENV)
            .ok_or_else(|| format!("{OIDC_ISSUER_ENV} needs {OIDC_ORGANISATION_ENV}"))?;
        for (name, value) in [(OIDC_ISSUER_ENV, &issuer), (OIDC_AUDIENCE_ENV, &audience)] {
            url_https_ou_loopback(value).map_err(|e| format!("{name}: {e}"))?;
        }
        Ok(Some(Self {
            issuer,
            audience,
            organisation,
            claim_organisation: var(OIDC_CLAIM_ORGANISATION_ENV)
                .unwrap_or_else(|| "organization".to_owned()),
        }))
    }

    /// RFC 9728 metadata URL for [`Self::audience`]: the well-known segment is
    /// inserted between the origin and the resource path.
    pub fn resource_metadata_url(&self) -> String {
        match reqwest::Url::parse(&self.audience) {
            Ok(url) => format!(
                "{}/.well-known/oauth-protected-resource{}",
                url.origin().ascii_serialization(),
                url.path().trim_end_matches('/')
            ),
            Err(_) => String::new(),
        }
    }

    /// RFC 9728 protected resource metadata document.
    pub fn resource_metadata(&self) -> Value {
        json!({
            "resource": self.audience,
            "authorization_servers": [self.issuer],
            "scopes_supported": Persona::SCOPES,
            "bearer_methods_supported": ["header"],
        })
    }
}

/// Persona a token's scopes grant (#1037 profiles, decision 25 on #1056).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Persona {
    /// `a11y` and `seo` tools.
    Auditeur,
    /// The auditor's tools plus reading client accounts.
    Agence,
    /// The agency's tools plus the account and connector writes (#1040).
    Admin,
}

impl Persona {
    /// Scopes announced in the resource metadata, narrowest first.
    pub const SCOPES: [&'static str; 3] = ["holo:auditeur", "holo:agence", "holo:admin"];

    /// The widest persona among space-separated `scopes`, if any.
    pub fn from_scopes<'a>(scopes: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        scopes
            .into_iter()
            .filter_map(|scope| match scope {
                "holo:auditeur" => Some(Self::Auditeur),
                "holo:agence" => Some(Self::Agence),
                "holo:admin" => Some(Self::Admin),
                _ => None,
            })
            .max()
    }

    /// Whether this persona may list and call `tool` (canonical or alias).
    /// Names outside the registry are developer-only, so always refused here.
    pub fn allows(self, tool: &str) -> bool {
        // `explore` sits in the a11y group but is the developer's tool.
        let Some(entry) = entry(tool).filter(|entry| entry.name != "explore") else {
            return false;
        };
        let auditeur = [
            CapabilityProfile::Minimal,
            CapabilityProfile::A11y,
            CapabilityProfile::Seo,
        ]
        .iter()
        .any(|profile| profile.includes(entry));
        match self {
            Self::Auditeur => auditeur,
            Self::Agence => auditeur || CapabilityProfile::Account.includes(entry),
            Self::Admin => auditeur || matches!(entry.group, "compte" | "research"),
        }
    }
}

/// A verified caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    /// The `sub` claim: the identity looked up in the client-account accords.
    pub sujet: String,
    pub persona: Persona,
}

/// Why a token was refused, mapped onto RFC 6750 error codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refus {
    /// Missing, malformed, badly signed, expired or foreign token. 401.
    Jeton(String),
    /// Valid token of another organisation. 403.
    Organisation,
    /// Valid token without a persona scope Holo honours. 403.
    Scope,
    /// The identity provider could not be reached. 503.
    Indisponible(String),
}

impl Refus {
    pub fn status(&self) -> axum::http::StatusCode {
        match self {
            Self::Jeton(_) => axum::http::StatusCode::UNAUTHORIZED,
            Self::Organisation | Self::Scope => axum::http::StatusCode::FORBIDDEN,
            Self::Indisponible(_) => axum::http::StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Jeton(raison) => format!("invalid OIDC access token: {raison}"),
            Self::Organisation => "token belongs to another organisation".to_owned(),
            Self::Scope => format!(
                "token grants none of the scopes {}",
                Persona::SCOPES.join(", ")
            ),
            Self::Indisponible(raison) => format!("OIDC provider unavailable: {raison}"),
        }
    }

    /// `WWW-Authenticate` value pointing the client at the metadata (RFC 9728 §5.1).
    pub fn www_authenticate(&self, config: &OidcConfig) -> Option<String> {
        let metadata = config.resource_metadata_url();
        match self {
            Self::Jeton(_) => Some(format!(
                r#"Bearer error="invalid_token", resource_metadata="{metadata}""#
            )),
            Self::Organisation | Self::Scope => Some(format!(
                r#"Bearer error="insufficient_scope", scope="{}", resource_metadata="{metadata}""#,
                Persona::SCOPES[0]
            )),
            Self::Indisponible(_) => None,
        }
    }
}

#[derive(Debug, Default)]
struct Cles {
    jwks: Option<jsonwebtoken::jwk::JwkSet>,
    dernier_rafraichissement: Option<Instant>,
    dernier_echec: Option<String>,
    dernier_inconnu: Option<Instant>,
}

/// Verifies access tokens against one OIDC provider.
#[derive(Debug)]
pub struct OidcVerifier {
    config: OidcConfig,
    http: reqwest::Client,
    cles: tokio::sync::Mutex<Cles>,
    rafraichissement: tokio::sync::Mutex<()>,
}

impl OidcVerifier {
    pub fn new(config: OidcConfig) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        Self {
            config,
            http,
            cles: tokio::sync::Mutex::default(),
            rafraichissement: tokio::sync::Mutex::default(),
        }
    }

    pub fn config(&self) -> &OidcConfig {
        &self.config
    }

    /// Verify one bearer token and resolve the caller it carries.
    pub async fn verifier(&self, token: &str) -> Result<Principal, Refus> {
        let jeton = |e: jsonwebtoken::errors::Error| Refus::Jeton(e.to_string());
        let header = decode_header(token).map_err(jeton)?;
        // Asymmetric algorithms only: an HS* token would be checked against a
        // "secret" taken from the public JWKS.
        if !matches!(
            header.alg,
            Algorithm::RS256 | Algorithm::PS256 | Algorithm::ES256
        ) {
            return Err(Refus::Jeton(format!(
                "algorithm {:?} not accepted",
                header.alg
            )));
        }
        let kid = header
            .kid
            .ok_or_else(|| Refus::Jeton("token has no kid".to_owned()))?;
        let jwk = self.cle(&kid).await?;
        let key = DecodingKey::from_jwk(&jwk).map_err(jeton)?;
        let mut validation = Validation::new(header.alg);
        validation.leeway = 30;
        validation.validate_nbf = true;
        validation.set_issuer(&[&self.config.issuer]);
        validation.set_audience(&[&self.config.audience]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        let claims = decode::<serde_json::Map<String, Value>>(token, &key, &validation)
            .map_err(jeton)?
            .claims;

        if !appartient(
            claims.get(&self.config.claim_organisation),
            &self.config.organisation,
        ) {
            return Err(Refus::Organisation);
        }
        let scopes: Vec<&str> = match (claims.get("scope"), claims.get("scp")) {
            (Some(Value::String(s)), _) => s.split_whitespace().collect(),
            (_, Some(Value::Array(a))) => a.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        let persona = Persona::from_scopes(scopes).ok_or(Refus::Scope)?;
        let sujet = claims
            .get("sub")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
            .ok_or_else(|| Refus::Jeton("invalid sub".to_owned()))?;
        Ok(Principal {
            sujet: sujet.to_owned(),
            persona,
        })
    }

    /// Resolve `kid` from a periodically refreshed JWKS, throttling unknown-key fetches.
    async fn cle(&self, kid: &str) -> Result<jsonwebtoken::jwk::Jwk, Refus> {
        let maintenant = Instant::now();
        let connu;
        let rafraichir;
        {
            let cles = self.cles.lock().await;
            connu = cles.jwks.as_ref().and_then(|set| set.find(kid)).cloned();
            rafraichir = match cles.dernier_rafraichissement {
                Some(t) => t.elapsed() >= REFETCH_MIN,
                None => true,
            };
            if connu.is_some() && !rafraichir {
                return Ok(connu.clone().expect("checked above"));
            }
            if connu.is_none()
                && cles
                    .dernier_inconnu
                    .is_some_and(|t| t.elapsed() < REFETCH_MIN)
            {
                return Err(match &cles.dernier_echec {
                    Some(error) => Refus::Indisponible(error.clone()),
                    None => Refus::Jeton(format!("unknown key id {kid}")),
                });
            }
        }
        let _refresh = match (connu, rafraichir) {
            (Some(jwk), true) => match self.rafraichissement.try_lock() {
                Ok(lock) => lock,
                Err(_) => return Ok(jwk),
            },
            _ => self.rafraichissement.lock().await,
        };
        // Another request may have completed the refresh while this one waited.
        {
            let cles = self.cles.lock().await;
            let latest = cles.jwks.as_ref().and_then(|set| set.find(kid)).cloned();
            if cles
                .dernier_rafraichissement
                .is_some_and(|t| t.elapsed() < REFETCH_MIN)
            {
                if let Some(jwk) = latest {
                    return Ok(jwk);
                }
            }
            if latest.is_none()
                && cles
                    .dernier_inconnu
                    .is_some_and(|t| t.elapsed() < REFETCH_MIN)
            {
                return Err(match &cles.dernier_echec {
                    Some(error) => Refus::Indisponible(error.clone()),
                    None => Refus::Jeton(format!("unknown key id {kid}")),
                });
            }
        }
        let fetched = self.charger_jwks().await;
        let mut cles = self.cles.lock().await;
        cles.dernier_rafraichissement = Some(maintenant);
        match fetched {
            Ok(set) => {
                cles.jwks = Some(set);
                cles.dernier_echec = None;
            }
            Err(error) => {
                tracing::error!(error = %error, "cannot fetch the OIDC provider's JWKS");
                cles.dernier_echec = Some(error);
                cles.dernier_inconnu = Some(Instant::now());
            }
        }
        if let Some(jwk) = cles.jwks.as_ref().and_then(|set| set.find(kid)).cloned() {
            return Ok(jwk);
        }
        cles.dernier_inconnu = Some(Instant::now());
        if let Some(error) = &cles.dernier_echec {
            return Err(Refus::Indisponible(error.clone()));
        }
        Err(Refus::Jeton(format!("unknown key id {kid}")))
    }

    async fn charger_jwks(&self) -> Result<jsonwebtoken::jwk::JwkSet, String> {
        let discovery: Value = self
            .http
            .get(format!(
                "{}/.well-known/openid-configuration",
                self.config.issuer.trim_end_matches('/')
            ))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        // OIDC Discovery §4.3: the document must name the issuer we trust.
        if !issuer_correspond(discovery["issuer"].as_str(), &self.config.issuer) {
            return Err("discovery document names another issuer".to_owned());
        }
        let jwks_uri = discovery["jwks_uri"]
            .as_str()
            .ok_or("discovery document has no jwks_uri")?;
        url_https_ou_loopback(jwks_uri).map_err(|e| format!("discovery jwks_uri: {e}"))?;
        self.http
            .get(jwks_uri)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())
    }
}

/// Whether an organisation claim names `organisation`: a string, an array of
/// strings, or an object keyed by organisation (Keycloak with attributes).
fn appartient(claim: Option<&Value>, organisation: &str) -> bool {
    match claim {
        Some(Value::String(s)) => s == organisation,
        Some(Value::Array(a)) => a.iter().any(|v| v.as_str() == Some(organisation)),
        Some(Value::Object(o)) => o.contains_key(organisation),
        _ => false,
    }
}

fn url_https_ou_loopback(value: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(value).map_err(|e| e.to_string())?;
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        return Err("URL must use HTTPS except on loopback".to_owned());
    }
    Ok(url)
}

fn issuer_correspond(discovered: Option<&str>, trusted: &str) -> bool {
    discovered == Some(trusted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_persona_la_plus_large_l_emporte_et_developpeur_ne_compte_pas() {
        assert_eq!(
            Persona::from_scopes(["openid", "holo:auditeur", "holo:agence"]),
            Some(Persona::Agence)
        );
        assert_eq!(Persona::from_scopes([SCOPE_DEVELOPPEUR, "openid"]), None);
    }

    #[test]
    fn les_personas_bornent_les_outils() {
        assert!(Persona::Auditeur.allows("a11y.analyze") && Persona::Auditeur.allows("analyze"));
        assert!(!Persona::Auditeur.allows("compte.list_comptes_clients"));
        assert!(Persona::Agence.allows("compte.list_comptes_clients"));
        assert!(!Persona::Agence.allows("compte.creer_compte_client"));
        assert!(Persona::Admin.allows("compte.creer_compte_client"));
        assert!(
            !Persona::Admin.allows("explore"),
            "developer-only names stay out"
        );
    }

    #[test]
    fn l_organisation_se_lit_sous_trois_formes() {
        assert!(appartient(Some(&json!("acme")), "acme"));
        assert!(appartient(Some(&json!(["x", "acme"])), "acme"));
        assert!(appartient(Some(&json!({"acme": {"id": "1"}})), "acme"));
        assert!(!appartient(Some(&json!(["autre"])), "acme"));
        assert!(!appartient(None, "acme"));
    }

    #[test]
    fn l_url_de_metadonnees_insere_le_segment_well_known() {
        let config = OidcConfig {
            issuer: "https://id.example.eu/realms/a".into(),
            audience: "https://holo.example.eu/mcp".into(),
            organisation: "a".into(),
            claim_organisation: "organization".into(),
        };
        assert_eq!(
            config.resource_metadata_url(),
            "https://holo.example.eu/.well-known/oauth-protected-resource/mcp"
        );
    }

    #[test]
    fn les_identifiants_issuer_conservent_le_slash_final() {
        let issuer = "https://id.example.eu/";
        assert!(issuer_correspond(Some(issuer), issuer));
        assert!(!issuer_correspond(Some("https://id.example.eu"), issuer));
        assert_eq!(
            format!(
                "{}/.well-known/openid-configuration",
                issuer.trim_end_matches('/')
            ),
            "https://id.example.eu/.well-known/openid-configuration"
        );
    }

    #[test]
    fn les_jwks_sont_https_sauf_sur_loopback() {
        assert!(url_https_ou_loopback("https://id.example.eu/jwks").is_ok());
        assert!(url_https_ou_loopback("http://127.0.0.1:8080/jwks").is_ok());
        assert!(url_https_ou_loopback("http://id.example.eu/jwks").is_err());
    }

    #[test]
    fn erreur_de_fournisseur_est_503_sans_challenge_invalid_token() {
        let refus = Refus::Indisponible("timeout".to_owned());
        assert_eq!(refus.status(), axum::http::StatusCode::SERVICE_UNAVAILABLE);
        let config = OidcConfig {
            issuer: "https://id.example.eu/".into(),
            audience: "https://holo.example.eu/mcp".into(),
            organisation: "a".into(),
            claim_organisation: "organization".into(),
        };
        assert_eq!(refus.www_authenticate(&config), None);
    }
}
