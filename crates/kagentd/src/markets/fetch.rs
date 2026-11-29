//! Reading a feed politely (markets.md section 4): through the web transport and its egress guard, conditional requests, a size cap, redirects
//! by hand, at most one fetch per feed every 5 minutes and a backoff for a feed that fails.

use std::time::Duration;

use reqwest::Url;

use super::feed_parse::{parse, Feed};
use crate::web::{Request, Transport, MAX_BODY};

/// No feed is fetched more often than this (seconds).
pub const MIN_INTERVAL: i64 = 300;
/// A failing feed is left alone for 5, 10, 20, 40 ... minutes, at most this (seconds).
pub const MAX_BACKOFF: i64 = 2 * 3600;
const MAX_REDIRECTS: usize = 5;

/// What is kept of a feed between fetches.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FeedState {
    pub id: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub last_fetch: i64,
    pub last_ok: i64,
    pub failures: u32,
    pub next_try: i64,
    pub error: String,
    pub title: String,
    pub items: u32,
}

/// Whether a feed may be fetched at `now` (unix seconds).
pub fn due(state: &FeedState, now: i64) -> bool {
    now >= state.next_try && now - state.last_fetch >= MIN_INTERVAL
}

/// The state after a failure at `now`: the backoff doubles.
pub fn failed(mut state: FeedState, now: i64, why: &str) -> FeedState {
    state.failures += 1;
    state.last_fetch = now;
    let wait = (MIN_INTERVAL * 2i64.saturating_pow(state.failures.saturating_sub(1).min(10))).min(MAX_BACKOFF);
    state.next_try = now + wait;
    state.error = why.chars().take(200).collect();
    state
}

#[derive(Debug)]
pub enum Outcome {
    NotModified,
    Feed { feed: Feed, etag: Option<String>, last_modified: Option<String> },
}

pub struct Reader {
    pub transport: Transport,
}

impl Reader {
    /// One feed, with the validators of the last answer. `Err` says why in a few words.
    pub async fn fetch(&self, url: &str, etag: Option<&str>, last_modified: Option<&str>) -> Result<Outcome, String> {
        let total = Duration::from_secs(20);
        tokio::time::timeout(total, self.hops(url, etag, last_modified)).await.unwrap_or_else(|_| Err("the feed did not answer in time".into()))
    }

    async fn hops(&self, url: &str, etag: Option<&str>, last_modified: Option<&str>) -> Result<Outcome, String> {
        let mut current = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let mut request = Request::get(&current);
            if let Some(tag) = etag {
                request.headers.push(("if-none-match", tag.to_string()));
            }
            if let Some(when) = last_modified {
                request.headers.push(("if-modified-since", when.to_string()));
            }
            let answer = self.transport.send(request).await.map_err(|f| f.to_string())?;
            match answer.status {
                304 => return Ok(Outcome::NotModified),
                300..=399 => {
                    let location = answer.header("location").ok_or("a redirect without a target")?.to_string();
                    current = Url::parse(&current).and_then(|b| b.join(location.trim())).map_err(|_| "a redirect to something that is not an address")?.to_string();
                }
                200..=299 => {
                    let (new_etag, new_lm) = (answer.header("etag").map(str::to_string), answer.header("last-modified").map(str::to_string));
                    let body = answer.body(MAX_BODY).await.map_err(|f| f.to_string())?;
                    let text = String::from_utf8_lossy(&body);
                    let feed = parse(&text, &current);
                    if feed.items.is_empty() && !looks_like_feed(&text) {
                        return Err("the address answered, but it is not a feed".into());
                    }
                    return Ok(Outcome::Feed { feed, etag: new_etag, last_modified: new_lm });
                }
                code => return Err(format!("the feed answered {code}{}", crate::web::reason(code))),
            }
        }
        Err("too many redirects".into())
    }
}

/// An empty feed is still a feed when it says so.
fn looks_like_feed(text: &str) -> bool {
    let head: String = text.chars().take(2000).collect::<String>().to_lowercase();
    head.contains("<rss") || head.contains("<feed") || head.contains("<rdf:rdf")
}

#[cfg(test)]
mod tests;
