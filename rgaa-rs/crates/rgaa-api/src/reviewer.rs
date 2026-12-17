//! Personal review sessions for the single-instance pilot (#963).
use axum::{
    extract::{Form, Request, State},
    http::{header, HeaderMap, Method, StatusCode},
    middleware::Next,
    response::{Html, IntoResponse, Redirect, Response},
};
use lettre::{transport::smtp::authentication::Credentials, Message, SmtpTransport, Transport};
use serde::Deserialize;
use std::{
    collections::HashMap,
    env,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Clone, Deserialize)]
pub(crate) struct Reviewer {
    pub org_id: Uuid,
    pub id: Uuid,
    pub email: String,
}

#[derive(Default)]
struct Sessions {
    links: HashMap<Uuid, (Reviewer, Instant)>,
    cookies: HashMap<Uuid, (Reviewer, Instant)>,
}

impl Sessions {
    fn invite(&mut self, person: Reviewer, now: Instant) -> Option<Uuid> {
        self.links
            .retain(|_, (_, issued)| now.duration_since(*issued) < Duration::from_secs(900));
        if self.links.values().any(|(r, issued)| {
            r.id == person.id && now.duration_since(*issued) < Duration::from_secs(60)
        }) {
            return None;
        }
        let token = Uuid::new_v4();
        self.links.insert(token, (person, now));
        Some(token)
    }

    fn exchange(&mut self, token: Uuid, now: Instant) -> Option<Uuid> {
        let (person, issued) = self.links.remove(&token)?;
        if now.duration_since(issued) >= Duration::from_secs(900) {
            return None;
        }
        self.links.retain(|_, (r, _)| r.id != person.id);
        self.cookies
            .retain(|_, (r, expiry)| r.id != person.id && *expiry > now);
        let session = Uuid::new_v4();
        self.cookies
            .insert(session, (person, now + Duration::from_secs(3600)));
        Some(session)
    }

    fn identify(&self, token: Uuid, now: Instant) -> Option<Reviewer> {
        let (person, expiry) = self.cookies.get(&token)?;
        (*expiry > now).then(|| person.clone())
    }
}

#[derive(Clone, Default)]
pub(crate) struct Browser(Arc<Mutex<Sessions>>);

fn origin() -> Option<String> {
    let value = env::var("RGAA_REVIEW_ORIGIN").ok()?;
    let parsed = url::Url::parse(&value).ok()?;
    (parsed.scheme() == "https" && parsed.origin().ascii_serialization() == value).then_some(value)
}

fn send(email: String, origin: String, token: Uuid) -> Option<()> {
    let mail = Message::builder()
        .from(env::var("RGAA_SMTP_FROM").ok()?.parse().ok()?)
        .to(email.parse().ok()?)
        .subject("Votre lien de revue Holo")
        .body(format!("Ouvrez ce lien personnel dans les 15 minutes pour accéder à la revue. Si vous ne l’avez pas demandé, ignorez ce message.\n\n{origin}/review/login#{token}")).ok()?;
    SmtpTransport::starttls_relay(&env::var("RGAA_SMTP_HOST").ok()?)
        .ok()?
        .port(env::var("RGAA_SMTP_PORT").ok()?.parse().ok()?)
        .credentials(Credentials::new(
            env::var("RGAA_SMTP_USER").ok()?,
            env::var("RGAA_SMTP_PASSWORD").ok()?,
        ))
        .build()
        .send(&mail)
        .ok()?;
    Some(())
}

pub(crate) async fn login() -> Html<&'static str> {
    Html(
        r#"<!doctype html><html lang="fr"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Connexion à la revue Holo</title>
<style>body{font:1.1rem/1.6 system-ui;max-width:34rem;margin:8vh auto;padding:1rem;color:#162c40}input,button{font:inherit;display:block;max-width:100%;margin:.8rem 0;padding:.5rem}button{background:#075985;color:white;border:0}</style>
<main><h1>Connexion à la revue</h1>
<form method="post" action="/review/login"><label for="email">Adresse électronique professionnelle</label><input id="email" name="email" type="email" required autocomplete="email"><button>Recevoir mon lien personnel</button></form>
<form hidden method="post" action="/review/login"><input type="hidden" name="token"><button>Ouvrir ma session personnelle</button></form></main>
<script>if(location.hash){document.forms[1].elements.token.value=location.hash.slice(1);history.replaceState(null,'',location.pathname);document.forms[0].hidden=true;document.forms[1].hidden=false}</script></html>"#,
    )
}

#[derive(Deserialize)]
pub(crate) struct Login {
    email: Option<String>,
    token: Option<Uuid>,
}

const COOKIE: &str = "__Host-holo-review";

pub(crate) async fn connect(
    State(browser): State<Browser>,
    Form(input): Form<Login>,
) -> Result<Response, StatusCode> {
    if let Some(token) = input.token {
        let session = browser
            .0
            .lock()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .exchange(token, Instant::now())
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let cookie =
            format!("{COOKIE}={session}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=3600");
        return Ok(([(header::SET_COOKIE, cookie)], Redirect::to("/review")).into_response());
    }
    let email = input.email.ok_or(StatusCode::BAD_REQUEST)?;
    let origin = origin().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let accounts = accounts()?;
    let mut matches = accounts.iter().filter(|r| r.email == email.trim());
    if let Some(person) = matches.next().filter(|r| {
        matches.next().is_none()
            && !r.id.is_nil()
            && !r.org_id.is_nil()
            && accounts.iter().filter(|p| p.id == r.id).count() == 1
    }) {
        let token = browser
            .0
            .lock()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .invite(person.clone(), Instant::now());
        if let Some(token) = token {
            let recipient = person.email.clone();
            tokio::task::spawn_blocking(move || {
                if send(recipient, origin, token).is_none() {
                    tracing::warn!("review email could not be delivered");
                }
            });
        }
    }
    Ok("Si cette adresse est autorisée, un lien valable 15 minutes sera envoyé.".into_response())
}

pub(crate) fn accounts() -> Result<Vec<Reviewer>, StatusCode> {
    env::var("RGAA_REVIEWERS")
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)
}

fn cookie(headers: &HeaderMap) -> Option<Uuid> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .find_map(|part| {
            let (name, value) = part.trim().split_once('=')?;
            (name == COOKIE)
                .then(|| Uuid::parse_str(value).ok())
                .flatten()
        })
}

pub(crate) async fn logout(
    State(browser): State<Browser>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    if let Some(token) = cookie(&headers) {
        browser
            .0
            .lock()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .cookies
            .remove(&token);
    }
    Ok((
        [(
            header::SET_COOKIE,
            "__Host-holo-review=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0",
        )],
        Redirect::to("/review/login"),
    )
        .into_response())
}

pub(crate) async fn authenticate(
    State(browser): State<Browser>,
    mut req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if req.headers().contains_key(header::AUTHORIZATION) {
        return Err(StatusCode::FORBIDDEN);
    }
    if req.method() == Method::POST {
        let expected = origin().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
        if req
            .headers()
            .get(header::ORIGIN)
            .and_then(|h| h.to_str().ok())
            != Some(&expected)
        {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    if req.uri().path() != "/review/login" {
        let reviewer = cookie(req.headers())
            .and_then(|token| browser.0.lock().ok()?.identify(token, Instant::now()));
        match reviewer {
            Some(person) => {
                req.extensions_mut().insert(person);
            }
            None if req.method() == Method::GET => {
                return Ok(Redirect::to("/review/login").into_response())
            }
            None => return Err(StatusCode::UNAUTHORIZED),
        }
    }
    let mut response = next.run(req).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        "frame-ancestors 'none'; form-action 'self'; base-uri 'none'"
            .parse()
            .unwrap(),
    );
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_time_personal_link_and_session_expiry() {
        let now = Instant::now();
        let person = Reviewer {
            email: "alice@example.test".into(),
            org_id: Uuid::new_v4(),
            id: Uuid::new_v4(),
        };
        let mut sessions = Sessions::default();
        let link = sessions.invite(person.clone(), now).unwrap();
        assert!(sessions.invite(person.clone(), now).is_none());
        assert!(sessions.identify(link, now).is_none());
        let token = sessions.exchange(link, now).unwrap();
        assert!(sessions.exchange(link, now).is_none());
        let actor = sessions.identify(token, now).unwrap();
        assert_eq!((actor.id, actor.org_id), (person.id, person.org_id));
        assert!(sessions
            .identify(token, now + Duration::from_secs(3600))
            .is_none());
        let expired = sessions.invite(person, now).unwrap();
        assert!(sessions
            .exchange(expired, now + Duration::from_secs(900))
            .is_none());
    }
}
