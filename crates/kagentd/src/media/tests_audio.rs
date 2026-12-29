//! `create_audio` and `transcribe` against the fake speech endpoints on loopback (shapes from documentation, not recorded).

use kagent_core::permission::{AllowRule, Decision, Origin, PermissionEngine, PermissionMode};
use kagent_core::session::artifacts::{ArtifactKind, MadeBy};
use kagent_core::tool::{Tool, ToolContext, ToolOutput};
use serde_json::{json, Value};

use super::audio::{CreateAudio, Transcribe};
use super::tests::{rig, Rig};

fn ctx(r: &Rig) -> ToolContext {
    let mut c = ToolContext::standalone(std::time::Duration::from_secs(30), 24_000);
    c.session_id = r.session.clone();
    c
}

fn speak_with(r: &Rig, provider: &str) {
    r.media.settings.write().unwrap().patch(json!({"voice": {"sttProvider": provider, "sttUrl": r.fake.base, "ttsProvider": provider, "ttsUrl": r.fake.base, "ttsVoice": "alloy"}})).unwrap();
}

async fn speech(r: &Rig, input: Value) -> ToolOutput {
    CreateAudio::new(r.cell.clone()).call(input, ctx(r)).await.unwrap()
}

async fn hear(r: &Rig, input: Value) -> ToolOutput {
    Transcribe::new(r.cell.clone()).call(input, ctx(r)).await.unwrap()
}

fn requests_to(r: &Rig, path: &str) -> Vec<super::fake::Seen> {
    r.fake.requests().into_iter().filter(|s| s.path.ends_with(path)).collect()
}

/// The requests of today counted for the local speech provider under models that start with `kind` (`tts:` or `stt:`).
fn counted(r: &Rig, kind: &str) -> u64 {
    let speech = r.media.usage.speech_view();
    let local = speech.as_array().unwrap().iter().find(|p| p["id"] == "local").unwrap().clone();
    local["models"].as_array().unwrap().iter().filter(|m| m["model"].as_str().unwrap().starts_with(kind)).map(|m| m["today"]["requests"].as_u64().unwrap()).sum()
}

#[tokio::test]
async fn speech_is_made_by_the_set_provider_kept_as_an_audio_artifact_and_counted() {
    let r = rig().await;
    speak_with(&r, "local");
    let out = speech(&r, json!({"text": "Hello there.", "voice": "nova"})).await;
    assert!(!out.is_error && out.content.starts_with("made speech, shown to the owner.\n::artifact{id=\""), "{}", out.content);
    assert!(out.content.contains("kind=\"audio\""));
    let seen = requests_to(&r, "/audio/speech");
    assert_eq!(seen.len(), 1);
    let body: Value = serde_json::from_slice(&seen[0].body).unwrap();
    assert_eq!((body["input"].as_str(), body["voice"].as_str(), body["response_format"].as_str()), (Some("Hello there."), Some("nova"), Some("mp3")));
    let id = out.content.split("id=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let a = r.media.sessions.artifact_ref(&r.session, &id).await.unwrap();
    assert_eq!((a.kind, a.mime.as_str(), a.made_by.provider.as_str(), a.prompt.as_deref()), (ArtifactKind::Audio, "audio/mpeg", "local", Some("Hello there.")));
    assert_eq!(counted(&r, "tts:"), 1, "counted as a text-to-speech request of the provider");
    // The voice of the setting when none is given.
    speech(&r, json!({"text": "Again."})).await;
    let body: Value = serde_json::from_slice(&requests_to(&r, "/audio/speech")[1].body).unwrap();
    assert_eq!(body["voice"], "alloy");
}

#[tokio::test]
async fn a_server_with_no_mp3_gives_wav() {
    let r = rig().await;
    speak_with(&r, "local");
    {
        let mut script = r.fake.script.lock().unwrap();
        script.refuse_mp3 = true;
        // 100 ms of silence as 24 kHz 16-bit mono WAV, which is what a server with no raw PCM answers.
        script.tts = (200, kagent_providers::voice::wav::from_pcm16(&vec![0u8; 4800], 24_000));
    }
    let out = speech(&r, json!({"text": "Hello"})).await;
    assert!(!out.is_error, "{}", out.content);
    let id = out.content.split("id=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let a = r.media.sessions.artifact_ref(&r.session, &id).await.unwrap();
    assert_eq!((a.mime.as_str(), a.seconds), ("audio/wav", Some(0.1)), "a WAV with its length");
    assert!(out.content.starts_with("made speech of 0.1 s, shown to the owner."), "{}", out.content);
    let formats: Vec<String> = requests_to(&r, "/audio/speech").iter().map(|s| serde_json::from_slice::<Value>(&s.body).unwrap()["response_format"].as_str().unwrap().to_string()).collect();
    assert_eq!(formats, ["mp3", "pcm"], "mp3 first, then the raw PCM, which the provider layer reads from a WAV and the tool keeps as one");
}

#[tokio::test]
async fn the_checks_come_first() {
    let r = rig().await;
    speak_with(&r, "local");
    for (input, has) in [(json!({"text": ""}), "the text is empty"), (json!({"text": "x".repeat(1501)}), "over 1500 characters"), (json!({"text": "hi", "x": 1}), "the arguments are wrong")] {
        let out = speech(&r, input).await;
        assert!(out.is_error && out.content.starts_with("not done: ") && out.content.contains(has), "{has}: {}", out.content);
    }
    r.media.settings.write().unwrap().patch(json!({"voice": {"ttsProvider": ""}})).unwrap();
    let out = speech(&r, json!({"text": "hi"})).await;
    assert!(out.content.contains("No text-to-speech provider is set") && out.content.contains("ask the owner to set the provider in Settings -> Voice -> Speech"), "{}", out.content);
    speak_with(&r, "local");
    r.fake.script.lock().unwrap().tts = (401, b"{}".to_vec());
    let out = speech(&r, json!({"text": "hi"})).await;
    assert!(out.is_error && out.content.contains("did not accept the key"), "{}", out.content);
}

#[tokio::test]
async fn a_transcript_has_the_language_and_a_note_when_the_provider_heard_little() {
    let r = rig().await;
    speak_with(&r, "local");
    let a = r.media.sessions.put_artifact(&r.session, b"OggS\0\x02xxxxxxxxxxxxxxxx".to_vec(), MadeBy::upload(), None, Some("note.ogg".into())).await.unwrap();
    let out = hear(&r, json!({"audio": a.id, "language": "en"})).await;
    assert!(!out.is_error && out.content == format!("{}\nTranscript (language: en):\nopen the browser", super::audio::UNTRUSTED_AUDIO), "{}", out.content);
    let seen = &requests_to(&r, "/audio/transcriptions")[0];
    assert!(seen.text().contains("name=\"language\"\r\n\r\nen") && seen.text().contains("filename=\"audio.ogg\""), "{}", seen.text());
    assert_eq!(counted(&r, "stt:"), 1);
    r.fake.script.lock().unwrap().stt = (200, r#"{"language":"english","duration":3.0,"text":"Thank you.","segments":[{"avg_logprob":-1.4,"no_speech_prob":0.92}]}"#.into());
    let out = hear(&r, json!({"audio": a.id})).await;
    assert!(out.content.contains("Thank you.") && out.content.contains("Low confidence: the provider heard little or no speech; check it before relying on it."), "{}", out.content);
    // What is not an audio file of this conversation is not sent anywhere.
    let img = r.media.sessions.put_artifact(&r.session, super::fake::png(8, 8), MadeBy::upload(), None, None).await.unwrap();
    let before = r.fake.requests().len();
    for id in [img.id.as_str(), "nope", "../x"] {
        let out = hear(&r, json!({"audio": id})).await;
        assert!(out.is_error && out.content.contains("no audio file") && out.content.contains("in this conversation"), "{}", out.content);
    }
    assert_eq!(r.fake.requests().len(), before, "nothing went out");
}

#[tokio::test]
async fn a_cloud_provider_asks_the_first_time_and_a_local_one_does_not() {
    let r = rig().await;
    speak_with(&r, "openai");
    r.media.speech.keys().cache_for_test("openai", "sk-test-0123456789");
    let say = CreateAudio::new(r.cell.clone());
    let listen = Transcribe::new(r.cell.clone());
    let a = say.assess(&json!({"text": "Hello"}));
    assert!(a.summary.contains("5 characters aloud with OpenAI") && a.summary.contains("the text goes there") && a.ask_first && a.needs_approval, "{}", a.summary);
    let b = listen.assess(&json!({"audio": "abc"}));
    assert!(b.summary.contains("transcribe audio abc with") && b.summary.contains("the audio goes there") && b.ask_first, "{}", b.summary);
    // A hosted provider has a fixed list of voices: another is refused before a request. A local server may have any.
    let out = speech(&r, json!({"text": "Hello", "voice": "nobody"})).await;
    assert!(out.is_error && out.content.contains("OpenAI has no voice 'nobody'") && out.content.contains("use one of alloy"), "{}", out.content);
    assert!(r.fake.requests().is_empty());
    let preview = say.preview(&json!({"text": "Hello"}), &ctx(&r)).await.unwrap();
    assert!(preview.contains("Provider: OpenAI") && preview.contains("Hello"), "{preview}");
    let engine = PermissionEngine::new(PermissionMode::Ask, vec![]);
    assert!(matches!(engine.evaluate_from("s1", "create_audio", &a, Origin::Chat), Decision::Ask { .. }));
    engine.add_session_rule("s1", AllowRule { tool: "create_audio".into(), prefix: a.rule_key.clone() });
    assert!(matches!(engine.evaluate_from("s1", "create_audio", &say.assess(&json!({"text": "More"})), Origin::Chat), Decision::Allow { .. }));
    assert!(matches!(engine.evaluate_from("s1", "create_audio", &a, Origin::Voice), Decision::Ask { .. }));
    speak_with(&r, "local");
    let a = say.assess(&json!({"text": "Hello"}));
    assert!(a.summary.contains("on this machine") && !a.needs_approval && !a.ask_first, "{}", a.summary);
    assert!(matches!(PermissionEngine::new(PermissionMode::Ask, vec![]).evaluate_from("s1", "create_audio", &a, Origin::Chat), Decision::Allow { .. }));
}

/// `provider` (Deepgram or ElevenLabs) answers at the fake, with a fake key and a voice id.
fn hosted(r: &Rig, provider: &str) {
    r.media.speech.base_for_test(provider, &r.fake.base.replace("/v1", ""));
    r.media.speech.keys().cache_for_test(provider, "FAKE-NOT-A-REAL-KEY-media-tests");
    r.media.settings.write().unwrap().patch(json!({"voice": {"ttsProvider": provider, "ttsUrl": "", "ttsVoice": if provider == "elevenlabs" { "abc" } else { "" }}})).unwrap();
}

#[tokio::test]
async fn a_refused_elevenlabs_or_deepgram_call_is_not_asked_again_as_pcm() {
    for (provider, path, status, body) in [("elevenlabs", "/v1/text-to-speech/abc", 422, r#"{"detail":[{"msg":"unknown model"}]}"#), ("deepgram", "/v1/speak", 400, r#"{"err_msg":"unknown model"}"#)] {
        let r = rig().await;
        hosted(&r, provider);
        r.fake.script.lock().unwrap().tts = (status, body.as_bytes().to_vec());
        let out = speech(&r, json!({"text": "Hello"})).await;
        assert!(out.is_error && out.content.contains("unknown model"), "{provider}: {}", out.content);
        assert_eq!(requests_to(&r, path).len(), 1, "{provider}: one request, no second one as PCM");
    }
}

#[tokio::test]
async fn a_voice_the_provider_cannot_use_is_said_not_dropped() {
    let r = rig().await;
    hosted(&r, "deepgram");
    let out = speech(&r, json!({"text": "Hello", "voice": "nova"})).await;
    assert!(out.is_error && out.content.starts_with("not done: ") && out.content.contains("Deepgram") && out.content.contains("part of the model"), "{}", out.content);
    assert!(requests_to(&r, "/v1/speak").is_empty(), "nothing was asked");
}
