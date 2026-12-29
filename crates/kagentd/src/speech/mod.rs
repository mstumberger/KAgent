//! Speech providers in the daemon (voice-providers.md): which provider does speech to text and which does text to speech (the
//! `voice.*` settings), their keys, the requests, the counters and the plain messages. The pipeline voice, the Telegram voice
//! notes and the Test rows of Settings -> Voice -> Speech all go through `Speech`; the adapters are in `kagent_providers::voice`.

pub mod http;
pub mod keys;
pub mod local;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_hosted;

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use kagent_core::model::CallSource;
use kagent_core::protocol::Usage;
use kagent_providers::usage::UsageSink;
use kagent_providers::voice::catalog::{self, Entry};
use kagent_providers::voice::adapter::Adapter;
use kagent_providers::voice::elevenlabs;
use kagent_providers::voice::local::{LocalPiper, LocalRun, LocalWhisper};
use kagent_providers::voice::openai::check_base;
use kagent_providers::voice::{AudioFormat, Kind, SpeechAudio, SpeechToText, SttRequest, TextToSpeech, Transcript, TtsRequest, VoiceError};

use crate::settings::Settings;
use crate::usage::UsageHub;

/// Said when the owner has not picked a provider yet.
pub const SET_STT: &str = "No speech-to-text provider is set: pick one in Settings -> Voice -> Speech.";
pub const SET_TTS: &str = "No text-to-speech provider is set: pick one in Settings -> Voice -> Speech.";

/// Why a request was not made or did not succeed, as a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeechError {
    /// Nothing is set (or the address is missing): where to set it.
    NotSet(String),
    /// The provider's name and what went wrong.
    Failed(String, VoiceError),
}

impl SpeechError {
    pub fn plain(&self) -> String {
        match self {
            Self::NotSet(what) => what.clone(),
            Self::Failed(provider, error) => error.plain(provider),
        }
    }
}

impl std::fmt::Display for SpeechError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.plain())
    }
}

/// A provider picked for one kind, with what its requests need.
pub struct Picked {
    pub entry: Entry,
    pub model: String,
    pub voice: String,
    adapter: Adapter,
    key: String,
}

impl Picked {
    /// A provider's own words with the key cut out, should it echo it. The adapters already cut it out before any message is cut short;
    /// this is the second line: the whole key, and a leading part of it of 8 or more characters left at the end of a cut message.
    fn failed(&self, e: VoiceError) -> SpeechError {
        let hide = |s: String| kagent_providers::voice::hide_key(&s, &self.key);
        let e = match e {
            VoiceError::Other(s) => VoiceError::Other(hide(s)),
            VoiceError::Unreachable(s) => VoiceError::Unreachable(hide(s)),
            VoiceError::TooLong(s) => VoiceError::TooLong(hide(s)),
            other => other,
        };
        SpeechError::Failed(self.entry.name.clone(), e)
    }
}

pub struct Speech {
    settings: Arc<RwLock<Settings>>,
    keys: keys::Keys,
    http: reqwest::Client,
    usage: Arc<UsageHub>,
    /// The local engines (local-speech.md): attached at start; without them the two entries are "not installed".
    local: std::sync::OnceLock<Arc<local::LocalSpeech>>,
    /// The base address of a hosted entry replaced, in tests only: the fake server stands in for Deepgram or ElevenLabs.
    #[cfg(test)]
    bases: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl Speech {
    pub fn new(settings: Arc<RwLock<Settings>>, usage: Arc<UsageHub>, config_dir: PathBuf) -> Arc<Self> {
        // No redirect: a key in a header must not travel to another host. The timeouts are per request.
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(std::time::Duration::from_secs(10)).build().expect("reqwest client");
        Arc::new(Self {
            settings,
            keys: keys::Keys::new(config_dir),
            http,
            usage,
            local: std::sync::OnceLock::new(),
            #[cfg(test)]
            bases: Default::default(),
        })
    }

    /// Send the requests of `id` to `base` instead of its documented host (a test's fake server).
    #[cfg(test)]
    pub fn base_for_test(&self, id: &str, base: &str) {
        self.bases.lock().unwrap().insert(id.to_string(), base.to_string());
    }

    /// The fixed address of a hosted entry: ElevenLabs' by `voice.elevenlabsRegion` (only the documented hosts), else the catalog's.
    fn hosted_base(&self, entry: &Entry, base: &str, region: &str) -> Result<String, SpeechError> {
        #[cfg(test)]
        if let Some(b) = self.bases.lock().unwrap().get(&entry.id) {
            return Ok(b.clone());
        }
        if entry.api != "elevenlabs" {
            return Ok(base.to_string());
        }
        elevenlabs::host(region).map(String::from).ok_or_else(|| SpeechError::NotSet(format!("The ElevenLabs region '{region}' is not one of the documented hosts: pick one in Settings -> Voice -> Speech.")))
    }

    /// Attach the local engines (once, at start).
    pub fn set_local(&self, local: Arc<local::LocalSpeech>) {
        let _ = self.local.set(local);
    }

    pub fn local(&self) -> Option<&Arc<local::LocalSpeech>> {
        self.local.get()
    }

    pub async fn load_keys(&self) {
        self.keys.load().await;
    }

    pub fn keys(&self) -> &keys::Keys {
        &self.keys
    }

    /// The provider set for `kind`, with its address, key, model and voice; `NotSet` says what is missing and where to set it.
    pub fn pick(&self, kind: Kind) -> Result<Picked, SpeechError> {
        let v = self.settings.read().unwrap().voice_config();
        let (id, model, url, voice) = match kind {
            Kind::Stt => (v.stt_provider, v.stt_model, v.stt_url, String::new()),
            Kind::Tts => (v.tts_provider, v.tts_model, v.tts_url, v.tts_voice),
        };
        let not_set = || SpeechError::NotSet(if kind == Kind::Stt { SET_STT } else { SET_TTS }.to_string());
        if id.is_empty() {
            return Err(not_set());
        }
        let entry = catalog::find(&id).filter(|e| e.does(kind)).ok_or_else(not_set)?;
        if entry.is_engine() {
            return self.pick_local(entry, kind, model, voice);
        }
        let base = match &entry.base {
            Some(base) => self.hosted_base(&entry, base, &v.elevenlabs_region)?,
            None if url.trim().is_empty() => return Err(SpeechError::NotSet(format!("{} needs its address: type it in Settings -> Voice -> Speech.", entry.name))),
            None => check_base(&url).map_err(|why| SpeechError::NotSet(format!("The address of {} is not usable: {why}.", entry.name)))?,
        };
        let key = self.keys.get(&entry.id);
        if key.is_empty() && !entry.key_optional {
            return Err(SpeechError::Failed(entry.name.clone(), VoiceError::NoKey));
        }
        let model = if model.trim().is_empty() { entry.models(kind).first().cloned().unwrap_or_default() } else { model.trim().to_string() };
        let voice = if voice.trim().is_empty() { entry.voices.first().cloned().unwrap_or_default() } else { voice.trim().to_string() };
        if kind == Kind::Tts && entry.voice_typed && voice.is_empty() {
            return Err(SpeechError::NotSet(format!("{} needs a voice id: type it in Settings -> Voice -> Speech.", entry.name)));
        }
        let adapter = Adapter::new(&entry.api, self.http.clone(), &base, &key);
        Ok(Picked { entry, model, voice, adapter, key })
    }

    /// A local engine (local-speech.md section 7): the model or voice of the fixed list, installed, with its program.
    fn pick_local(&self, entry: Entry, kind: Kind, model: String, voice: String) -> Result<Picked, SpeechError> {
        let choice = match kind {
            Kind::Stt => if model.trim().is_empty() { entry.stt_models.first().cloned().unwrap_or_default() } else { model.trim().to_string() },
            Kind::Tts => if voice.trim().is_empty() { entry.voices.first().cloned().unwrap_or_default() } else { voice.trim().to_string() },
        };
        let local = self.local.get().ok_or_else(|| SpeechError::NotSet(local::not_installed(&entry.name)))?;
        let ready = local.ready(&entry.id, &choice).map_err(SpeechError::NotSet)?;
        let what = local.catalog.engine(&ready.engine).map(|e| e.program.clone()).unwrap_or_default();
        let program = local::program::check(&ready.program.display().to_string(), &what, &local.forbidden(), entry.api == "piper").map_err(|why| SpeechError::NotSet(format!("The program of {}: {why}. Fix it in Settings -> Voice -> Speech.", entry.name)))?;
        let forbidden = local.forbidden();
        let masks = program.binds.iter().flat_map(|b| kagent_core::sandbox::grants::masks(b, &forbidden)).collect();
        let mut read_only = program.binds;
        read_only.push(ready.dir.clone());
        let run = LocalRun { program: program.path, read_only, work_root: local.store.root.join("run"), sandbox: local.sandbox.clone(), masks };
        let (model, voice, adapter) = if entry.api == "whisper" {
            (choice, String::new(), Adapter::Whisper(LocalWhisper { run, model: ready.model }))
        } else {
            ("piper".to_string(), choice.clone(), Adapter::Piper(LocalPiper { run, voice: choice, voice_dir: ready.dir }))
        };
        Ok(Picked { entry, model, voice, adapter, key: String::new() })
    }

    /// Whether `kind` can be asked for now: what is missing, or empty.
    pub fn missing(&self, kind: Kind) -> String {
        self.pick(kind).err().map(|e| e.plain()).unwrap_or_default()
    }

    fn count(&self, picked: &Picked, kind: Kind) {
        // One request of kind `stt` or `tts` under the provider `voice:<id>` (usage.md section 2).
        self.usage.counted(&format!("voice:{}", picked.entry.id), &format!("{}:{}", kind.as_str(), picked.model), CallSource::Voice, &Usage::default());
    }

    /// Speech to text through the provider set. `mime` is the audio's type; `seconds` its length when known.
    pub async fn transcribe(&self, audio: Vec<u8>, mime: &str, language: Option<&str>, seconds: Option<f64>) -> Result<Transcript, SpeechError> {
        let picked = self.pick(Kind::Stt)?;
        let request = SttRequest { audio, mime: mime.into(), language: language.map(String::from), model: picked.model.clone(), seconds };
        let transcript = picked.adapter.transcribe(request).await.map_err(|e| picked.failed(e))?;
        self.count(&picked, Kind::Stt);
        Ok(transcript)
    }

    /// Text to speech through the provider set.
    pub async fn speak(&self, text: &str, format: AudioFormat) -> Result<SpeechAudio, SpeechError> {
        self.speak_as(text, format, None).await
    }

    /// Text to speech in `voice` when one is given (media.md section 4), else the voice that is set.
    pub async fn speak_as(&self, text: &str, format: AudioFormat, voice: Option<&str>) -> Result<SpeechAudio, SpeechError> {
        let picked = self.pick(Kind::Tts)?;
        let voice = voice.map(str::trim).filter(|v| !v.is_empty()).map_or_else(|| picked.voice.clone(), str::to_string);
        let request = TtsRequest { text: text.into(), model: picked.model.clone(), voice, format };
        let audio = picked.adapter.speak(request).await.map_err(|e| picked.failed(e))?;
        self.count(&picked, Kind::Tts);
        Ok(audio)
    }
}
