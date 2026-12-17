use reqwest::{Client, Url, redirect};
use std::{net::IpAddr, time::Duration};

const ADDRESS: &str = "Введите публичный HTTPS-адрес источника без данных входа. / Enter a public HTTPS source URL without credentials.";
pub(crate) const CONNECT: &str = "Источник недоступен. Проверьте сеть и адрес. / Source unavailable. Check the connection and URL.";
const LARGE: &str = "Ответ источника слишком большой. / Source response is too large.";
const MAX_BYTES: usize = 12 * 1024 * 1024;

pub(crate) fn public_url(input: &str) -> Result<Url, String> {
    let url = Url::parse(input.trim()).map_err(|_| ADDRESS)?;
    if url.scheme() != "https"
        || url.domain().is_none()
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || input.len() > 4096
    {
        return Err(ADDRESS.into());
    }
    Ok(url)
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && a != 0
                && a < 224
                && !(a == 100 && (64..128).contains(&b))
                && !(a == 198 && matches!(b, 18 | 19))
                && !(a == 192 && (b == 0 && c == 0 || b == 88 && c == 99))
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            (0x2000..0x4000).contains(&a)
                && a != 0x2002
                && a != 0x3fff
                && !(a == 0x2001 && (b < 0x200 || b == 0xdb8))
        }
    }
}

pub(crate) async fn get(input: &str) -> Result<Vec<u8>, String> {
    checked_bytes(request(input).await?).await
}

pub(crate) async fn request(input: &str) -> Result<reqwest::Response, String> {
    let url = public_url(input)?;
    let client = public_client(&url).await?.build().map_err(|_| CONNECT)?;
    client.get(url).send().await.map_err(|_| CONNECT.into())
}

pub(crate) async fn public_client(url: &Url) -> Result<reqwest::ClientBuilder, String> {
    let host = url.domain().ok_or(ADDRESS)?;
    let timeout = Duration::from_secs(8);
    let addrs = tokio::time::timeout(timeout, tokio::net::lookup_host((host, 443)))
        .await
        .map_err(|_| CONNECT)?
        .map_err(|_| CONNECT)?
        .collect::<Vec<_>>();
    if addrs.is_empty() || addrs.iter().any(|addr| !public_ip(addr.ip())) {
        return Err(ADDRESS.into());
    }
    // Connect to the validated addresses while preserving the original TLS hostname.
    Ok(Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .resolve_to_addrs(host, &addrs)
        .user_agent(concat!("CareerAssist/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(timeout)
        .timeout(Duration::from_secs(35)))
}

pub(crate) async fn checked_bytes(response: reqwest::Response) -> Result<Vec<u8>, String> {
    let status = response.status();
    if !status.is_success() {
        return Err(format!(
            "Источник ответил HTTP {status}. Проверьте конечный URL и доступ. / Source returned HTTP {status}. Check the final URL and access."
        ));
    }
    response_bytes(response).await
}

pub(crate) async fn response_bytes(response: reqwest::Response) -> Result<Vec<u8>, String> {
    bounded_bytes(response, MAX_BYTES).await
}

pub(crate) async fn bounded_bytes(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, String> {
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(LARGE.into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| CONNECT)? {
        if chunk.len() > limit - bytes.len() {
            return Err(LARGE.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_public_https_sources_and_global_addresses() {
        assert!(public_url("https://example.org/jobs.xml").is_ok());
        for url in [
            "http://example.org",
            "file:///tmp/feed",
            "https://user:pass@example.org",
            "https://127.0.0.1:443",
        ] {
            assert!(public_url(url).is_err());
        }
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "100.64.0.1",
            "169.254.1.1",
            "224.0.0.1",
            "::1",
            "fd01::1",
            "::ffff:127.0.0.1",
            "2002:7f00:1::",
        ] {
            assert!(!public_ip(ip.parse().unwrap()), "{ip}");
        }
        assert!(public_ip("1.1.1.1".parse().unwrap()));
        assert!(public_ip("2606:4700::1111".parse().unwrap()));
    }
}
