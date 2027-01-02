//! HTTP + SSE transport for the RGAA MCP tool server (JSON-RPC over POST /mcp).

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use futures::stream::Stream;
use rmcp::handler::server::wrapper::{Json as McpJson, Parameters};
use rmcp::model::{CallToolRequestParams, ErrorCode, Tool};
use rmcp::ErrorData;
use serde_json::{json, Value};
use std::convert::Infallible;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tower_http::cors::{AllowHeaders, CorsLayer};

pub mod oidc;

pub use oidc::{OidcConfig, OidcVerifier, Persona};
pub use rgaa_license::LicenseGate;
pub use rgaa_mcp::ToolServer;
use rgaa_mcp::{denial_error_data_for_tool, LicenseOutcome};

/// Shared server state: the tool server plus a progress event bus for SSE.
#[derive(Clone)]
pub struct AppState {
    server: Arc<ToolServer>,
    events: tokio::sync::broadcast::Sender<ProgressEvent>,
    /// Flipped to `true` once the process has decided to stop. Only the SSE
    /// handler reads it; see [`AppState::begin_shutdown`].
    shutdown: tokio::sync::watch::Sender<bool>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct ProgressEvent {
    pub event: &'static str,
    pub tool: String,
}

impl AppState {
    /// State whose tool server checks every call against `gate` (#87).
    ///
    /// The licence decision lives in the tool server, so it covers stdio and
    /// HTTP alike; this is shorthand for `server.with_license(gate)`.
    pub fn with_license(server: ToolServer, gate: Arc<LicenseGate>) -> Self {
        Self::new(server.with_license(gate))
    }

    pub fn new(server: ToolServer) -> Self {
        let (events, _) = tokio::sync::broadcast::channel(64);
        let (shutdown, _) = tokio::sync::watch::channel(false);
        Self {
            server: Arc::new(server),
            events,
            shutdown,
        }
    }

    /// Ends every open `/mcp/events` stream.
    ///
    /// Must be called before the graceful shutdown starts waiting. Axum's
    /// graceful shutdown drains *connections*, and an SSE response never
    /// completes on its own: a single attached browser would hold the
    /// process open past SIGTERM until something killed it, which is exactly
    /// the hang a drain is supposed to avoid.
    pub fn begin_shutdown(&self) {
        // `send_replace`, not `send`: `watch::Sender::send` returns `Err`
        // when there is no live receiver and — this is the part that bites —
        // leaves the stored value untouched. `AppState::new` drops the
        // initial receiver, so with no SSE client attached the flag would
        // stay `false`, and a request already accepted that subscribes
        // *after* this call would never see the shutdown. That stream then
        // holds the drain open: exactly the hang this whole mechanism
        // exists to prevent, in a narrower window.
        let _ = self.shutdown.send_replace(true);
    }
}

/// Build the router with the CORS allowlist and bearer token taken from the
/// environment (`RGAA_CORS_ORIGINS` and `RGAA_MCP_TOKEN`).
///
/// If no non-blank token is configured, only serve this router on loopback.
pub fn app(state: AppState) -> Router {
    app_with_auth_complete(
        state,
        std::env::var("RGAA_CORS_ORIGINS").ok().as_deref(),
        std::env::var("RGAA_MCP_TOKEN").ok().as_deref(),
        std::env::var(IDENTITES_ENV).ok().as_deref(),
    )
}

/// Build the router with an explicit CORS allowlist, so a caller that got the
/// origins from a command-line flag does not have to write them back into the
/// environment to be heard. The bearer token still comes from
/// `RGAA_MCP_TOKEN`.
///
/// If no non-blank token is configured, only serve this router on loopback.
pub fn app_with_cors(state: AppState, cors_origins: Option<&str>) -> Router {
    app_with_auth_complete(
        state,
        cors_origins,
        std::env::var("RGAA_MCP_TOKEN").ok().as_deref(),
        std::env::var(IDENTITES_ENV).ok().as_deref(),
    )
}

/// Build the router with a caller-supplied licence gate.
///
/// Production HTTP startup uses [`LicenseGate::from_env`] in [`run`], while
/// tests and embedders can inject an in-memory gate with a deterministic
/// clock and counter.  The gate is installed on the [`ToolServer`] before
/// the state is shared by the router, so every transport path makes exactly
/// one licence decision per tool call.
///
/// If `token` is absent or blank, only serve the returned router on loopback.
pub fn app_with_license(
    server: ToolServer,
    gate: Arc<LicenseGate>,
    cors_origins: Option<&str>,
    token: Option<&str>,
) -> Router {
    app_with_auth(AppState::with_license(server, gate), cors_origins, token)
}

/// Build the router for `/health`, `/mcp` (JSON-RPC) and `/mcp/events` (SSE)
/// with an explicit CORS allowlist and an optional bearer token.
///
/// The CORS layer alone does not protect this endpoint: it governs what a
/// browser is allowed to *read*, not what the server is willing to *run*. A
/// simple cross-origin `text/plain` POST needs no preflight, so without the
/// guard below the browser fires it, `tools/call` dispatches, `analyze`
/// fetches a caller-chosen URL, and only the *response* is withheld from the
/// attacking page. [`guard`] therefore rejects the request before dispatch.
///
/// # Security
///
/// This function does not bind a listener or know its address. A non-loopback
/// listener must be configured with a non-blank token. Audit history reads
/// require a valid token on every listener, including loopback.
pub fn app_with_auth(state: AppState, cors_origins: Option<&str>, token: Option<&str>) -> Router {
    // Shared-token mode only: identity mode is opt-in through
    // [`app_with_auth_complete`] and the `RGAA_MCP_IDENTITES` environment.
    app_with_auth_complete(state, cors_origins, token, None)
}

/// Build the router with a caller-supplied CORS allowlist, bearer token and
/// identity table (#1004). `identites_json` is the raw `RGAA_MCP_IDENTITES`
/// value; `None` keeps the shared-token mode unchanged.
pub fn app_with_auth_complete(
    state: AppState,
    cors_origins: Option<&str>,
    token: Option<&str>,
    identites_json: Option<&str>,
) -> Router {
    router_for(
        state,
        cors_origins,
        AuthPolicy::complete(cors_origins, token, identites_json),
    )
}

/// Build the router for the hosted mode (#1056): every MCP request must carry
/// an access token issued by the configured OIDC provider. Fixed tokens are not
/// accepted here; they stay a local and development mechanism.
pub fn app_with_oidc(state: AppState, cors_origins: Option<&str>, oidc: OidcVerifier) -> Router {
    let oidc = Arc::new(oidc);
    let metadata = oidc.config().resource_metadata();
    let policy = AuthPolicy {
        oidc: Some(oidc),
        ..AuthPolicy::new(cors_origins, None)
    };
    let metadata = move || {
        let metadata = metadata.clone();
        async move { Json(metadata) }
    };
    // RFC 9728: ChatGPT and Codex discover the authorization server here,
    // at the bare well-known path and the one suffixed with the resource path.
    router_for(state, cors_origins, policy)
        .route(
            "/.well-known/oauth-protected-resource",
            get(metadata.clone()),
        )
        .route("/.well-known/oauth-protected-resource/mcp", get(metadata))
}

fn router_for(state: AppState, cors_origins: Option<&str>, policy: AuthPolicy) -> Router {
    let policy = Arc::new(policy);

    // The guarded routes live in their own router behind `route_layer`, not
    // on the whole tree behind `layer`. `layer` wraps *every* route the
    // router ends up holding, `/health` included, which turned the liveness
    // probe into a 401 the moment a token was configured — a supervisor
    // would then restart a perfectly healthy server in a loop. `route_layer`
    // runs only for requests that match a route in this sub-router.
    let guarded = Router::new()
        .route("/mcp", post(jsonrpc))
        .route("/mcp/events", get(sse_events))
        .route_layer(axum::middleware::from_fn(move |req, next| {
            let policy = Arc::clone(&policy);
            async move { guard(policy, req, next).await }
        }));

    Router::new()
        // `/health` stays outside the guard: a liveness probe that needs a
        // credential is one more thing to misconfigure, and it discloses
        // nothing but the version a supervisor already knows.
        .route("/health", get(health))
        .merge(guarded)
        .layer(cors_from_origins(cors_origins))
        .with_state(state)
}

/// Environment variable holding the identity table (#1004): a JSON object
/// mapping each bearer token to the identity it carries. Its presence
/// replaces the single shared `RGAA_MCP_TOKEN`.
pub const IDENTITES_ENV: &str = "RGAA_MCP_IDENTITES";

/// Request-side authorization for the MCP endpoints (issue #198), extended
/// with hosted identity mode (#1004).
#[derive(Debug, Clone, Default)]
pub struct AuthPolicy {
    /// Origins a browser is allowed to call from — the same list the CORS
    /// layer uses, so the two cannot drift apart.
    allowed_origins: Vec<HeaderValue>,
    /// When set, every MCP request must carry `Authorization: Bearer <token>`.
    token: Option<String>,
    /// Identity mode (#1004): when set, every MCP request must carry a
    /// bearer token from this table, and the token resolves to the identity
    /// used for client-account authorization. Replaces [`Self::token`]: a
    /// deployment configures one or the other.
    identites: Option<std::collections::BTreeMap<String, String>>,
    /// OIDC mode (#1056): tokens are verified against an external provider.
    /// Exclusive with [`Self::token`] and [`Self::identites`].
    oidc: Option<Arc<OidcVerifier>>,
}

/// Why a request was turned away, so the handler can answer with the status
/// that tells the caller what to change.
#[derive(Debug, PartialEq, Eq)]
pub enum Denied {
    /// The `Origin` header is absent from the allowlist: a browser page that
    /// is not one of ours. 403 — no credential would help.
    Origin,
    /// A token is required and the request did not present a valid one. 401.
    Token,
}

impl AuthPolicy {
    /// Build the policy from the same allowlist string the CORS layer gets
    /// and an optional shared token. A blank or whitespace-only token counts
    /// as no token at all.
    pub fn new(cors_origins: Option<&str>, token: Option<&str>) -> Self {
        Self {
            allowed_origins: parse_origins(cors_origins),
            token: token
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(ToOwned::to_owned),
            identites: None,
            oidc: None,
        }
    }

    /// Build the full policy, including identity mode (#1004).
    ///
    /// `identites_json` is the raw `RGAA_MCP_IDENTITES` value: a JSON object
    /// mapping each bearer token to the identity it carries. A value present
    /// but unreadable fails closed — no token resolves, so every request is
    /// refused — instead of silently falling back to the shared-token mode.
    #[must_use]
    pub fn complete(
        cors_origins: Option<&str>,
        token: Option<&str>,
        identites_json: Option<&str>,
    ) -> Self {
        let policy = Self::new(cors_origins, token);
        match identites_json.map(str::trim).filter(|v| !v.is_empty()) {
            Some(raw) => {
                match serde_json::from_str::<std::collections::BTreeMap<String, String>>(raw) {
                    Ok(identites)
                        if identites.iter().all(|(token, identite)| {
                            !token.trim().is_empty()
                                && !identite.trim().is_empty()
                                && !token.chars().any(char::is_control)
                                && !identite.chars().any(char::is_control)
                        }) =>
                    {
                        policy.avec_identites(identites)
                    }
                    Ok(_) => {
                        tracing::error!(
                        "RGAA_MCP_IDENTITES contains an empty or invalid token or identity; refusing every bearer token"
                    );
                        policy.avec_identites(std::collections::BTreeMap::new())
                    }
                    Err(error) => {
                        tracing::error!(
                            error = %error,
                            "RGAA_MCP_IDENTITES is unreadable; refusing every bearer token"
                        );
                        policy.avec_identites(std::collections::BTreeMap::new())
                    }
                }
            }
            None => policy,
        }
    }

    /// Switch to identity mode: each configured bearer token resolves to an
    /// identity name used for client-account authorization (#1004).
    #[must_use]
    pub fn avec_identites(mut self, identites: std::collections::BTreeMap<String, String>) -> Self {
        self.identites = Some(identites);
        self
    }

    /// Decide on one request from its headers alone.
    ///
    /// Split from the middleware so the table of cases below is a unit test
    /// rather than a fleet of sockets.
    pub fn check(&self, headers: &HeaderMap) -> Result<(), Denied> {
        // An `Origin` means a browser sent this. Browsers attach it to every
        // cross-origin request including the simple `text/plain` POST that
        // skips preflight, which is exactly the hole the CORS layer leaves
        // open, so an origin we do not know is refused outright.
        if let Some(origin) = headers.get(axum::http::header::ORIGIN) {
            if !self.allowed_origins.iter().any(|a| a == origin) {
                return Err(Denied::Origin);
            }
        }

        // Identity mode (#1004): the bearer must be one of the configured
        // tokens. An empty table therefore refuses everyone — an operator
        // who configured the variable and listed nobody meant nobody.
        if let Some(identites) = &self.identites {
            let presented = presented_token(headers).unwrap_or_default();
            if !identites
                .keys()
                .any(|token| constant_time_eq(presented.as_bytes(), token.as_bytes()))
            {
                return Err(Denied::Token);
            }
            return Ok(());
        }

        // No `Origin` means a direct client (the CLI, curl, another service).
        // CORS never constrained those, so the token is the only thing that
        // does — and when one is configured it is required of browsers too.
        if let Some(expected) = &self.token {
            let presented = presented_token(headers).unwrap_or_default();
            if !constant_time_eq(presented.as_bytes(), expected.as_bytes()) {
                return Err(Denied::Token);
            }
        }
        Ok(())
    }

    /// The identity carried by the presented token, when identity mode is
    /// on (#1004). `None` in the shared-token mode: there is one anonymous
    /// agency caller, nothing per-person to authorize.
    #[must_use]
    pub fn identite(&self, headers: &HeaderMap) -> Option<String> {
        let identites = self.identites.as_ref()?;
        let presented = presented_token(headers)?;
        identites
            .iter()
            .find(|(token, _)| constant_time_eq(presented.as_bytes(), token.as_bytes()))
            .map(|(_, identite)| identite.clone())
    }
}

/// The bearer token of a request, without the `Bearer ` scheme prefix.
fn presented_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
}

/// Compare without leaking the position of the first mismatch through timing.
///
/// Lengths are compared first and in the clear: the length of a bearer token
/// is not the secret, and branching on it keeps the loop a fixed shape.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Proof that the guard verified a configured bearer token for this request.
#[derive(Clone, Copy)]
struct Authenticated;

/// The identity the guard resolved for this request (#1004): the name the
/// bearer token maps to in `RGAA_MCP_IDENTITES`. Only present in identity
/// mode; the shared-token mode has no per-person identity to carry.
#[derive(Clone)]
struct Identite(String);

/// Middleware that applies [`AuthPolicy`] before anything reaches a handler.
async fn guard(policy: Arc<AuthPolicy>, mut req: Request, next: Next) -> Response {
    if let Some(oidc) = policy.oidc.as_deref() {
        if policy.check(req.headers()).is_ok() {
            return oidc_guard(oidc, req, next).await;
        }
    }
    match policy.check(req.headers()) {
        Ok(()) => {
            if policy.token.is_some() || policy.identites.is_some() {
                req.extensions_mut().insert(Authenticated);
            }
            if let Some(identite) = policy.identite(req.headers()) {
                req.extensions_mut().insert(Identite(identite));
            }
            next.run(req).await
        }
        Err(denied) => {
            let (status, message) = match denied {
                Denied::Origin => (
                    StatusCode::FORBIDDEN,
                    "origin not allowed; see --cors-origin / RGAA_CORS_ORIGINS",
                ),
                Denied::Token => {
                    // Identity mode names its own table: pointing at the
                    // shared-token variable would send the operator to the
                    // wrong configuration.
                    let message = if policy.identites.is_some() {
                        "missing or invalid bearer token; see RGAA_MCP_IDENTITES"
                    } else {
                        "missing or invalid bearer token; see --auth-token / RGAA_MCP_TOKEN"
                    };
                    (StatusCode::UNAUTHORIZED, message)
                }
            };
            tracing::warn!(
                status = status.as_u16(),
                reason = message,
                "MCP request refused"
            );
            // A JSON-RPC envelope, not a bare status line: the caller is an
            // RPC client and should be able to read the refusal with the
            // parser it already has.
            (
                status,
                Json(rpc_err(None, ErrorCode::INVALID_REQUEST.0, message)),
            )
                .into_response()
        }
    }
}

/// The OIDC half of [`guard`] (#1056), once the origin check has passed.
async fn oidc_guard(oidc: &OidcVerifier, mut req: Request, next: Next) -> Response {
    let token = presented_token(req.headers()).unwrap_or_default();
    match oidc.verifier(token).await {
        Ok(principal) => {
            let extensions = req.extensions_mut();
            extensions.insert(Authenticated);
            extensions.insert(Identite(principal.sujet));
            extensions.insert(principal.persona);
            next.run(req).await
        }
        Err(refus) => {
            tracing::warn!(status = refus.status().as_u16(), reason = %refus.message(), "MCP request refused");
            let mut response = (
                refus.status(),
                Json(rpc_err(None, ErrorCode::INVALID_REQUEST.0, refus.message())),
            )
                .into_response();
            if let Some(value) = refus
                .www_authenticate(oidc.config())
                .and_then(|value| HeaderValue::from_str(&value).ok())
            {
                response
                    .headers_mut()
                    .insert(axum::http::header::WWW_AUTHENTICATE, value);
            }
            response
        }
    }
}

/// Liveness probe. Supervisors and the plugin front-end poll this to decide
/// the server is up, so it must answer without touching the tool services:
/// a health check that can hang behind an audit is not a health check.
async fn health() -> Json<Value> {
    Json(json!({"status": "ok", "version": env!("CARGO_PKG_VERSION")}))
}

/// CORS for the MCP endpoint, from a comma-separated allowlist (the
/// `--cors-origin` flag, defaulting to `RGAA_CORS_ORIGINS`).
///
/// Fails closed: with the allowlist absent, empty, or holding nothing that
/// parses as an origin, no cross-origin request is allowed. The previous
/// default allowed any origin, which is not safe for this endpoint even bound
/// to loopback — a page open in the user's browser can POST to
/// `http://127.0.0.1:3000/mcp`, and `jsonrpc` takes the body as a `String`
/// without checking `Content-Type`, so a `text/plain` POST (no preflight)
/// reaches `tools/call`. `analyze` and `audit_url` then fetch
/// caller-controlled URLs and return the results. CWE-942.
///
/// Note this layer is not authentication: anything that can reach the port
/// directly, rather than through a browser, is unaffected by CORS.
pub fn cors_from_origins(raw: Option<&str>) -> CorsLayer {
    let base = CorsLayer::new()
        .allow_methods([
            axum::http::Method::GET,
            axum::http::Method::POST,
            axum::http::Method::OPTIONS,
        ])
        // Named one by one, not `Any`: a wildcard `expose-headers` is ignored
        // on credentialed requests, the same trap as `allow-headers` below.
        // Without these a browser client cannot read its tier or quota.
        .expose_headers(
            rgaa_license::gate::headers::EXPOSED
                .iter()
                .map(|&name| HeaderName::from_static(name))
                .collect::<Vec<_>>(),
        )
        // `mirror_request`, not `Any`. `Any` emits
        // `Access-Control-Allow-Headers: *`, and under the Fetch spec that
        // wildcard deliberately does NOT cover `Authorization`. With a token
        // configured, an allowlisted browser origin would therefore fail its
        // preflight and never send the POST at all — the one case the docs
        // promise works. Mirroring echoes back exactly the headers the
        // preflight asked for, which covers `Authorization` and keeps the
        // previous "any header" latitude for everything else. The origin
        // allowlist, not this, is what decides who gets a usable preflight.
        .allow_headers(AllowHeaders::mirror_request());

    let origins = parse_origins(raw);
    if origins.is_empty() {
        if raw.is_some_and(|r| !r.trim().is_empty()) {
            tracing::warn!(
                "CORS allowlist contained no usable origin; denying all cross-origin requests"
            );
        }
        return base;
    }
    base.allow_origin(origins)
}

/// Parse a comma-separated allowlist into origins.
///
/// Shared by the CORS layer and [`AuthPolicy`] so the list a browser may read
/// a response from and the list it may *run a tool* from cannot drift apart.
fn parse_origins(raw: Option<&str>) -> Vec<HeaderValue> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    let mut origins = Vec::new();
    for candidate in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        match HeaderValue::from_str(candidate) {
            Ok(origin) => origins.push(origin),
            // Named rather than silently dropped: a typo used to widen the
            // policy to "any origin" instead of narrowing it.
            Err(_) => tracing::warn!(
                origin = candidate,
                "ignoring unparseable entry in the CORS allowlist"
            ),
        }
    }
    origins
}

#[derive(Debug, serde::Deserialize)]
struct JsonRpcRequest {
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Option<Value>,
}

fn rpc_ok(id: Option<Value>, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn rpc_err(id: Option<Value>, code: i32, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

fn error_data_to_rpc(id: Option<Value>, error: ErrorData) -> Value {
    let mut response = rpc_err(id, error.code.0, error.message.as_ref());
    if let Some(data) = error.data {
        response["error"]["data"] = data;
    }
    response
}

/// #1004 : per-request context for client-account authorization, built when
/// identity mode resolves an identity and the accords directory is
/// configured. Absent in the local single-agency mode, where nothing is
/// checked.
struct ContexteAutorisation {
    identite: String,
    accords: rgaa_mcp::autorisation::Accords,
}

/// Why a tool call was refused before dispatch (#1004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefusAppel {
    /// The identity has no accord on the target account.
    PasDAccord,
    /// The identity has an accord on the account, but none of its roles
    /// covers the action.
    RoleInsuffisant,
    /// Agency-level account management (creation, import) is not covered.
    GestionComptes,
    /// The accords directory is unreadable: fail closed.
    Configuration,
    /// An explicit confirmation is required for an account write or revocation.
    Confirmation,
    /// A targeted audit is not stored or has no client account binding (#1160).
    AuditSansCompte,
    /// `a11y.audit_url` without `compte_id`: its audit would be stored unreadable (#1167).
    AuditUrlSansCompte,
    /// The audit storage could not be read to find the audit's account: fail closed.
    Stockage,
}

impl RefusAppel {
    fn message(self) -> &'static str {
        match self {
            Self::Configuration => {
                "client account accords configuration is unreadable; see RGAA_ACCORDS_CLIENTS"
            }
            Self::PasDAccord | Self::RoleInsuffisant => {
                "identity not authorized for this client account; see RGAA_ACCORDS_CLIENTS"
            }
            Self::GestionComptes => {
                "identity not authorized to manage client accounts; see RGAA_ACCORDS_CLIENTS"
            }
            Self::Confirmation => {
                "account write requires explicit confirmation with X-Rgaa-Confirm-Write: true"
            }
            Self::AuditSansCompte => {
                "audit is not stored or not bound to a client account; refused while RGAA_ACCORDS_CLIENTS is configured"
            }
            Self::AuditUrlSansCompte => {
                "audit_url requires compte_id while RGAA_ACCORDS_CLIENTS is configured; add the client account to audit"
            }
            Self::Stockage => "audit storage is unreadable; cannot check the audit's client account",
        }
    }

    fn status(self) -> StatusCode {
        match self {
            Self::Configuration | Self::Stockage => StatusCode::INTERNAL_SERVER_ERROR,
            Self::PasDAccord
            | Self::RoleInsuffisant
            | Self::GestionComptes
            | Self::AuditSansCompte
            | Self::AuditUrlSansCompte => StatusCode::FORBIDDEN,
            Self::Confirmation => StatusCode::PRECONDITION_REQUIRED,
        }
    }
}

/// Build the per-request authorization context (#1004).
///
/// `Ok(None)`: local single-agency mode — no directory configured, nothing
/// to check or filter. A directory present but unreadable is an error: the
/// call is refused rather than served unmetered.
fn construire_contexte(identite: &str) -> Result<Option<ContexteAutorisation>, RefusAppel> {
    match rgaa_mcp::autorisation::Accords::depuis_env(rgaa_mcp::autorisation::ACCORDS_CLIENTS_ENV) {
        Ok(Some(accords)) => Ok(Some(ContexteAutorisation {
            identite: identite.to_owned(),
            accords,
        })),
        Ok(None) => Ok(None),
        Err(error) => {
            tracing::error!(
                error = %error,
                "client account accords configuration is unreadable; refusing tool calls"
            );
            Err(RefusAppel::Configuration)
        }
    }
}

/// Verify one tool call against the caller's identity before dispatch
/// (#1004). Lists are not refused: their response is filtered to the granted
/// accounts once the tool has run.
fn verifier_appel(
    tool: &str,
    arguments: &Value,
    contexte: &ContexteAutorisation,
) -> Result<(), RefusAppel> {
    use rgaa_mcp::autorisation::{
        cible_compte_outil, est_outil_liste_comptes, outil_niveau_agence,
    };
    if est_outil_liste_comptes(tool) {
        return Ok(());
    }
    if let Some((compte_id, action)) = cible_compte_outil(tool, arguments) {
        return decider_compte(contexte, &compte_id, action);
    }
    if matches!(tool, "audit_url" | "a11y.audit_url") {
        return Err(RefusAppel::AuditUrlSansCompte);
    }
    if let Some(action) = outil_niveau_agence(tool) {
        if contexte
            .accords
            .accorde_niveau_agence(&contexte.identite, action)
        {
            return Ok(());
        }
        return Err(RefusAppel::GestionComptes);
    }
    Ok(())
}

fn decider_compte(
    contexte: &ContexteAutorisation,
    compte_id: &str,
    action: rgaa_mcp::autorisation::Action,
) -> Result<(), RefusAppel> {
    use rgaa_mcp::autorisation::{Decision, MotifRefus};
    match contexte
        .accords
        .decider(&contexte.identite, compte_id, action)
    {
        Decision::Accorde => Ok(()),
        Decision::Refuse(MotifRefus::PasDAccord) => Err(RefusAppel::PasDAccord),
        Decision::Refuse(MotifRefus::RoleInsuffisant) => Err(RefusAppel::RoleInsuffisant),
    }
}

/// #1160: a tool that names a stored audit by id is decided on the account that owns the
/// audit, exactly as if it had passed that `compte_id`. An unbound or unknown audit is
/// refused. Returns the implicit `reaudit` reference to pin into the call's arguments.
async fn verifier_audits(
    server: &ToolServer,
    tool: &str,
    arguments: &Value,
    contexte: &ContexteAutorisation,
) -> Result<Option<String>, RefusAppel> {
    let cibles = server
        .comptes_des_audits_cibles(tool, arguments)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, tool = %tool, "audit account lookup failed");
            RefusAppel::Stockage
        })?;
    let Some(cibles) = cibles else {
        return Ok(None);
    };
    for compte in cibles.comptes {
        let compte = compte.ok_or(RefusAppel::AuditSansCompte)?;
        decider_compte(contexte, &compte, cibles.action)?;
    }
    Ok(cibles.reference_implicite)
}

fn exige_confirmation_ecriture(tool: &str) -> bool {
    matches!(
        rgaa_mcp::groups::dispatch_name(tool),
        "creer_compte_client"
            | "ajouter_actif"
            | "importer_comptes_clients"
            | "connecteur_connecter"
            | "connecteur_importer"
            | "connecteur_revoquer"
            | "importer_piece"
            | "compte_create"
            | "compte_add_asset"
            | "compte_import"
    )
}

/// #1004: keep only the accounts granted to the caller in a list response.
/// A `*` accord keeps everything; an identity without any accord keeps
/// nothing.
fn filtrer_liste_comptes(value: &mut Value, contexte: &ContexteAutorisation) {
    let Some(visibles) = contexte.accords.comptes_visibles(&contexte.identite) else {
        // Accord `*` : tous les comptes de l'agence restent visibles.
        return;
    };
    let Value::Array(comptes) = value else {
        // Shape unexpected: leave the response untouched rather than
        // guessing at a filter.
        return;
    };
    comptes.retain(|compte| {
        compte
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| visibles.iter().any(|visible| visible == id))
    });
}

/// A refusal before dispatch, as a JSON-RPC error with the status that tells
/// the caller what to change (403 for a right, 500 for a broken config).
fn reponse_refus(id: Option<Value>, refus: RefusAppel) -> Response {
    let mut response = (
        refus.status(),
        Json(rpc_err(id, ErrorCode::INVALID_REQUEST.0, refus.message())),
    )
        .into_response();
    if refus == RefusAppel::Confirmation {
        // Tells the caller which header to resend with the request.
        append_headers(&mut response, vec![("x-rgaa-confirm-write", "true".into())]);
    }
    response
}

async fn jsonrpc(
    State(state): State<AppState>,
    authenticated: Option<Extension<Authenticated>>,
    identite: Option<Extension<Identite>>,
    persona: Option<Extension<Persona>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let request: JsonRpcRequest = match serde_json::from_str(&body) {
        Ok(r) => r,
        Err(e) => {
            return Json(rpc_err(None, ErrorCode::PARSE_ERROR.0, e.to_string())).into_response();
        }
    };
    let id = request.id.clone();
    let envelope = match request.method.as_str() {
        "initialize" => rpc_ok(
            id,
            json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "rgaa-mcp-http", "version": env!("CARGO_PKG_VERSION")}
            }),
        ),
        "notifications/initialized" | "notifications/cancelled" => {
            return StatusCode::NO_CONTENT.into_response();
        }
        "tools/list" => {
            let mut tools: Vec<Tool> = state.server.available_tools();
            if let Some(Extension(persona)) = persona {
                tools.retain(|tool| persona.allows(&tool.name));
            }
            rgaa_mcp::registry::filter_output_schemas_2025_03_26(&mut tools);
            rpc_ok(id, json!({"tools": tools}))
        }
        "tools/call" => {
            let mut params: CallToolRequestParams = match request
                .params
                .clone()
                .map(serde_json::from_value)
                .transpose()
            {
                Ok(Some(p)) => p,
                Ok(None) => {
                    return Json(rpc_err(id, ErrorCode::INVALID_PARAMS.0, "missing params"))
                        .into_response();
                }
                Err(e) => {
                    return Json(rpc_err(id, ErrorCode::INVALID_PARAMS.0, e.to_string()))
                        .into_response();
                }
            };
            // #1056: the token's persona narrows the tools before anything else.
            if let Some(Extension(persona)) = persona {
                if !persona.allows(params.name.as_ref()) {
                    let mut response = (
                        StatusCode::FORBIDDEN,
                        Json(rpc_err(
                            id,
                            ErrorCode::INVALID_REQUEST.0,
                            format!(
                                "tool is not available for the token's scopes: {}",
                                params.name
                            ),
                        )),
                    )
                        .into_response();
                    response.headers_mut().insert(
                        axum::http::header::WWW_AUTHENTICATE,
                        HeaderValue::from_static(r#"Bearer error="insufficient_scope""#),
                    );
                    return response;
                }
            }
            let name = rgaa_mcp::groups::dispatch_name(params.name.as_ref());
            if matches!(
                name,
                "get_audit_result"
                    | "list_audits"
                    | "valider_echantillon"
                    | "reaudit"
                    | "batch_status"
                    | "batch_result"
                    | "creer"
                    | "lister"
                    | "rattacher_audit"
                    | "journal"
                    | "changer_etape"
                    | "lister_pieces"
            ) && authenticated.is_none()
            {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(rpc_err(
                        id,
                        ErrorCode::INVALID_REQUEST.0,
                        "audit history requires a bearer token; configure RGAA_MCP_TOKEN",
                    )),
                )
                    .into_response();
            }
            // #1004 : identité → comptes clients. Le mode local
            // mono-agence (identité non résolue) ne vérifie rien et garde
            // exactement le comportement du jeton partagé.
            let contexte = match identite {
                Some(Extension(identite)) => match construire_contexte(&identite.0) {
                    Ok(contexte) => contexte,
                    Err(refus) => return reponse_refus(id, refus),
                },
                None => None,
            };
            if let Some(contexte) = &contexte {
                let arguments = Value::Object(params.arguments.clone().unwrap_or_default());
                if let Err(refus) = verifier_appel(name, &arguments, contexte) {
                    tracing::warn!(
                        identite = %contexte.identite,
                        tool = %name,
                        refus = ?refus,
                        "tool call refused before dispatch"
                    );
                    return reponse_refus(id, refus);
                }
            }
            // The capability profile narrows what authorization allows; it never
            // replaces it, so it runs after the account check (#1004).
            if let Err(refus) = state.server.profile_refusal(params.name.as_ref()) {
                return Json(error_data_to_rpc(id, refus)).into_response();
            }
            // #1160: stored audits are read only for a call the profile admits.
            if let Some(contexte) = &contexte {
                let arguments = Value::Object(params.arguments.clone().unwrap_or_default());
                match verifier_audits(&state.server, name, &arguments, contexte).await {
                    Ok(Some(reference)) => {
                        params
                            .arguments
                            .get_or_insert_with(Default::default)
                            .insert("reference_audit_id".into(), Value::String(reference));
                    }
                    Ok(None) => {}
                    Err(refus) => {
                        tracing::warn!(
                            identite = %contexte.identite,
                            tool = %name,
                            refus = ?refus,
                            "tool call refused before dispatch"
                        );
                        return reponse_refus(id, refus);
                    }
                }
            }
            // After the profile check: a tool the profile refuses is refused the
            // same way as over stdio, never with a confirmation request (#1084).
            if exige_confirmation_ecriture(name)
                && !headers
                    .get("x-rgaa-confirm-write")
                    .and_then(|value| value.to_str().ok())
                    .is_some_and(|value| value.eq_ignore_ascii_case("true"))
            {
                return reponse_refus(id, RefusAppel::Confirmation);
            }
            let tool_name = params.name.to_string();
            let _ = state.events.send(ProgressEvent {
                event: "tool_started",
                tool: tool_name.clone(),
            });
            // The tool method makes the licence decision itself (one check
            // for stdio and HTTP); capturing it here gives the HTTP response
            // the refusal's status and headers without checking twice.
            let (outcome, licence) = rgaa_mcp::capture_license_outcome(call_tool(
                &state.server,
                name,
                params.arguments,
                contexte.as_ref(),
            ))
            .await;
            let _ = state.events.send(ProgressEvent {
                event: "tool_completed",
                tool: tool_name.clone(),
            });
            // #1035 : a call through a legacy alias still runs, but says so.
            let alias_of = rgaa_mcp::groups::canonical_for_alias(&tool_name);
            let outcome = outcome.map(|result| mark_alias_result(result, alias_of));
            match licence {
                Some(LicenseOutcome::Denied(denial)) => {
                    return mark_alias_response(denial_response(id, &tool_name, &denial), alias_of);
                }
                Some(LicenseOutcome::Admitted(admission)) => {
                    let envelope = match outcome {
                        Ok(result) => rpc_ok(id, result),
                        Err(error) => error_data_to_rpc(id, error),
                    };
                    let mut response = Json(envelope).into_response();
                    append_headers(&mut response, admission.headers());
                    return mark_alias_response(response, alias_of);
                }
                Some(LicenseOutcome::Exempt) | None => {
                    let envelope = match outcome {
                        Ok(result) => rpc_ok(id, result),
                        Err(error) => error_data_to_rpc(id, error),
                    };
                    return mark_alias_response(Json(envelope).into_response(), alias_of);
                }
            }
        }
        other => rpc_err(id, ErrorCode::METHOD_NOT_FOUND.0, other),
    };
    Json(envelope).into_response()
}

/// Adds `_meta.deprecation` to the result of a call made through a legacy alias.
fn mark_alias_result(mut result: Value, canonical: Option<&str>) -> Value {
    if let (Some(canonical), Some(object)) = (canonical, result.as_object_mut()) {
        object.insert(
            "_meta".into(),
            json!({"deprecation": {
                "deprecated": true,
                "use": canonical,
                "notice": rgaa_mcp::groups::ALIAS_COMPATIBILITY_NOTICE,
                "sunset": rgaa_mcp::groups::ALIAS_SUNSET_DATE,
            }}),
        );
    }
    result
}

/// `Deprecation`, `Sunset` (RFC 8594) and `X-Rgaa-Tool-Replacement` headers, whatever the outcome of the call.
fn mark_alias_response(mut response: Response, canonical: Option<&str>) -> Response {
    if let Some(canonical) = canonical {
        append_headers(
            &mut response,
            vec![
                ("deprecation", "true".to_string()),
                (
                    "sunset",
                    rgaa_mcp::groups::ALIAS_SUNSET_HTTP_DATE.to_string(),
                ),
                ("x-rgaa-tool-replacement", canonical.to_string()),
            ],
        );
    }
    response
}

/// A licence refusal over HTTP: the denial's status (401/402/429) and headers
/// (`Retry-After` on quota), with a JSON-RPC error that names the denied tool.
fn denial_response(id: Option<Value>, tool: &str, denial: &rgaa_license::Denial) -> Response {
    let status = StatusCode::from_u16(denial.http_status()).unwrap_or(StatusCode::PAYMENT_REQUIRED);
    let envelope = error_data_to_rpc(id, denial_error_data_for_tool(tool, denial));
    let mut response = (status, Json(envelope)).into_response();
    append_headers(&mut response, denial.headers());
    response
}

fn append_headers(response: &mut Response, pairs: Vec<(&'static str, String)>) {
    let headers = response.headers_mut();
    for (name, value) in pairs {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(&value),
        ) {
            headers.insert(name, value);
        }
    }
}

fn parse_args<T: serde::de::DeserializeOwned>(_name: &str, args: Value) -> Result<T, ErrorData> {
    let arguments = args.as_object().cloned().unwrap_or_default();
    rmcp::handler::server::tool::parse_json_object(arguments)
}

/// A dossier belongs to no client account yet, so with per-account control an
/// identity could read or write another account's dossier: refused until it does.
fn refuser_dossier_sous_controle_de_compte(
    contexte: Option<&ContexteAutorisation>,
) -> Result<(), ErrorData> {
    if contexte.is_some() {
        return Err(rgaa_mcp::McpFailure::policy(
            "dossier tools are unavailable under per-account access control: a dossier is not bound to a client account yet",
        )
        .into_error_data());
    }
    Ok(())
}

async fn call_tool(
    server: &ToolServer,
    name: &str,
    arguments: Option<serde_json::Map<String, Value>>,
    // #1004 : present in hosted mode with a configured accords directory;
    // used to filter account-list responses to the granted accounts.
    contexte: Option<&ContexteAutorisation>,
) -> Result<Value, ErrorData> {
    let arguments = Value::Object(arguments.unwrap_or_default());
    let value: Value = match name {
        "list_controls" | "seo.list_controls" => {
            let McpJson(resp) = server.seo_list_controls()?;
            resp
        }
        "evaluate" | "seo.evaluate" => {
            let req: rgaa_mcp::EvaluateSeoInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.seo_evaluate(Parameters(req)).await?;
            resp
        }
        "snapshot_on_audit_run" | "seo.snapshot_on_audit_run" => {
            let req: rgaa_mcp::SeoSnapshotInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.seo_snapshot_on_audit_run(Parameters(req)).await?;
            resp
        }
        "collect_performance" | "seo.collect_performance" => {
            let req: rgaa_mcp::CollectPerformanceInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.seo_collect_performance(Parameters(req)).await?;
            resp
        }
        "get_profile" => {
            let McpJson(resp) = server.eaa_get_profile()?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize EAA profile response: {e}"), None)
            })?
        }
        "get_requirement" => {
            let req: rgaa_mcp::GetEaaRequirementInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.eaa_get_requirement(Parameters(req))?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize EAA requirement response: {e}"), None)
            })?
        }
        "analyze" | "a11y.analyze" => {
            let req: rgaa_mcp::AnalyzeRequest = parse_args(name, arguments)?;
            let McpJson(resp) = server.analyze(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize analyze response: {e}"), None)
            })?
        }
        "remediate" | "a11y.remediate" => {
            let req: rgaa_mcp::RemediationRequest = parse_args(name, arguments)?;
            let McpJson(resp) = server.remediate(Parameters(req))?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize remediate response: {e}"), None)
            })?
        }
        "igt" | "a11y.igt" => {
            let req: rgaa_mcp::GuidedTestRequest = parse_args(name, arguments)?;
            let McpJson(resp) = server.igt(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize igt response: {e}"), None)
            })?
        }
        "audit_url" | "a11y.audit_url" => {
            let req: rgaa_mcp::AuditUrlInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.audit_url(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize audit_url response: {e}"), None)
            })?
        }
        "get_audit_result" => {
            let req: rgaa_mcp::GetAuditInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.get_audit_result(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize get_audit_result response: {e}"), None)
            })?
        }
        "list_audits" => {
            let req: rgaa_mcp::ListAuditsInput = parse_args(name, arguments)?;
            // #1160: in identity mode, only the audits of accounts the caller may read.
            let resp = match contexte {
                Some(contexte) => {
                    let visible = |compte: &str| {
                        matches!(
                            contexte.accords.decider(
                                &contexte.identite,
                                compte,
                                rgaa_mcp::autorisation::Action::Lire,
                            ),
                            rgaa_mcp::autorisation::Decision::Accorde
                        )
                    };
                    server.list_audits_visibles(req, &visible).await?
                }
                None => server.list_audits(Parameters(req)).await?.0,
            };
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize list_audits response: {e}"), None)
            })?
        }
        "valider_echantillon" => {
            let req: rgaa_mcp::ValiderEchantillonInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.valider_echantillon(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize valider_echantillon response: {e}"),
                    None,
                )
            })?
        }
        // Dossier tools (#562): `dispatch_name` strips the `dossier.` prefix.
        "creer" => {
            refuser_dossier_sous_controle_de_compte(contexte)?;
            let req: rgaa_mcp::DossierCreerInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.dossier_creer(Parameters(req)).await?;
            resp
        }
        "lister" => {
            refuser_dossier_sous_controle_de_compte(contexte)?;
            let req: rgaa_mcp::DossierListerInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.dossier_lister(Parameters(req)).await?;
            resp
        }
        "rattacher_audit" => {
            refuser_dossier_sous_controle_de_compte(contexte)?;
            let req: rgaa_mcp::DossierRattacherInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.dossier_rattacher_audit(Parameters(req)).await?;
            resp
        }
        "journal" => {
            refuser_dossier_sous_controle_de_compte(contexte)?;
            let req: rgaa_mcp::DossierRefInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.dossier_journal(Parameters(req)).await?;
            resp
        }
        "changer_etape" => {
            refuser_dossier_sous_controle_de_compte(contexte)?;
            let req: rgaa_mcp::DossierEtapeInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.dossier_changer_etape(Parameters(req)).await?;
            resp
        }
        "lister_pieces" => {
            refuser_dossier_sous_controle_de_compte(contexte)?;
            let req: rgaa_mcp::DossierRefInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.dossier_lister_pieces(Parameters(req)).await?;
            resp
        }
        "reaudit" => {
            let req: rgaa_mcp::ReauditInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.reaudit(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize reaudit response: {e}"), None)
            })?
        }
        "batch_run" | "audit.batch_run" => {
            let req: rgaa_mcp::BatchRunInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.audit_batch_run(Parameters(req)).await?;
            resp
        }
        "batch_status" | "audit.batch_status" => {
            let req: rgaa_mcp::BatchRefInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.audit_batch_status(Parameters(req)).await?;
            resp
        }
        "batch_result" | "audit.batch_result" => {
            let req: rgaa_mcp::BatchRefInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.audit_batch_result(Parameters(req)).await?;
            resp
        }
        // A tool is only reachable over HTTP once it has an arm here: this
        // dispatch is hand-written, while `tools/list` comes from the macro
        // router, so a missing arm advertises a tool that then 404s.
        "source_map" | "depot.source_map" => {
            let req: rgaa_mcp::SourceMapRequest = parse_args(name, arguments)?;
            let McpJson(resp) = server.source_map(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize source_map response: {e}"), None)
            })?
        }
        "verify_fix" | "a11y.verify_fix" => {
            let req: rgaa_mcp::VerifyFixRequest = parse_args(name, arguments)?;
            let McpJson(resp) = server.verify_fix(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize verify_fix response: {e}"), None)
            })?
        }
        "verify_replay" | "a11y.verify_replay" => {
            let req: rgaa_mcp::VerifyReplayRequest = parse_args(name, arguments)?;
            let McpJson(resp) = server.verify_replay(Parameters(req)).await?;
            resp
        }
        "list_criteria" | "a11y.list_criteria" => {
            let McpJson(resp) = server.list_criteria()?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize list_criteria response: {e}"), None)
            })?
        }
        "search" | "catalog.search" => {
            let req: rgaa_mcp::CatalogSearchInput = parse_args(name, arguments)?;
            let McpJson(result) = server.catalog_search_tool(Parameters(req))?;
            serde_json::to_value(result).map_err(|e| {
                ErrorData::internal_error(format!("serialize catalog.search response: {e}"), None)
            })?
        }
        "lint_static" | "a11y.lint_static" => {
            let req: rgaa_mcp::LintStaticRequest = parse_args(name, arguments)?;
            let McpJson(resp) = server.lint_static(Parameters(req))?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize lint_static response: {e}"), None)
            })?
        }
        "get_test_methodology" | "a11y.get_test_methodology" => {
            let req: rgaa_mcp::GetTestMethodologyRequest = parse_args(name, arguments)?;
            let McpJson(resp) = server.get_test_methodology(Parameters(req))?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize get_test_methodology response: {e}"),
                    None,
                )
            })?
        }
        "connecteur_connecter" | "compte.connecteur_connecter" => {
            let req: rgaa_mcp::tools::connector_context::ConnectorConnectInput =
                parse_args(name, arguments)?;
            let McpJson(resp) = server.connecteur_connecter(Parameters(req)).await?;
            resp
        }
        "connecteur_lister" | "compte.connecteur_lister" => {
            let req: rgaa_mcp::tools::connector_context::ConnectorAccountInput =
                parse_args(name, arguments)?;
            let McpJson(resp) = server.connecteur_lister(Parameters(req)).await?;
            resp
        }
        "connecteur_importer" | "compte.connecteur_importer" => {
            let req: rgaa_mcp::tools::connector_context::ConnectorImportInput =
                parse_args(name, arguments)?;
            let McpJson(resp) = server.connecteur_importer(Parameters(req)).await?;
            resp
        }
        "connecteur_inspecter" | "compte.connecteur_inspecter" => {
            let req: rgaa_mcp::tools::connector_context::ConnectorInspectInput =
                parse_args(name, arguments)?;
            let McpJson(resp) = server.connecteur_inspecter(Parameters(req)).await?;
            resp
        }
        "connecteur_revoquer" | "compte.connecteur_revoquer" => {
            let req: rgaa_mcp::tools::connector_context::ConnectorRevokeInput =
                parse_args(name, arguments)?;
            let McpJson(resp) = server.connecteur_revoquer(Parameters(req)).await?;
            resp
        }
        "list_analysis_plugins" | "a11y.list_analysis_plugins" => {
            let McpJson(resp) = server.list_analysis_plugins()?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize list_analysis_plugins response: {e}"),
                    None,
                )
            })?
        }
        "run_analysis_plugin" | "a11y.run_analysis_plugin" => {
            let req: rgaa_mcp::RunAnalysisPluginInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.run_analysis_plugin(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize run_analysis_plugin response: {e}"),
                    None,
                )
            })?
        }
        "rgesn_audit" | "a11y.rgesn_audit" => {
            let req: rgaa_mcp::RgesnAuditInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.a11y_rgesn_audit(Parameters(req)).await?;
            resp
        }
        "list_comptes_clients" | "compte_list" => {
            let req: rgaa_mcp::CompteListInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.compte_list(Parameters(req)).await?;
            let mut value = serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize compte_list response: {e}"), None)
            })?;
            // #1004 : the caller only sees the accounts they have an accord
            // on; a `*` accord keeps the whole agency list.
            if let Some(contexte) = contexte {
                filtrer_liste_comptes(&mut value, contexte);
            }
            value
        }
        "get_compte_client" | "compte_get" => {
            let req: rgaa_mcp::CompteGetInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.compte_get(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize compte_get response: {e}"), None)
            })?
        }
        "creer_compte_client" | "compte_create" => {
            let req: rgaa_mcp::CompteCreateInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.compte_create(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize compte_create response: {e}"), None)
            })?
        }
        "ajouter_actif" | "compte_add_asset" => {
            let req: rgaa_mcp::CompteAddAssetInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.compte_add_asset(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize compte_add_asset response: {e}"), None)
            })?
        }
        "importer_comptes_clients" | "compte_import" => {
            let req: rgaa_mcp::CompteImportInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.compte_import(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize compte_import response: {e}"), None)
            })?
        }
        "brief_de_compte" | "compte_brief" => {
            let req: rgaa_mcp::CompteBriefInput = parse_args(name, arguments)?;
            let resp = server.compte_brief(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize compte_brief response: {e}"), None)
            })?
        }
        "compte_demander_validation" => {
            let req = parse_args(name, arguments)?;
            let McpJson(resp) = server.compte_demander_validation(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize compte_demander_validation response: {e}"),
                    None,
                )
            })?
        }
        "verifier_catalogue" | "compte.verifier_catalogue" => {
            let req: rgaa_mcp::CompteVerifierCatalogueInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.compte_verifier_catalogue(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize compte.verifier_catalogue response: {e}"),
                    None,
                )
            })?
        }
        "verifier_rapport" | "compte.verifier_rapport" => {
            let req: rgaa_mcp::CompteVerifierRapportInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.compte_verifier_rapport(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize compte.verifier_rapport response: {e}"),
                    None,
                )
            })?
        }
        "importer_piece" | "compte.importer_piece" => {
            let req: rgaa_mcp::ImporterPieceInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.compte_importer_piece(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize compte.importer_piece response: {e}"),
                    None,
                )
            })?
        }
        "proposer_levier" | "compte_proposer_levier" => {
            let req: rgaa_mcp::CompteProposerLevierInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.compte_proposer_levier(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize compte_proposer_levier response: {e}"),
                    None,
                )
            })?
        }
        "compte_proposer_recherche" => {
            let req: rgaa_mcp::CompteProposerRechercheInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.compte_proposer_recherche(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize compte_proposer_recherche response: {e}"),
                    None,
                )
            })?
        }
        "cartographier_compte_client" => {
            let req: rgaa_mcp::CompteClientInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.cartographier_compte_client(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize cartographier_compte_client response: {e}"),
                    None,
                )
            })?
        }
        "auditer_compte_client" => {
            let req: rgaa_mcp::AuditerCompteClientInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.auditer_compte_client(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize auditer_compte_client response: {e}"),
                    None,
                )
            })?
        }
        "opportunites_compte_client" => {
            let req: rgaa_mcp::CompteClientInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.opportunites_compte_client(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(
                    format!("serialize opportunites_compte_client response: {e}"),
                    None,
                )
            })?
        }
        "veille_ecarts" => {
            let req: rgaa_mcp::CompteClientInput = parse_args(name, arguments)?;
            let McpJson(resp) = server.veille_ecarts(Parameters(req)).await?;
            serde_json::to_value(resp).map_err(|e| {
                ErrorData::internal_error(format!("serialize veille_ecarts response: {e}"), None)
            })?
        }
        other => {
            return Err(ErrorData::invalid_params(
                format!("unknown tool: {other}"),
                None,
            ));
        }
    };
    Ok(json!({
        "content": [{"type": "text", "text": value.to_string()}],
        "structuredContent": value,
        "isError": false
    }))
}

async fn sse_events(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.events.subscribe();
    let stop = state.shutdown.subscribe();
    let stream = futures::stream::unfold((rx, stop), |(mut rx, mut stop)| async move {
        // Checked before awaiting as well as inside the select: a client that
        // connects after `begin_shutdown` would otherwise never observe the
        // `changed()` edge and would keep the connection — and the drain —
        // open.
        if *stop.borrow_and_update() {
            return None;
        }
        loop {
            let received = tokio::select! {
                _ = stop.changed() => return None,
                received = rx.recv() => received,
            };
            match received {
                Ok(ev) => {
                    let data = serde_json::to_string(&ev).unwrap_or_else(|_| "{}".into());
                    let event = Event::default().event(ev.event).data(data);
                    return Some((Ok(event), (rx, stop)));
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

// Re-export for callers that need the tool server type.
pub use rgaa_mcp::ToolServer as _ToolServerReexportGuard;

/// Listen, CORS and transport flags for the MCP server.
///
/// Lives here rather than in either binary because both `rgaa mcp-server`
/// and the standalone `rgaa-mcp-http` start the same server: two hand-rolled
/// copies of the flags is how `--cors-origin` ends up meaning two different
/// things depending on which entry point you used.
#[derive(Debug, Clone, clap::Args)]
pub struct McpServerArgs {
    /// TCP port to listen on.
    #[arg(long, env = "PORT", default_value_t = 3000)]
    pub port: u16,
    /// Address to bind. Defaults to loopback; binding elsewhere requires
    /// `--auth-token` or `RGAA_MCP_TOKEN`.
    #[arg(long, env = "HOST", default_value = "127.0.0.1")]
    pub host: String,
    /// Comma-separated browser origins allowed to call the server.
    ///
    /// Unset means no cross-origin request is allowed. That is deliberate:
    /// see [`cors_from_origins`].
    #[arg(long, env = "RGAA_CORS_ORIGINS")]
    pub cors_origin: Option<String>,
    /// Shared secret every MCP request must present as
    /// `Authorization: Bearer <token>`.
    ///
    /// Required for audit history over HTTP, even on loopback, and for any
    /// non-loopback listener. A tokenless loopback listener still allows
    /// other tools and should only be used on a trusted machine.
    ///
    /// Prefer the `RGAA_MCP_TOKEN` environment variable over this flag: a
    /// command line is world-readable through `ps` and
    /// `/proc/<pid>/cmdline`, so passing the secret as an argument hands it
    /// to every local user and to anything sampling process listings.
    #[arg(long, env = "RGAA_MCP_TOKEN")]
    pub auth_token: Option<String>,
    /// Serve MCP over stdin/stdout instead of HTTP.
    ///
    /// Kept so the MCP client configurations written by `install.sh` before
    /// the HTTP transport existed keep working unchanged.
    #[arg(long)]
    pub stdio: bool,
    /// Capability profile whose tools `tools/list` announces and `tools/call`
    /// admits: `minimal`, `a11y`, `seo`, `account` or `developer` (#1034).
    ///
    /// Defaults to `minimal`. Select `developer` for the full registry.
    /// Licence and scopes still apply to every call.
    #[arg(long, env = "RGAA_MCP_PROFILE")]
    pub profile: Option<rgaa_mcp::registry::CapabilityProfile>,
}

/// Why the server stopped early. The variants are separate because the
/// operator's next move differs: a bind failure is a port clash, an HTTP
/// failure is not.
#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    /// HTTP startup was refused because no non-blank token was configured.
    #[error(
        "refusing to serve MCP on non-loopback address {host}: set --auth-token or RGAA_MCP_TOKEN"
    )]
    AuthRequired {
        /// Host configured for the refused listener.
        host: String,
    },
    /// Secret loading failed before the server started.
    #[error("secret configuration failed: {0}")]
    Configuration(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// #1004: the client-account accords directory is configured but no
    /// identity source is — per-account authorization needs identities to
    /// check against, so the server refuses to start in that half-configured
    /// state rather than serving unmetered account tools.
    #[error(
        "RGAA_ACCORDS_CLIENTS is configured without identities: set RGAA_MCP_IDENTITES to authorize client accounts per person"
    )]
    AccordsSansIdentites,
    #[error("cannot bind {addr}: {source}")]
    Bind {
        addr: String,
        #[source]
        source: std::io::Error,
    },
    #[error("HTTP server failed: {0}")]
    Http(#[source] std::io::Error),
    #[error("stdio transport failed: {0}")]
    Stdio(String),
}

/// The tool server the binaries expose, wired to the real Obscura bridge.
///
/// The bridge is lazy so that starting the server does not require a browser
/// substrate to be installed: tools that need one fail when called, rather
/// than the process refusing to start and taking `/health` down with it. For
/// the same reason its CDP port is ephemeral but allocated only when a tool
/// first starts the browser: an allocation failure is then that tool's error.
pub fn default_tool_server() -> ToolServer {
    let bridge = Arc::new(rgaa_mcp::LazyObscuraBridge::new(
        rgaa_obscura::ObscuraBridge::from_env().with_deferred_ephemeral_port(),
    ));
    ToolServer::new_with_analysis(
        Arc::new(rgaa_mcp::ObscuraAnalyzeService::new(Arc::clone(&bridge))),
        Arc::new(rgaa_mcp::RemediationServiceImpl::default()),
        Arc::new(rgaa_mcp::ObscuraGuidedService::new(Arc::clone(&bridge))),
        Arc::new(rgaa_mcp::OrchestrationService::new()),
        rgaa_mcp::configured_audit_storage(),
        Arc::new(rgaa_mcp::RegistryAnalysisService::with_bridge(bridge)),
    )
}

/// [`default_tool_server`] restricted to the configured capability profile (#1034).
fn profiled_tool_server(profile: Option<rgaa_mcp::registry::CapabilityProfile>) -> ToolServer {
    default_tool_server().with_capability_profile(profile.unwrap_or_default())
}

/// Loads the configuration and identity sources for the HTTP server.
///
/// # Safety
///
/// Call before creating any thread or giving one access to the process
/// environment: this function mutates it through `std::env::set_var`, which is
/// not safe against concurrent access.
pub unsafe fn load_mcp_secrets() -> Result<(), ServeError> {
    // SAFETY: the caller guarantees process environment is not accessed concurrently.
    unsafe { rgaa_mcp::secrets::load_mcp_secrets(true) }
        .map_err(|error| ServeError::Configuration(error.into_boxed_dyn_error()))
}

/// Run the MCP server as configured by `args`, returning once it has shut
/// down cleanly. Call [`load_mcp_secrets`] before parsing env-backed options.
pub async fn run(args: McpServerArgs) -> Result<(), ServeError> {
    run_inner(args, || {}).await
}

async fn run_inner(args: McpServerArgs, on_ready: impl FnOnce()) -> Result<(), ServeError> {
    if args.stdio {
        return run_stdio(args.profile).await;
    }

    let identites = std::env::var(IDENTITES_ENV)
        .ok()
        .filter(|valeur| !valeur.trim().is_empty());
    let oidc = OidcConfig::from_env().map_err(|e| ServeError::Configuration(e.into()))?;
    let fixed_token = args
        .auth_token
        .as_deref()
        .is_some_and(|token| !token.trim().is_empty())
        || identites.is_some();
    // #1056: one credential source per instance. Fixed tokens next to OIDC
    // would let a leaked development token bypass the provider.
    if oidc.is_some() && fixed_token {
        return Err(ServeError::Configuration(
            format!(
                "{} cannot be combined with RGAA_MCP_TOKEN or {IDENTITES_ENV}",
                oidc::OIDC_ISSUER_ENV
            )
            .into(),
        ));
    }
    let has_auth_token = fixed_token || oidc.is_some();
    if !has_auth_token && !is_loopback(&args.host) {
        return Err(ServeError::AuthRequired {
            host: args.host.clone(),
        });
    }
    // #1004 : un répertoire d'accords sans source d'identité ne peut pas
    // décider pour qui : refus de démarrer plutôt que d'exposer les outils
    // de comptes sans vérification par personne.
    let accords_configures = std::env::var(rgaa_mcp::autorisation::ACCORDS_CLIENTS_ENV)
        .ok()
        .is_some_and(|valeur| !valeur.trim().is_empty());
    if accords_configures && identites.is_none() && oidc.is_none() {
        return Err(ServeError::AccordsSansIdentites);
    }
    // Hosted HTTP: tier gating *and* the daily quota (#87). stdio keeps the
    // tool server's local default, which does not meter.
    let gate = Arc::new(LicenseGate::from_env(
        true,
        rgaa_mcp::upgrade_url_from_env(),
    ));
    let state = AppState::with_license(profiled_tool_server(args.profile), gate);
    let app = match oidc {
        Some(config) => app_with_oidc(
            state.clone(),
            args.cors_origin.as_deref(),
            OidcVerifier::new(config),
        ),
        None => app_with_auth_complete(
            state.clone(),
            args.cors_origin.as_deref(),
            args.auth_token.as_deref(),
            identites.as_deref(),
        ),
    };
    let addr = format!("{}:{}", args.host, args.port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .map_err(|source| ServeError::Bind {
            addr: addr.clone(),
            source,
        })?;
    on_ready();
    tracing::info!("rgaa mcp-server listening on http://{addr}");

    serve_until(listener, app, async move {
        terminate_signal().await;
        tracing::info!("termination signal received, draining in-flight requests");
        state.begin_shutdown();
    })
    .await
    .map_err(ServeError::Http)
}

/// Whether `host` keeps the listener on this machine.
///
/// Non-IP hostnames other than `localhost` are not resolved, avoiding DNS
/// lookups when deciding whether an unauthenticated listener is safe.
fn is_loopback(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| match ip {
            std::net::IpAddr::V4(ip) => ip.is_loopback(),
            std::net::IpAddr::V6(ip) => {
                // `to_ipv4` recognizes IPv4-mapped IPv6 addresses, not arbitrary IPv6 addresses.
                ip.is_loopback() || ip.to_ipv4().is_some_and(|ip| ip.is_loopback())
            }
        })
}

async fn run_stdio(
    profile: Option<rgaa_mcp::registry::CapabilityProfile>,
) -> Result<(), ServeError> {
    use rmcp::ServiceExt;
    let service = profiled_tool_server(profile)
        .serve(rmcp::transport::io::stdio())
        .await
        .map_err(|e| ServeError::Stdio(e.to_string()))?;
    service
        .waiting()
        .await
        .map_err(|e| ServeError::Stdio(e.to_string()))?;
    Ok(())
}

/// Serve `app` until `shutdown` resolves, then wait for the requests already
/// being handled to produce their responses.
///
/// Split out from [`run`] so the drain can be driven by something other than
/// a real signal in tests.
///
/// Serve a router on a pre-bound TCP listener until `shutdown` completes.
///
/// # Security
///
/// The router's authentication policy cannot be inferred from the listener;
/// callers must configure a non-blank token before serving on non-loopback.
pub async fn serve_until<F>(
    listener: tokio::net::TcpListener,
    app: Router,
    shutdown: F,
) -> std::io::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
}

/// Resolves on SIGTERM or SIGINT.
///
/// SIGTERM is the one that matters: it is what a container runtime, systemd
/// and the plugin supervisor send, and the default disposition kills the
/// process outright, cutting whatever response was mid-flight.
pub async fn terminate_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = match signal(SignalKind::terminate()) {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, "cannot listen for SIGTERM; falling back to Ctrl-C");
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[cfg(test)]
mod shutdown_tests {
    /// A stream that subscribes *after* `begin_shutdown` must still see it.
    ///
    /// This is the case `watch::Sender::send` gets wrong: with no live
    /// receiver it returns `Err` and leaves the stored value `false`, so a
    /// request accepted just before shutdown — then reaching the SSE handler
    /// and subscribing — would never be told to stop, and would hold the
    /// drain open indefinitely.
    ///
    /// `AppState::new` drops its initial receiver, so "no live receiver" is
    /// the *normal* state of a server with nobody streaming.
    #[tokio::test]
    async fn a_stream_subscribing_after_shutdown_still_sees_it() {
        let (shutdown, _) = tokio::sync::watch::channel(false);
        let _ = shutdown.send_replace(true);
        assert!(
            *shutdown.subscribe().borrow(),
            "a late subscriber must observe the shutdown flag"
        );
    }

    /// Pins the tokio behaviour the fix works around, so the reason for
    /// `send_replace` survives someone "simplifying" it back to `send`.
    #[tokio::test]
    async fn plain_send_loses_the_flag_when_nobody_is_listening() {
        let (shutdown, _) = tokio::sync::watch::channel(false);
        assert!(
            shutdown.send(true).is_err(),
            "send must report the absence of receivers"
        );
        assert!(
            !*shutdown.subscribe().borrow(),
            "and must leave the stored value untouched — which is the bug"
        );
    }
}

#[cfg(test)]
mod profile_flag_tests {
    use super::*;
    use rgaa_mcp::registry::CapabilityProfile;

    #[derive(clap::Parser)]
    struct Cli {
        #[command(flatten)]
        args: McpServerArgs,
    }

    #[test]
    fn profile_flag_selects_a_profile_and_rejects_unknown_ones() {
        use clap::Parser as _;
        let parsed = Cli::try_parse_from(["rgaa-mcp-http", "--profile", "minimal"]).unwrap();
        assert_eq!(parsed.args.profile, Some(CapabilityProfile::Minimal));
        assert!(Cli::try_parse_from(["rgaa-mcp-http", "--profile", "root"]).is_err());
    }

    #[test]
    fn the_configured_profile_narrows_discovery_without_recompiling() {
        // Open every group so the result never depends on the installed licence.
        let server = |profile| {
            profiled_tool_server(profile).with_group_gate(Arc::new(rgaa_mcp::groups::AllGroups))
        };
        let minimal = server(Some(CapabilityProfile::Minimal));
        assert_eq!(minimal.available_tool_names().len(), 8);
        assert!(!minimal.available_tool_names().contains(&"a11y.remediate"));
        assert_eq!(
            server(None).available_tool_names(),
            minimal.available_tool_names()
        );
        assert!(server(Some(CapabilityProfile::Developer))
            .available_tool_names()
            .contains(&"a11y.remediate"));
    }
}

#[cfg(test)]
mod startup_auth_tests {
    use super::*;

    async fn server_starts(host: &str, auth_token: Option<&str>) -> bool {
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(run_inner(
            McpServerArgs {
                host: host.to_owned(),
                port: 0,
                cors_origin: None,
                auth_token: auth_token.map(str::to_owned),
                stdio: false,
                profile: None,
            },
            move || {
                let _ = ready_tx.send(());
            },
        ));
        let started = matches!(
            tokio::time::timeout(Duration::from_secs(2), ready_rx).await,
            Ok(Ok(()))
        );
        server.abort();
        let _ = server.await;
        started
    }

    #[tokio::test]
    async fn non_loopback_without_token_is_refused() {
        let error = run(McpServerArgs {
            host: "0.0.0.0".to_owned(),
            port: 0,
            cors_origin: None,
            auth_token: None,
            stdio: false,
            profile: None,
        })
        .await
        .unwrap_err();
        assert!(matches!(error, ServeError::AuthRequired { .. }));
        assert_eq!(
            error.to_string(),
            "refusing to serve MCP on non-loopback address 0.0.0.0: set --auth-token or RGAA_MCP_TOKEN"
        );
    }

    #[tokio::test]
    async fn non_loopback_with_token_starts() {
        assert!(server_starts("0.0.0.0", Some("secret")).await);
    }

    #[tokio::test]
    async fn loopback_without_token_starts() {
        assert!(server_starts("127.0.0.1", None).await);
    }
}

#[cfg(test)]
mod cors_tests {
    use super::*;
    use axum::http::{HeaderValue, Method, Request};
    use tower::{Layer, ServiceExt};

    /// Runs one cross-origin GET through the layer and returns the
    /// `access-control-allow-origin` it answered with, if any.
    async fn allow_origin_for(raw: Option<&str>, origin: &str) -> Option<String> {
        let svc = cors_from_origins(raw).layer(tower::service_fn(
            |_req: Request<axum::body::Body>| async move {
                Ok::<_, std::convert::Infallible>(axum::response::Response::new(
                    axum::body::Body::empty(),
                ))
            },
        ));
        let req = Request::builder()
            .method(Method::GET)
            .uri("/mcp")
            .header("origin", HeaderValue::from_str(origin).unwrap())
            .body(axum::body::Body::empty())
            .unwrap();
        let resp = svc.oneshot(req).await.unwrap();
        resp.headers()
            .get("access-control-allow-origin")
            .map(|v| v.to_str().unwrap().to_string())
    }

    #[tokio::test]
    async fn an_unset_allowlist_denies_every_origin() {
        assert_eq!(allow_origin_for(None, "https://evil.example").await, None);
    }

    #[tokio::test]
    async fn a_blank_allowlist_denies_every_origin() {
        assert_eq!(
            allow_origin_for(Some("   "), "https://evil.example").await,
            None
        );
    }

    #[tokio::test]
    async fn an_allowlist_of_only_garbage_fails_closed() {
        // The old code widened to "any origin" here, so a typo in the
        // variable silently removed the protection it was meant to configure.
        assert_eq!(
            allow_origin_for(Some("not-an-origin, also bad"), "https://evil.example").await,
            None
        );
    }

    #[tokio::test]
    async fn a_configured_origin_is_allowed_and_others_are_not() {
        assert_eq!(
            allow_origin_for(Some("https://plugin.example"), "https://plugin.example").await,
            Some("https://plugin.example".to_string())
        );
        assert_eq!(
            allow_origin_for(Some("https://plugin.example"), "https://evil.example").await,
            None
        );
    }

    /// Returns the `access-control-allow-headers` a preflight is answered
    /// with, for a preflight that asks to send `authorization`.
    async fn preflight_allow_headers(raw: Option<&str>, origin: &str) -> Option<String> {
        let svc = cors_from_origins(raw).layer(tower::service_fn(
            |_req: Request<axum::body::Body>| async move {
                Ok::<_, std::convert::Infallible>(axum::response::Response::new(
                    axum::body::Body::empty(),
                ))
            },
        ));
        let req = Request::builder()
            .method(Method::OPTIONS)
            .uri("/mcp")
            .header("origin", HeaderValue::from_str(origin).unwrap())
            .header("access-control-request-method", "POST")
            .header("access-control-request-headers", "authorization")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp = svc.oneshot(req).await.unwrap();
        resp.headers()
            .get("access-control-allow-headers")
            .map(|v| v.to_str().unwrap().to_lowercase())
    }

    /// The bug a `*` wildcard hides: under the Fetch spec
    /// `Access-Control-Allow-Headers: *` does **not** cover `Authorization`,
    /// so with a token configured an allowlisted browser origin would fail
    /// its preflight and never send the request. The header has to be named.
    #[tokio::test]
    async fn a_preflight_asking_for_authorization_is_granted_it_by_name() {
        let allowed =
            preflight_allow_headers(Some("https://plugin.example"), "https://plugin.example")
                .await
                .expect("an allowlisted preflight must be answered");
        assert!(
            allowed.contains("authorization"),
            "a wildcard does not cover Authorization under the Fetch spec, so it \
             must be named explicitly; got {allowed:?}"
        );
    }

    #[tokio::test]
    async fn a_valid_origin_survives_an_invalid_neighbour() {
        assert_eq!(
            allow_origin_for(
                Some("nonsense, https://plugin.example"),
                "https://plugin.example"
            )
            .await,
            Some("https://plugin.example".to_string())
        );
    }
}

#[cfg(test)]
mod auth_tests {
    use super::*;

    /// Builds a `HeaderMap` from name/value pairs, so each case below reads
    /// as the request it stands for.
    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(
                axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                HeaderValue::from_str(v).unwrap(),
            );
        }
        h
    }

    /// The hole issue #198 is about: CORS lets the browser *send* this, it
    /// just hides the answer. The guard must stop it before dispatch.
    #[test]
    fn a_browser_origin_outside_the_allowlist_is_refused() {
        let policy = AuthPolicy::new(Some("https://plugin.example"), None);
        assert_eq!(
            policy.check(&headers(&[
                ("origin", "https://evil.example"),
                ("content-type", "text/plain"),
            ])),
            Err(Denied::Origin)
        );
    }

    #[test]
    fn an_allowlisted_origin_passes() {
        let policy = AuthPolicy::new(Some("https://plugin.example"), None);
        assert_eq!(
            policy.check(&headers(&[("origin", "https://plugin.example")])),
            Ok(())
        );
    }

    /// With no allowlist configured, *no* origin is allowed — the same
    /// fail-closed posture `cors_from_origins` takes.
    #[test]
    fn an_unset_allowlist_refuses_every_browser_origin() {
        let policy = AuthPolicy::new(None, None);
        assert_eq!(
            policy.check(&headers(&[("origin", "https://plugin.example")])),
            Err(Denied::Origin)
        );
    }

    /// A direct client sends no `Origin`. CORS never constrained it and this
    /// guard does not either, until a token is configured.
    #[test]
    fn a_request_with_no_origin_and_no_token_configured_passes() {
        assert_eq!(AuthPolicy::new(None, None).check(&HeaderMap::new()), Ok(()));
    }

    #[test]
    fn a_configured_token_is_required_of_direct_clients() {
        let policy = AuthPolicy::new(None, Some("  s3cret \t"));
        assert_eq!(policy.check(&HeaderMap::new()), Err(Denied::Token));
        assert_eq!(
            policy.check(&headers(&[("authorization", "Bearer wrong")])),
            Err(Denied::Token)
        );
        assert_eq!(
            policy.check(&headers(&[("authorization", "Bearer s3cret")])),
            Ok(())
        );
    }

    /// Order matters for the status code: an unknown origin is 403 whatever
    /// credential it carries, because no credential makes that page ours.
    #[test]
    fn a_bad_origin_beats_a_good_token() {
        let policy = AuthPolicy::new(Some("https://plugin.example"), Some("s3cret"));
        assert_eq!(
            policy.check(&headers(&[
                ("origin", "https://evil.example"),
                ("authorization", "Bearer s3cret"),
            ])),
            Err(Denied::Origin)
        );
    }

    /// An allowlisted browser still needs the token when one is set.
    #[test]
    fn an_allowlisted_origin_without_the_token_is_refused() {
        let policy = AuthPolicy::new(Some("https://plugin.example"), Some("s3cret"));
        assert_eq!(
            policy.check(&headers(&[("origin", "https://plugin.example")])),
            Err(Denied::Token)
        );
    }

    /// A blank `RGAA_MCP_TOKEN` is an unset one, not a token equal to "".
    /// Otherwise exporting the variable empty would make `Bearer ` a valid
    /// credential — worse than no token at all, because it looks configured.
    #[test]
    fn a_blank_token_configures_no_token() {
        let policy = AuthPolicy::new(None, Some("   "));
        assert_eq!(policy.check(&HeaderMap::new()), Ok(()));
    }

    #[test]
    fn constant_time_eq_still_compares_correctly() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn loopback_hosts_are_recognised() {
        assert!(is_loopback("127.0.0.1"));
        assert!(is_loopback("127.0.0.0"));
        assert!(is_loopback("127.12.34.56"));
        assert!(is_loopback("127.255.255.255"));
        assert!(is_loopback("::1"));
        assert!(is_loopback("[::1]"));
        assert!(is_loopback("::ffff:127.0.0.1"));
        assert!(is_loopback("::ffff:127.255.255.255"));
        assert!(!is_loopback("::ffff:192.168.1.10"));
        assert!(!is_loopback("0.0.0.0"));
        assert!(!is_loopback("192.168.1.10"));
        assert!(!is_loopback("myhost.local"));
        assert!(!is_loopback("myserver"));
        assert!(is_loopback("localhost"));
        assert!(is_loopback("LOCALHOST"));
    }
}

#[cfg(test)]
mod identity_authorization_tests {
    use super::*;
    use rgaa_mcp::autorisation::{Accord, Role};
    use std::collections::BTreeMap;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(
                axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                HeaderValue::from_str(v).unwrap(),
            );
        }
        h
    }

    fn identites() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("jeton-alice".to_owned(), "alice".to_owned()),
            ("jeton-bob".to_owned(), "bob".to_owned()),
        ])
    }

    fn contexte(accords: Vec<Accord>, identite: &str) -> ContexteAutorisation {
        ContexteAutorisation {
            identite: identite.to_owned(),
            accords: rgaa_mcp::autorisation::Accords::depuis(accords),
        }
    }

    fn accord(identite: &str, compte: &str, role: Role) -> Accord {
        Accord {
            identite: identite.into(),
            compte_id: compte.into(),
            role,
        }
    }

    #[test]
    fn identity_mode_accepts_only_its_configured_tokens() {
        let policy = AuthPolicy::new(None, None).avec_identites(identites());
        assert_eq!(
            policy.check(&headers(&[("authorization", "Bearer jeton-alice")])),
            Ok(())
        );
        assert_eq!(
            policy.check(&headers(&[("authorization", "Bearer inconnu")])),
            Err(Denied::Token)
        );
        assert_eq!(policy.check(&HeaderMap::new()), Err(Denied::Token));
    }

    #[test]
    fn identity_mode_resolves_the_carried_identity() {
        let policy = AuthPolicy::new(None, None).avec_identites(identites());
        assert_eq!(
            policy.identite(&headers(&[("authorization", "Bearer jeton-bob")])),
            Some("bob".to_owned())
        );
        assert_eq!(
            policy.identite(&headers(&[("authorization", "Bearer inconnu")])),
            None
        );
        // Shared-token mode carries no per-person identity.
        assert_eq!(
            AuthPolicy::new(None, Some("s3cret")).identite(&HeaderMap::new()),
            None
        );
    }

    #[test]
    fn an_empty_identity_table_refuses_everyone() {
        let policy = AuthPolicy::new(None, None).avec_identites(BTreeMap::new());
        assert_eq!(
            policy.check(&headers(&[("authorization", "Bearer jeton-alice")])),
            Err(Denied::Token)
        );
    }

    #[test]
    fn empty_identity_tokens_or_names_fail_closed() {
        for raw in [r#"{"":"alice"}"#, r#"{"token":" "}"#] {
            let policy = AuthPolicy::complete(None, None, Some(raw));
            assert_eq!(
                policy.check(&headers(&[("authorization", "Bearer token")])),
                Err(Denied::Token)
            );
        }
    }

    /// A configured but unreadable table must not fall back to the
    /// shared-token mode: no token resolves, every request is refused.
    #[test]
    fn an_unreadable_identity_table_fails_closed() {
        let policy = AuthPolicy::complete(None, None, Some("{pas du JSON"));
        assert!(policy.identites.is_some());
        assert_eq!(
            policy.check(&headers(&[("authorization", "Bearer jeton-alice")])),
            Err(Denied::Token)
        );
        assert_eq!(
            policy.identite(&headers(&[("authorization", "Bearer x")])),
            None
        );
    }

    #[test]
    fn a_blank_identity_variable_keeps_the_shared_token_mode() {
        let policy = AuthPolicy::complete(None, Some("s3cret"), Some("   "));
        assert!(policy.identites.is_none());
        assert_eq!(
            policy.check(&headers(&[("authorization", "Bearer s3cret")])),
            Ok(())
        );
    }

    #[test]
    fn a_list_tool_is_never_refused_but_filtered() {
        let contexte = contexte(vec![accord("alice", "compte-a", Role::Collecte)], "alice");
        for tool in ["list_comptes_clients", "compte_list"] {
            assert_eq!(
                verifier_appel(tool, &serde_json::json!({}), &contexte),
                Ok(())
            );
        }
    }

    #[test]
    fn a_compte_tool_is_refused_without_the_right_role() {
        let contexte = contexte(vec![accord("alice", "compte-a", Role::Revue)], "alice");
        let arguments = serde_json::json!({"compte_id": "compte-a"});
        // Read: the revue role covers it.
        assert_eq!(
            verifier_appel(
                "get_compte_client",
                &serde_json::json!({"id": "compte-a"}),
                &contexte
            ),
            Ok(())
        );
        // Collection on an account she only reviews: refused.
        assert_eq!(
            verifier_appel("auditer_compte_client", &arguments, &contexte),
            Err(RefusAppel::RoleInsuffisant)
        );
        // Another account entirely: no accord at all.
        assert_eq!(
            verifier_appel(
                "auditer_compte_client",
                &serde_json::json!({"compte_id": "compte-b"}),
                &contexte
            ),
            Err(RefusAppel::PasDAccord)
        );
        for tool in ["verifier_rapport", "compte.verifier_rapport"] {
            assert_eq!(
                verifier_appel(
                    tool,
                    &serde_json::json!({"compte_id": "compte-b"}),
                    &contexte
                ),
                Err(RefusAppel::PasDAccord),
                "{tool}"
            );
        }
    }

    #[test]
    fn connector_tools_are_refused_for_an_ungranted_account() {
        let revue_context = contexte(vec![accord("alice", "compte-a", Role::Revue)], "alice");
        let arguments = serde_json::json!({"compte_id": "compte-b"});
        for tool in [
            "connecteur_connecter",
            "compte.connecteur_connecter",
            "connecteur_lister",
            "compte.connecteur_lister",
            "connecteur_importer",
            "compte.connecteur_importer",
            "connecteur_inspecter",
            "compte.connecteur_inspecter",
            "connecteur_revoquer",
            "compte.connecteur_revoquer",
        ] {
            assert_eq!(
                verifier_appel(tool, &arguments, &revue_context),
                Err(RefusAppel::PasDAccord),
                "{tool}"
            );
        }
        let granted = serde_json::json!({"compte_id": "compte-a"});
        for tool in [
            "connecteur_connecter",
            "compte.connecteur_connecter",
            "connecteur_importer",
            "compte.connecteur_importer",
            "connecteur_revoquer",
            "compte.connecteur_revoquer",
        ] {
            assert_eq!(
                verifier_appel(tool, &granted, &revue_context),
                Err(RefusAppel::RoleInsuffisant),
                "{tool}"
            );
        }
        let connector = contexte(
            vec![accord("alice", "compte-a", Role::Connecteurs)],
            "alice",
        );
        for tool in [
            "connecteur_connecter",
            "compte.connecteur_connecter",
            "connecteur_lister",
            "compte.connecteur_lister",
            "connecteur_inspecter",
            "compte.connecteur_inspecter",
            "connecteur_revoquer",
            "compte.connecteur_revoquer",
        ] {
            assert_eq!(verifier_appel(tool, &granted, &connector), Ok(()), "{tool}");
        }
        let uppercase_uuid = serde_json::json!({
            "compte_id": "550E8400-E29B-41D4-A716-446655440000"
        });
        let canonical_uuid = contexte(
            vec![accord(
                "alice",
                "550e8400-e29b-41d4-a716-446655440000",
                Role::Connecteurs,
            )],
            "alice",
        );
        assert_eq!(
            verifier_appel("compte.connecteur_lister", &uppercase_uuid, &canonical_uuid),
            Ok(())
        );
        let collector = contexte(vec![accord("alice", "compte-a", Role::Collecte)], "alice");
        for tool in ["connecteur_importer", "compte.connecteur_importer"] {
            assert_eq!(verifier_appel(tool, &granted, &collector), Ok(()), "{tool}");
        }
    }

    #[test]
    fn account_writes_and_revocation_require_explicit_confirmation() {
        for tool in [
            "compte.creer_compte_client",
            "compte.ajouter_actif",
            "compte.importer_comptes_clients",
            "compte.connecteur_connecter",
            "compte.connecteur_importer",
            "compte.connecteur_revoquer",
            "compte.importer_piece",
            "compte_create",
            "compte_add_asset",
            "compte_import",
        ] {
            assert!(exige_confirmation_ecriture(tool), "{tool}");
        }
        for tool in [
            "compte.get_compte_client",
            "compte.connecteur_lister",
            "compte.connecteur_inspecter",
            "a11y.analyze",
        ] {
            assert!(!exige_confirmation_ecriture(tool), "{tool}");
        }
    }

    #[test]
    fn agency_level_tools_need_management_on_some_account() {
        let revue = contexte(vec![accord("alice", "compte-a", Role::Revue)], "alice");
        assert_eq!(
            verifier_appel(
                "creer_compte_client",
                &serde_json::json!({"nom": "x"}),
                &revue
            ),
            Err(RefusAppel::GestionComptes)
        );
        let administration = contexte(
            vec![accord("alice", "compte-a", Role::Administration)],
            "alice",
        );
        assert_eq!(
            verifier_appel(
                "importer_comptes_clients",
                &serde_json::json!({"urls": []}),
                &administration
            ),
            Ok(())
        );
        // Tools without a compte target are nobody's business here.
        assert_eq!(
            verifier_appel("analyze", &serde_json::json!({"url": "x"}), &revue),
            Ok(())
        );
    }

    #[test]
    fn a_wildcard_accord_keeps_the_whole_list() {
        let contexte = contexte(vec![accord("alice", "*", Role::Collecte)], "alice");
        let mut value = serde_json::json!([{"id": "compte-a"}, {"id": "compte-b"}]);
        filtrer_liste_comptes(&mut value, &contexte);
        assert_eq!(value.as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_limited_identity_only_sees_its_granted_accounts() {
        let contexte = contexte(
            vec![
                accord("alice", "compte-a", Role::Revue),
                accord("alice", "compte-c", Role::Approbation),
            ],
            "alice",
        );
        let mut value = serde_json::json!([
            {"id": "compte-a"},
            {"id": "compte-b"},
            {"id": "compte-c"},
            {"nom": "sans identifiant"},
        ]);
        filtrer_liste_comptes(&mut value, &contexte);
        assert_eq!(
            value,
            serde_json::json!([{"id": "compte-a"}, {"id": "compte-c"}])
        );
    }

    #[test]
    fn an_identity_without_accords_sees_no_account() {
        let contexte = contexte(vec![accord("bob", "compte-a", Role::Revue)], "alice");
        let mut value = serde_json::json!([{"id": "compte-a"}]);
        filtrer_liste_comptes(&mut value, &contexte);
        assert_eq!(value, serde_json::json!([]));
    }

    #[test]
    fn dossier_tools_are_refused_under_per_account_control_only() {
        assert!(refuser_dossier_sous_controle_de_compte(None).is_ok());
        let contexte = contexte(vec![accord("alice", "compte-a", Role::Revue)], "alice");
        let refus = refuser_dossier_sous_controle_de_compte(Some(&contexte)).unwrap_err();
        assert!(
            refus.message.starts_with("POLICY_DENIED: "),
            "{}",
            refus.message
        );
    }

    #[test]
    fn an_unexpected_list_shape_is_left_untouched() {
        let contexte = contexte(vec![accord("alice", "compte-a", Role::Revue)], "alice");
        let mut value = serde_json::json!({"erreur": "instance injoignable"});
        filtrer_liste_comptes(&mut value, &contexte);
        assert_eq!(value, serde_json::json!({"erreur": "instance injoignable"}));
    }
}

#[cfg(test)]
mod rpc_error_tests {
    #[test]
    fn http_error_conversion_preserves_configuration_code() {
        let error = rgaa_mcp::McpFailure::unsupported(
            "compte instance is not configured; set RGAA_COMPTE_BASE_URL and RGAA_COMPTE_API_KEY",
        )
        .into_error_data();
        let response = super::error_data_to_rpc(Some(serde_json::json!(7)), error);

        assert_eq!(response["id"], 7);
        assert_eq!(
            response["error"]["data"]["code"],
            "UNSUPPORTED_CONFIGURATION"
        );
    }

    #[test]
    fn http_argument_parse_errors_match_rmcp() {
        #[derive(Debug, serde::Deserialize)]
        #[allow(dead_code)] // only deserialized, to compare the parse error
        struct Required {
            value: String,
        }
        let arguments = serde_json::json!({"value": null});
        let http = super::parse_args::<Required>("test", arguments.clone()).unwrap_err();
        let stdio = rmcp::handler::server::tool::parse_json_object::<Required>(
            arguments.as_object().unwrap().clone(),
        )
        .unwrap_err();
        assert_eq!(http, stdio);
    }
}
