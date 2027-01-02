//! Provider API keys in the desktop keyring (Secret Service: KWallet on Plasma, GNOME
//! Keyring elsewhere). Keys are loaded into memory at startup; `providers.json` keeps
//! only `apiKeyRef: "secret-service"`. Without a keyring the 0600 file stays the store.
//! The Telegram bot token is kept the same way (`TokenStore`, bots.md section 1).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use secret_service::{EncryptionType, SecretService};
use tokio::sync::mpsc;

use kagent_providers::{ProviderStore, SecretSink};

pub mod all;

const APP: &str = "kagent";
const KIND: &str = "provider";
/// The Telegram bot token is a kind of its own, apart from the provider keys.
const TELEGRAM_KIND: &str = "telegram";
const TELEGRAM_ID: &str = "bot";
const TELEGRAM_SECRET: &str = "telegram.secret";

enum Cmd {
    Put(String, String),
    Delete(String),
}

/// Non-blocking sink: forwards to a task that owns the D-Bus connection.
struct KeyringSink(mpsc::UnboundedSender<Cmd>);

impl SecretSink for KeyringSink {
    fn put(&self, id: &str, key: &str) {
        let _ = self.0.send(Cmd::Put(id.into(), key.into()));
    }
    fn delete(&self, id: &str) {
        let _ = self.0.send(Cmd::Delete(id.into()));
    }
}

fn attrs(id: &str) -> HashMap<&str, &str> {
    HashMap::from([("app", APP), ("kind", KIND), ("id", id)])
}

async fn put<'a>(ss: &SecretService<'_>, label: &str, attrs: HashMap<&'a str, &'a str>, key: &str) -> anyhow::Result<()> {
    let col = ss.get_default_collection().await?;
    col.unlock().await?;
    col.create_item(label, attrs, key.as_bytes(), true, "text/plain").await?;
    Ok(())
}

async fn delete<'a>(ss: &SecretService<'_>, attrs: HashMap<&'a str, &'a str>) -> anyhow::Result<()> {
    let col = ss.get_default_collection().await?;
    for item in col.search_items(attrs).await? {
        item.delete().await?;
    }
    Ok(())
}

async fn get<'a>(ss: &SecretService<'_>, attrs: HashMap<&'a str, &'a str>) -> anyhow::Result<Option<String>> {
    let col = ss.get_default_collection().await?;
    col.unlock().await?;
    match col.search_items(attrs).await?.first() {
        Some(item) => Ok(Some(String::from_utf8(item.get_secret().await?)?)),
        None => Ok(None),
    }
}

/// Connect, load keys of providers marked `secret-service`, install the sink and migrate
/// plain keys (the save moves them). Returns false when no keyring is available.
pub async fn attach(store: Arc<ProviderStore>) -> bool {
    // The keyring is shared by every KAgent on this login. A separate KAGENT_HOME (tests,
    // a second instance) must never read or overwrite the real keys: once a test daemon
    // stored its fake Gemini key over the owner's. Opt in with KAGENT_KEYRING=1.
    if std::env::var_os("KAGENT_HOME").is_some() && std::env::var_os("KAGENT_KEYRING").is_none() {
        tracing::info!("KAGENT_HOME is set: provider keys stay in this home's providers.json, the desktop keyring is not used");
        return false;
    }
    let ss = match tokio::time::timeout(std::time::Duration::from_secs(5), SecretService::connect(EncryptionType::Dh)).await {
        Ok(Ok(ss)) => ss,
        Ok(Err(e)) => {
            tracing::warn!("no Secret Service ({e}); provider keys stay in providers.json (0600)");
            return false;
        }
        Err(_) => {
            tracing::warn!("Secret Service did not answer; provider keys stay in providers.json (0600)");
            return false;
        }
    };
    let file = store.providers();
    for (id, p) in &file.providers {
        if p.api_key_ref.as_deref() == Some(kagent_providers::store::SECRET_SERVICE) && p.api_key.is_empty() {
            match get(&ss, attrs(id)).await {
                Ok(Some(k)) => store.restore_key(id, k),
                Ok(None) => tracing::warn!(provider = id.as_str(), "key missing from keyring; re-enter it in Providers"),
                Err(e) => tracing::warn!(provider = id.as_str(), "keyring read failed: {e}"),
            }
        }
    }
    for (provider, list) in &file.credentials {
        for c in list.iter().filter(|c| c.api_key_ref.as_deref() == Some(kagent_providers::store::SECRET_SERVICE) && c.api_key.is_empty()) {
            let id = format!("{provider}#{}", c.name);
            match get(&ss, attrs(&id)).await {
                Ok(Some(k)) => store.restore_credential_key(provider, &c.name, k),
                Ok(None) => tracing::warn!(provider = provider.as_str(), credential = c.name.as_str(), "key missing from keyring; add the credential again"),
                Err(e) => tracing::warn!(provider = provider.as_str(), credential = c.name.as_str(), "keyring read failed: {e}"),
            }
        }
    }
    drop(ss);

    let (tx, mut rx) = mpsc::unbounded_channel::<Cmd>();
    tokio::spawn(async move {
        while let Some(cmd) = rx.recv().await {
            let res = match SecretService::connect(EncryptionType::Dh).await {
                Ok(ss) => match &cmd {
                    Cmd::Put(id, key) => put(&ss, &format!("KAgent provider {id}"), attrs(id), key).await,
                    Cmd::Delete(id) => delete(&ss, attrs(id)).await,
                },
                Err(e) => Err(e.into()),
            };
            if let Err(e) = res {
                tracing::warn!("keyring write failed: {e:#}");
            }
        }
    });
    store.set_secret_sink(Arc::new(KeyringSink(tx)));
    // Migrate plain keys now (save moves them into the keyring).
    let needs_migration = file.providers.values().any(|p| !p.api_key.is_empty() && p.api_key_ref.is_none()) || file.credentials.values().flatten().any(|c| !c.api_key.is_empty() && c.api_key_ref.is_none());
    if needs_migration {
        match store.save() {
            Ok(()) => tracing::info!("moved provider API keys into the Secret Service"),
            Err(e) => tracing::warn!("key migration save failed: {e:#}"),
        }
    }
    true
}

/// A shorter "key" is a word a local server is given, no secret (`none`, `1234`).
const SHORTEST_KEY: usize = 8;

/// The daemon's redactor (token-guard.md section 3): its API token, the credential files, the provider keys in memory and each secret that
/// passed through a `TokenStore`.
pub fn redactor(token: impl AsRef<str>, providers: Arc<ProviderStore>) -> kagent_core::tool::Redactor {
    use kagent_core::redact::{Masker, Secret, API_TOKEN};
    let token = Secret { label: API_TOKEN.into(), value: token.as_ref().to_string() };
    let masker = Masker::new(move || {
        let file = providers.providers();
        let keys = file.providers.iter().map(|(id, p)| (id, &p.api_key)).chain(file.credentials.iter().flat_map(|(id, list)| list.iter().map(move |c| (id, &c.api_key))));
        std::iter::once(token.clone()).chain(keys.filter(|(_, k)| k.trim().len() >= SHORTEST_KEY).map(|(id, k)| Secret { label: format!("the key of {id}"), value: k.clone() })).collect()
    });
    Arc::new(move |text: &str| masker.mask(text))
}

/// Where one secret lives in the keyring and in the fallback file: the Telegram bot
/// token, the calendar's OAuth record and the Maps key are three of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    /// `kind` and `id` of the Secret Service item (`app=kagent`).
    pub kind: &'static str,
    pub id: &'static str,
    /// The label the keyring shows.
    pub label: &'static str,
    /// The 0600 file under `<config>` that holds it without a keyring.
    pub file: &'static str,
}

pub const TELEGRAM: Slot = Slot { kind: TELEGRAM_KIND, id: TELEGRAM_ID, label: "KAgent Telegram bot", file: TELEGRAM_SECRET };
/// The Google Maps key of the places lookup (calendar.md section 2).
pub const MAPS: Slot = Slot { kind: "maps", id: "places", label: "KAgent Google Maps key", file: "maps.secret" };
/// The stock price source's data key (markets.md section 5): read-only market data, never a key that can trade.
pub const MARKET_DATA: Slot = Slot { kind: "market-data", id: "alphavantage", label: "KAgent market data key (Alpha Vantage)", file: "market-data.secret" };
/// The token the owner pastes for gated Hugging Face repositories (local-models.md section 10).
pub const HF_TOKEN: Slot = Slot { kind: "hub", id: "huggingface", label: "KAgent Hugging Face token", file: "hf.secret" };
/// The calendar's OAuth record (calendar.md section 1): client secret and refresh token, one JSON text.
pub const CALENDAR: Slot = Slot { kind: "calendar", id: "oauth", label: "KAgent Google Calendar", file: "calendar.json" };

/// The sign-in records of MCP servers at an address (mcp-client.md section 9.8): one JSON text for every server.
pub const MCP_OAUTH: Slot = Slot { kind: "mcp-oauth", id: "tokens", label: "KAgent MCP sign-in", file: "mcp-oauth.secret" };

/// The Jira API token or personal access token of the time tracker (time-tracker.md section 12.3), kept with the origin it was entered for.
pub const JIRA: Slot = Slot { kind: "jira", id: "time-tracker", label: "KAgent Jira", file: "jira.secret" };

/// The long-lived access token of Home Assistant (home-assistant.md section 3), kept with the origin it was entered for.
pub const HOME_ASSISTANT: Slot = Slot { kind: "home-assistant", id: "token", label: "KAgent Home Assistant", file: "home-assistant.secret" };

/// Where a secret is kept (bots.md section 1, calendar.md section 1, config.md section 11).
pub enum TokenStore {
    /// The Secret Service, as `app=kagent, kind=<kind>, id=<id>`; the slot's file when none answers.
    Keyring(Slot),
    /// The same for a secret whose `id` is only known while the daemon runs (one per mailbox watch, mail-watch.md section 2): the item
    /// `app=kagent, kind=<kind>, id=<id>`; `file` when no Secret Service answers.
    KeyringOf { kind: &'static str, label: &'static str, id: String, file: PathBuf },
    /// A file (0600).
    File(PathBuf),
    /// No token, ever: a client that must never send one (the local speech files). Reads nothing, stores nothing.
    None,
}

impl TokenStore {
    /// The store of this daemon: the file under `KAGENT_HOME` (unless `KAGENT_KEYRING`
    /// is set, the rule of `attach`), else the keyring.
    pub fn telegram(config_dir: &Path) -> Self {
        Self::slot(config_dir, TELEGRAM)
    }

    /// The store of a slot, by the same rule.
    pub fn slot(config_dir: &Path, slot: Slot) -> Self {
        if std::env::var_os("KAGENT_HOME").is_some() && std::env::var_os("KAGENT_KEYRING").is_none() {
            Self::File(config_dir.join(slot.file))
        } else {
            Self::Keyring(slot)
        }
    }

    /// The store of a secret with an id of its own, by the same rule. `file`: its name under `config_dir`.
    pub fn named(config_dir: &Path, kind: &'static str, label: &'static str, id: &str, file: &str) -> Self {
        let file = config_dir.join(file);
        if std::env::var_os("KAGENT_HOME").is_some() && std::env::var_os("KAGENT_KEYRING").is_none() {
            Self::File(file)
        } else {
            Self::KeyringOf { kind, label, id: id.to_string(), file }
        }
    }

    /// The keyring item of this store and its fallback file; none: it is no keyring store.
    fn item(&self) -> Option<Item<'_>> {
        match self {
            Self::Keyring(slot) => Some(Item { kind: slot.kind, id: slot.id, label: slot.label, file: secret_file(slot) }),
            Self::KeyringOf { kind, label, id, file } => Some(Item { kind, id, label, file: file.clone() }),
            Self::File(_) | Self::None => None,
        }
    }

    /// The token, or `None` when none is stored. A keyring that does not answer is not
    /// fatal: the file is read, where a write of such a moment left the token.
    pub async fn get(&self) -> anyhow::Result<Option<String>> {
        let kept = self.read().await?;
        if let Some(value) = &kept {
            self.note(value);
        }
        Ok(kept)
    }

    /// A secret that passes here is known to the redactor from now on (token-guard.md section 3).
    fn note(&self, value: &str) {
        kagent_core::redact::note(self.item().map_or("a key that KAgent keeps", |i| i.label), value);
    }

    async fn read(&self) -> anyhow::Result<Option<String>> {
        match self {
            Self::None => Ok(None),
            Self::File(path) => Ok(read_secret(path)),
            Self::Keyring(_) | Self::KeyringOf { .. } => {
                let Some(item) = self.item() else { return Ok(None) };
                match connect().await {
                    Some(ss) => Ok(get(&ss, item.attrs()).await?.or_else(|| read_secret(&item.file))),
                    None => {
                        tracing::warn!("no Secret Service for the {} secret; {} is read instead", item.kind, item.file.display());
                        Ok(read_secret(&item.file))
                    }
                }
            }
        }
    }

    /// Keep the token.
    pub async fn set(&self, token: &str) -> anyhow::Result<()> {
        self.note(token);
        match self {
            Self::None => anyhow::bail!("this client never keeps a token"),
            Self::File(path) => write_secret(path, token),
            Self::Keyring(_) | Self::KeyringOf { .. } => {
                let Some(item) = self.item() else { anyhow::bail!("this store has no keyring item") };
                match connect().await {
                    Some(ss) => {
                        delete(&ss, item.attrs()).await?;
                        put(&ss, item.label, item.attrs(), token).await
                    }
                    None => {
                        tracing::warn!("no Secret Service for the {} secret; it is kept in {} (0600) instead", item.kind, item.file.display());
                        write_secret(&item.file, token)
                    }
                }
            }
        }
    }

    /// Forget the token; forgetting none is not an error. The fallback file goes too.
    pub async fn clear(&self) -> anyhow::Result<()> {
        self.clear_in(Self::keyring, false).await
    }

    /// As `clear`, but a keyring that does not answer is an error and nothing is removed: the secret may still be in it, so whoever
    /// deletes what the secret belongs to is told (a mailbox watch, mail-watch.md section 2 rule 9).
    pub async fn clear_surely(&self) -> anyhow::Result<()> {
        self.clear_in(Self::keyring, true).await
    }

    async fn keyring() -> Option<SecretService<'static>> {
        connect().await
    }

    /// `clear` with the keyring `reach` gives; a test gives none.
    async fn clear_in<F: std::future::Future<Output = Option<SecretService<'static>>>>(&self, reach: fn() -> F, surely: bool) -> anyhow::Result<()> {
        let item = match self {
            Self::None => return Ok(()),
            Self::File(path) => return remove_secret(path),
            Self::Keyring(_) | Self::KeyringOf { .. } => self.item(),
        };
        let Some(item) = item else { return Ok(()) };
        match reach().await {
            Some(ss) => delete(&ss, item.attrs()).await?,
            None if surely => anyhow::bail!("the keyring does not answer: the {} secret may still be in it", item.kind),
            None => tracing::warn!("no Secret Service: the {} secret may still be in the keyring", item.kind),
        }
        remove_secret(&item.file)
    }
}

/// One item of the Secret Service and the file that stands in for it.
struct Item<'a> {
    kind: &'a str,
    id: &'a str,
    label: &'a str,
    file: PathBuf,
}

impl Item<'_> {
    fn attrs(&self) -> HashMap<&str, &str> {
        HashMap::from([("app", APP), ("kind", self.kind), ("id", self.id)])
    }
}

/// The file a daemon without a keyring falls back to.
fn secret_file(slot: &Slot) -> PathBuf {
    crate::paths::Paths::resolve().config.join(slot.file)
}

fn read_secret(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// A file of 0600, private from its creation: a token is never readable by others, even
/// for the moment between its creation and a `chmod`.
fn write_secret(path: &Path, token: &str) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    kagent_core::atomic::write_with(path, token.as_bytes(), kagent_core::atomic::Options::PRIVATE)?;
    Ok(())
}

fn remove_secret(path: &Path) -> anyhow::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// The Secret Service, or `None` when none answers within 5 s.
async fn connect() -> Option<SecretService<'static>> {
    tokio::time::timeout(std::time::Duration::from_secs(5), SecretService::connect(EncryptionType::Dh)).await.ok()?.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// token-guard.md section 3: the token, a provider's key and a secret that passed through a store, whole and in part.
    #[tokio::test]
    async fn the_redactor_knows_the_token_the_provider_keys_and_the_stored_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let made = |a: &str| [a, "-made", "-up-", "for", "-this-test"].concat();
        let file = dir.path().join("providers.json");
        std::fs::write(&file, serde_json::json!({"providers": {"acme": {"id": "acme", "name": "Acme", "api": {"type": "openai-chat-completions", "baseUrl": "http://127.0.0.1:7992"}, "apiKey": made("provider")}}}).to_string()).unwrap();
        let store = Arc::new(ProviderStore::load(file, ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
        assert_eq!(store.provider("acme").unwrap().api_key, made("provider"), "the fixture holds a key");
        let mask = redactor(made("token"), store);
        TokenStore::File(dir.path().join("x.secret")).set(&made("stored")).await.unwrap();
        assert_eq!(mask(&format!("a {} b", made("token"))), "a <redacted: KAgent API token> b");
        assert_eq!(mask(&made("provider")), "<redacted: the key of acme>");
        assert!(mask(&made("stored")).starts_with("<redacted: "));
        assert!(mask(&made("token")[3..14]).contains("<redacted: "), "a part of it");
        assert_eq!(mask("nothing of ours"), "nothing of ours");
        // What a local server is given for a key is a plain word, not a secret.
        for word in ["none", "ollama", "local", "1234567"] {
            let file = dir.path().join(format!("{word}.json"));
            std::fs::write(&file, serde_json::json!({"providers": {"acme": {"id": "acme", "name": "Acme", "api": {"type": "openai-chat-completions", "baseUrl": "http://127.0.0.1:7992"}, "apiKey": word}}}).to_string()).unwrap();
            let mask = redactor(made("token"), Arc::new(ProviderStore::load(file, ProviderStore::builtin_catalog().unwrap(), &[]).unwrap()));
            assert_eq!(mask(&format!("say {word} twice")), format!("say {word} twice"));
        }
    }

    #[tokio::test]
    async fn the_token_file_round_trips_private_and_forgets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join(TELEGRAM_SECRET);
        let store = TokenStore::File(path.clone());
        assert_eq!(store.get().await.unwrap(), None, "nothing stored yet");
        store.clear().await.unwrap();

        store.set("123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw").await.unwrap();
        assert_eq!(store.get().await.unwrap().as_deref(), Some("123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600, "only the owner may read the token");
        assert!(!path.with_extension("tmp").exists(), "written whole, in one step");

        // What a hand edit leaves: whitespace around the token is not part of it, an empty file is no token.
        std::fs::write(&path, "  42:abc\n").unwrap();
        assert_eq!(store.get().await.unwrap().as_deref(), Some("42:abc"));
        std::fs::write(&path, "\n").unwrap();
        assert_eq!(store.get().await.unwrap(), None);

        store.set("42:abc").await.unwrap();
        store.clear().await.unwrap();
        assert!(!path.exists());
        assert_eq!(store.get().await.unwrap(), None);
        store.clear().await.unwrap();
    }

    #[tokio::test]
    async fn a_keyring_that_does_not_answer_clears_nothing_when_the_caller_must_know() {
        async fn gone() -> Option<SecretService<'static>> {
            None
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mail-watch-w1.secret");
        std::fs::write(&file, "me\npw").unwrap();
        let store = TokenStore::KeyringOf { kind: "mail-watch", label: "l", id: "w1".into(), file: file.clone() };
        let why = store.clear_in(gone, true).await.unwrap_err().to_string();
        assert!(why.contains("does not answer") && !why.contains("pw"), "{why}");
        assert!(file.exists(), "nothing is removed: the caller keeps what the secret belongs to");
        // The plain clear goes on as before: a token of a feature that is switched off must not block on a keyring that is gone.
        store.clear_in(gone, false).await.unwrap();
        assert!(!file.exists());
    }
}
