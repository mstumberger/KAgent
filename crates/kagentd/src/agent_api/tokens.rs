//! The agent tokens (agent-integration.md section 2). A token is `at_` and 32 random bytes in hex; the file keeps only its SHA-256, so
//! reading the file gives nothing to send. Shown once, when it is made.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};

use crate::capture::keys::hash_of;
use crate::server::token_eq;

pub const MAX_TOKENS: usize = 10;
pub const MAX_NAME: usize = 40;
pub const MAX_DAYS: u32 = 365;
/// `lastUsedAt` is written at most this often per token.
const USE_WRITE: Duration = Duration::from_secs(60);

/// What a token may do instead of the default of `settings.agents.allow`: a list that is set replaces the default list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct TokenAllow {
    pub read: Option<Vec<String>>,
    pub propose: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    id: String,
    name: String,
    /// SHA-256 of the token, hex.
    hash: String,
    created_at: DateTime<Utc>,
    #[serde(default)]
    expires_at: Option<DateTime<Utc>>,
    #[serde(default)]
    last_used_at: Option<DateTime<Utc>>,
    #[serde(default)]
    allow: TokenAllow,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    tokens: Vec<Record>,
}

/// A token as the window lists it and as a request carries it: never the hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenView {
    pub id: String,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub allow: TokenAllow,
    /// The research run a run token belongs to (agent-integration.md section 2.1); `None` for a token the owner made.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
}

impl From<&Record> for TokenView {
    fn from(r: &Record) -> Self {
        Self { id: r.id.clone(), name: r.name.clone(), created_at: r.created_at, expires_at: r.expires_at, last_used_at: r.last_used_at, allow: r.allow.clone(), run: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    BadName(&'static str),
    BadExpiry,
    /// A token of that name exists.
    Taken,
    /// `MAX_TOKENS` tokens exist.
    Full,
    Failed(String),
}

#[derive(Default)]
struct Inner {
    records: Vec<Record>,
    last_write: HashMap<String, SystemTime>,
}

pub struct Tokens {
    path: PathBuf,
    inner: Mutex<Inner>,
    /// The tokens of research runs, in memory only (`run_tokens.rs`): not in the file, not in `list`, not counted in `MAX_TOKENS`.
    pub runs: super::run_tokens::RunTokens,
}

fn random_hex(n: usize) -> String {
    let mut bytes = vec![0u8; n];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Tokens {
    /// The tokens of `path`. A file that cannot be read is moved aside (`.damaged`) and the list starts empty: a token that cannot be
    /// read cannot be used, and nothing is overwritten.
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let records = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<File>(&text) {
                Ok(f) => f.tokens,
                Err(e) => {
                    tracing::warn!("agent tokens: {} is damaged ({e}); moved to .damaged", path.display());
                    let _ = std::fs::rename(&path, path.with_extension("damaged"));
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        Self { path, inner: Mutex::new(Inner { records, ..Default::default() }), runs: Default::default() }
    }

    fn save(&self, records: &[Record]) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&File { tokens: records.to_vec() }).map_err(|e| e.to_string())?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        kagent_core::atomic::write_with(&self.path, &bytes, kagent_core::atomic::Options::PRIVATE).map_err(|e| e.to_string())
    }

    pub fn list(&self) -> Vec<TokenView> {
        self.inner.lock().unwrap().records.iter().map(TokenView::from).collect()
    }

    pub fn get(&self, id: &str) -> Option<TokenView> {
        self.inner.lock().unwrap().records.iter().find(|r| r.id == id).map(TokenView::from)
    }

    /// A new token: `(the token, its view)`. The token is in no other place than this answer.
    pub fn create(&self, name: &str, days: Option<u32>, allow: TokenAllow, now: SystemTime) -> Result<(String, TokenView), TokenError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(TokenError::BadName("a token needs a name"));
        }
        if name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
            return Err(TokenError::BadName("a name is at most 40 characters, without control characters"));
        }
        if days.is_some_and(|d| d == 0 || d > MAX_DAYS) {
            return Err(TokenError::BadExpiry);
        }
        let mut inner = self.inner.lock().unwrap();
        if inner.records.len() >= MAX_TOKENS {
            return Err(TokenError::Full);
        }
        if inner.records.iter().any(|r| r.name.eq_ignore_ascii_case(name)) {
            return Err(TokenError::Taken);
        }
        let token = format!("at_{}", random_hex(32));
        let created = DateTime::<Utc>::from(now);
        let record = Record {
            id: format!("a_{}", random_hex(4)),
            name: name.to_string(),
            hash: hash_of(&token),
            created_at: created,
            expires_at: days.map(|d| created + chrono::Duration::days(i64::from(d))),
            last_used_at: None,
            allow,
        };
        let view = TokenView::from(&record);
        let mut next = inner.records.clone();
        next.push(record);
        self.save(&next).map_err(TokenError::Failed)?;
        inner.records = next;
        Ok((token, view))
    }

    /// The token a bearer value is, or `None` (unknown, revoked or expired): one the owner made, else the token of a live research run.
    pub fn authenticate(&self, presented: &str, now: SystemTime) -> Option<TokenView> {
        self.authenticate_file(presented, now).or_else(|| self.runs.authenticate(presented))
    }

    /// A token of the file. Every hash is compared, in constant time each.
    fn authenticate_file(&self, presented: &str, now: SystemTime) -> Option<TokenView> {
        let hash = hash_of(presented);
        let mut inner = self.inner.lock().unwrap();
        let mut found = None;
        for (i, r) in inner.records.iter().enumerate() {
            if token_eq(&r.hash, &hash) {
                found = Some(i);
            }
        }
        let i = found?;
        if inner.records[i].expires_at.is_some_and(|at| at <= DateTime::<Utc>::from(now)) {
            return None;
        }
        let id = inner.records[i].id.clone();
        let due = inner.last_write.get(&id).is_none_or(|at| now.duration_since(*at).unwrap_or_default() >= USE_WRITE);
        if due {
            inner.records[i].last_used_at = Some(DateTime::<Utc>::from(now));
            let records = inner.records.clone();
            if let Err(e) = self.save(&records) {
                tracing::warn!("agent tokens: {e}");
            }
            inner.last_write.insert(id, now);
        }
        Some(TokenView::from(&inner.records[i]))
    }

    pub fn set_allow(&self, id: &str, allow: TokenAllow) -> Result<bool, String> {
        let mut inner = self.inner.lock().unwrap();
        let mut next = inner.records.clone();
        let Some(r) = next.iter_mut().find(|r| r.id == id) else { return Ok(false) };
        r.allow = allow;
        self.save(&next)?;
        inner.records = next;
        Ok(true)
    }

    pub fn revoke(&self, id: &str) -> Result<bool, String> {
        let mut inner = self.inner.lock().unwrap();
        let next: Vec<Record> = inner.records.iter().filter(|r| r.id != id).cloned().collect();
        if next.len() == inner.records.len() {
            return Ok(false);
        }
        self.save(&next)?;
        inner.records = next;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens() -> (Tokens, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (Tokens::load(dir.path().join("agent-tokens.json")), dir)
    }

    #[test]
    fn a_token_is_kept_hashed_listed_used_and_revoked() {
        let (t, d) = tokens();
        let now = SystemTime::now();
        let (token, view) = t.create("claude-code", None, TokenAllow::default(), now).unwrap();
        assert!(token.starts_with("at_") && token.len() == 67, "{token}");
        let path = d.path().join("agent-tokens.json");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains(&token) && text.contains(&hash_of(&token)), "the file holds the hash only");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(t.authenticate("at_wrong", now).is_none() && t.authenticate("", now).is_none());
        assert_eq!(t.authenticate(&token, now).unwrap().id, view.id);
        assert!(t.list()[0].last_used_at.is_some());
        assert!(Tokens::load(&path).authenticate(&token, now).is_some(), "a restart keeps the tokens");
        assert!(t.revoke(&view.id).unwrap() && !t.revoke(&view.id).unwrap());
        assert!(t.authenticate(&token, now).is_none() && t.list().is_empty());
        assert!(Tokens::load(&path).list().is_empty());
    }

    #[test]
    fn a_token_expires_and_names_are_checked() {
        let (t, _d) = tokens();
        let now = SystemTime::now();
        let (token, view) = t.create("  codex ", Some(2), TokenAllow::default(), now).unwrap();
        assert_eq!(view.name, "codex");
        assert!(view.expires_at.is_some());
        assert!(t.authenticate(&token, now + Duration::from_secs(86_400)).is_some());
        assert!(t.authenticate(&token, now + Duration::from_secs(2 * 86_400 + 1)).is_none(), "expired");
        assert_eq!(t.create("CODEX", None, TokenAllow::default(), now).unwrap_err(), TokenError::Taken);
        assert!(matches!(t.create(" ", None, TokenAllow::default(), now), Err(TokenError::BadName(_))));
        assert!(matches!(t.create(&"x".repeat(41), None, TokenAllow::default(), now), Err(TokenError::BadName(_))));
        assert!(matches!(t.create("a\nb", None, TokenAllow::default(), now), Err(TokenError::BadName(_))));
        assert_eq!(t.create("z", Some(0), TokenAllow::default(), now).unwrap_err(), TokenError::BadExpiry);
        assert_eq!(t.create("z", Some(366), TokenAllow::default(), now).unwrap_err(), TokenError::BadExpiry);
    }

    #[test]
    fn ten_tokens_at_most_a_damaged_file_is_set_aside_and_allow_changes() {
        let (t, d) = tokens();
        let now = SystemTime::now();
        let mut first = String::new();
        for i in 0..MAX_TOKENS {
            let (_, v) = t.create(&format!("a{i}"), None, TokenAllow::default(), now).unwrap();
            if i == 0 {
                first = v.id;
            }
        }
        assert_eq!(t.create("one more", None, TokenAllow::default(), now).unwrap_err(), TokenError::Full);
        assert!(t.set_allow(&first, TokenAllow { read: Some(vec!["system".into()]), propose: None }).unwrap());
        assert_eq!(t.get(&first).unwrap().allow.read, Some(vec!["system".to_string()]));
        assert!(!t.set_allow("a_nothing", TokenAllow::default()).unwrap());
        let path = d.path().join("agent-tokens.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(Tokens::load(&path).list().is_empty());
        assert!(path.with_extension("damaged").exists());
    }
}
