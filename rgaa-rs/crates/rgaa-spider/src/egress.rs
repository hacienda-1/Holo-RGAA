use spider::client::dns::{Addrs, Name, Resolve, Resolving};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

const MAX_PUBLIC_PDF_BYTES: usize = 32 * 1024 * 1024;
const MAX_PUBLIC_PDF_REDIRECTS: usize = 5;

/// Downloads a publicly linked PDF with the same DNS-pinned egress policy as the crawler.
pub async fn download_public_pdf(raw: &str) -> Result<Vec<u8>, crate::SpiderError> {
    download_public_pdf_with_limit(raw, MAX_PUBLIC_PDF_BYTES).await
}

/// Downloads a public PDF while respecting the caller's remaining transfer budget.
pub async fn download_public_pdf_with_limit(
    raw: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, crate::SpiderError> {
    let mut downloaded_bytes = 0;
    download_public_pdf_accounting(
        raw,
        max_bytes.min(MAX_PUBLIC_PDF_BYTES),
        &mut downloaded_bytes,
    )
    .await
    .map(|(bytes, _)| bytes)
}

/// Downloads a public PDF and charges every received body byte, even if validation later fails.
pub async fn download_public_pdf_accounting(
    raw: &str,
    max_bytes: usize,
    downloaded_bytes: &mut usize,
) -> Result<(Vec<u8>, String), crate::SpiderError> {
    let (bytes, url) = download_public_bytes(raw, max_bytes, downloaded_bytes).await?;
    let header = &bytes[..bytes.len().min(1024)];
    if !header.windows(5).any(|window| window == b"%PDF-") {
        return Err(crate::SpiderError::PageFetchFailed(
            "linked resource is not a PDF".into(),
        ));
    }
    Ok((bytes, url))
}

/// Downloads bounded public bytes with the crawler's DNS-pinned egress guards.
pub async fn download_public_bytes_accounting(
    raw: &str,
    max_bytes: usize,
    downloaded_bytes: &mut usize,
) -> Result<(Vec<u8>, String), crate::SpiderError> {
    download_public_bytes(raw, max_bytes, downloaded_bytes).await
}

/// Reads a public source page with the crawler's redirect and DNS checks.
pub async fn download_public_source(raw: &str) -> Result<String, crate::SpiderError> {
    let (bytes, _) = download_public_bytes(raw, 2 * 1024 * 1024, &mut 0).await?;
    String::from_utf8(bytes)
        .map_err(|_| crate::SpiderError::PageFetchFailed("source is not UTF-8".into()))
}

async fn download_public_bytes(
    raw: &str,
    max_bytes: usize,
    downloaded_bytes: &mut usize,
) -> Result<(Vec<u8>, String), crate::SpiderError> {
    // `cache_mem` fait de `spider::client::Client` un client à middleware, sans `builder()` :
    // on prend le reqwest que spider embarque, pour garder le même résolveur DNS.
    use spider::client::request_client::reqwest::{redirect::Policy, Client};

    if max_bytes == 0 || *downloaded_bytes >= max_bytes {
        return Err(crate::SpiderError::PageFetchFailed(
            "public PDF download budget is exhausted".into(),
        ));
    }
    let mut url = url::Url::parse(raw)
        .map_err(|_| crate::SpiderError::InvalidUrl("malformed PDF URL".into()))?;
    if !public_http_url(url.as_str()) {
        return Err(crate::SpiderError::InvalidUrl(
            "PDF URL must target a public HTTP(S) host".into(),
        ));
    }

    let client = Client::builder()
        .no_proxy()
        .dns_resolver(PublicResolver)
        .redirect(Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| crate::SpiderError::PageFetchFailed("could not build PDF client".into()))?;

    for redirect_count in 0..=MAX_PUBLIC_PDF_REDIRECTS {
        let response =
            client.get(url.clone()).send().await.map_err(|_| {
                crate::SpiderError::PageFetchFailed("public PDF request failed".into())
            })?;
        if response.status().is_redirection() {
            if redirect_count == MAX_PUBLIC_PDF_REDIRECTS {
                return Err(crate::SpiderError::PageFetchFailed(
                    "public PDF exceeded the redirect limit".into(),
                ));
            }
            let location = response
                .headers()
                .get(spider::client::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| {
                    crate::SpiderError::PageFetchFailed("PDF redirect has no valid location".into())
                })?;
            url = url.join(location).map_err(|_| {
                crate::SpiderError::PageFetchFailed("PDF redirect location is malformed".into())
            })?;
            if !public_http_url(url.as_str()) {
                return Err(crate::SpiderError::InvalidUrl(
                    "PDF redirect must target a public HTTP(S) host".into(),
                ));
            }
            continue;
        }
        if !response.status().is_success() {
            return Err(crate::SpiderError::PageFetchFailed(
                "public PDF request returned an unsuccessful status".into(),
            ));
        }
        if response.content_length().is_some_and(|size| {
            size > MAX_PUBLIC_PDF_BYTES as u64
                || size > max_bytes.saturating_sub(*downloaded_bytes) as u64
        }) {
            return Err(crate::SpiderError::PageFetchFailed(
                "public PDF exceeds the download size limit".into(),
            ));
        }

        let mut response = response;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| {
            crate::SpiderError::PageFetchFailed("public PDF response could not be read".into())
        })? {
            *downloaded_bytes = (*downloaded_bytes).saturating_add(chunk.len());
            if bytes.len().saturating_add(chunk.len()) > MAX_PUBLIC_PDF_BYTES
                || *downloaded_bytes > max_bytes
            {
                return Err(crate::SpiderError::PageFetchFailed(
                    "public PDF exceeds the download size limit".into(),
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        return Ok((bytes, url.to_string()));
    }

    Err(crate::SpiderError::PageFetchFailed(
        "public PDF redirect handling failed".into(),
    ))
}

/// Resolves only public destinations. The returned addresses are the ones reqwest connects to,
/// so a later DNS answer cannot rebind the request to a private host.
pub struct PublicResolver;

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            if forbidden_domain(&host) {
                return Err(
                    io::Error::new(io::ErrorKind::PermissionDenied, "forbidden host").into(),
                );
            }
            let addresses = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let allowed = public_addresses(addresses)?;
            Ok(Box::new(allowed.into_iter()) as Addrs)
        })
    }
}

fn public_addresses(addresses: impl Iterator<Item = SocketAddr>) -> io::Result<Vec<SocketAddr>> {
    let mut public = Vec::new();
    for address in addresses {
        if is_forbidden_ip(address.ip()) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "forbidden address",
            ));
        }
        public.push(address);
    }
    if public.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "host has no addresses",
        ));
    }
    Ok(public)
}

pub fn forbidden_domain(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host == "metadata"
        || host.starts_with("metadata.")
}

pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => forbidden_v4(ip),
        IpAddr::V6(ip) => {
            if ip.is_unspecified()
                || ip.is_loopback()
                || ip.is_multicast()
                || ip.segments()[0] & 0xfe00 == 0xfc00
                || ip.segments()[0] & 0xffc0 == 0xfe80
                || ip.segments()[0] & 0xffc0 == 0xfec0
            {
                return true;
            }
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return forbidden_v4(mapped);
            }
            let segments = ip.segments();
            // IANA marks 2001::/23 non-global except for its more-specific global allocations.
            if segments[0] == 0x2001 && segments[1] & 0xfe00 == 0 {
                return !globally_reachable_2001_allocation(&segments);
            }
            // Reject transition/translation prefixes and IANA special-purpose ranges that are
            // explicitly not globally reachable.
            (segments[0] == 0x2002) // 6to4, 2002::/16
                || (segments[0] == 0x0064 && segments[1] == 0xff9b) // NAT64, 64:ff9b::/32
                || (segments[0] == 0x0100
                    && segments[1] == 0
                    && segments[2] == 0
                    && segments[3] == 0) // 100::/64
                || (segments[0] == 0x0100
                    && segments[1] == 0
                    && segments[2] == 0
                    && segments[3] == 1) // 100:0:0:1::/64
                || (segments[0] == 0x2001 && segments[1] == 0x0db8) // 2001:db8::/32
                || segments[0] & 0xfff0 == 0x3ff0 // 3fff::/20
                || segments[0] == 0x5f00 // 5f00::/16
        }
    }
}

fn globally_reachable_2001_allocation(segments: &[u16; 8]) -> bool {
    match segments[1] {
        // Port Control Protocol, TURN relay, and DNS-SD anycast are single-address exceptions.
        1 => segments[2..7].iter().all(|segment| *segment == 0) && matches!(segments[7], 1..=3),
        3 => true,                  // AMT, 2001:3::/32
        4 => segments[2] == 0x0112, // AS112, 2001:4:112::/48
        value => {
            value & 0xfff0 == 0x0020 // ORCHIDv2, 2001:20::/28
                || value & 0xfff0 == 0x0030 // DRIP DET, 2001:30::/28
        }
    }
}

fn forbidden_v4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_broadcast()
        || octets[0] == 0
        || octets[0] == 100 && (0x40..=0x7f).contains(&octets[1])
        || octets[0] == 198 && (octets[1] == 18 || octets[1] == 19)
        || octets[0] == 198 && octets[1] == 51 && octets[2] == 100
        || octets[0] == 192 && octets[1] == 0 && octets[2] == 0 && !matches!(octets[3], 9 | 10)
        || octets[0] == 192 && octets[1] == 0 && octets[2] == 2
        || octets[0] == 192 && octets[1] == 88 && octets[2] == 99
        || octets[0] == 203 && octets[1] == 0 && octets[2] == 113
        || octets[0] >= 240
}

/// `false` si l'URL n'est pas HTTP(S), porte des identifiants ou vise une destination interdite.
/// Ne résout pas les noms : à compléter par [`PublicResolver`].
pub fn public_http_url(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return false;
    }
    match url.host() {
        Some(url::Host::Ipv4(ip)) => !is_forbidden_ip(IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => !is_forbidden_ip(IpAddr::V6(ip)),
        Some(url::Host::Domain(host)) => !forbidden_domain(host),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_private_and_special_destinations() {
        assert!(!public_http_url("http://127.0.0.1/"));
        assert!(!public_http_url("http://[::1]/"));
        assert!(!public_http_url("http://metadata.google.internal/"));
        assert!(public_http_url("https://example.com/"));
    }

    #[test]
    fn blocks_embedded_private_ipv4_addresses() {
        assert!(is_forbidden_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("2002:7f00:1::".parse().unwrap()));
        assert!(is_forbidden_ip("64:ff9b::7f00:1".parse().unwrap()));
        assert!(is_forbidden_ip("fec0::1".parse().unwrap()));
        assert!(!is_forbidden_ip("2606:4700:4700::1111".parse().unwrap()));
    }

    #[test]
    fn rejects_a_mixed_public_and_private_dns_answer() {
        let addresses = ["93.184.216.34:0", "10.0.0.1:0"].map(|address| address.parse().unwrap());
        assert_eq!(
            public_addresses(addresses.into_iter()).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[tokio::test]
    async fn refuses_private_pdf_urls_before_network_access() {
        assert!(matches!(
            download_public_pdf("http://127.0.0.1/private.pdf").await,
            Err(crate::SpiderError::InvalidUrl(_))
        ));
    }

    #[tokio::test]
    async fn exhausted_pdf_budget_fails_before_network_access() {
        assert!(matches!(
            download_public_pdf_with_limit("https://example.com/document.pdf", 0).await,
            Err(crate::SpiderError::PageFetchFailed(_))
        ));
    }
}
