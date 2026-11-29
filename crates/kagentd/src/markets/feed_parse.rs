//! RSS 2.0, RSS 1.0 and Atom 1.0 over the tolerant tokenizer (markets.md section 4). A feed is untrusted text: titles are cut, summaries
//! are plain text of at most 600 characters, an item without a title or without a way to name it is dropped.

use chrono::{DateTime, NaiveDateTime};
use reqwest::Url;

use super::xml::{decode_entities, tokens, Tok};

pub const MAX_ITEMS: usize = 200;
const TITLE_MAX: usize = 300;
const SUMMARY_MAX: usize = 600;
/// What one field collects at most (an item of megabytes is read as its start).
const FIELD_MAX: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedItem {
    pub title: String,
    pub link: String,
    pub summary: String,
    /// Unix seconds; none when the feed gave no date or an unreadable one.
    pub published: Option<i64>,
    /// What names the item: the guid or id, else the link, else the title.
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Feed {
    pub title: String,
    pub items: Vec<FeedItem>,
}

/// `<p>a</p> b` as `a b`: tags out, entities decoded once more (a description is often escaped HTML), spaces collapsed.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let decoded = decode_entities(&out);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}...", text[..end].trim_end()),
        None => text.to_string(),
    }
}

/// A date of a feed as unix seconds: RFC 3339, RFC 2822 (zone names and a missing seconds field tolerated) and a few plain forms.
pub fn parse_date(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.timestamp());
    }
    let mut t = s.to_string();
    for (from, to) in [(" UTC", " +0000"), (" UT", " +0000"), (" GMT", " +0000"), (" Z", " +0000")] {
        if let Some(head) = t.strip_suffix(from) {
            t = format!("{head}{to}");
            break;
        }
    }
    if let Ok(d) = DateTime::parse_from_rfc2822(&t) {
        return Some(d.timestamp());
    }
    for fmt in ["%a, %d %b %Y %H:%M %z", "%d %b %Y %H:%M:%S %z", "%d %b %Y %H:%M %z"] {
        if let Ok(d) = DateTime::parse_from_str(&t, fmt) {
            return Some(d.timestamp());
        }
    }
    for fmt in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S", "%a, %d %b %Y %H:%M:%S"] {
        if let Ok(d) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(d.and_utc().timestamp());
        }
    }
    None
}

#[derive(Default)]
struct Draft {
    title: String,
    link: String,
    atom_link: Option<String>,
    guid: String,
    summary: String,
    content: String,
    date: String,
}

fn push_capped(target: &mut String, text: &str) {
    if target.len() < FIELD_MAX {
        target.push_str(text);
    }
}

fn resolve(base: &Option<Url>, link: &str) -> String {
    let link = link.trim();
    if link.is_empty() {
        return String::new();
    }
    let joined = match base {
        Some(b) => b.join(link).ok(),
        None => Url::parse(link).ok(),
    };
    joined.filter(|u| matches!(u.scheme(), "http" | "https")).map(|u| u.to_string()).unwrap_or_default()
}

fn finish(d: Draft, base: &Option<Url>) -> Option<FeedItem> {
    let title = cut(&plain(&d.title), TITLE_MAX);
    if title.is_empty() {
        return None;
    }
    let link = resolve(base, if d.link.trim().is_empty() { d.atom_link.as_deref().unwrap_or("") } else { &d.link });
    let body = if d.summary.trim().is_empty() { &d.content } else { &d.summary };
    let summary = cut(&plain(body), SUMMARY_MAX);
    let guid = d.guid.trim().to_string();
    let key = [guid, link.clone(), title.clone()].into_iter().find(|k| !k.is_empty()).unwrap_or_default();
    Some(FeedItem { title, link, summary, published: parse_date(&d.date), key })
}

/// The items of a feed body. `feed_url` is where it was fetched from (relative links are resolved against it, or against `xml:base`).
pub fn parse(body: &str, feed_url: &str) -> Feed {
    let mut base = Url::parse(feed_url).ok();
    let mut feed = Feed::default();
    let mut draft: Option<Draft> = None;
    let mut field: Option<(String, usize)> = None;
    let mut channel_title = true;
    for tok in tokens(body) {
        match tok {
            Tok::Open { name, attrs, selfclose } => {
                if let Some(b) = attrs.iter().find(|(k, _)| k == "xml:base").and_then(|(_, v)| Url::parse(v).ok()) {
                    base = Some(b);
                }
                if name == "item" || name == "entry" {
                    if let Some(done) = draft.take().and_then(|d| finish(d, &base)) {
                        feed.items.push(done);
                    }
                    draft = Some(Draft::default());
                    field = None;
                    channel_title = false;
                    continue;
                }
                let Some(d) = draft.as_mut() else {
                    if name == "title" && channel_title && feed.title.is_empty() {
                        field = Some(("channel-title".into(), 0));
                    } else if let Some((_, depth)) = field.as_mut() {
                        if !selfclose {
                            *depth += 1;
                        }
                    }
                    continue;
                };
                if name == "link" && (attrs.iter().any(|(k, _)| k == "href")) {
                    let rel = attrs.iter().find(|(k, _)| k == "rel").map(|(_, v)| v.as_str()).unwrap_or("alternate");
                    if rel == "alternate" && d.atom_link.is_none() {
                        d.atom_link = attrs.iter().find(|(k, _)| k == "href").map(|(_, v)| v.clone());
                    }
                }
                match &mut field {
                    Some((_, depth)) => {
                        if !selfclose {
                            *depth += 1;
                        }
                    }
                    None if !selfclose => field = Some((name, 0)),
                    None => {}
                }
            }
            Tok::Close(name) => {
                if name == "item" || name == "entry" {
                    if let Some(done) = draft.take().and_then(|d| finish(d, &base)) {
                        feed.items.push(done);
                        if feed.items.len() >= MAX_ITEMS {
                            break;
                        }
                    }
                    field = None;
                } else if let Some((current, depth)) = field.as_mut() {
                    if *current == name || *depth == 0 {
                        field = None;
                    } else {
                        *depth -= 1;
                    }
                }
            }
            Tok::Text(text) => {
                let Some((name, _)) = &field else { continue };
                if name == "channel-title" {
                    feed.title.push_str(&text);
                    continue;
                }
                let Some(d) = draft.as_mut() else { continue };
                match name.as_str() {
                    "title" => push_capped(&mut d.title, &text),
                    "link" => push_capped(&mut d.link, &text),
                    "guid" | "id" => push_capped(&mut d.guid, &text),
                    "description" | "summary" => push_capped(&mut d.summary, &text),
                    "content:encoded" | "content" => push_capped(&mut d.content, &text),
                    "pubdate" | "published" | "dc:date" | "date" => push_capped(&mut d.date, &text),
                    "updated" if d.date.is_empty() => push_capped(&mut d.date, &text),
                    _ => {}
                }
            }
        }
    }
    if let Some(done) = draft.take().and_then(|d| finish(d, &base)) {
        if feed.items.len() < MAX_ITEMS {
            feed.items.push(done);
        }
    }
    feed.title = plain(&feed.title);
    feed
}

#[cfg(test)]
mod tests;
