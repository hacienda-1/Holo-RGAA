//! GitHub App REST adapter for confirmed issue writes.

use super::*;
use reqwest_egress::Method;
use serde_json::{json, Value};

/// Trusted mapping configured by the operator, never from a dry-run payload.
#[derive(Clone)]
pub struct Installation {
    pub org_id: Uuid,
    pub compte_id: Uuid,
    pub repository: String,
    pub repository_id: u64,
    pub installation_id: u64,
}

impl Installation {
    fn reference(&self) -> String {
        format!(
            "github:{}:{}:{}:{}",
            self.org_id, self.compte_id, self.installation_id, self.repository_id
        )
    }
}

/// Supply a fresh signed App JWT per exchange. No installation tokens are cached.
///
/// # Errors
/// Returns an error if the HTTPS client cannot be initialized.
pub fn client(
    bindings: Vec<Installation>,
    jwt: impl Fn() -> Result<String, String> + Send + Sync,
) -> Result<impl GitHubIssueClient, reqwest_egress::Error> {
    let http = reqwest_egress::Client::builder()
        .no_proxy()
        .user_agent("Holo-RGAA")
        .redirect(reqwest_egress::redirect::Policy::none())
        .retry(reqwest_egress::retry::never())
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    Ok(App {
        bindings,
        jwt,
        http,
    })
}

struct App<T, F> {
    bindings: Vec<Installation>,
    jwt: F,
    http: T,
}

#[async_trait]
trait Transport: Send + Sync {
    async fn send(
        &self,
        method: Method,
        path: &str,
        bearer: &str,
        body: Value,
    ) -> Result<Value, String>;
}

#[async_trait]
impl Transport for reqwest_egress::Client {
    async fn send(
        &self,
        method: Method,
        path: &str,
        bearer: &str,
        body: Value,
    ) -> Result<Value, String> {
        let mut request = self
            .request(method, format!("https://api.github.com{path}"))
            .bearer_auth(bearer);
        if !body.is_null() {
            request = request
                .header("Content-Type", "application/json")
                .body(body.to_string());
        }
        let response = request.send().await.map_err(|_| "GitHub indisponible")?;
        if !response.status().is_success() {
            return Err(format!("GitHub HTTP {}", response.status()));
        }
        if response.status() == reqwest_egress::StatusCode::NO_CONTENT {
            return Ok(Value::Null);
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|_| "réponse GitHub illisible")?;
        serde_json::from_slice(&bytes).map_err(|_| "réponse GitHub invalide".into())
    }
}

fn binding(grant: &GitHubAppGrant) -> Result<&Installation, String> {
    grant
        .binding
        .as_ref()
        .filter(|_| grant.expires_at > Utc::now())
        .ok_or_else(|| "autorisation GitHub absente ou expirée".into())
}

fn checked_repository<'a>(
    grant: &'a GitHubAppGrant,
    write: &IssueWrite,
) -> Result<&'a str, String> {
    let target = binding(grant)?;
    if target.compte_id != write.compte_id || target.repository != write.repository {
        return Err("dépôt GitHub hors mandat".into());
    }
    Ok(&target.repository)
}

/// Tolérance d'horloge locale sur la borne haute : GitHub émet des jetons d'une heure,
/// une horloge en retard de quelques secondes ne doit pas les faire rejeter.
const CLOCK_SKEW: chrono::Duration = chrono::Duration::seconds(60);

fn valid_expiry(expires: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    expires > now && expires <= now + chrono::Duration::hours(1) + CLOCK_SKEW
}

fn issue(value: &Value, expected: Option<u64>) -> Result<u64, String> {
    value["number"]
        .as_u64()
        .filter(|n| {
            *n > 0 && expected.is_none_or(|e| e == *n) && value.get("pull_request").is_none()
        })
        .ok_or_else(|| "issue GitHub invalide".into())
}

#[async_trait]
impl<T: Transport, F: Fn() -> Result<String, String> + Send + Sync> GitHubIssueClient
    for App<T, F>
{
    async fn grant(
        &self,
        org_id: Uuid,
        compte_id: Uuid,
        repository: &str,
    ) -> Result<GitHubAppGrant, String> {
        let target = self
            .bindings
            .iter()
            .find(|b| b.org_id == org_id && b.compte_id == compte_id && b.repository == repository)
            .ok_or("installation GitHub inconnue")?;
        if !valid_repository(repository) || repository.split('/').any(|s| matches!(s, "." | "..")) {
            return Err("dépôt GitHub invalide".into());
        }
        let jwt = (self.jwt)().map_err(|_| "signature GitHub indisponible")?;
        if jwt.split('.').count() != 3 || jwt.split('.').any(str::is_empty) {
            return Err("JWT GitHub App requis".into());
        }
        let response = self
            .http
            .send(
                Method::POST,
                &format!(
                    "/app/installations/{}/access_tokens",
                    target.installation_id
                ),
                &jwt,
                json!({"repository_ids":[target.repository_id],"permissions":{"issues":"write"}}),
            )
            .await?;
        let token = response["token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("jeton GitHub absent")?;
        let expires = response["expires_at"]
            .as_str()
            .and_then(|s| s.parse::<DateTime<Utc>>().ok());
        let now = Utc::now();
        let repos = &response["repositories"];
        let permissions = &response["permissions"];
        if permissions["issues"] != "write"
            || !permissions.as_object().is_some_and(|scopes| {
                scopes
                    .iter()
                    .all(|(key, value)| key == "issues" || (key == "metadata" && value == "read"))
            })
            || repos.as_array().map(Vec::len) != Some(1)
            || repos[0]["id"] != target.repository_id
            || repos[0]["full_name"] != repository
            || !expires.is_some_and(|t| valid_expiry(t, now))
        {
            let _ = self
                .http
                .send(Method::DELETE, "/installation/token", token, Value::Null)
                .await;
            return Err("portée ou expiration GitHub invalide".into());
        }
        Ok(GitHubAppGrant {
            installation_reference: target.reference(),
            expires_at: expires.ok_or("expiration absente")?,
            token: token.into(),
            binding: Some(target.clone()),
        })
    }

    async fn snapshot(&self, grant: &GitHubAppGrant, write: &IssueWrite) -> Result<String, String> {
        let repo = checked_repository(grant, write)?;
        let IssueChange::Update { issue_number, .. } = &write.change else {
            return Ok("null".into());
        };
        let value = self
            .http
            .send(
                Method::GET,
                &format!("/repos/{repo}/issues/{issue_number}"),
                grant.token(),
                Value::Null,
            )
            .await?;
        issue(&value, Some(*issue_number))?;
        Ok(value.to_string())
    }

    async fn apply(
        &self,
        grant: &GitHubAppGrant,
        write: &IssueWrite,
        _key: &str,
    ) -> Result<String, String> {
        let repo = checked_repository(grant, write)?;
        let (method, path, payload, expected) = match &write.change {
            IssueChange::Create { title, body } => (
                Method::POST,
                format!("/repos/{repo}/issues"),
                json!({"title":title,"body":body}),
                None,
            ),
            IssueChange::Update {
                issue_number,
                title,
                body,
            } => {
                // Un numéro de pull request doit être refusé avant l'écriture, pas sur sa réponse.
                self.snapshot(grant, write).await?;
                let mut payload = json!({});
                if let Some(title) = title {
                    payload["title"] = json!(title);
                }
                if let Some(body) = body {
                    payload["body"] = json!(body);
                }
                (
                    Method::PATCH,
                    format!("/repos/{repo}/issues/{issue_number}"),
                    payload,
                    Some(*issue_number),
                )
            }
        };
        let value = self
            .http
            .send(method, &path, grant.token(), payload)
            .await?;
        issue(&value, expected)?;
        Ok(value.to_string())
    }

    async fn compensate(
        &self,
        grant: &GitHubAppGrant,
        journal: &ConnectorWriteJournal,
    ) -> Result<String, String> {
        let target = binding(grant)?;
        if journal.authorization_reference != target.reference()
            || journal.provider != "github"
            || journal.scope != "issues"
        {
            return Err("journal hors mandat".into());
        }
        let after: Value = serde_json::from_str(journal.after.as_deref().ok_or("issue absente")?)
            .map_err(|_| "issue illisible")?;
        let number = issue(&after, None)?;
        let path = format!("/repos/{}/issues/{number}", target.repository);
        let current = self
            .http
            .send(Method::GET, &path, grant.token(), Value::Null)
            .await?;
        issue(&current, Some(number))?;
        self.http
            .send(
                Method::PATCH,
                &path,
                grant.token(),
                json!({"state":"closed"}),
            )
            .await?;
        let comment = self
            .http
            .send(
                Method::POST,
                &format!("{path}/comments"),
                grant.token(),
                json!({"body":"Compensation de l’écriture Holo-RGAA."}),
            )
            .await?;
        comment["id"]
            .as_u64()
            .map(|id| id.to_string())
            .ok_or_else(|| "commentaire GitHub absent".into())
    }

    async fn revoke(&self, grant: GitHubAppGrant) -> Result<(), String> {
        grant
            .binding
            .as_ref()
            .ok_or("autorisation GitHub absente")?;
        self.http
            .send(
                Method::DELETE,
                "/installation/token",
                grant.token(),
                Value::Null,
            )
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake(Mutex<Vec<(Method, String, Value)>>);

    #[async_trait]
    impl Transport for Fake {
        async fn send(
            &self,
            method: Method,
            path: &str,
            bearer: &str,
            body: Value,
        ) -> Result<Value, String> {
            self.0
                .lock()
                .unwrap()
                .push((method.clone(), path.into(), body));
            if path == "/app/installations/12/access_tokens" {
                assert_eq!(bearer, "a.b.c");
                return Ok(
                    json!({"token":"installation", "expires_at":Utc::now()+chrono::Duration::minutes(59),
                    "permissions":{"issues":"write","metadata":"read"}, "repositories":[{"id":42,"full_name":"owner/repo"}]}),
                );
            }
            assert_eq!(bearer, "installation");
            Ok(match path {
                "/installation/token" => Value::Null,
                "/repos/owner/repo/issues/7/comments" => json!({"id":55}),
                "/repos/owner/repo/issues/8" => json!({"number":8,"pull_request":{}}),
                "/repos/owner/repo/issues" | "/repos/owner/repo/issues/7" => {
                    json!({"number":7,"title":"Titre","body":"Texte","state":"open"})
                }
                _ => panic!("unexpected request"),
            })
        }
    }

    #[tokio::test]
    async fn only_the_bound_tenant_account_and_repository_can_write() {
        let org = Uuid::new_v4();
        let account = Uuid::new_v4();
        let repo = "owner/repo";
        let mut app = App {
            bindings: vec![Installation {
                org_id: org,
                compte_id: account,
                repository: repo.into(),
                repository_id: 42,
                installation_id: 12,
            }],
            jwt: || Ok("a.b.c".into()),
            http: Fake::default(),
        };
        for (tenant, client, name) in [
            (Uuid::new_v4(), account, repo),
            (org, Uuid::new_v4(), repo),
            (org, account, "other/repo"),
        ] {
            assert!(app.grant(tenant, client, name).await.is_err());
        }
        assert!(app.http.0.lock().unwrap().is_empty());
        app.bindings[0].repository_id = 43;
        assert!(app.grant(org, account, repo).await.is_err());
        {
            let mut calls = app.http.0.lock().unwrap();
            assert_eq!(calls[1].1, "/installation/token");
            assert_eq!(calls[1].0, Method::DELETE);
            calls.clear();
        }
        app.bindings[0].repository_id = 42;
        let mut grant = app.grant(org, account, repo).await.unwrap();
        let mut write = IssueWrite {
            idempotency_key: "key".into(),
            compte_id: account,
            repository: repo.into(),
            change: IssueChange::Create {
                title: "Titre".into(),
                body: "Texte".into(),
            },
        };
        assert_eq!(app.snapshot(&grant, &write).await.unwrap(), "null");
        let after = app.apply(&grant, &write, "key").await.unwrap();
        write.compte_id = Uuid::new_v4();
        assert!(app.apply(&grant, &write, "key").await.is_err());
        write.compte_id = account;
        write.change = IssueChange::Update {
            issue_number: 8,
            title: Some("Titre".into()),
            body: None,
        };
        assert!(app.snapshot(&grant, &write).await.is_err());
        assert!(app.apply(&grant, &write, "key").await.is_err());
        write.change = IssueChange::Update {
            issue_number: 7,
            title: Some("Titre".into()),
            body: None,
        };
        assert_eq!(app.snapshot(&grant, &write).await.unwrap(), after);
        app.apply(&grant, &write, "key").await.unwrap();
        let mut journal = ConnectorWriteJournal {
            idempotency_key: "key".into(),
            provider: "github".into(),
            scope: "issues".into(),
            authorization_reference: "foreign".into(),
            confirmed_by: "human".into(),
            dry_run_reference: "plan".into(),
            before: "null".into(),
            after: Some(after),
            compensation_reference: None,
            expires_at: grant.expires_at.to_rfc3339(),
        };
        assert!(app.compensate(&grant, &journal).await.is_err());
        journal.authorization_reference = grant.installation_reference.clone();
        assert_eq!(app.compensate(&grant, &journal).await.unwrap(), "55");
        grant.expires_at = Utc::now();
        assert!(app.apply(&grant, &write, "key").await.is_err());
        app.revoke(grant).await.unwrap();
        let calls = app.http.0.lock().unwrap();
        assert_eq!(
            calls[0].2,
            json!({"repository_ids":[42],"permissions":{"issues":"write"}})
        );
        assert_eq!(
            calls[1],
            (
                Method::POST,
                "/repos/owner/repo/issues".into(),
                json!({"title":"Titre","body":"Texte"})
            )
        );
        assert!(!calls
            .iter()
            .any(|c| c.0 == Method::PATCH && c.1.ends_with("/issues/8")));
        assert_eq!(calls[6].2, json!({"title":"Titre"}));
        assert_eq!(calls[8].2, json!({"state":"closed"}));
        assert_eq!(calls[9].0, Method::POST);
        assert_eq!(calls[10].0, Method::DELETE);
        assert_eq!(calls.len(), 11);
    }

    #[test]
    fn expiry_tolerates_bounded_clock_skew_only() {
        let now = Utc::now();
        let hour = chrono::Duration::hours(1);
        let secs = chrono::Duration::seconds;
        assert!(valid_expiry(now + hour, now));
        assert!(valid_expiry(now + hour + secs(2), now));
        assert!(valid_expiry(now + hour + CLOCK_SKEW, now));
        assert!(!valid_expiry(now + hour + CLOCK_SKEW + secs(1), now));
        assert!(!valid_expiry(now, now));
        assert!(!valid_expiry(now - secs(1), now));
    }
}
