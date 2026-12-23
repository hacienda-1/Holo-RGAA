//! RGAA 12.3 — links of the site-map page (#271).
//!
//! `HEAD` requests only, same host only, `robots.txt` respected, capped (default 50) and
//! counted apart from the LLM budget. The verdict is conservative: a broken link is a
//! `fail` with the list (URL, HTTP status); everything else is `review`, never `pass`,
//! because whether the map is representative (test 1) stays a human judgement.
#![allow(dead_code)]

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::time::Duration;

use rgaa_core::CriterionStatus;

use crate::site_comparison::SiteCriterionObservation;

pub(crate) const DEFAULT_LINK_CAP: usize = 50;

/// Link cap from `RGAA_SITEMAP_LINK_CAP`, falling back to [`DEFAULT_LINK_CAP`].
pub(crate) fn link_cap_from_env() -> usize {
    std::env::var("RGAA_SITEMAP_LINK_CAP")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|cap| *cap > 0)
        .unwrap_or(DEFAULT_LINK_CAP)
}

/// What the HEAD pass found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LinkCheck {
    pub sitemap_url: String,
    /// Same-host links found on the map page, before the cap.
    pub candidates: usize,
    pub cap: usize,
    pub checked: usize,
    pub skipped_by_robots: usize,
    /// `(url, status)`; a transport error is reported as status 0.
    pub broken: Vec<(String, u16)>,
    /// Every attempted link; status 0 means a transport error and location is a redirect target.
    pub statuses: Vec<(String, u16, Option<String>)>,
}

/// Whether the link-checker user agent is disallowed from requesting `path`.
pub(crate) fn robots_disallows(robots_txt: &str, path: &str) -> bool {
    !rgaa_spider::RobotsTxt::lire(robots_txt)
        .decider("rgaa-rs-linkcheck", path)
        .autorise
}

/// Same-origin http(s) links, deduplicated in first-seen order, fragment removed.
fn same_origin_links(sitemap_url: &str, links: &[String], include_base: bool) -> Vec<String> {
    let Ok(base) = reqwest::Url::parse(sitemap_url) else {
        return Vec::new();
    };
    let origin = base.origin();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for link in links {
        let Ok(mut url) = reqwest::Url::parse(link) else {
            continue;
        };
        if !matches!(url.scheme(), "http" | "https") || url.origin() != origin {
            continue;
        }
        url.set_fragment(None);
        let key = url.to_string();
        if (include_base || key != base.as_str()) && seen.insert(key.clone()) {
            out.push(key);
        }
    }
    out
}

/// Same-origin links, excluding a sitemap's self-link.
pub(crate) fn same_host_links(sitemap_url: &str, links: &[String]) -> Vec<String> {
    same_origin_links(sitemap_url, links, false)
}

pub(crate) fn prioritized_links(
    sitemap_url: &str,
    audited_pages: &[String],
    sitemap_links: &[String],
) -> Vec<String> {
    let mut links = Vec::with_capacity(audited_pages.len() + sitemap_links.len());
    links.extend(audited_pages.iter().cloned());
    links.extend(sitemap_links.iter().cloned());
    same_host_links(sitemap_url, &links)
}

/// Check at most `cap` links with `HEAD`. `robots_txt` is the site's robots file when it
/// could be read; a link it forbids is skipped, not requested.
pub(crate) async fn check_links(
    client: &impl HeadRequestClient,
    sitemap_url: &str,
    links: &[String],
    cap: usize,
    robots_txt: Option<&str>,
) -> LinkCheck {
    let candidates = same_host_links(sitemap_url, links);
    check_candidates(client, sitemap_url, candidates, cap, robots_txt).await
}

/// Check audited pages on the selected site's origin, including the root page.
pub(crate) async fn check_audited_pages(
    client: &AuditLinkClients,
    root_url: &str,
    pages: &[String],
    cap: usize,
    robots_txt: Option<&str>,
) -> LinkCheck {
    let candidates = same_origin_links(root_url, pages, true);
    check_candidates(client, root_url, candidates, cap, robots_txt).await
}

async fn check_candidates(
    client: &impl HeadRequestClient,
    sitemap_url: &str,
    candidates: Vec<String>,
    cap: usize,
    robots_txt: Option<&str>,
) -> LinkCheck {
    let mut check = LinkCheck {
        sitemap_url: sitemap_url.to_string(),
        candidates: candidates.len(),
        cap,
        ..LinkCheck::default()
    };
    for link in &candidates {
        if check.checked >= cap {
            break;
        }
        if let (Some(robots), Ok(url)) = (robots_txt, reqwest::Url::parse(link)) {
            if robots_disallows(
                robots,
                &url[url::Position::BeforePath..url::Position::AfterQuery],
            ) {
                check.skipped_by_robots += 1;
                continue;
            }
        }
        check.checked += 1;
        match client.head(link).send().await {
            Ok(response) => {
                let status = response.status().as_u16();
                let location = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned);
                check.statuses.push((link.clone(), status, location));
                if matches!(status, 404 | 410) {
                    check.broken.push((link.clone(), status));
                }
            }
            Err(_) => check.statuses.push((link.clone(), 0, None)),
        }
    }
    check
}

pub(crate) trait HeadRequestClient {
    fn head(&self, url: &str) -> reqwest::RequestBuilder;
}

impl HeadRequestClient for reqwest::Client {
    fn head(&self, url: &str) -> reqwest::RequestBuilder {
        reqwest::Client::head(self, url)
    }
}

impl HeadRequestClient for AuditLinkClients {
    fn head(&self, url: &str) -> reqwest::RequestBuilder {
        AuditLinkClients::head(self, url)
    }
}

/// A client suited to link checking: short timeouts, no hidden redirect loops.
pub(crate) fn link_client() -> Result<reqwest::Client, reqwest::Error> {
    link_client_with_timeout(Duration::from_secs(10))
}

pub(crate) fn link_client_with_timeout(
    timeout: Duration,
) -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .no_proxy()
        .dns_resolver(std::sync::Arc::new(PublicResolver))
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("rgaa-rs-linkcheck")
        .build()
}

/// A client that respects configured proxies while guarding direct connections.
///
/// Direct and `NO_PROXY` destinations are checked when connected. Proxied target
/// URLs are checked by the caller before sending; the configured proxy is trusted
/// to enforce its own destination policy because it performs the target lookup.
pub(crate) fn audit_link_client() -> Result<AuditLinkClients, reqwest::Error> {
    audit_link_client_with_timeout(Duration::from_secs(10))
}

pub(crate) fn audit_link_client_with_timeout(
    timeout: Duration,
) -> Result<AuditLinkClients, reqwest::Error> {
    let proxies_enabled = std::env::var_os("REQUEST_METHOD").is_none();
    let no_proxy = current_no_proxy();
    let http_proxy = if proxies_enabled {
        configured_proxy_value("HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy")
            .map(|proxy| build_proxy_client(&proxy, timeout))
            .transpose()?
    } else {
        None
    };
    let https_proxy = if proxies_enabled {
        configured_proxy_value("HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy")
            .map(|proxy| build_proxy_client(&proxy, timeout))
            .transpose()?
    } else {
        None
    };
    let direct = reqwest::Client::builder()
        .no_proxy()
        .dns_resolver(std::sync::Arc::new(PublicResolver))
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("rgaa-rs-linkcheck")
        .build()?;
    Ok(AuditLinkClients {
        direct,
        http_proxy,
        https_proxy,
        proxies_enabled,
        no_proxy,
    })
}

fn build_proxy_client(proxy: &str, timeout: Duration) -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .no_proxy()
        .proxy(reqwest::Proxy::all(proxy)?)
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("rgaa-rs-linkcheck")
        .build()
}

fn configured_proxy_value(
    scheme_upper: &str,
    scheme_lower: &str,
    all_upper: &str,
    all_lower: &str,
) -> Option<String> {
    let scheme_proxy = first_env_value(scheme_upper, scheme_lower);
    let all_proxy = first_env_value(all_upper, all_lower);
    choose_proxy_candidate(scheme_proxy, all_proxy)
}

fn choose_proxy_candidate(
    scheme_proxy: Option<String>,
    all_proxy: Option<String>,
) -> Option<String> {
    parsed_proxy_candidate(scheme_proxy).or_else(|| parsed_proxy_candidate(all_proxy))
}

fn first_env_value(upper: &str, lower: &str) -> Option<String> {
    std::env::var(upper).or_else(|_| std::env::var(lower)).ok()
}

fn parsed_proxy_candidate(candidate: Option<String>) -> Option<String> {
    let candidate = candidate?;
    reqwest::Proxy::all(candidate.clone()).ok()?;
    Some(candidate)
}

pub(crate) struct AuditLinkClients {
    direct: reqwest::Client,
    http_proxy: Option<reqwest::Client>,
    https_proxy: Option<reqwest::Client>,
    proxies_enabled: bool,
    no_proxy: String,
}

impl AuditLinkClients {
    fn uses_proxy(&self, url: &reqwest::Url) -> bool {
        if !self.proxies_enabled
            || no_proxy_matches(url.host_str().unwrap_or_default(), &self.no_proxy)
        {
            return false;
        }
        match url.scheme() {
            "http" => self.http_proxy.is_some(),
            "https" => self.https_proxy.is_some(),
            _ => false,
        }
    }

    fn client_for(&self, raw: &str) -> &reqwest::Client {
        let Ok(url) = reqwest::Url::parse(raw) else {
            return &self.direct;
        };
        if !self.uses_proxy(&url) {
            return &self.direct;
        }
        match url.scheme() {
            "http" => self.http_proxy.as_ref().unwrap_or(&self.direct),
            "https" => self.https_proxy.as_ref().unwrap_or(&self.direct),
            _ => &self.direct,
        }
    }

    pub(crate) fn get(&self, raw: &str) -> reqwest::RequestBuilder {
        self.client_for(raw).get(raw)
    }

    pub(crate) fn head(&self, raw: &str) -> reqwest::RequestBuilder {
        self.client_for(raw).head(raw)
    }

    /// Check syntax and URL-level restrictions for every target. Direct requests also receive
    /// DNS preflight and connection-time public-address checks; proxied target DNS is delegated
    /// to the configured proxy because the proxy performs the target lookup.
    pub(crate) async fn validate_audit_probe_url(&self, raw: &str) -> rgaa_core::Result<()> {
        let Ok(url) = reqwest::Url::parse(raw) else {
            return crate::egress::validate_audit_url(raw).await;
        };
        let Some(host) = url.host_str() else {
            return crate::egress::validate_audit_url(raw).await;
        };
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || rgaa_spider::forbidden_domain(host)
            || url.host().is_some_and(|host| match host {
                url::Host::Ipv4(ip) => rgaa_spider::is_forbidden_ip(ip.into()),
                url::Host::Ipv6(ip) => rgaa_spider::is_forbidden_ip(ip.into()),
                url::Host::Domain(_) => false,
            })
        {
            return Err(rgaa_core::RgaaError::Egress(
                "audit URL is not public".into(),
            ));
        }
        if self.uses_proxy(&url) {
            Ok(())
        } else {
            crate::egress::validate_audit_url(raw).await
        }
    }
}

fn current_no_proxy() -> String {
    first_env_value("NO_PROXY", "no_proxy").unwrap_or_default()
}

fn no_proxy_matches(host: &str, no_proxy: &str) -> bool {
    let host = host.trim_matches(['[', ']']);
    no_proxy.split(',').any(|entry| {
        let entry = entry.trim();
        if entry == "*" {
            return true;
        }
        if let Ok(host_ip) = host.parse::<IpAddr>() {
            if let Ok(entry_ip) = entry.parse::<IpAddr>() {
                return host_ip == entry_ip;
            }
            if let Some((network, prefix)) = entry.split_once('/') {
                if let (Ok(network), Ok(prefix)) = (network.parse::<IpAddr>(), prefix.parse::<u8>())
                {
                    return ip_in_network(host_ip, network, prefix);
                }
            }
            return false;
        }
        let entry = entry.trim_start_matches('.');
        host.eq_ignore_ascii_case(entry)
            || host
                .to_ascii_lowercase()
                .ends_with(&format!(".{}", entry.to_ascii_lowercase()))
    })
}

fn ip_in_network(address: IpAddr, network: IpAddr, prefix: u8) -> bool {
    match (address, network) {
        (IpAddr::V4(address), IpAddr::V4(network)) if prefix <= 32 => {
            let mask = u32::MAX.checked_shl(u32::from(32 - prefix)).unwrap_or(0);
            u32::from(address) & mask == u32::from(network) & mask
        }
        (IpAddr::V6(address), IpAddr::V6(network)) if prefix <= 128 => {
            let mask = u128::MAX.checked_shl(u32::from(128 - prefix)).unwrap_or(0);
            u128::from(address) & mask == u128::from(network) & mask
        }
        _ => false,
    }
}

/*
 * The direct client never inherits proxy-host trust. Keeping the resolver shared with proxy
 * clients would let a direct request to a proxy hostname inherit the proxy's private-address
 * exception, which is unsafe because the resolver only receives the hostname, not the route.
 */
#[derive(Default)]
struct PublicResolver;

impl PublicResolver {
    fn allows_address(address: IpAddr) -> bool {
        !rgaa_spider::is_forbidden_ip(address)
    }
}

impl reqwest::dns::Resolve for PublicResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            if rgaa_spider::forbidden_domain(&host) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "forbidden host",
                )
                .into());
            }
            let addresses = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let mut public = Vec::new();
            for address in addresses {
                if !PublicResolver::allows_address(address.ip()) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "forbidden address",
                    )
                    .into());
                }
                public.push(address);
            }
            if public.is_empty() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "host has no addresses",
                )
                .into());
            }
            Ok(Box::new(public.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// 12.3 verdict. `None` means no site-map page could be located or read.
pub(crate) fn verdict(check: Option<&LinkCheck>) -> SiteCriterionObservation {
    let (status, details, sampled) = match check {
        None => (
            CriterionStatus::NeedsReview,
            "page plan du site introuvable: à vérifier manuellement".to_string(),
            0,
        ),
        Some(check) => {
            let budget = format!(
                "{} lien(s) vérifié(s) par HEAD sur {} (plafond {}), {} ignoré(s) par robots.txt",
                check.checked, check.candidates, check.cap, check.skipped_by_robots
            );
            if check.broken.is_empty() {
                (
                    CriterionStatus::NeedsReview,
                    format!(
                        "{}: aucun lien cassé; représentativité du plan et intitulés des liens à vérifier ({budget})",
                        check.sitemap_url
                    ),
                    check.checked,
                )
            } else {
                let list: Vec<String> = check
                    .broken
                    .iter()
                    .map(|(url, status)| format!("{url} ({status})"))
                    .collect();
                (
                    CriterionStatus::Fail,
                    format!(
                        "{}: lien(s) cassé(s): {} ({budget})",
                        check.sitemap_url,
                        list.join(", ")
                    ),
                    check.checked,
                )
            }
        }
    };
    SiteCriterionObservation {
        criterion_id: "12.3",
        status,
        details,
        sampled_pages: sampled,
        failed_pages: 0,
        sample_complete: check.is_some_and(|c| c.candidates <= c.cap),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn robots_longest_match_and_allow_tie() {
        let robots = "User-agent: *\nDisallow: /private\nAllow: /private/open\n";
        assert!(robots_disallows(robots, "/private/x"));
        assert!(!robots_disallows(robots, "/private/open/page"));
        assert!(!robots_disallows(robots, "/public"));
        assert!(!robots_disallows("User-agent: bot\nDisallow: /\n", "/x"));
        assert!(!robots_disallows("User-agent: *\nDisallow:\n", "/x"));
        assert!(robots_disallows(
            "User-agent: *\nDisallow: /*.pdf$",
            "/guide.pdf"
        ));
        assert!(!robots_disallows(
            "User-agent: *\nDisallow: /*.pdf$",
            "/guide.pdf/extra"
        ));
        assert!(robots_disallows(
            "User-agent: *\nDisallow: /*.pdf$",
            "/a.pdf.pdf"
        ));
        assert!(robots_disallows("User-agent: *\nDisallow: /a*/a", "/a/x/a"));
        assert!(!robots_disallows(
            "User-agent: *\nDisallow: /a*/a",
            "/x/a/a"
        ));
        assert!(robots_disallows(
            "User-agent: *\nAllow: /private/open/long\nUser-agent: rgaa-rs-linkcheck\nDisallow: /private",
            "/private/open/long"
        ));
    }

    #[test]
    fn links_are_same_origin_deduplicated_and_exclude_the_map_itself() {
        let links = vec![
            "https://a.test/plan".to_string(),
            "https://a.test/x#top".to_string(),
            "https://a.test/x".to_string(),
            "https://other.test/y".to_string(),
            "https://a.test:444/x".to_string(),
            "mailto:me@a.test".to_string(),
        ];
        assert_eq!(
            same_host_links("https://a.test/plan", &links),
            vec!["https://a.test/x".to_string()]
        );
    }

    #[test]
    fn direct_resolver_rejects_private_proxy_hosts_without_rejecting_public_addresses() {
        let private = IpAddr::from([10, 2, 3, 4]);
        let public = IpAddr::from([93, 184, 216, 34]);

        assert!(!PublicResolver::allows_address(private));
        assert!(PublicResolver::allows_address(public));
    }

    #[test]
    fn invalid_scheme_proxy_falls_back_to_a_valid_all_proxy() {
        assert_eq!(
            choose_proxy_candidate(
                Some(String::new()),
                Some("http://proxy.internal:8080".into())
            ),
            Some("http://proxy.internal:8080".into())
        );
        assert_eq!(
            choose_proxy_candidate(Some("not a proxy".into()), None),
            None
        );
    }

    #[test]
    fn direct_routes_keep_public_sites_even_when_the_host_is_also_a_proxy() {
        let direct = reqwest::Client::builder().no_proxy().build().unwrap();
        let proxy = reqwest::Client::builder().no_proxy().build().unwrap();
        let clients = AuditLinkClients {
            direct,
            http_proxy: Some(proxy),
            https_proxy: None,
            proxies_enabled: true,
            no_proxy: ".internal".into(),
        };
        let direct_target = reqwest::Url::parse("http://proxy.internal:8080/").unwrap();
        assert!(!clients.uses_proxy(&direct_target));
        let cgi_clients = AuditLinkClients {
            direct: reqwest::Client::builder().no_proxy().build().unwrap(),
            http_proxy: Some(reqwest::Client::builder().no_proxy().build().unwrap()),
            https_proxy: None,
            proxies_enabled: false,
            no_proxy: String::new(),
        };
        assert!(!cgi_clients.uses_proxy(&direct_target));
        assert!(no_proxy_matches("proxy.internal", ".internal"));
        assert!(no_proxy_matches("api.internal", "internal"));
        assert!(!no_proxy_matches("notinternal", "internal"));
        assert!(no_proxy_matches("192.168.1.9", "192.168.1.0/24"));
        assert!(!no_proxy_matches("192.168.2.9", "192.168.1.0/24"));
    }

    #[test]
    fn audited_page_candidates_include_root_and_remove_fragments() {
        let pages = vec![
            "https://a.test/#home".into(),
            "https://a.test/#other".into(),
            "https://a.test:444/other".into(),
        ];

        assert_eq!(
            same_origin_links("https://a.test/", &pages, true),
            vec!["https://a.test/".to_string()]
        );
    }

    #[test]
    fn verdict_never_passes_and_fails_only_on_a_broken_link() {
        let none = verdict(None);
        assert_eq!(none.status, CriterionStatus::NeedsReview);
        let clean = verdict(Some(&LinkCheck {
            sitemap_url: "https://a.test/plan".into(),
            candidates: 3,
            cap: 50,
            checked: 3,
            ..LinkCheck::default()
        }));
        assert_eq!(clean.status, CriterionStatus::NeedsReview);
        let broken = verdict(Some(&LinkCheck {
            sitemap_url: "https://a.test/plan".into(),
            candidates: 3,
            cap: 50,
            checked: 3,
            broken: vec![("https://a.test/gone".into(), 404)],
            ..LinkCheck::default()
        }));
        assert_eq!(broken.status, CriterionStatus::Fail);
        assert!(broken.details.contains("https://a.test/gone (404)"));
        assert!(broken.details.contains("plafond 50"));
    }

    /// Minimal HTTP server: covers success, redirect and missing links; HEAD only is expected.
    async fn serve() -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let handle = tokio::spawn(async move {
            let mut requests = Vec::new();
            for _ in 0..4 {
                let Ok(Ok((mut socket, _))) =
                    tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
                else {
                    break;
                };
                let mut buffer = [0u8; 1024];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                let first = request.lines().next().unwrap_or("").to_string();
                if first.contains("/drop") {
                    requests.push(first);
                    continue; // socket closed without a response: a transport error
                }
                let status = if first.contains("/gone") {
                    "404 Not Found"
                } else if first.contains("/boom") {
                    "500 Internal Server Error"
                } else if first.contains("/redirect") {
                    "302 Found"
                } else {
                    "200 OK"
                };
                let location = if first.contains("/redirect") {
                    "Location: /ok\r\n"
                } else {
                    ""
                };
                let _ = socket
                    .write_all(
                        format!(
                            "HTTP/1.1 {status}\r\n{location}Content-Length: 0\r\nConnection: close\r\n\r\n"
                        )
                        .as_bytes(),
                    )
                    .await;
                requests.push(first);
            }
            requests
        });
        (base, handle)
    }

    #[tokio::test]
    async fn head_requests_find_the_broken_link_and_respect_the_cap() {
        let (base, server) = serve().await;
        let client = link_client().expect("client");
        let links: Vec<String> = ["ok", "gone", "redirect", "second", "third"]
            .iter()
            .map(|p| format!("{base}/{p}"))
            .collect();
        let check = check_links(&client, &format!("{base}/plan"), &links, 4, None).await;
        assert_eq!(check.candidates, 5);
        assert_eq!(check.checked, 4, "the cap bounds the requests");
        assert_eq!(check.broken, vec![(format!("{base}/gone"), 404)]);
        assert!(check.statuses.contains(&(format!("{base}/ok"), 200, None)));
        assert!(check
            .statuses
            .contains(&(format!("{base}/gone"), 404, None)));
        assert!(check
            .statuses
            .contains(&(format!("{base}/redirect"), 302, Some("/ok".into()))));
        let requests = server.await.expect("server");
        assert!(
            requests.iter().all(|r| r.starts_with("HEAD ")),
            "{requests:?}"
        );
        assert_eq!(requests.len(), 4);
    }

    #[tokio::test]
    async fn server_and_transport_errors_are_recorded_but_not_broken_links() {
        let (base, server) = serve().await;
        let links: Vec<String> = ["boom", "drop", "ok"]
            .iter()
            .map(|p| format!("{base}/{p}"))
            .collect();
        let check = check_links(
            &link_client().expect("client"),
            &format!("{base}/plan"),
            &links,
            50,
            None,
        )
        .await;
        assert_eq!(check.checked, 3);
        assert!(check.broken.is_empty(), "{:?}", check.broken);
        assert!(check
            .statuses
            .contains(&(format!("{base}/boom"), 500, None)));
        assert!(check.statuses.contains(&(format!("{base}/drop"), 0, None)));
        assert!(check.statuses.contains(&(format!("{base}/ok"), 200, None)));
        assert_eq!(server.await.expect("server").len(), 3);
    }

    #[tokio::test]
    async fn audited_page_redirects_use_the_shared_cap_and_are_not_followed() {
        let (base, server) = serve().await;
        let audited_pages = vec![format!("{base}/redirect"), format!("{base}/gone")];
        let sitemap_links = vec![
            format!("{base}/sitemap-only-1"),
            format!("{base}/sitemap-only-2"),
        ];
        let links = prioritized_links(
            &format!("{base}/sitemap.xml"),
            &audited_pages,
            &sitemap_links,
        );
        let check = check_links(
            &link_client().expect("client"),
            &format!("{base}/sitemap.xml"),
            &links,
            4,
            None,
        )
        .await;

        assert_eq!(check.checked, 4);
        assert!(check
            .statuses
            .contains(&(format!("{base}/redirect"), 302, Some("/ok".into()))));
        let requests = server.await.expect("server");
        assert_eq!(requests.len(), 4);
        assert!(requests[0].contains("/redirect"));
        assert!(requests[1].contains("/gone"));
        assert!(requests.iter().all(|request| !request.contains("/ok")));
        assert!(requests.iter().all(|request| request.starts_with("HEAD ")));
    }

    #[tokio::test]
    async fn check_targets_includes_a_target_equal_to_its_reference_url() {
        let (base, server) = serve().await;
        let targets = vec![base.clone()];
        let check =
            check_candidates(&link_client().expect("client"), &base, targets, 1, None).await;

        assert_eq!(check.checked, 1);
        assert_eq!(check.statuses[0].0, base);
        assert_eq!(server.await.expect("server").len(), 1);
    }

    #[tokio::test]
    async fn robots_forbidden_links_are_not_requested() {
        let (base, server) = serve().await;
        let client = link_client().expect("client");
        let links = vec![format!("{base}/private/a"), format!("{base}/ok")];
        let robots = "User-agent: *\nDisallow: /private\n";
        let check = check_links(&client, &format!("{base}/plan"), &links, 50, Some(robots)).await;
        assert_eq!((check.checked, check.skipped_by_robots), (1, 1));
        assert!(check.broken.is_empty());
        let requests = server.await.expect("server");
        assert_eq!(requests.len(), 1);
    }
}
