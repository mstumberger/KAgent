//! settings.voice (config.md section 11): who thinks in a voice session and what the
//! live model gets (voice.md). The section type moved here from `sections.rs` in S26.

use serde::{Deserialize, Serialize};

use kagent_providers::voice::{catalog, elevenlabs};
use kagent_providers::voice::openai::check_base;
use kagent_providers::voice::Kind;

use super::SectionError;
use crate::settings::{known_groups, Settings};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VoiceSection {
    /// `routed`: the chat model thinks and the live model reads its reply; `live`: the
    /// live model alone; `auto`: the live model decides per utterance.
    pub brain: VoiceBrain,
    /// Groups declared to the live model in `live` and `auto`. Empty: no tools.
    pub tool_groups: Vec<String>,
    /// The live model is told the summary, the memory, the todo list and the open alerts.
    pub context: bool,
    /// Terms the transcription should know (voice.md section 5).
    pub vocabulary: bool,
    /// Pause media players while a voice session is open.
    pub pause_media: bool,
    /// A card raised by another origin (an outside agent, a subagent, a workflow worker, a scheduled task) is said in an open `live` or
    /// `auto` session and answered by voice, by its id (voice.md section 12, amendment 2026-11-29). Off: said never, answered on the screen.
    pub announce_cards: bool,
    /// 0..=100: the loudness of KAgent's speech (the page's playback gain), not the system volume.
    pub volume: u8,
    /// After login the daemon opens its window and a live session starts by itself (voice.md section 14). Protected key.
    pub listen_on_start: bool,
    /// 1..=120: a session started that way ends after this long without speech of the owner. Protected key.
    pub listen_on_start_idle_minutes: u32,
    /// `live` (default) or `pipeline`: which engine the next voice session runs (voice.md section 15). Protected key.
    pub engine: VoiceEngine,
    /// The speech-to-text provider (a catalog id of voice-providers.md, or empty), its model and, for the local server, its address.
    /// Protected keys: they decide where what is said goes.
    pub stt_provider: String,
    pub stt_model: String,
    pub stt_url: String,
    /// The text-to-speech provider, its model, voice and, for the local server, its address.
    pub tts_provider: String,
    pub tts_model: String,
    pub tts_voice: String,
    pub tts_url: String,
    /// The host of ElevenLabs for both kinds: `""` (api.elevenlabs.io) or `us`, `eu`, `in`, `sg` (voice-providers.md section 10.3).
    /// Protected key: it decides where what is said goes.
    pub elevenlabs_region: String,
    /// The absolute path of the `whisper-cli` the owner installed, and of the `python3` of an environment with `piper-tts`
    /// (local-speech.md section 4). Checked in full before every run. Protected keys: they decide which program runs.
    pub whisper_program: String,
    pub piper_program: String,
    /// `page` (default) or `daemon`: who records the microphone and plays the answer (voice-audio.md). Protected key.
    pub audio: VoiceAudio,
    /// A PipeWire node name for the microphone and the speaker of a daemon session; empty is the default device. Protected keys.
    pub mic_device: String,
    pub speaker_device: String,
    /// A daemon session loads PipeWire's echo-cancel module (default true); without it the session is half duplex. Protected key.
    pub echo_cancel: bool,
}

/// Where the audio of a voice session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VoiceAudio {
    /// The page: its microphone, its playback, its echo cancellation.
    #[default]
    Page,
    /// KAgent, through PipeWire's programs; no window is needed.
    Daemon,
}

/// Which engine a voice session runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VoiceEngine {
    /// Gemini Live: one model listens, thinks and speaks (the default).
    #[default]
    Live,
    /// Speech to text, the Brain, text to speech, each from its own provider.
    Pipeline,
}

impl Default for VoiceSection {
    fn default() -> Self {
        Self {
            brain: VoiceBrain::Live,
            tool_groups: ["desktop", "tasks", "system", "network"].iter().map(|g| g.to_string()).collect(),
            context: true,
            vocabulary: true,
            pause_media: true,
            announce_cards: true,
            volume: 100,
            listen_on_start: false,
            listen_on_start_idle_minutes: 10,
            engine: VoiceEngine::Live,
            stt_provider: String::new(),
            stt_model: String::new(),
            stt_url: String::new(),
            tts_provider: String::new(),
            tts_model: String::new(),
            tts_voice: String::new(),
            tts_url: String::new(),
            elevenlabs_region: String::new(),
            whisper_program: String::new(),
            piper_program: String::new(),
            audio: VoiceAudio::Page,
            mic_device: String::new(),
            speaker_device: String::new(),
            echo_cancel: true,
        }
    }
}

impl VoiceSection {
    /// The groups must be known tool groups, as in `toolGroups`: an unknown name makes
    /// the settings file invalid, on a patch and on load.
    pub fn validate(&self) -> Result<(), SectionError> {
        if self.volume > 100 {
            return Err(SectionError::Invalid { key: "voice".into(), message: format!("volume must be between 0 and 100, not {}", self.volume) });
        }
        if !(1..=120).contains(&self.listen_on_start_idle_minutes) {
            return Err(SectionError::Invalid { key: "voice".into(), message: format!("listenOnStartIdleMinutes must be between 1 and 120, not {}", self.listen_on_start_idle_minutes) });
        }
        let bad = |message: String| SectionError::Invalid { key: "voice".into(), message };
        for (kind, provider, url) in [(Kind::Stt, &self.stt_provider, &self.stt_url), (Kind::Tts, &self.tts_provider, &self.tts_url)] {
            if !provider.is_empty() && !catalog::find(provider).is_some_and(|e| e.does(kind)) {
                return Err(bad(format!("{}Provider '{provider}' is not a voice provider that does {}", kind.as_str(), kind.as_str())));
            }
            if !url.is_empty() {
                check_base(url).map_err(|why| bad(format!("{}Url: {why}", kind.as_str())))?;
            }
        }
        if elevenlabs::host(&self.elevenlabs_region).is_none() {
            return Err(bad(format!("elevenlabsRegion '{}' is not one of \"\", us, eu, in, sg", self.elevenlabs_region)));
        }
        // The ElevenLabs voice is a path segment of its URL: checked here and again before a request.
        if catalog::find(&self.tts_provider).is_some_and(|e| e.api == "elevenlabs") && !self.tts_voice.trim().is_empty() {
            elevenlabs::check_voice_id(&self.tts_voice).map_err(|why| bad(format!("ttsVoice: {why}")))?;
        }
        // The local engines (local-speech.md sections 2.1 and 4): the model and the voice from the fixed lists, the programs as absolute paths.
        if let Some(e) = catalog::find(&self.stt_provider).filter(|e| e.api == "whisper") {
            if !self.stt_model.trim().is_empty() && !e.stt_models.iter().any(|m| m == self.stt_model.trim()) {
                return Err(bad(format!("sttModel '{}' is not a model of {}: one of {}", self.stt_model, e.name, e.stt_models.join(", "))));
            }
        }
        if let Some(e) = catalog::find(&self.tts_provider).filter(|e| e.api == "piper") {
            if !self.tts_voice.trim().is_empty() && !e.voices.iter().any(|v| v == self.tts_voice.trim()) {
                return Err(bad(format!("ttsVoice '{}' is not a voice of {}: one of {}", self.tts_voice, e.name, e.voices.join(", "))));
            }
        }
        for (key, path) in [("whisperProgram", &self.whisper_program), ("piperProgram", &self.piper_program)] {
            check_program_path(path).map_err(|why| bad(format!("{key}: {why}")))?;
        }
        for (key, device) in [("micDevice", &self.mic_device), ("speakerDevice", &self.speaker_device)] {
            kagent_core::platform::audio::check_device(device).map_err(|why| bad(format!("{key}: {why}")))?;
        }
        match self.tool_groups.iter().find(|g| !known_groups().contains(&g.as_str())) {
            Some(group) => Err(SectionError::Invalid { key: "voice".into(), message: format!("toolGroups must name tool groups: unknown tool group '{group}'") }),
            None => Ok(()),
        }
    }
}

/// The shape of a program path on a patch (empty, or absolute, at most 1000 characters, no control character); the rest is checked before
/// every run (`speech::local::program`).
pub fn check_program_path(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Ok(());
    }
    if path.chars().count() > 1000 || path.chars().any(char::is_control) {
        return Err("a path of at most 1000 characters, without control characters".into());
    }
    if !path.starts_with('/') {
        return Err(format!("'{path}' is not an absolute path"));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VoiceBrain {
    /// The chat model thinks; the live model listens and reads out its reply.
    Routed,
    /// The live model alone (the default).
    #[default]
    Live,
    Auto,
}

impl Settings {
    /// `voice.hotkey` (an existing key the settings keep as it stands): the combination that starts Talk, for the `input` tool's refusal.
    pub fn voice_hotkeys(&self) -> Vec<String> {
        self.extra.get("voice").and_then(|v| v.get("hotkey")).and_then(serde_json::Value::as_str).map(|h| vec![h.to_string()]).unwrap_or_default()
    }

    /// settings.voice: who thinks in a voice session, and what the live model gets.
    pub fn voice_config(&self) -> VoiceSection {
        self.section::<VoiceSection>("voice").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Decision 10 of media jobs (media.md section 9.3): the paid media tools are off for voice by default. The default is the list of
    /// `VoiceSection::default` above (`desktop`, `tasks`, `system`, `network`), and the media tools are the group `media` (`group_of`).
    #[test]
    fn the_media_tools_are_off_for_voice_by_default() {
        let groups = Settings::defaults().voice_config().tool_groups;
        for tool in ["create_video", "create_music", "create_image", "create_audio"] {
            assert_eq!(kagent_core::tools::group_of(tool), "media", "{tool}");
            assert!(!groups.iter().any(|g| g == "media"), "{tool} is in a default voice group: {groups:?}");
        }
    }

    /// voice.md section 3: group names are validated like `toolGroups`.
    #[test]
    fn voice_tool_groups_must_be_known_on_patch_and_on_load() {
        let mut s = Settings::defaults();
        assert_eq!(s.voice_config(), VoiceSection::default(), "a missing section has the defaults");
        for group in &s.voice_config().tool_groups {
            assert!(known_groups().contains(&group.as_str()), "the default group {group} is a known one");
        }
        s.patch(json!({"voice": {"toolGroups": ["desktop", "system"]}})).unwrap();
        let err = s.patch(json!({"voice": {"toolGroups": ["desktop", "nope"]}})).unwrap_err();
        assert!(err.contains("invalid settings.voice: toolGroups must name tool groups: unknown tool group 'nope'"), "{err}");
        assert_eq!(s.voice_config().tool_groups, vec!["desktop", "system"], "a rejected patch changes nothing");
        // An empty list is no tools (not every group, as for chat): the live model of
        // `live` mode then has nothing to call.
        s.patch(json!({"voice": {"toolGroups": []}})).unwrap();
        assert!(s.voice_config().tool_groups.is_empty());
        s.patch(json!({"voice": {"toolGroups": ["router", "other", "agent", "memory"]}})).unwrap();
        assert_eq!(s.voice_config().tool_groups.len(), 4);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, json!({"voice": {"brain": "auto", "toolGroups": ["router", "bogus"]}}).to_string()).unwrap();
        let err = Settings::load(&path).unwrap_err().to_string();
        assert!(err.contains("invalid settings.voice: toolGroups must name tool groups: unknown tool group 'bogus'"), "refused on load: {err}");
    }

    #[test]
    fn every_field_is_read() {
        let mut s = Settings::defaults();
        s.patch(json!({"voice": {"brain": "auto", "toolGroups": ["tasks"], "context": false, "vocabulary": false}})).unwrap();
        let v = s.voice_config();
        assert_eq!((v.brain, v.tool_groups.clone(), v.context, v.vocabulary, v.pause_media), (VoiceBrain::Auto, vec!["tasks".to_string()], false, false, true));
        assert_eq!(serde_json::to_value(&v).unwrap(), json!({"brain": "auto", "toolGroups": ["tasks"], "context": false, "vocabulary": false, "pauseMedia": true, "announceCards": true, "volume": 100, "listenOnStart": false, "listenOnStartIdleMinutes": 10,
            "engine": "live", "sttProvider": "", "sttModel": "", "sttUrl": "", "ttsProvider": "", "ttsModel": "", "ttsVoice": "", "ttsUrl": "", "elevenlabsRegion": "", "whisperProgram": "", "piperProgram": "", "audio": "page", "micDevice": "", "speakerDevice": "", "echoCancel": true}), "the names of config.md section 11");
        // The speech settings are read back as they were set (voice-providers.md section 4).
        s.patch(json!({"voice": {"engine": "pipeline", "sttProvider": "groq", "sttModel": "whisper-large-v3", "ttsProvider": "local", "ttsModel": "kokoro", "ttsVoice": "af_heart", "ttsUrl": "http://127.0.0.1:8880/v1"}})).unwrap();
        let v = s.voice_config();
        assert_eq!((v.engine, v.stt_provider.as_str(), v.stt_model.as_str(), v.tts_provider.as_str(), v.tts_model.as_str(), v.tts_voice.as_str(), v.tts_url.as_str()), (VoiceEngine::Pipeline, "groq", "whisper-large-v3", "local", "kokoro", "af_heart", "http://127.0.0.1:8880/v1"));
        assert!(s.patch(json!({"voice": {"engine": "both"}})).is_err(), "an unknown engine is refused");
    }

    #[test]
    fn the_elevenlabs_region_is_a_documented_host_and_its_voice_a_plain_id() {
        let mut s = Settings::defaults();
        s.patch(json!({"voice": {"elevenlabsRegion": "eu", "ttsProvider": "elevenlabs", "ttsVoice": "21m00Tcm4TlvDq8ikWAM", "sttProvider": "deepgram"}})).unwrap();
        let v = s.voice_config();
        assert_eq!((v.elevenlabs_region.as_str(), v.tts_voice.as_str(), v.stt_provider.as_str()), ("eu", "21m00Tcm4TlvDq8ikWAM", "deepgram"));
        for region in ["de", "api.evil.example", "EU"] {
            assert!(s.patch(json!({"voice": {"elevenlabsRegion": region}})).unwrap_err().contains("elevenlabsRegion"), "{region}");
        }
        for voice in ["../../v1/user", "a/b", "a b", "a.b"] {
            assert!(s.patch(json!({"voice": {"ttsVoice": voice}})).unwrap_err().contains("ttsVoice"), "{voice}");
        }
        assert_eq!(s.voice_config().tts_voice, "21m00Tcm4TlvDq8ikWAM", "a refused patch changes nothing");
        // Another provider's voice is its own business: OpenAI's names are not checked as ElevenLabs ids.
        s.patch(json!({"voice": {"ttsProvider": "deepgram", "ttsVoice": ""}})).unwrap();
        s.patch(json!({"voice": {"ttsProvider": "local", "ttsUrl": "http://127.0.0.1:8880/v1", "ttsVoice": "af.heart voice"}})).unwrap();
    }

    /// local-speech.md sections 2.1 and 4: the fixed lists of the local engines, and program paths that are absolute.
    #[test]
    fn the_local_engines_take_their_fixed_lists_and_absolute_programs() {
        let mut s = Settings::defaults();
        s.patch(json!({"voice": {"sttProvider": "local-whisper", "sttModel": "small", "ttsProvider": "local-piper", "ttsVoice": "sl_SI-artur-medium", "whisperProgram": "/usr/bin/whisper-cli", "piperProgram": "/home/o/piper/bin/python3"}})).unwrap();
        let v = s.voice_config();
        assert_eq!((v.stt_model.as_str(), v.tts_voice.as_str(), v.whisper_program.as_str(), v.piper_program.as_str()), ("small", "sl_SI-artur-medium", "/usr/bin/whisper-cli", "/home/o/piper/bin/python3"));
        for (patch, key) in [
            (json!({"sttModel": "large-v3"}), "sttModel"),
            (json!({"sttModel": "../../x"}), "sttModel"),
            (json!({"ttsVoice": "de_DE-thorsten-medium"}), "ttsVoice"),
            (json!({"whisperProgram": "whisper-cli"}), "whisperProgram"),
            (json!({"piperProgram": "~/piper/bin/python3"}), "piperProgram"),
            (json!({"whisperProgram": "/usr/bin/x\nrm"}), "whisperProgram"),
            (json!({"whisperProgram": format!("/{}", "a".repeat(1000))}), "whisperProgram"),
        ] {
            let err = s.patch(json!({"voice": patch})).unwrap_err();
            assert!(err.contains(key), "{patch}: {err}");
        }
        assert_eq!(s.voice_config(), v, "a refused patch changes nothing");
        s.patch(json!({"voice": {"whisperProgram": "", "sttModel": ""}})).unwrap();
    }

    #[test]
    fn announcing_cards_is_on_unless_the_owner_turns_it_off() {
        let mut s = Settings::defaults();
        assert!(s.voice_config().announce_cards);
        s.patch(json!({"voice": {"announceCards": false}})).unwrap();
        assert!(!s.voice_config().announce_cards);
        assert!(s.patch(json!({"voice": {"announceCard": true}})).is_err(), "a typo is refused");
    }

    #[test]
    fn volume_is_zero_to_one_hundred_and_defaults_to_full() {
        let mut s = Settings::defaults();
        assert_eq!(s.voice_config().volume, 100);
        s.patch(json!({"voice": {"volume": 0}})).unwrap();
        assert_eq!(s.voice_config().volume, 0, "0 is silence, not a missing value");
        s.patch(json!({"voice": {"volume": 60}})).unwrap();
        assert!(s.patch(json!({"voice": {"volume": 101}})).unwrap_err().contains("volume must be between 0 and 100"));
        assert!(s.patch(json!({"voice": {"volume": -5}})).is_err());
        assert_eq!(s.voice_config().volume, 60, "a refused patch changes nothing");
    }

    #[test]
    fn listen_on_start_is_off_and_its_idle_time_is_one_to_one_hundred_twenty_minutes() {
        let mut s = Settings::defaults();
        assert!(!s.voice_config().listen_on_start, "the microphone never turns itself on by default");
        assert_eq!(s.voice_config().listen_on_start_idle_minutes, 10);
        s.patch(json!({"voice": {"listenOnStart": true, "listenOnStartIdleMinutes": 120}})).unwrap();
        assert!(s.voice_config().listen_on_start && s.voice_config().listen_on_start_idle_minutes == 120);
        for bad in [0, 121, 5000] {
            let err = s.patch(json!({"voice": {"listenOnStartIdleMinutes": bad}})).unwrap_err();
            assert!(err.contains("listenOnStartIdleMinutes must be between 1 and 120"), "{bad}: {err}");
        }
        assert!(s.patch(json!({"voice": {"listenOnStartIdleMinutes": -1}})).is_err());
        assert_eq!(s.voice_config().listen_on_start_idle_minutes, 120, "a refused patch changes nothing");
        s.patch(json!({"voice": {"listenOnStartIdleMinutes": 1}})).unwrap();
        s.patch(json!({"voice": {"listenOnStart": false}})).unwrap();
        assert!(!s.voice_config().listen_on_start);
    }

    #[test]
    fn the_brain_is_live_unless_the_file_says_otherwise() {
        assert_eq!(VoiceSection::default().brain, VoiceBrain::Live);
        let mut s = Settings::defaults();
        assert_eq!(s.voice_config().brain, VoiceBrain::Live, "no section");
        s.patch(json!({"voice": {"pauseMedia": false}})).unwrap();
        assert_eq!(s.voice_config().brain, VoiceBrain::Live, "a section without the key");
        s.patch(json!({"voice": {"brain": "routed"}})).unwrap();
        assert_eq!(s.voice_config().brain, VoiceBrain::Routed, "what the owner chose stays");
    }
}
