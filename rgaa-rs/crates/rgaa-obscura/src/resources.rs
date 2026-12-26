//! Same-origin resource download for analysis plugins, shared by the MCP tool
//! and the orchestrator.

use futures_util::StreamExt;

const MAX_PAGE_RESOURCE_BYTES: u64 = 20 * 1024 * 1024;

/// Downloads the resources of one audited page for an analysis plugin: same
/// origin only, no redirect, 20 MiB at most (P-00 §4, R-P3).
pub struct SameOriginResourceFetcher {
    client: reqwest::Client,
    page: reqwest::Url,
}

impl SameOriginResourceFetcher {
    /// # Errors
    ///
    /// Returns a message when the page URL is invalid or no HTTP client can be built.
    pub fn new(page: &str) -> Result<Self, String> {
        let page =
            reqwest::Url::parse(page).map_err(|error| format!("invalid page URL: {error}"))?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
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
