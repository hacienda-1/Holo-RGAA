use crate::egress::{public_http_url, PublicResolver};
use crate::error::SpiderError;
use crate::types::{CrawlSiteArgs, CrawlSiteOutput, CrawlStats, PageSummary};
use futures::StreamExt;
use rig_core::tool::{Tool, ToolContext};
use serde::{Deserialize, Serialize};
use spider::client::redirect::Policy;
use spider::configuration::RedirectPolicy;
use spider::reqwest_middleware::reqwest::{
    Body, Request, Response, ResponseBuilderExt, StatusCode,
};
use spider::reqwest_middleware::{self, Middleware, Next};
use spider::website::Website;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::Semaphore;

// Keep the complete HTML needed by the raw-vs-rendered comparison (F-MES-4).
const HTML_TRUNCATE_LEN: usize = 256 * 1024;
// Leave room for link discovery beyond the saved HTML prefix. Charge every
// decoded chunk to a shared crawl budget, including robots.txt and retries.
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const MAX_CRAWL_BYTES: usize = 32 * MAX_RESPONSE_BYTES;
const MAX_REQUESTS_PER_CRAWL: usize = 8;
static ACTIVE_CRAWLS: Semaphore = Semaphore::const_new(4);
/// Broadcast channel capacity for `Website::subscribe` — increased to handle
/// faster producers without lagging. Use larger buffer for concurrent crawls.
const SUBSCRIBE_CAPACITY: usize = 64;
/// A crawl with no caller-supplied budget still needs one: an unbounded
/// crawl can hold the tool (and the agent waiting on it) forever.
const DEFAULT_CRAWL_TIMEOUT: Duration = Duration::from_secs(60);
/// Slack above the crawl's own budget for the outer guard, which also
/// covers a single connect that ignores the internal timeout.
const OUTER_TIMEOUT_SLACK: Duration = Duration::from_secs(5);

/// Stops the spawned crawl if the calling future is dropped before it completes.
struct AbortCrawlOnDrop(tokio::task::AbortHandle);

impl Drop for AbortCrawlOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct CrawlBodyLimit {
    per_response: usize,
    remaining: Arc<AtomicUsize>,
    respect_robots: bool,
}

impl CrawlBodyLimit {
    fn new(per_response: usize, per_crawl: usize, respect_robots: bool) -> Self {
        Self {
            per_response,
            remaining: Arc::new(AtomicUsize::new(per_crawl)),
            respect_robots,
        }
    }

    fn response_builder(response: &mut Response) -> http::response::Builder {
        let url = response.url().clone();
        let mut builder = http::Response::builder()
            .status(response.status())
            .version(response.version());
        if let Some(headers) = builder.headers_mut() {
            *headers = std::mem::take(response.headers_mut());
        }
        if let Some(extensions) = builder.extensions_mut() {
            extensions.extend(std::mem::take(response.extensions_mut()));
        }
        // The final URL is separate from the HTTP response metadata.
        builder.url(url)
    }

    fn limit(&self, mut response: Response) -> reqwest_middleware::Result<Response> {
        let builder = Self::response_builder(&mut response);
        // Reqwest exposes the decoded stream here.
        let limited = futures::stream::try_unfold(
            (
                Box::pin(response.bytes_stream()),
                self.per_response,
                Arc::clone(&self.remaining),
            ),
            |(mut stream, remaining, crawl_remaining)| async move {
                let Some(chunk) = stream.next().await else {
                    return Ok::<_, io::Error>(None);
                };
                let chunk = chunk.map_err(io::Error::other)?;
                let remaining = remaining.checked_sub(chunk.len()).ok_or_else(|| {
                    io::Error::other("decoded response exceeds crawler byte limit")
                })?;
                crawl_remaining
                    .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |budget| {
                        budget.checked_sub(chunk.len())
                    })
                    .map_err(|_| io::Error::other("crawl exceeds decoded byte budget"))?;
                Ok(Some((chunk, (stream, remaining, crawl_remaining))))
            },
        );

        builder
            .body(Body::wrap_stream(limited))
            .map(Response::from)
            .map_err(reqwest_middleware::Error::middleware)
    }
}

#[async_trait::async_trait]
impl Middleware for CrawlBodyLimit {
    async fn handle(
        &self,
        request: Request,
        extensions: &mut http::Extensions,
        next: Next<'_>,
    ) -> reqwest_middleware::Result<Response> {
        let robots = self.respect_robots && request.url().path().ends_with("/robots.txt");
        let mut response = self.limit(next.run(request, extensions).await?)?;
        if !robots || response.status() != StatusCode::OK {
            return Ok(response);
        }

        // Spider allows crawling on robots.txt stream errors. Read the
        // already bounded body here so an incomplete policy fails closed.
        let url = response.url().clone();
        let builder = Self::response_builder(&mut response);
        match response.bytes().await {
            Ok(bytes) => builder.body(Body::from(bytes)),
            Err(_) => http::Response::builder()
                .url(url)
                .status(StatusCode::FORBIDDEN)
                .body(Body::default()),
        }
        .map(Response::from)
        .map_err(reqwest_middleware::Error::middleware)
    }
}

/// Truncates at the last UTF-8 character boundary at or before `max`, never
/// in the middle of a multi-byte character. The second field reports whether
/// anything was cut off.
fn truncate_utf8(input: &str, max: usize) -> (&str, bool) {
    if input.len() <= max {
        return (input, false);
    }
    let mut end = max;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    (&input[..end], true)
}

fn crawl_budget(args: &CrawlSiteArgs) -> Duration {
    args.crawl_timeout_ms
        .map(Duration::from_millis)
        .unwrap_or(DEFAULT_CRAWL_TIMEOUT)
}

/// True when `url` matches any blacklist pattern (plain substring match).
fn is_blacklisted(url: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|pat| url.contains(pat.as_str()))
}

fn page_link_urls<'a>(
    links: impl IntoIterator<Item = &'a spider::CaseInsensitiveString>,
) -> Vec<String> {
    let mut urls: Vec<String> = links.into_iter().map(String::from).collect();
    urls.sort_unstable();
    urls
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpiderTool;

impl SpiderTool {
    pub const fn new() -> Self {
        Self
    }
}

impl Default for SpiderTool {
    fn default() -> Self {
        Self::new()
    }
}

impl Tool for SpiderTool {
    const NAME: &'static str = "crawl_site";
    type Error = SpiderError;
    type Args = CrawlSiteArgs;
    type Output = CrawlSiteOutput;

    fn description(&self) -> String {
        "Crawl a website and discover pages for RGAA accessibility auditing. \
         Returns raw HTML and links for each discovered page so the LLM can \
         determine which pages are RGAA-relevant (mandatory pages, forms, \
         navigation, etc.)."
            .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(CrawlSiteArgs)).expect("valid schema")
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let start = std::time::Instant::now();
        let max_pages = args.max_pages.unwrap_or(20);
        let max_depth = args.max_depth.unwrap_or(3);
        let respect_robots = args.respect_robots_txt.unwrap_or(true);
        let crawl_timeout = crawl_budget(&args);

        if !public_http_url(&args.url) {
            return Err(SpiderError::InvalidUrl(args.url));
        }

        let mut website = Website::new(&args.url);
        website
            .with_depth(max_depth as usize)
            .with_limit(max_pages)
            .with_respect_robots_txt(respect_robots)
            .with_return_page_links(true)
            .with_user_agent(Some("RGAA-Audit-Bot/1.0"))
            .with_redirect_policy(RedirectPolicy::Strict);

        website.with_concurrency_limit(Some(
            args.concurrency_limit
                .unwrap_or(MAX_REQUESTS_PER_CRAWL)
                .clamp(1, MAX_REQUESTS_PER_CRAWL),
        ));
        if let Some(delay) = args.request_delay_ms {
            website.with_delay(delay);
        }
        if let Some(timeout_ms) = args.request_timeout_ms {
            website.with_request_timeout(Some(Duration::from_millis(timeout_ms)));
        }
        // Always set a budget — the default when the caller supplies none.
        website.with_crawl_timeout(Some(crawl_timeout));
        if let Some(retry) = args.retry_budget {
            website.with_retry(retry);
        }
        // Use Spider's base builder to keep its strict redirects and headers.
        // The cache_mem feature exposes the middleware client type. Disable
        // Spider's cache so all fetched bodies go through this client.
        website.configuration.cache = false;
        let strict_redirects = website.setup_redirect_policy();
        let mut builder = website
            .configure_base_client()
            .no_proxy()
            .dns_resolver(PublicResolver)
            .redirect(Policy::custom(move |attempt| {
                // IP literals bypass DNS, so apply the seed URL guard before
                // delegating host scoping and hop limits to spider.
                if public_http_url(attempt.url().as_str()) {
                    strict_redirects.redirect(attempt)
                } else {
                    attempt.error("redirect destination is not a public HTTP(S) URL")
                }
            }));
        if let Some(timeout) = website.configuration.request_timeout {
            builder = builder.timeout(timeout);
        }
        let client = builder
            .build()
            .map_err(|error| SpiderError::PageFetchFailed(error.to_string()))?;
        website.set_http_client(
            reqwest_middleware::ClientBuilder::new(client)
                .with(CrawlBodyLimit::new(
                    MAX_RESPONSE_BYTES,
                    MAX_CRAWL_BYTES,
                    respect_robots,
                ))
                .build(),
        );
        // Filtered on receipt below rather than via `Website::with_blacklist_url`,
        // which takes the crawler's own `CompactString` type — a version-pinned
        // transitive dep not worth taking on directly for a substring filter.
        let url_blacklist = args.url_blacklist.clone().unwrap_or_default();

        // Stream page summaries as they're crawled instead of buffering the
        // whole crawl: subscribe before starting, then drain the broadcast
        // channel concurrently with the crawl task. `total_discovered` counts
        // every page the crawler saw; `pages` is capped at `max_pages`.
        let mut rx = website.subscribe(SUBSCRIBE_CAPACITY);
        let crawl_handle = tokio::spawn(async move {
            let permit = ACTIVE_CRAWLS
                .acquire()
                .await
                .expect("crawl semaphore is never closed");
            let crawl_started = std::time::Instant::now();
            website.crawl().await;
            let timed_out = crawl_started.elapsed() >= crawl_timeout;
            let blocked_by_robots = website.get_extra_links().len();
            // Drop `website` (and its broadcast sender) here, at the end of
            // the task's own execution, rather than returning it: the sender
            // must go away as soon as the crawl finishes so `drain`'s
            // `rx.recv()` observes the channel close promptly. Returning
            // `website` instead would keep it (and the sender) alive inside
            // the still-unpolled JoinHandle result, deadlocking `drain`.
            drop(website);
            // Keep admission charged until the caller has drained the channel
            // as well: join retains this result until both futures finish.
            (blocked_by_robots, timed_out, permit)
        });
        // The outer audit timeout may drop this call before the crawl's own
        // deadline. Never detach the spawned crawl when that happens.
        let _abort_crawl_on_drop = AbortCrawlOnDrop(crawl_handle.abort_handle());

        let mut pages = Vec::new();
        let mut total_discovered: usize = 0;
        let drain = async {
            loop {
                match rx.recv().await {
                    Ok(page) => {
                        // Count every page the crawler actually produced,
                        // before the blacklist filters it out — a blacklist
                        // match means "don't keep it", not "the crawler
                        // never saw it".
                        total_discovered += 1;
                        let url = page.get_url().to_string();
                        // Bind emitted evidence to the crawler's observed final URL.
                        if !public_http_url(&url) {
                            continue;
                        }
                        if is_blacklisted(&url, &url_blacklist) {
                            continue;
                        }
                        if pages.len() < max_pages as usize {
                            let raw_html = page.get_html_cow();
                            let (html, truncated) =
                                truncate_utf8(raw_html.as_ref(), HTML_TRUNCATE_LEN);
                            let html = html.to_string();
                            pages.push(PageSummary {
                                url,
                                html,
                                links: page_link_urls(
                                    page.page_links.iter().flat_map(|links| links.iter()),
                                ),
                                status_code: page.status_code.as_u16(),
                                truncated: truncated || page.content_truncated,
                                headers: page
                                    .headers
                                    .iter()
                                    .flatten()
                                    .filter_map(|(k, v)| {
                                        Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned()))
                                    })
                                    .collect(),
                                redirected_to: page.final_redirect_destination.clone(),
                            });
                        }
                    }
                    // Channel closes once the crawl finishes and drops its sender.
                    Err(RecvError::Closed) => break,
                    // We fell behind the broadcast buffer — keep draining
                    // rather than treating a slow consumer as a crawl
                    // failure, but still count the pages we missed so
                    // total_discovered doesn't understate them.
                    Err(RecvError::Lagged(skipped)) => {
                        total_discovered += skipped as usize;
                        continue;
                    }
                }
            }
        };

        // Belt-and-suspenders: `with_crawl_timeout` makes the crawl itself
        // stop at the budget, but an outer timeout guarantees this call never
        // hangs the caller even if that internal timeout is bypassed (e.g. a
        // single pathological connect that ignores it).
        let outer_budget = crawl_timeout + OUTER_TIMEOUT_SLACK;
        let (timed_out, blocked_count) =
            match tokio::time::timeout(outer_budget, futures::future::join(drain, crawl_handle))
                .await
            {
                Ok((_, Ok((blocked_by_robots, timed_out, _permit)))) => {
                    (timed_out, blocked_by_robots)
                }
                Ok((_, Err(_join_err))) => (false, 0),
                Err(_elapsed) => {
                    // Outer guard fired: the internal crawl_timeout didn't stop
                    // the crawl on its own. Returning drops the abort guard so
                    // the crawl cannot outlive this call or hold a worker.
                    (true, 0)
                }
            };

        let duration_ms = start.elapsed().as_millis() as u64;

        let crawl_stats = CrawlStats {
            pages_crawled: pages.len(),
            duration_ms,
            blocked_by_robots: blocked_count,
            timed_out,
        };

        Ok(CrawlSiteOutput {
            pages,
            total_discovered,
            crawl_stats,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spider::reqwest_middleware::reqwest::Client;
    use std::collections::HashSet;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn page_links_are_returned_in_stable_order() {
        let links = HashSet::from([
            spider::CaseInsensitiveString::from("https://example.test/z.pdf"),
            spider::CaseInsensitiveString::from("https://example.test/a.pdf"),
        ]);
        assert_eq!(
            page_link_urls(links.iter()),
            ["https://example.test/a.pdf", "https://example.test/z.pdf"]
        );
        assert!(page_link_urls(HashSet::new().iter()).is_empty());
    }

    #[tokio::test]
    async fn compressed_page_and_robots_bodies_are_limited_after_decoding() {
        // gzip("hello crawler! " repeated eight times): 38 wire bytes, 120 decoded.
        const GZIP: &[u8] = &[
            31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 203, 72, 205, 201, 201, 87, 72, 46, 74, 44, 207, 73,
            45, 82, 84, 200, 160, 23, 23, 0, 89, 76, 196, 106, 120, 0, 0, 0,
        ];
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut tail = [0; 4];
                while &tail != b"\r\n\r\n" {
                    tail.rotate_left(1);
                    tail[3] = socket.read_u8().await.unwrap();
                }
                let headers = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    GZIP.len()
                );
                socket.write_all(headers.as_bytes()).await.unwrap();
                socket.write_all(GZIP).await.unwrap();
            }
        });

        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let client = reqwest_middleware::ClientBuilder::new(client)
            .with(CrawlBodyLimit::new(64, 256, true))
            .build();
        let response = client.get(&url).send().await.unwrap();
        assert_eq!(response.url().as_str(), url);
        assert_eq!(response.headers()["content-type"], "text/html");
        assert!(response.bytes().await.is_err());
        let robots = client.get(format!("{url}robots.txt")).send().await.unwrap();
        assert_eq!(robots.status(), StatusCode::FORBIDDEN);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn individually_valid_responses_share_the_crawl_budget() {
        let limiter = CrawlBodyLimit::new(8, 12, false);
        let response = || Response::from(http::Response::new(Body::from("12345678")));
        let first = limiter.limit(response()).unwrap();
        let second = limiter.limit(response()).unwrap();
        let (first, second) = tokio::join!(first.bytes(), second.bytes());
        assert_ne!(first.is_ok(), second.is_ok());
        assert_eq!(first.or(second).unwrap(), "12345678");
    }

    #[test]
    fn blacklist_matches_substring() {
        let patterns = vec!["/admin".to_string(), "logout".to_string()];
        assert!(is_blacklisted("https://example.com/admin/users", &patterns));
        assert!(is_blacklisted("https://example.com/user/logout", &patterns));
    }

    #[test]
    fn blacklist_rejects_non_matching_url() {
        let patterns = vec!["/admin".to_string()];
        assert!(!is_blacklisted("https://example.com/home", &patterns));
    }

    #[test]
    fn empty_blacklist_matches_nothing() {
        assert!(!is_blacklisted("https://example.com/admin", &[]));
    }

    #[test]
    fn truncation_never_splits_a_multibyte_character() {
        // One 2-byte character per code point: cutting at an arbitrary byte
        // would land inside a character and panic on slicing.
        let input = "é".repeat(10);
        let (short, truncated) = truncate_utf8(&input, 5);
        assert!(truncated);
        assert_eq!(short, "é".repeat(2));
        assert!(short.len() <= 5);
        assert!(std::str::from_utf8(short.as_bytes()).is_ok());
    }

    #[test]
    fn truncation_leaves_short_input_untouched() {
        let input = "café";
        let (kept, truncated) = truncate_utf8(input, HTML_TRUNCATE_LEN);
        assert_eq!(kept, input);
        assert!(!truncated);
    }

    #[test]
    fn two_hundred_kilobyte_page_is_kept_for_raw_vs_rendered_comparison() {
        let input = "a".repeat(200 * 1024);
        let (kept, truncated) = truncate_utf8(&input, HTML_TRUNCATE_LEN);
        assert_eq!(kept.len(), input.len());
        assert!(!truncated);
    }

    #[test]
    fn a_missing_crawl_budget_uses_the_default_and_an_explicit_one_wins() {
        let args = CrawlSiteArgs {
            url: "https://example.test".to_string(),
            max_pages: None,
            max_depth: None,
            respect_robots_txt: None,
            concurrency_limit: None,
            request_delay_ms: None,
            request_timeout_ms: None,
            crawl_timeout_ms: None,
            retry_budget: None,
            url_blacklist: None,
        };
        assert_eq!(crawl_budget(&args), DEFAULT_CRAWL_TIMEOUT);
        let args = CrawlSiteArgs {
            crawl_timeout_ms: Some(1_234),
            ..args
        };
        assert_eq!(crawl_budget(&args), Duration::from_millis(1_234));
    }

    #[tokio::test]
    async fn dropping_the_call_future_aborts_the_crawl_task() {
        let started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let crawl_started = std::sync::Arc::clone(&started);
        let crawl_handle = tokio::spawn(async move {
            crawl_started.store(true, std::sync::atomic::Ordering::Release);
            std::future::pending::<()>().await;
        });
        while !started.load(std::sync::atomic::Ordering::Acquire) {
            tokio::task::yield_now().await;
        }

        {
            let abort_on_drop = AbortCrawlOnDrop(crawl_handle.abort_handle());
            let call_future = async move {
                let _abort_on_drop = abort_on_drop;
                std::future::pending::<()>().await;
            };
            tokio::pin!(call_future);
            tokio::select! {
                biased;
                () = &mut call_future => panic!("call future should remain pending"),
                () = tokio::task::yield_now() => (),
            }
        }
        assert!(crawl_handle.await.unwrap_err().is_cancelled());
    }
}
