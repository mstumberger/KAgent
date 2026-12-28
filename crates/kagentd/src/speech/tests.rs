use std::sync::{Arc, RwLock};

use kagent_providers::voice::{AudioFormat, VoiceError};
use kagent_providers::ProviderStore;
use serde_json::json;

use super::fake::{tone, Fake};
use super::*;
use crate::settings::Settings;
use crate::usage::store::Counters;

pub(super) struct Rig {
    pub speech: Arc<Speech>,
    pub settings: Arc<RwLock<Settings>>,
    pub usage: Arc<UsageHub>,
    pub fake: Fake,
    _dir: tempfile::TempDir,
}

/// A speech runtime whose both providers are the fake local server.
pub(super) async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::start().await;
    let mut s = Settings::defaults();
    s.patch(json!({"voice": {"sttProvider": "local", "sttUrl": fake.base, "ttsProvider": "local", "ttsUrl": fake.base, "ttsVoice": "alloy"}})).unwrap();
    let settings = Arc::new(RwLock::new(s));
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    let (events, _) = tokio::sync::broadcast::channel(8);
    let usage = UsageHub::new(Counters::memory().unwrap(), providers, settings.clone(), events);
    let speech = Speech::new(settings.clone(), usage.clone(), dir.path().into());
    Rig { speech, settings, usage, fake, _dir: dir }
}

#[tokio::test]
async fn a_transcription_is_a_multipart_request_with_the_key_in_a_header() {
    let r = rig().await;
    r.speech.keys.cache_for_test("local", "sk-local-secret");
    let t = r.speech.transcribe(vec![1, 2, 3, 4], "audio/ogg", Some("sl"), Some(2.0)).await.unwrap();
    assert_eq!((t.text.as_str(), t.language.as_deref(), t.low_confidence), ("open the browser", Some("en"), false));
    let seen = &r.fake.requests()[0];
    assert_eq!(seen.path, "/v1/audio/transcriptions");
    assert_eq!(seen.authorization.as_deref(), Some("Bearer sk-local-secret"));
    assert!(seen.content_type.starts_with("multipart/form-data; boundary="));
    let body = seen.text();
    for field in ["name=\"model\"\r\n\r\nwhisper-1", "name=\"response_format\"\r\n\r\nverbose_json", "name=\"language\"\r\n\r\nsl", "filename=\"audio.ogg\"", "Content-Type: audio/ogg"] {
        assert!(body.contains(field), "{field} in {body}");
    }
}

#[tokio::test]
async fn nothing_set_says_where_to_set_it_and_a_key_is_asked_for_by_name() {
    let r = rig().await;
    r.settings.write().unwrap().patch(json!({"voice": {"sttProvider": "", "ttsProvider": "groq"}})).unwrap_err();
    r.settings.write().unwrap().patch(json!({"voice": {"sttProvider": ""}})).unwrap();
    assert_eq!(r.speech.transcribe(vec![1], "audio/wav", None, None).await.unwrap_err().plain(), SET_STT);
    assert!(r.fake.requests().is_empty(), "nothing was asked");
    r.settings.write().unwrap().patch(json!({"voice": {"sttProvider": "groq"}})).unwrap();
    let e = r.speech.transcribe(vec![1], "audio/wav", None, None).await.unwrap_err();
    assert_eq!(e, SpeechError::Failed("Groq".into(), VoiceError::NoKey));
    assert_eq!(e.plain(), "Groq needs an API key: add it in Settings -> Voice -> Speech.");
    r.settings.write().unwrap().patch(json!({"voice": {"sttProvider": "local", "sttUrl": ""}})).unwrap();
    assert!(r.speech.transcribe(vec![1], "audio/wav", None, None).await.unwrap_err().plain().contains("needs its address"));
    assert_eq!(r.speech.missing(Kind::Tts), "", "text to speech is still set");
}

#[tokio::test]
async fn a_provider_that_cannot_do_the_kind_is_refused_by_the_settings() {
    let r = rig().await;
    let e = r.settings.write().unwrap().patch(json!({"voice": {"ttsProvider": "groq"}})).unwrap_err();
    assert!(e.contains("not a voice provider that does tts"), "{e}");
    let e = r.settings.write().unwrap().patch(json!({"voice": {"sttUrl": "ftp://x"}})).unwrap_err();
    assert!(e.contains("sttUrl"), "{e}");
}

#[tokio::test]
async fn provider_errors_become_plain_messages_that_name_the_provider() {
    let r = rig().await;
    for (status, body, has) in [(401, "{\"error\":\"invalid key sk-local-secret\"}", "did not accept the key"), (429, "{}", "used up"), (413, "x", "too long")] {
        r.fake.script.lock().unwrap().stt = (status, body.into());
        let said = r.speech.transcribe(vec![1, 2], "audio/wav", None, None).await.unwrap_err().plain();
        assert!(said.starts_with("A local server") && said.contains(has), "{status}: {said}");
        assert!(!said.contains("sk-local-secret"), "a key is never in a message");
    }
    assert_eq!(r.usage.speech_view()[0]["today"], 0, "a failed request is not counted");
}

#[tokio::test]
async fn a_server_that_is_down_is_unreachable_and_a_long_recording_is_not_sent() {
    let r = rig().await;
    r.settings.write().unwrap().patch(json!({"voice": {"sttUrl": "http://127.0.0.1:1/v1"}})).unwrap();
    assert!(r.speech.transcribe(vec![1, 2], "audio/wav", None, None).await.unwrap_err().plain().contains("not reachable"));
    let e = r.speech.transcribe(vec![1, 2], "audio/wav", None, Some(601.0)).await.unwrap_err().plain();
    assert!(e.contains("too long"), "{e}");
}

#[tokio::test]
async fn speech_comes_back_as_pcm_and_a_server_without_pcm_is_asked_for_wav() {
    let r = rig().await;
    let a = r.speech.speak("Hello there.", AudioFormat::Pcm).await.unwrap();
    assert_eq!((a.rate, a.bytes.len()), (24_000, tone(300, 24_000).len()));
    let seen = &r.fake.requests()[0];
    assert_eq!(seen.path, "/v1/audio/speech");
    let body: serde_json::Value = serde_json::from_slice(&seen.body).unwrap();
    assert_eq!(body, json!({"model": "tts-1", "input": "Hello there.", "voice": "alloy", "response_format": "pcm"}));
    // A server with no raw PCM answers 400; the retry asks for WAV and the PCM is cut out of it.
    {
        let mut s = r.fake.script.lock().unwrap();
        s.refuse_pcm = true;
        s.tts = (200, kagent_providers::voice::wav::from_pcm16(&tone(100, 22_050), 22_050));
    }
    let b = r.speech.speak("Again.", AudioFormat::Pcm).await.unwrap();
    assert_eq!((b.rate, b.bytes.len()), (22_050, tone(100, 22_050).len()));
    let wanted: Vec<String> = r.fake.requests().iter().skip(1).map(|s| serde_json::from_slice::<serde_json::Value>(&s.body).unwrap()["response_format"].as_str().unwrap().to_string()).collect();
    assert_eq!(wanted, ["pcm", "wav"], "the second call asked for pcm, was refused, and asked again for wav");
}

#[tokio::test]
async fn every_answered_request_is_counted_as_stt_or_tts_and_no_other_is() {
    let r = rig().await;
    r.speech.transcribe(vec![1, 2], "audio/wav", None, None).await.unwrap();
    r.speech.transcribe(vec![1, 2], "audio/wav", None, None).await.unwrap();
    r.speech.speak("Hi.", AudioFormat::Pcm).await.unwrap();
    let local = &r.usage.speech_view()[0];
    assert_eq!((local["id"].as_str(), local["today"].as_u64(), local["month"].as_u64()), (Some("local"), Some(3), Some(3)));
    let mut models: Vec<(String, u64)> = local["models"].as_array().unwrap().iter().map(|m| (m["model"].as_str().unwrap().to_string(), m["today"]["requests"].as_u64().unwrap())).collect();
    models.sort();
    assert_eq!(models, [("stt:whisper-1".to_string(), 2), ("tts:tts-1".to_string(), 1)]);
    assert_eq!(r.usage.view()["speech"][0]["today"], 3, "and the usage answer carries it");
}

#[tokio::test]
async fn a_key_is_never_in_an_answer_of_the_api_or_in_a_test_output() {
    let r = rig().await;
    r.speech.keys.cache_for_test("groq", "gsk_very_secret_value");
    r.speech.keys.cache_for_test("local", "sk-local-secret");
    let answer = super::http::view(&r.speech, &r.settings, r.usage.speech_view()).to_string();
    assert!(!answer.contains("very_secret") && !answer.contains("local-secret"), "{answer}");
    let has: Vec<(String, bool)> = serde_json::from_str::<serde_json::Value>(&answer).unwrap()["providers"].as_array().unwrap().iter().map(|p| (p["id"].as_str().unwrap().to_string(), p["hasKey"].as_bool().unwrap())).collect();
    let want: Vec<(String, bool)> = [("local", true), ("local-whisper", false), ("local-piper", false), ("groq", true), ("openai", false), ("deepgram", false), ("elevenlabs", false)].iter().map(|(id, k)| (id.to_string(), *k)).collect();
    assert_eq!(has, want);
    // The message of a failed request, with the key in the provider's own error text, is the same sentence with no body in it.
    r.fake.script.lock().unwrap().stt = (500, r#"{"error":{"message":"bad request from sk-local-secret"}}"#.into());
    let said = r.speech.transcribe(vec![1, 2], "audio/wav", None, None).await.unwrap_err().plain();
    assert!(said.contains("500") && said.contains("<key>") && !said.contains("sk-local-secret"), "{said}");
}

/// local-speech.md section 7: the two local engines are off until installed, and say where the owner installs them.
#[tokio::test]
async fn a_local_engine_is_refused_until_it_is_installed() {
    let r = rig().await;
    r.settings.write().unwrap().patch(json!({"voice": {"sttProvider": "local-whisper", "ttsProvider": "local-piper", "ttsVoice": ""}})).unwrap();
    for attached in [false, true] {
        if attached {
            r.speech.set_local(super::local::LocalSpeech::with(super::local::engines::Catalog::shipped(), r._dir.path().join("data/speech"), r.settings.clone()));
        }
        let heard = r.speech.transcribe(vec![1, 2], "audio/wav", None, None).await.unwrap_err();
        let said = r.speech.speak("hello", AudioFormat::Pcm).await.unwrap_err();
        for e in [heard, said] {
            assert!(matches!(e, SpeechError::NotSet(_)) && e.plain().contains("is not installed") && e.plain().contains("Settings -> Voice -> Speech"), "{e}");
        }
    }
    assert!(r.fake.requests().is_empty(), "nothing was asked of any server");
    assert!(!r._dir.path().join("data/speech").exists(), "nothing was written");
}
