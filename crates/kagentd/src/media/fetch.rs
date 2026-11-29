//! A picture an image provider answers as a URL (media.md section 3): fetched through the web guard (no loopback, no private address,
//! no redirect that leads there) with a cap of 8 MB and 20 s. A LOCAL provider is the one exception: a URL on the provider's own
//! host and port is fetched directly, since a local server serves its files from where it listens; any other host still goes
//! through the guard.

use std::time::Duration;

use crate::web::transport::{Request, Transport};

/// The most one fetched picture may have.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);

/// The scheme, host and port of an address, or `None`.
fn origin(raw: &str) -> Option<(String, String, u16)> {
    let url = reqwest::Url::parse(raw.trim()).ok()?;
    Some((url.scheme().to_string(), url.host_str()?.to_ascii_lowercase(), url.port_or_known_default()?))
}

/// Whether `url` is on the host of `provider_base`.
pub fn same_origin(url: &str, provider_base: &str) -> bool {
    origin(url).is_some_and(|a| origin(provider_base) == Some(a))
}

/// The bytes at `url`, or why not (a sentence for the model).
pub async fn fetch_picture(transport: &Transport, http: &reqwest::Client, url: &str, local_base: Option<&str>) -> Result<Vec<u8>, String> {
    if let Some(base) = local_base.filter(|b| same_origin(url, b)) {
        return fetch_direct(http, url, base).await;
    }
    let mut t = transport.clone();
    t.timeout = TIMEOUT;
    let answer = t.send(Request::get(url)).await.map_err(|f| f.to_string())?;
    if !(200..300).contains(&answer.status) {
        return Err(format!("the picture's address answered {}", answer.status));
    }
    answer.body(MAX_BYTES).await.map_err(|f| f.to_string())
}

async fn fetch_direct(http: &reqwest::Client, url: &str, _base: &str) -> Result<Vec<u8>, String> {
    let mut response = http.get(url).timeout(TIMEOUT).send().await.map_err(|e| format!("could not fetch the picture: {}", e.without_url()))?;
    if !response.status().is_success() {
        return Err(format!("the picture's address answered {}", response.status().as_u16()));
    }
    let mut out = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| format!("the picture was cut: {}", e.without_url()))? {
        if out.len() + chunk.len() > MAX_BYTES {
            return Err(format!("the picture is larger than {} MB", MAX_BYTES / 1024 / 1024));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}
