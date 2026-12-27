//! Same-origin resource download for analysis plugins, shared by the MCP tool
//! and the orchestrator.

use futures_util::StreamExt;

const MAX_PAGE_RESOURCE_BYTES: u64 = 20 * 1024 * 1024;

/// Downloads the resources of one audited page for an analysis plugin: same
/// origin only, no redirect, 20 MiB at most (P-00 §4, R-P3).
pub struct SameOriginResourceFetcher {
    client: reqwest_egress::Client,
    page: reqwest::Url,
}

impl SameOriginResourceFetcher {
    /// # Errors
    ///
    /// Returns a message when the page URL is invalid or no HTTP client can be built.
    pub fn new(page: &str) -> Result<Self, String> {
        if !rgaa_spider::public_http_url(page) {
            return Err("audited page URL is not public HTTP(S)".to_owned());
        }
        let page =
            reqwest::Url::parse(page).map_err(|error| format!("invalid page URL: {error}"))?;
        let client = reqwest_egress::Client::builder()
            .dns_resolver(std::sync::Arc::new(rgaa_spider::PublicResolver))
            .redirect(reqwest_egress::redirect::Policy::none())
            .build()
            .map_err(|error| format!("resource client unavailable: {error}"))?;
        Ok(Self { client, page })
    }
}

#[async_trait::async_trait]
impl rgaa_analysis::ResourceFetcher for SameOriginResourceFetcher {
    async fn fetch(&self, url: &str) -> rgaa_analysis::Result<Vec<u8>> {
        let resource = self.page.join(url).map_err(|error| {
            rgaa_analysis::analysis_error("resources", format!("invalid resource URL: {error}"))
        })?;
        if resource.scheme() != self.page.scheme()
            || resource.host_str() != self.page.host_str()
            || resource.port_or_known_default() != self.page.port_or_known_default()
            || !resource.username().is_empty()
            || resource.password().is_some()
        {
            return Err(rgaa_analysis::analysis_error(
                "resources",
                "resource is outside the audited page origin",
            ));
        }
        let response = self.client.get(resource).send().await.map_err(|error| {
            rgaa_analysis::analysis_error("resources", format!("resource request failed: {error}"))
        })?;
        if !response.status().is_success() {
            return Err(rgaa_analysis::analysis_error(
                "resources",
                format!("resource returned {}", response.status()),
            ));
        }
        if response
            .content_length()
            .is_some_and(|size| size > MAX_PAGE_RESOURCE_BYTES)
        {
            return Err(rgaa_analysis::analysis_error(
                "resources",
                "resource exceeds 20 MiB",
            ));
        }
        let mut stream = response.bytes_stream();
        let mut bytes = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| {
                rgaa_analysis::analysis_error("resources", format!("resource read failed: {error}"))
            })?;
            if bytes.len() as u64 + chunk.len() as u64 > MAX_PAGE_RESOURCE_BYTES {
                return Err(rgaa_analysis::analysis_error(
                    "resources",
                    "resource exceeds 20 MiB",
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::SameOriginResourceFetcher;

    #[test]
    fn rejects_non_public_page_urls_before_fetching_resources() {
        assert!(SameOriginResourceFetcher::new("http://127.0.0.1/").is_err());
        assert!(SameOriginResourceFetcher::new("http://localhost/").is_err());
        assert!(SameOriginResourceFetcher::new("file:///tmp/page.html").is_err());
    }
}
