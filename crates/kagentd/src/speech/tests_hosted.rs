//! Deepgram and ElevenLabs through the daemon (voice-providers.md section 10) against the fake server: the request of each of the four
//! calls, the statuses, the key in no message, the region and the voice id, the counters. FIXTURES are from documentation, not recorded.

use kagent_providers::voice::{AudioFormat, VoiceError};
use serde_json::json;

use super::fake::tone;
use super::tests::{rig, Rig};
use super::*;

const DG_KEY: &str = "dg_secret_key_0123456789";
const XI_KEY: &str = "xi_secret_key_0123456789";
// FIXTURE: from documentation, not recorded (the shape of Deepgram's pre-recorded answer).
const DG_LISTEN: &str = r#"{"metadata":{"request_id":"r1"},"results":{"channels":[{"alternatives":[{"transcript":"open the browser","confidence":0.97,"words":[]}]}]}}"#;
// FIXTURE: from documentation, not recorded (a Scribe answer).
const XI_SCRIBE: &str = r#"{"language_code":"eng","language_probability":0.98,"text":"open the browser","words":[{"text":"open","type":"word","start":0.0,"end":0.3}]}"#;

/// Both kinds set to `provider`, its key stored and its requests sent to the fake.
async fn hosted(provider: &str) -> Rig {
    let r = rig().await;
    r.speech.base_for_test(provider, &r.fake.base.replace("/v1", ""));
    r.speech.keys.cache_for_test("deepgram", DG_KEY);
    r.speech.keys.cache_for_test("elevenlabs", XI_KEY);
    let voice = if provider == "elevenlabs" { "21m00Tcm4TlvDq8ikWAM" } else { "" };
    r.settings.write().unwrap().patch(json!({"voice": {"sttProvider": provider, "sttUrl": "", "ttsProvider": provider, "ttsUrl": "", "ttsVoice": voice}})).unwrap();
    r
}

fn script(r: &Rig, stt: (u16, &str), tts: (u16, Vec<u8>)) {
    let mut s = r.fake.script.lock().unwrap();
    s.stt = (stt.0, stt.1.to_string());
    s.tts = tts;
}

#[tokio::test]
async fn deepgram_listen_sends_the_audio_with_its_type_and_the_token_header() {
    let r = hosted("deepgram").await;
    script(&r, (200, DG_LISTEN), (200, Vec::new()));
    let t = r.speech.transcribe(vec![1, 2, 3, 4], "audio/ogg; codecs=opus", None, Some(2.0)).await.unwrap();
    assert_eq!((t.text.as_str(), t.language), ("open the browser", None));
    let seen = &r.fake.requests()[0];
    assert_eq!((seen.method.as_str(), seen.path.as_str()), ("POST", "/v1/listen"));
    assert_eq!(seen.query, "model=nova-3&smart_format=true&detect_language=true");
    assert_eq!(seen.authorization.as_deref(), Some(format!("Token {DG_KEY}").as_str()), "the documented form, not Bearer");
    assert_eq!((seen.content_type.as_str(), seen.body.as_slice()), ("audio/ogg", &[1u8, 2, 3, 4][..]), "the bytes as they are, typed as they are");
    // A language the caller knows is sent instead of detection; a model the owner picked is used.
    r.settings.write().unwrap().patch(json!({"voice": {"sttModel": "nova-2"}})).unwrap();
    let t = r.speech.transcribe(vec![1, 2], "audio/wav", Some("sl"), None).await.unwrap();
    assert_eq!(t.language.as_deref(), Some("sl"));
    assert_eq!(r.fake.requests()[1].query, "model=nova-2&smart_format=true&language=sl");
}

#[tokio::test]
async fn deepgram_speak_asks_for_wav_ogg_or_mp3_and_sends_only_the_text() {
    let r = hosted("deepgram").await;
    script(&r, (200, DG_LISTEN), (200, kagent_providers::voice::wav::from_pcm16(&tone(100, 24_000), 24_000)));
    let a = r.speech.speak("Hello there.", AudioFormat::Pcm).await.unwrap();
    assert_eq!((a.format, a.rate, a.bytes.len()), (AudioFormat::Pcm, 24_000, tone(100, 24_000).len()), "the PCM is cut out of the WAV");
    script(&r, (200, DG_LISTEN), (200, b"OggS-audio".to_vec()));
    assert_eq!(r.speech.speak("Hello there.", AudioFormat::Opus).await.unwrap().bytes, b"OggS-audio");
    r.speech.speak("Hello there.", AudioFormat::Mp3).await.unwrap();
    let seen = r.fake.requests();
    let token = format!("Token {DG_KEY}");
    assert!(seen.iter().all(|s| s.method == "POST" && s.path == "/v1/speak" && s.authorization.as_deref() == Some(token.as_str()) && s.xi_api_key.is_none()));
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&seen[0].body).unwrap(), json!({"text": "Hello there."}), "the voice is part of the model");
    assert!(seen[0].content_type.starts_with("application/json"));
    let queries: Vec<&str> = seen.iter().map(|s| s.query.as_str()).collect();
    assert_eq!(queries, [
        "model=aura-2-thalia-en&encoding=linear16&container=wav&sample_rate=24000",
        "model=aura-2-thalia-en&encoding=opus&container=ogg&sample_rate=48000",
        "model=aura-2-thalia-en&encoding=mp3&bit_rate=48000",
    ]);
}

#[tokio::test]
async fn elevenlabs_speech_goes_to_its_voice_with_the_xi_header() {
    let r = hosted("elevenlabs").await;
    script(&r, (200, XI_SCRIBE), (200, b"ID3-mp3".to_vec()));
    let a = r.speech.speak("Hello there.", AudioFormat::Mp3).await.unwrap();
    assert_eq!((a.format, a.bytes.as_slice()), (AudioFormat::Mp3, &b"ID3-mp3"[..]));
    let seen = &r.fake.requests()[0];
    assert_eq!((seen.method.as_str(), seen.path.as_str(), seen.query.as_str()), ("POST", "/v1/text-to-speech/21m00Tcm4TlvDq8ikWAM", "output_format=mp3_44100_128"));
    assert_eq!((seen.xi_api_key.as_deref(), seen.authorization.as_deref()), (Some(XI_KEY), None));
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&seen.body).unwrap(), json!({"text": "Hello there.", "model_id": "eleven_multilingual_v2"}));
    // The page's PCM comes as a 24 kHz WAV; Opus is refused before any request (its container is not documented), and nothing is counted.
    script(&r, (200, XI_SCRIBE), (200, kagent_providers::voice::wav::from_pcm16(&tone(50, 24_000), 24_000)));
    assert_eq!(r.speech.speak("Hi.", AudioFormat::Pcm).await.unwrap().rate, 24_000);
    assert_eq!(r.fake.requests()[1].query, "output_format=wav_24000");
    let e = r.speech.speak("Hi.", AudioFormat::Opus).await.unwrap_err();
    assert!(e.plain().contains("MP3 is used"), "{e}");
    assert_eq!(r.fake.requests().len(), 2);
    assert_eq!(r.usage.speech_view().as_array().unwrap().iter().find(|p| p["id"] == "elevenlabs").unwrap()["today"], 2);
}

#[tokio::test]
async fn elevenlabs_scribe_is_a_multipart_with_model_file_and_language() {
    let r = hosted("elevenlabs").await;
    script(&r, (200, XI_SCRIBE), (200, Vec::new()));
    let t = r.speech.transcribe(vec![9, 8, 7], "audio/mpeg", Some("en"), Some(1.0)).await.unwrap();
    assert_eq!((t.text.as_str(), t.language.as_deref()), ("open the browser", Some("en")));
    let seen = &r.fake.requests()[0];
    assert_eq!((seen.method.as_str(), seen.path.as_str(), seen.query.as_str()), ("POST", "/v1/speech-to-text", ""));
    assert_eq!(seen.xi_api_key.as_deref(), Some(XI_KEY));
    assert!(seen.content_type.starts_with("multipart/form-data; boundary="));
    let body = seen.text();
    for field in ["name=\"model_id\"\r\n\r\nscribe_v3", "name=\"language_code\"\r\n\r\nen", "name=\"file\"; filename=\"audio.mp3\"", "Content-Type: audio/mpeg"] {
        assert!(body.contains(field), "{field} in {body}");
    }
    assert!(!body.contains("scribe_v1") && !body.contains("webhook"));
    // An empty transcript is an answer with no text, not an error.
    script(&r, (200, r#"{"text":"","words":[]}"#), (200, Vec::new()));
    assert_eq!(r.speech.transcribe(vec![1], "audio/wav", None, None).await.unwrap().text, "");
}

#[tokio::test]
async fn statuses_become_plain_sentences_and_the_key_is_in_none() {
    for provider in ["deepgram", "elevenlabs"] {
        let r = hosted(provider).await;
        let key = if provider == "deepgram" { DG_KEY } else { XI_KEY };
        let echo = format!("{{\"message\":\"rejected {key}\",\"detail\":[{{\"msg\":\"bad {key}\"}}]}}");
        let cases: [(u16, &str, &str); 7] = [
            (400, r#"{"err_code":"Bad Request","err_msg":"Invalid Request"}"#, "said: 400: Invalid Request"),
            (401, &echo, "did not accept the key"),
            (403, "{}", "did not accept the key"),
            (422, r#"{"detail":[{"loc":["body","model_id"],"msg":"unknown model","type":"value_error"}]}"#, "said: 422: unknown model"),
            (429, &echo, "used up"),
            (500, &echo, "said: 500:"),
            (503, "<html>busy</html>", "said: 503: <html>busy</html>"),
        ];
        for (status, body, has) in cases {
            script(&r, (status, body), (status, body.as_bytes().to_vec()));
            for said in [r.speech.transcribe(vec![1, 2], "audio/wav", None, None).await.unwrap_err().plain(), r.speech.speak("Hi.", AudioFormat::Mp3).await.unwrap_err().plain()] {
                assert!(said.contains(has), "{provider} {status}: {said}");
                assert!(!said.contains(key), "{provider} {status}: a key is never in a message: {said}");
            }
        }
        script(&r, (504, "Gateway Timeout"), (200, Vec::new()));
        let said = r.speech.transcribe(vec![1, 2], "audio/wav", None, None).await.unwrap_err();
        if provider == "deepgram" {
            assert!(matches!(&said, SpeechError::Failed(_, VoiceError::TooLong(m)) if m.contains("over 10 minutes")), "{said}");
        } else {
            assert_eq!(said, SpeechError::Failed("ElevenLabs".into(), VoiceError::Other("504: Gateway Timeout".into())));
        }
        assert_eq!(r.usage.speech_view().as_array().unwrap().iter().find(|p| p["id"] == provider).map_or(0, |p| p["today"].as_u64().unwrap()), 0, "a failed request is not counted");
    }
}

#[tokio::test]
async fn a_missing_key_voice_or_region_is_said_before_any_request() {
    let r = hosted("elevenlabs").await;
    r.settings.write().unwrap().patch(json!({"voice": {"ttsVoice": ""}})).unwrap();
    assert_eq!(r.speech.missing(Kind::Tts), "ElevenLabs needs a voice id: type it in Settings -> Voice -> Speech.");
    assert_eq!(r.speech.missing(Kind::Stt), "", "speech to text needs no voice");
    let r = rig().await;
    r.settings.write().unwrap().patch(json!({"voice": {"sttProvider": "deepgram", "ttsProvider": "elevenlabs", "ttsVoice": "abc"}})).unwrap();
    assert_eq!(r.speech.missing(Kind::Stt), "Deepgram needs an API key: add it in Settings -> Voice -> Speech.");
    assert_eq!(r.speech.missing(Kind::Tts), "ElevenLabs needs an API key: add it in Settings -> Voice -> Speech.");
    // A voice handed in by a tool is checked too: it never reaches the path unchecked.
    let r = hosted("elevenlabs").await;
    let e = r.speech.speak_as("Hi.", AudioFormat::Mp3, Some("../../v1/user")).await.unwrap_err();
    assert!(e.plain().contains("voice id"), "{e}");
    assert!(r.fake.requests().is_empty(), "nothing was asked");
}

#[tokio::test]
async fn elevenlabs_goes_only_to_the_documented_host_of_its_region() {
    let r = rig().await;
    r.speech.keys.cache_for_test("elevenlabs", XI_KEY);
    r.settings.write().unwrap().patch(json!({"voice": {"ttsProvider": "elevenlabs", "ttsVoice": "abc", "elevenlabsRegion": "eu"}})).unwrap();
    let picked = r.speech.pick(Kind::Tts).unwrap();
    assert!(format!("{:?}", picked.adapter).contains("https://api.eu.residency.elevenlabs.io"), "{:?}", picked.adapter);
    r.settings.write().unwrap().patch(json!({"voice": {"elevenlabsRegion": ""}})).unwrap();
    assert!(format!("{:?}", r.speech.pick(Kind::Tts).unwrap().adapter).contains("\"https://api.elevenlabs.io\""));
    assert!(!format!("{:?}", r.speech.pick(Kind::Tts).unwrap().adapter).contains(XI_KEY), "the debug line has no key");
    let d = { r.speech.keys.cache_for_test("deepgram", DG_KEY); r.settings.write().unwrap().patch(json!({"voice": {"sttProvider": "deepgram"}})).unwrap(); r.speech.pick(Kind::Stt).unwrap() };
    assert!(format!("{:?}", d.adapter).contains("\"https://api.deepgram.com\""));
}

#[tokio::test]
async fn the_api_answer_has_the_regions_and_never_a_key() {
    let r = hosted("elevenlabs").await;
    let answer = super::http::view(&r.speech, &r.settings, r.usage.speech_view());
    let text = answer.to_string();
    assert!(!text.contains(DG_KEY) && !text.contains(XI_KEY), "{text}");
    let ids: Vec<&str> = answer["providers"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["local", "local-whisper", "local-piper", "groq", "openai", "deepgram", "elevenlabs"]);
    assert_eq!(answer["elevenlabs"]["region"], "");
    let hosts: Vec<&str> = answer["elevenlabs"]["regions"].as_array().unwrap().iter().map(|x| x["host"].as_str().unwrap()).collect();
    assert_eq!(hosts, ["api.elevenlabs.io", "api.us.elevenlabs.io", "api.eu.residency.elevenlabs.io", "api.in.residency.elevenlabs.io", "api.sg.residency.elevenlabs.io"]);
    assert_eq!(answer["providers"][6]["voiceTyped"], true);
}

/// An obviously fake key, long enough to be cut in the middle.
const FAKE_KEY: &str = "FAKE-NOT-A-REAL-KEY-for-tests-only-000";

/// Whether any leading part of 8 or more characters of `key` is in `said`.
fn leaks(said: &str, key: &str) -> bool {
    (8..=key.len()).any(|n| said.contains(&key[..n]))
}

#[tokio::test]
async fn a_key_at_the_cut_of_an_error_never_leaks_in_part_for_any_provider() {
    for provider in ["local", "deepgram", "elevenlabs"] {
        let r = if provider == "local" { rig().await } else { hosted(provider).await };
        r.speech.keys.cache_for_test(provider, FAKE_KEY);
        // The key starts at character 190 of the provider's message: a cut at 200 keeps its first 10 characters.
        let msg = format!("{}{FAKE_KEY} and more", "x".repeat(190));
        for body in [json!({"error": {"message": msg}}).to_string(), json!({"message": msg}).to_string(), json!({"detail": [{"msg": msg}]}).to_string(), msg.clone()] {
            script(&r, (500, &body), (500, body.as_bytes().to_vec()));
            for said in [r.speech.transcribe(vec![1, 2], "audio/wav", None, None).await.unwrap_err().plain(), r.speech.speak("Hi.", AudioFormat::Mp3).await.unwrap_err().plain()] {
                assert!(!leaks(&said, FAKE_KEY), "{provider}: {said}");
            }
        }
        // An answer that is not JSON is shown cut at 80 characters: the key at character 70.
        let plain = format!("{}{FAKE_KEY}", "y".repeat(70));
        script(&r, (200, &plain), (200, Vec::new()));
        let said = r.speech.transcribe(vec![1, 2], "audio/wav", None, None).await.unwrap_err().plain();
        assert!(said.contains("not JSON") && !leaks(&said, FAKE_KEY), "{provider}: {said}");
    }
}

#[tokio::test]
async fn a_leading_part_of_the_key_at_the_end_of_a_message_is_cut_out() {
    let r = hosted("deepgram").await;
    r.speech.keys.cache_for_test("deepgram", FAKE_KEY);
    let picked = r.speech.pick(Kind::Stt).unwrap();
    for e in [VoiceError::Other(format!("500: rejected {}", &FAKE_KEY[..12])), VoiceError::Unreachable(format!("closed {}", &FAKE_KEY[..8])), VoiceError::TooLong(format!("x {FAKE_KEY}"))] {
        let said = picked.failed(e).plain();
        assert!(!leaks(&said, FAKE_KEY) && said.contains("<key>"), "{said}");
    }
    // Seven characters are too few to be taken for the key: an ordinary word that happens to match stays.
    assert!(picked.failed(VoiceError::Other(format!("500: {}", &FAKE_KEY[..7]))).plain().ends_with(&FAKE_KEY[..7]));
}
