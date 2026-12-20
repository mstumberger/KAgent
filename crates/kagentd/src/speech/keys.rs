//! The keys of the voice providers (voice-providers.md section 4): one per provider, in the desktop keyring as `kind=voice, id=<provider>`
//! like the provider keys, in a 0600 file under `<config>` when there is no keyring (or `KAGENT_HOME` is set, the rule of `secrets.rs`).
//! A key is read into memory at start and never leaves it: not in an API answer, a log line or an error.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::secrets::{Slot, TokenStore};

/// The slot of a provider's key: its keyring item and its fallback file. A provider outside the catalog has none.
pub fn slot(id: &str) -> Option<Slot> {
    Some(match id {
        "local" => Slot { kind: "voice", id: "local", label: "KAgent voice: local server", file: "voice-local.secret" },
        "groq" => Slot { kind: "voice", id: "groq", label: "KAgent voice: Groq", file: "voice-groq.secret" },
        "openai" => Slot { kind: "voice", id: "openai", label: "KAgent voice: OpenAI", file: "voice-openai.secret" },
        "deepgram" => Slot { kind: "voice", id: "deepgram", label: "KAgent voice: Deepgram", file: "voice-deepgram.secret" },
        "elevenlabs" => Slot { kind: "voice", id: "elevenlabs", label: "KAgent voice: ElevenLabs", file: "voice-elevenlabs.secret" },
        _ => return None,
    })
}

pub struct Keys {
    config_dir: PathBuf,
    cache: Mutex<HashMap<String, String>>,
}

/// What a key may look like: one token, printable, not longer than a real key.
pub fn check(key: &str) -> Result<&str, &'static str> {
    let key = key.trim();
    if key.is_empty() {
        return Err("the key is empty");
    }
    if key.len() > 512 || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("that does not look like an API key");
    }
    Ok(key)
}

impl Keys {
    pub fn new(config_dir: PathBuf) -> Self {
        Self { config_dir, cache: Mutex::new(HashMap::new()) }
    }

    fn store(&self, id: &str) -> Option<TokenStore> {
        slot(id).map(|s| TokenStore::slot(&self.config_dir, s))
    }

    /// Read every stored key into memory (at start).
    pub async fn load(&self) {
        for entry in kagent_providers::voice::catalog::all() {
            let Some(store) = self.store(&entry.id) else { continue };
            match store.get().await {
                Ok(Some(key)) => {
                    self.cache.lock().unwrap().insert(entry.id, key);
                }
                Ok(None) => {}
                Err(e) => tracing::warn!(provider = entry.id.as_str(), "the voice key could not be read: {e:#}"),
            }
        }
    }

    /// The key of `id`, or empty.
    pub fn get(&self, id: &str) -> String {
        self.cache.lock().unwrap().get(id).cloned().unwrap_or_default()
    }

    /// Put a key in memory without a store (a test).
    #[cfg(test)]
    pub fn cache_for_test(&self, id: &str, key: &str) {
        self.cache.lock().unwrap().insert(id.to_string(), key.to_string());
    }

    pub fn has(&self, id: &str) -> bool {
        self.cache.lock().unwrap().contains_key(id)
    }

    pub async fn set(&self, id: &str, key: &str) -> anyhow::Result<()> {
        let store = self.store(id).ok_or_else(|| anyhow::anyhow!("no such voice provider"))?;
        store.set(key).await?;
        self.cache.lock().unwrap().insert(id.to_string(), key.to_string());
        Ok(())
    }

    pub async fn clear(&self, id: &str) -> anyhow::Result<()> {
        let store = self.store(id).ok_or_else(|| anyhow::anyhow!("no such voice provider"))?;
        store.clear().await?;
        self.cache.lock().unwrap().remove(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_provider_has_a_slot_and_a_key_is_one_plain_token() {
        for e in kagent_providers::voice::catalog::all() {
            if e.is_engine() {
                assert!(slot(&e.id).is_none(), "a local engine has no key: {}", e.id);
                continue;
            }
            let s = slot(&e.id).unwrap_or_else(|| panic!("{} has no slot", e.id));
            assert_eq!((s.kind, s.id), ("voice", e.id.as_str()));
            assert_eq!(s.file, format!("voice-{}.secret", e.id));
        }
        assert_eq!(slot("deepgram").map(|s| s.label), Some("KAgent voice: Deepgram"));
        assert_eq!(slot("elevenlabs").map(|s| s.label), Some("KAgent voice: ElevenLabs"));
        assert!(slot("azure").is_none() && slot("../openai").is_none(), "a provider outside the catalog has no slot");
        assert_eq!(check("  gsk_abc123  "), Ok("gsk_abc123"));
        for bad in ["", "   ", "two words", "a\nb", &"x".repeat(513)] {
            assert!(check(bad).is_err(), "{bad:?}");
        }
    }

    /// With `KAGENT_HOME` set the keys live in files of 0600 under the config folder, never in the keyring.
    #[tokio::test]
    async fn a_key_is_kept_in_a_private_file_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        // The slot's own fallback file is read when no keyring answers; this test uses the file store directly through `TokenStore::File`.
        let path = dir.path().join("voice-groq.secret");
        let store = TokenStore::File(path.clone());
        store.set("gsk_test_key").await.unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(store.get().await.unwrap().as_deref(), Some("gsk_test_key"));
        store.clear().await.unwrap();
        assert!(!path.exists());
        let keys = Keys::new(dir.path().into());
        assert!(!keys.has("groq") && keys.get("groq").is_empty());
        assert!(keys.set("nobody", "k").await.is_err());
    }
}
