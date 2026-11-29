//! The body of `POST /api/capture` and its limits (extension.md section 6.1). Everything is checked here, before anything is made.

use axum::http::StatusCode;
use base64::Engine;
use serde::Deserialize;

use crate::server::{bad_request, HttpError};

pub const MAX_TEXT_BYTES: usize = 200 * 1024;
pub const MAX_BLOCKS: usize = 20;
pub const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_TITLE: usize = 200;
pub const MAX_NOTE: usize = 4000;
pub const MAX_URL: usize = 2000;
pub const MAX_CLIENT_ID: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Selection,
    Link,
    Image,
    Page,
    Blocks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    #[default]
    Ticket,
    TicketAndStart,
    Ask,
    Remember,
}

impl Action {
    pub fn word(self) -> &'static str {
        match self {
            Self::Ticket => "ticket",
            Self::TicketAndStart => "ticket_and_start",
            Self::Ask => "ask",
            Self::Remember => "remember",
        }
    }

    /// The two that start a turn: the text goes to the Brain.
    pub fn starts_a_turn(self) -> bool {
        matches!(self, Self::TicketAndStart | Self::Ask)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BlockIn {
    pub tag: String,
    pub text: String,
    #[serde(default)]
    pub markdown: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImageIn {
    pub data_base64: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptureIn {
    pub kind: Kind,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub selection: Option<String>,
    #[serde(default)]
    pub markdown: Option<String>,
    #[serde(default)]
    pub blocks: Vec<BlockIn>,
    #[serde(default)]
    pub fragment_url: Option<String>,
    #[serde(default)]
    pub link_url: Option<String>,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub image: Option<ImageIn>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub action: Action,
    #[serde(default)]
    pub seen_by: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
}

/// A capture that passed every limit, with its text cleaned and its addresses checked.
#[derive(Debug, Clone)]
pub struct Checked {
    pub kind: Kind,
    pub title: String,
    pub url: String,
    pub fragment_url: Option<String>,
    pub link_url: Option<String>,
    pub image_url: Option<String>,
    /// The selection as Markdown (or as text), without the blocks.
    pub text: String,
    pub blocks: Vec<(String, String)>,
    pub note: String,
    pub project: Option<String>,
    pub labels: Vec<String>,
    pub action: Action,
    pub seen_by: Option<String>,
    pub client_id: Option<String>,
    pub image: Option<Vec<u8>>,
}

/// Control characters (but newline and tab) and the invisible direction marks are dropped: the text is shown and quoted, never run.
pub fn clean(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| matches!(c, '\n' | '\t') || !(c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'))).collect()
}

fn too_large(msg: String) -> HttpError {
    HttpError(StatusCode::PAYLOAD_TOO_LARGE, "too_large", msg)
}

/// An `http` or `https` address with a host and no `user:password@`.
pub fn web_url(what: &str, raw: &str) -> Result<String, HttpError> {
    let raw = raw.trim();
    if raw.len() > MAX_URL {
        return Err(bad_request(format!("{what} has {} characters; at most {MAX_URL} are accepted", raw.len())));
    }
    let url = reqwest::Url::parse(raw).map_err(|_| bad_request(format!("{what} must be an http or https address")))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(str::is_empty) {
        return Err(bad_request(format!("{what} must be an http or https address with a host")));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(bad_request(format!("{what} must not hold a user name or a password")));
    }
    Ok(url.to_string())
}

fn optional_url(what: &str, raw: Option<&str>) -> Result<Option<String>, HttpError> {
    raw.map(str::trim).filter(|s| !s.is_empty()).map(|s| web_url(what, s)).transpose()
}

fn cut_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

impl CaptureIn {
    pub fn check(self) -> Result<Checked, HttpError> {
        let url = web_url("url", &self.url)?;
        let fragment_url = optional_url("fragmentUrl", self.fragment_url.as_deref())?;
        let link_url = optional_url("linkUrl", self.link_url.as_deref())?;
        let image_url = optional_url("imageUrl", self.image_url.as_deref())?;
        if self.blocks.len() > MAX_BLOCKS {
            return Err(bad_request(format!("{} blocks: at most {MAX_BLOCKS} are accepted; send fewer", self.blocks.len())));
        }
        let mut blocks = Vec::new();
        let mut size = self.title.len() + self.selection.as_deref().map_or(0, str::len) + self.markdown.as_deref().map_or(0, str::len) + self.note.as_deref().map_or(0, str::len);
        for b in &self.blocks {
            if b.tag.is_empty() || b.tag.len() > 16 || !b.tag.bytes().all(|c| c.is_ascii_alphanumeric()) {
                return Err(bad_request("a block's tag is 1 to 16 letters or digits"));
            }
            size += b.text.len() + b.markdown.as_deref().map_or(0, str::len);
            blocks.push((b.tag.to_ascii_lowercase(), clean(b.markdown.as_deref().filter(|m| !m.trim().is_empty()).unwrap_or(&b.text))));
        }
        if size > MAX_TEXT_BYTES {
            return Err(too_large(format!("the capture has {} KB of text; at most {} KB are accepted: select less", size / 1024, MAX_TEXT_BYTES / 1024)));
        }
        let note = clean(self.note.as_deref().unwrap_or("")).trim().to_string();
        if note.chars().count() > MAX_NOTE {
            return Err(bad_request(format!("the note has {} characters; at most {MAX_NOTE} are accepted", note.chars().count())));
        }
        if let Some(id) = self.client_id.as_deref() {
            if id.is_empty() || id.len() > MAX_CLIENT_ID || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') {
                return Err(bad_request("clientId is 1 to 64 letters, digits, - or _"));
            }
        }
        let image = match &self.image {
            None => None,
            Some(i) => {
                if !self.action.starts_a_turn() {
                    return Err(bad_request("an image goes with a conversation: choose Ask now or Start on it (a ticket keeps the image's address)"));
                }
                // The base64 text is checked before it is decoded: 4 characters make 3 bytes.
                if i.data_base64.len() > MAX_IMAGE_BYTES / 3 * 4 + 8 {
                    return Err(too_large(format!("the image is over {} MB: send a smaller one", MAX_IMAGE_BYTES / 1024 / 1024)));
                }
                let bytes = base64::engine::general_purpose::STANDARD.decode(i.data_base64.trim()).map_err(|_| bad_request("image.dataBase64 is not base64"))?;
                if bytes.len() > MAX_IMAGE_BYTES {
                    return Err(too_large(format!("the image is {} MB; at most {} MB are accepted", bytes.len() / 1024 / 1024, MAX_IMAGE_BYTES / 1024 / 1024)));
                }
                Some(bytes)
            }
        };
        if self.action == Action::Ask && note.is_empty() {
            return Err(bad_request("say what you want to know about it: Ask now needs a note"));
        }
        let text = clean(self.markdown.as_deref().filter(|m| !m.trim().is_empty()).or(self.selection.as_deref()).unwrap_or("")).trim().to_string();
        let mut title = clean(&self.title).replace('\n', " ").trim().to_string();
        if title.is_empty() {
            title = text.lines().next().or_else(|| blocks.first().and_then(|b| b.1.lines().next())).map(|l| cut_chars(l.trim(), 80)).unwrap_or_default();
        }
        if title.is_empty() {
            title = reqwest::Url::parse(&url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| "A page".into());
        }
        Ok(Checked {
            kind: self.kind,
            title: cut_chars(&title, MAX_TITLE),
            url,
            fragment_url,
            link_url,
            image_url,
            text,
            blocks,
            note,
            project: self.project.map(|p| p.trim().to_string()).filter(|p| !p.is_empty()),
            labels: self.labels,
            action: self.action,
            seen_by: self.seen_by.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            client_id: self.client_id,
            image,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn input(v: serde_json::Value) -> Result<Checked, HttpError> {
        serde_json::from_value::<CaptureIn>(v).map_err(|e| bad_request(e.to_string()))?.check()
    }
    fn base() -> serde_json::Value {
        json!({"kind": "selection", "title": "A page", "url": "https://example.com/a?b=1#c", "selection": "text"})
    }

    #[test]
    fn a_plain_capture_passes_with_a_ticket_as_the_action() {
        let c = input(base()).unwrap();
        assert_eq!((c.action, c.title.as_str(), c.text.as_str()), (Action::Ticket, "A page", "text"));
        assert_eq!(c.url, "https://example.com/a?b=1#c");
    }

    #[test]
    fn only_http_and_https_addresses_without_credentials_pass() {
        for bad in ["javascript:alert(1)", "file:///etc/passwd", "ftp://example.com/", "https://user:pw@example.com/", "https://user@example.com/", "data:text/html,x", "chrome://settings", "example.com", "", "https://"] {
            let mut v = base();
            v["url"] = json!(bad);
            assert!(input(v).is_err(), "{bad}");
        }
        let mut v = base();
        v["url"] = json!(format!("https://example.com/{}", "a".repeat(2000)));
        assert!(input(v).is_err(), "too long");
        let mut v = base();
        v["fragmentUrl"] = json!("javascript:1");
        assert!(input(v).is_err());
    }

    #[test]
    fn the_limits_of_text_blocks_image_and_note() {
        let mut v = base();
        v["selection"] = json!("x".repeat(MAX_TEXT_BYTES + 1));
        assert_eq!(input(v).unwrap_err().0, StatusCode::PAYLOAD_TOO_LARGE);
        let mut v = base();
        v["selection"] = json!("x".repeat(MAX_TEXT_BYTES - 100));
        assert!(input(v).is_ok(), "just under 200 KB");
        let mut v = base();
        v["blocks"] = json!((0..21).map(|_| json!({"tag": "p", "text": "t"})).collect::<Vec<_>>());
        assert!(input(v).is_err(), "21 blocks");
        let mut v = base();
        v["blocks"] = json!((0..20).map(|_| json!({"tag": "p", "text": "t"})).collect::<Vec<_>>());
        assert_eq!(input(v).unwrap().blocks.len(), 20);
        let mut v = base();
        v["blocks"] = json!([{"tag": "<script>", "text": "t"}]);
        assert!(input(v).is_err(), "a tag is letters");
        let mut v = base();
        v["note"] = json!("n".repeat(MAX_NOTE + 1));
        assert!(input(v).is_err());
        let b64 = base64::engine::general_purpose::STANDARD;
        let mut v = base();
        v["action"] = json!("ask");
        v["note"] = json!("what is this?");
        v["image"] = json!({"dataBase64": b64.encode(vec![0u8; MAX_IMAGE_BYTES + 1])});
        assert_eq!(input(v).unwrap_err().0, StatusCode::PAYLOAD_TOO_LARGE, "9 MB");
        let mut v = base();
        v["action"] = json!("ask");
        v["note"] = json!("what is this?");
        v["image"] = json!({"dataBase64": b64.encode(vec![0u8; MAX_IMAGE_BYTES])});
        assert_eq!(input(v).unwrap().image.unwrap().len(), MAX_IMAGE_BYTES, "exactly 8 MB");
        let mut v = base();
        v["image"] = json!({"dataBase64": "AAAA"});
        assert!(input(v).is_err(), "an image has no home in a ticket");
    }

    #[test]
    fn ask_needs_a_note_and_unknown_fields_and_actions_are_refused() {
        let mut v = base();
        v["action"] = json!("ask");
        assert!(input(v.clone()).is_err());
        v["note"] = json!("  is it true?  ");
        assert_eq!(input(v).unwrap().note, "is it true?");
        let mut v = base();
        v["extra"] = json!(1);
        assert!(input(v).is_err(), "deny_unknown_fields");
        let mut v = base();
        v["action"] = json!("delete_everything");
        assert!(input(v).is_err());
        let mut v = base();
        v["clientId"] = json!("a b");
        assert!(input(v).is_err());
    }

    #[test]
    fn the_title_is_cut_and_never_empty_and_control_characters_go() {
        let mut v = base();
        v["title"] = json!("t".repeat(500));
        assert_eq!(input(v).unwrap().title.chars().count(), 200);
        let mut v = base();
        v["title"] = json!("  ");
        v["selection"] = json!("First line\nsecond");
        assert_eq!(input(v).unwrap().title, "First line");
        let mut v = base();
        v["title"] = json!(" ");
        v["selection"] = json!("");
        assert_eq!(input(v).unwrap().title, "example.com");
        let mut v = base();
        v["selection"] = json!("a\u{0}b\u{202e}c\r\nd\te");
        assert_eq!(input(v).unwrap().text, "abc\nd\te");
    }
}
