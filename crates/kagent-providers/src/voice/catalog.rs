//! The catalog of voice providers (voice-providers.md section 2): `catalog.json`, shipped inside the binary. Names, kinds, where a key
//! is made, default models and voices, and which adapter speaks to it (`api`). No price is kept (the fields `sttPrice` and `ttsPrice` are empty), only the pricing page.

use serde::{Deserialize, Serialize};

use super::Kind;

const FILE: &str = include_str!("catalog.json");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub name: String,
    /// The adapter: `openai` (absent), `deepgram`, `elevenlabs` (voice-providers.md section 2), or a local engine KAgent runs: `whisper`,
    /// `piper` (local-speech.md section 2.1).
    #[serde(default = "openai_api")]
    pub api: String,
    pub kinds: Vec<Kind>,
    pub free: bool,
    pub free_note: String,
    pub local: bool,
    /// `yes`, `partly`, `no` or `unknown`: never guessed.
    pub slovenian: String,
    pub pricing_url: String,
    pub key_url: String,
    /// The fixed address of the endpoints; `None` for the entry whose address the owner types.
    pub base: Option<String>,
    /// The provider works without a key.
    pub key_optional: bool,
    pub stt_models: Vec<String>,
    pub tts_models: Vec<String>,
    pub voices: Vec<String>,
    /// The voice is an id the owner types: no list is shipped, and text to speech is not set until one is typed.
    #[serde(default)]
    pub voice_typed: bool,
    pub note: String,
    /// What a request costs (media.md section 8.1): a field of the entry; no shipped entry has a value.
    #[serde(default)]
    pub stt_price: Option<crate::price::Price>,
    #[serde(default)]
    pub tts_price: Option<crate::price::Price>,
}

/// The `api` of the two local engines (local-speech.md section 2.1).
pub fn is_engine_api(api: &str) -> bool {
    matches!(api, "whisper" | "piper")
}

fn openai_api() -> String {
    "openai".into()
}

#[derive(Deserialize)]
struct File {
    providers: Vec<Entry>,
}

impl Entry {
    pub fn does(&self, kind: Kind) -> bool {
        self.kinds.contains(&kind)
    }

    /// A program KAgent runs on this machine (local-speech.md), not an address: no key, no base, a fixed list of models and voices.
    pub fn is_engine(&self) -> bool {
        is_engine_api(&self.api)
    }

    pub fn models(&self, kind: Kind) -> &[String] {
        match kind {
            Kind::Stt => &self.stt_models,
            Kind::Tts => &self.tts_models,
        }
    }
}

/// Every provider, in the order of the page: local first, then free, then the paid ones.
pub fn all() -> Vec<Entry> {
    let mut list = serde_json::from_str::<File>(FILE).expect("catalog.json is valid").providers;
    list.sort_by_key(|e| (!e.local, !e.free));
    list
}

pub fn find(id: &str) -> Option<Entry> {
    all().into_iter().find(|e| e.id == id)
}

/// The providers that do `kind`, in the order of the page.
pub fn of_kind(kind: Kind) -> Vec<Entry> {
    all().into_iter().filter(|e| e.does(kind)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_is_valid_and_ordered_free_and_local_first() {
        let list = all();
        let ids: Vec<&str> = list.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["local", "local-whisper", "local-piper", "groq", "openai", "deepgram", "elevenlabs"]);
        for e in &list {
            assert!(!e.kinds.is_empty() && !e.name.is_empty() && e.key_url.starts_with("https://"), "{}", e.id);
            assert!(["yes", "partly", "no", "unknown"].contains(&e.slovenian.as_str()), "{}", e.id);
            assert_eq!(e.base.is_none(), e.local, "only the local entries have no fixed address: {}", e.id);
            assert!(e.base.as_deref().is_none_or(|b| b.starts_with("https://")), "a hosted provider is reached over https: {}", e.id);
            for kind in [Kind::Stt, Kind::Tts] {
                assert_eq!(e.does(kind), !e.models(kind).is_empty(), "{} lists models for the kinds it does: {kind:?}", e.id);
            }
        }
        assert_eq!(of_kind(Kind::Stt).len(), 6);
        assert_eq!(of_kind(Kind::Tts).iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["local", "local-piper", "openai", "deepgram", "elevenlabs"], "Groq is speech to text only here");
        assert!(find("groq").is_some_and(|g| g.base.as_deref() == Some("https://api.groq.com/openai/v1") && g.api == "openai"));
        for e in &list {
            assert!(["openai", "deepgram", "elevenlabs", "whisper", "piper"].contains(&e.api.as_str()), "{}", e.id);
            assert_eq!(e.is_engine(), e.id.starts_with("local-"), "{}", e.id);
            assert!(!e.voice_typed || e.voices.is_empty(), "a typed voice has no list: {}", e.id);
            assert!(e.stt_price.is_none() && e.tts_price.is_none(), "no price is shipped: {}", e.id);
        }
    }

    /// local-speech.md section 2.1: the two engines, local and free, no key, the fixed lists of the facts.
    #[test]
    fn the_local_engines_have_their_fixed_lists() {
        let w = find("local-whisper").unwrap();
        assert_eq!((w.api.as_str(), w.kinds.as_slice(), w.local, w.free, w.key_optional, w.base.as_deref()), ("whisper", &[Kind::Stt][..], true, true, true, None));
        assert_eq!(w.stt_models, ["base", "tiny", "small", "medium"], "the multilingual models only, base first");
        assert!(w.voices.is_empty() && w.tts_models.is_empty());
        let p = find("local-piper").unwrap();
        assert_eq!((p.api.as_str(), p.kinds.as_slice(), p.local, p.free, p.key_optional), ("piper", &[Kind::Tts][..], true, true, true));
        assert_eq!(p.voices, ["sl_SI-artur-medium", "en_US-lessac-medium"]);
        assert!(!p.voice_typed && w.slovenian == "unknown" && p.slovenian == "unknown");
        assert!(!find("local").unwrap().is_engine(), "the local server is an address, not an engine");
    }

    #[test]
    fn deepgram_and_elevenlabs_have_their_documented_hosts_and_defaults() {
        let d = find("deepgram").unwrap();
        assert_eq!((d.api.as_str(), d.base.as_deref(), d.stt_models[0].as_str(), d.tts_models[0].as_str()), ("deepgram", Some("https://api.deepgram.com"), "nova-3", "aura-2-thalia-en"));
        assert!(d.voices.is_empty() && !d.voice_typed, "the voice is part of the model");
        let e = find("elevenlabs").unwrap();
        assert_eq!((e.api.as_str(), e.base.as_deref(), e.stt_models[0].as_str(), e.tts_models[0].as_str()), ("elevenlabs", Some(crate::voice::elevenlabs::REGIONS[0].1), "scribe_v3", "eleven_multilingual_v2"));
        assert!(e.voice_typed && !e.stt_models.iter().any(|m| m == "scribe_v1"), "never the deprecated scribe_v1");
        assert!(e.tts_models.iter().all(|m| crate::voice::elevenlabs::CHAR_LIMITS.iter().any(|(x, _)| x == m)), "every offered model has its documented limit");
    }
}
