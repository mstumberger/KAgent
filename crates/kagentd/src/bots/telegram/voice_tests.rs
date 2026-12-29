//! Voice notes on Telegram (bots.md section 3.1): in through the speech-to-text provider, out through text to speech when the owner spoke.
//! The speech providers are the fake of `fakes/agent/voice.rs`; Telegram is `FakeApi`. Nothing here leaves the machine.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use kagent_core::protocol::TurnStatus;

use super::tests::{now, with, CHAT};
use crate::bots::fakes::{eventually, text, voice, FakeAgent, FakeApi, FakeVoice};
use crate::bots::settings::{Pairing, VoiceReplies};
use crate::bots::telegram_api::Markup;
use crate::bots::voice_io::Heard;

fn rig(io: Arc<FakeVoice>) -> super::tests::Rig {
    let r = with(FakeAgent { voice_io: Some(io), ..Default::default() });
    r.bot.set_username("kagent_bot");
    r.bot.pair(Pairing { bot_username: "kagent_bot".into(), chat_id: CHAT, user_id: 42, first_name: "Marko".into(), paired_at: String::new() }).unwrap();
    *r.api.file.lock().unwrap() = ("voice/file_1.oga".into(), vec![1, 2, 3]);
    r
}

fn texts(api: &FakeApi) -> Vec<String> {
    api.texts()
}

#[tokio::test]
async fn a_voice_note_is_heard_by_the_provider_echoed_and_handled_as_his_text() {
    let io = FakeVoice::new("Switch the router off.");
    let r = rig(io.clone());
    r.agent.ends_with(TurnStatus::Completed, "Done.");
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert!(eventually(|| r.api.texts().contains(&"Done.".to_string())).await, "{:?}", r.api.texts());
    let sent = r.api.sent();
    assert_eq!((sent[0].text.as_str(), sent[0].markup), ("<i>heard: Switch the router off.</i>", Markup::Html), "what was heard, as it was heard, comes first");
    assert_eq!(sent[1].text, "Working on it...");
    assert_eq!(r.agent.sends()[0].1, "Switch the router off.", "the transcript is the owner's text message");
    assert_eq!(*r.api.downloads.lock().unwrap(), ["voice/file_1.oga".to_string()]);
    assert_eq!(*io.notes.lock().unwrap(), [(3, 4.0)], "the note's bytes and its length went to the provider");
}

#[tokio::test]
async fn what_he_said_is_escaped_in_the_echo() {
    let r = rig(FakeVoice::new("Is 1 < 2 & 3 > 2?"));
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert_eq!(r.api.sent()[0].text, "<i>heard: Is 1 &lt; 2 &amp; 3 &gt; 2?</i>");
}

#[tokio::test]
async fn the_answer_is_also_a_voice_note_when_he_spoke_and_never_instead_of_the_text() {
    let io = FakeVoice::new("What is the CPU temperature?");
    let r = rig(io.clone());
    r.agent.ends_with(TurnStatus::Completed, "**It is 45 C** on `coretemp`.\n\n```sh\nsensors\n```");
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert!(eventually(|| !r.api.voices.lock().unwrap().is_empty()).await, "{:?}", r.api.texts());
    // The text is there, in full, and was sent before the voice note.
    assert!(r.api.texts().iter().any(|t| t.contains("<b>It is 45 C</b>") && t.contains("sensors")), "{:?}", r.api.texts());
    assert_eq!(*io.spoken.lock().unwrap(), ["It is 45 C on coretemp. The code is on screen."], "the speakable form: no markup, no code");
    assert_eq!(*r.api.voices.lock().unwrap(), [(CHAT, 7, "audio/ogg".to_string())]);
    // A typed message after it is answered in text only (`whenSpoken`).
    r.agent.ends_with(TurnStatus::Completed, "Fine.");
    r.bot.handle(&text(2, CHAT, "and the fans?"), now(10)).await;
    assert!(eventually(|| r.api.texts().contains(&"Fine.".to_string())).await);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(r.api.voices.lock().unwrap().len(), 1, "he did not speak: no voice note");
    assert_eq!(io.spoken.lock().unwrap().len(), 1, "and no speech request was made");
}

#[tokio::test]
async fn voice_replies_always_and_never() {
    let io = FakeVoice::new("hello there");
    let r = rig(io.clone());
    *r.agent.voice_replies.lock().unwrap() = VoiceReplies::Always;
    r.agent.ends_with(TurnStatus::Completed, "Typed, answered aloud.");
    r.bot.handle(&text(1, CHAT, "say it"), now(0)).await;
    assert!(eventually(|| r.api.voices.lock().unwrap().len() == 1).await, "always: also after a typed message");
    *r.agent.voice_replies.lock().unwrap() = VoiceReplies::Never;
    r.agent.ends_with(TurnStatus::Completed, "Spoken, answered in text.");
    r.bot.handle(&voice(2, CHAT, "f1"), now(10)).await;
    assert!(eventually(|| r.api.texts().contains(&"Spoken, answered in text.".to_string())).await);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(r.api.voices.lock().unwrap().len(), 1, "never: even after a voice note");
}

#[tokio::test]
async fn only_what_completed_is_spoken_and_secrets_are_not() {
    let r = rig(FakeVoice::new("hello there"));
    let (events, _) = tokio::sync::broadcast::channel(4);
    r.bot.wire(None, events, Arc::new(|t: &str| t.replace("hunter2", "[redacted]")));
    r.agent.ends_with(TurnStatus::Failed, "");
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert!(eventually(|| r.api.texts().iter().any(|t| t.starts_with("The turn failed"))).await);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(r.api.voices.lock().unwrap().is_empty(), "a failed turn is not read out");
    // The provider is given the text after the daemon's redactor.
    let io = FakeVoice::new("hello there");
    let r = rig(io.clone());
    let (events, _) = tokio::sync::broadcast::channel(4);
    r.bot.wire(None, events, Arc::new(|t: &str| t.replace("hunter2", "[redacted]")));
    r.agent.ends_with(TurnStatus::Completed, "The password is hunter2.");
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert!(eventually(|| !r.api.voices.lock().unwrap().is_empty()).await);
    assert_eq!(*io.spoken.lock().unwrap(), ["The password is [redacted]."]);
}

#[tokio::test]
async fn no_text_to_speech_provider_leaves_the_text_alone_and_a_failure_says_why() {
    let mut io = FakeVoice::new("hello there");
    Arc::get_mut(&mut io).unwrap().tts = false;
    let r = rig(io);
    r.agent.ends_with(TurnStatus::Completed, "Only text.");
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert!(eventually(|| r.api.texts().contains(&"Only text.".to_string())).await);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(r.api.voices.lock().unwrap().is_empty() && r.api.texts().iter().all(|t| !t.contains("voice reply")), "no provider: the text stands, no complaint");

    let io = FakeVoice::new("hello there");
    *io.said.lock().unwrap() = Err("OpenAI said: 400: unsupported response_format opus".into());
    let r = rig(io);
    r.agent.ends_with(TurnStatus::Completed, "Answer.");
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert!(r.api.until(|s| s.text == "The voice reply could not be made: OpenAI said: 400: unsupported response_format opus").await, "{:?}", r.api.texts());
    assert!(r.api.texts().contains(&"Answer.".to_string()));

    let r = rig(FakeVoice::new("hello there"));
    r.api.refuse_voice.store(true, Ordering::SeqCst);
    r.agent.ends_with(TurnStatus::Completed, "Answer.");
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert!(r.api.until(|s| s.text.starts_with("The voice reply could not be sent")).await, "{:?}", r.api.texts());
}

#[tokio::test]
async fn nothing_set_is_one_line_that_says_where_and_a_provider_error_is_its_own_sentence() {
    let r = with(FakeAgent::default());
    r.bot.pair(Pairing { bot_username: "kagent_bot".into(), chat_id: CHAT, user_id: 42, first_name: "Marko".into(), paired_at: String::new() }).unwrap();
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert_eq!(texts(&r.api), ["Voice notes need a speech-to-text provider: Settings -> Voice -> Speech."], "the line replaces `not supported yet`");
    assert!(r.api.downloads.lock().unwrap().is_empty() && r.agent.sends().is_empty());

    let io = FakeVoice::new("x");
    *io.heard.lock().unwrap() = Err("Groq: the free quota or the balance is used up for now. Try later, or pick another provider.".into());
    let r = rig(io);
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert_eq!(texts(&r.api), ["Groq: the free quota or the balance is used up for now. Try later, or pick another provider."]);
    assert!(r.agent.sends().is_empty(), "no turn");
}

#[tokio::test]
async fn a_long_or_big_note_is_refused_before_it_is_downloaded() {
    let io = FakeVoice::new("x");
    let r = rig(io.clone());
    let mut long = voice(1, CHAT, "f1");
    long.message.as_mut().unwrap().voice.as_mut().unwrap().duration = 301;
    r.bot.handle(&long, now(0)).await;
    let mut big = voice(2, CHAT, "f2");
    big.message.as_mut().unwrap().voice.as_mut().unwrap().file_size = Some(21 * 1024 * 1024);
    r.bot.handle(&big, now(1)).await;
    assert_eq!(texts(&r.api), ["That voice note is longer than 5 minutes. Send a shorter one, or type it.", "That voice note is over 20 MB, which is more than Telegram lets a bot download. Send a shorter one, or type it."]);
    assert!(r.api.downloads.lock().unwrap().is_empty() && io.notes.lock().unwrap().is_empty(), "nothing downloaded, nothing sent to a provider");
    // The limit itself is allowed.
    let mut edge = voice(3, CHAT, "f3");
    edge.message.as_mut().unwrap().voice.as_mut().unwrap().duration = 300;
    r.bot.handle(&edge, now(2)).await;
    assert_eq!(io.notes.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn another_language_a_doubtful_transcript_and_an_empty_one_start_no_turn() {
    for (heard, line) in [
        (Heard { text: "Guten Tag, wie geht es dir?".into(), language: Some("german".into()), low_confidence: false }, "I did not catch that."),
        (Heard { text: "thank you for watching".into(), language: Some("en".into()), low_confidence: true }, "The voice note said nothing I could hear. Try again, or type instead."),
        (Heard { text: "  ".into(), language: None, low_confidence: false }, "The voice note said nothing I could hear. Try again, or type instead."),
    ] {
        let io = FakeVoice::new("x");
        *io.heard.lock().unwrap() = Ok(heard.clone());
        let r = rig(io);
        r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
        assert_eq!(texts(&r.api), [line], "{heard:?}");
        assert!(r.agent.sends().is_empty());
    }
    // Slovenian is the owner's own language.
    let io = FakeVoice::new("Odpri brskalnik.");
    *io.heard.lock().unwrap() = Ok(Heard { text: "Odpri brskalnik.".into(), language: Some("sl".into()), low_confidence: false });
    let r = rig(io);
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert_eq!(r.agent.sends()[0].1, "Odpri brskalnik.");
}

#[tokio::test]
async fn a_voice_note_of_a_stranger_reaches_no_provider() {
    let io = FakeVoice::new("x");
    let r = rig(io.clone());
    r.bot.handle(&voice(1, 99, "f1"), now(0)).await;
    assert!(r.api.sent().is_empty() && r.api.downloads.lock().unwrap().is_empty() && io.notes.lock().unwrap().is_empty(), "the owner-only check comes first");
}

#[tokio::test]
async fn the_gemini_model_still_reads_a_note_when_no_provider_is_set() {
    use crate::bots::fakes::FakeTranscriber;
    let r = with(FakeAgent { transcriber: Some(Arc::new(FakeTranscriber("From Gemini."))), ..Default::default() });
    r.bot.pair(Pairing { bot_username: "kagent_bot".into(), chat_id: CHAT, user_id: 42, first_name: "Marko".into(), paired_at: String::new() }).unwrap();
    *r.api.file.lock().unwrap() = ("voice/file_1.oga".into(), vec![1]);
    r.agent.ends_with(TurnStatus::Completed, "ok");
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert_eq!(r.api.sent()[0].text, "<i>heard: From Gemini.</i>");
    assert_eq!(r.agent.sends()[0].1, "From Gemini.");
}

use crate::bots::fakes::{audio, document};

#[tokio::test]
async fn an_audio_file_and_an_audio_document_are_heard_with_their_own_type() {
    let io = FakeVoice::new("Open the mail.");
    let r = rig(io.clone());
    r.agent.ends_with(TurnStatus::Completed, "ok");
    r.bot.handle(&audio(1, CHAT, "a1", Some("audio/mpeg"), Some("memo.mp3")), now(0)).await;
    r.bot.handle(&document(2, CHAT, "d1", "audio/x-m4a", "memo.m4a"), now(30)).await;
    r.bot.handle(&audio(3, CHAT, "a2", None, Some("memo.FLAC")), now(60)).await;
    assert_eq!(*io.mimes.lock().unwrap(), ["audio/mpeg", "audio/mp4", "audio/flac"], "the provider is told what it gets; nothing is converted");
    assert_eq!(*io.notes.lock().unwrap(), [(3, 90.0), (3, 0.0), (3, 90.0)], "the length is the update's, none for a document");
    assert_eq!(r.api.sent()[0].text, "<i>heard: Open the mail.</i>");
    assert_eq!(r.agent.sends()[0].1, "Open the mail.", "the transcript is the owner's message");
    assert_eq!(*r.api.downloads.lock().unwrap(), vec!["voice/file_1.oga".to_string(); 3]);
}

#[tokio::test]
async fn a_format_no_provider_takes_is_refused_by_name_before_any_download() {
    let io = FakeVoice::new("x");
    let r = rig(io.clone());
    r.bot.handle(&audio(1, CHAT, "a1", Some("audio/aac"), Some("memo.aac")), now(0)).await;
    r.bot.handle(&document(2, CHAT, "d1", "audio/amr", "memo.amr"), now(30)).await;
    let line = |f: &str| format!("That audio is in {f}, which the speech-to-text providers do not take. Send it as Ogg, MP3, M4A, FLAC or WAV, or type instead.");
    assert_eq!(texts(&r.api), [line("AAC"), line("AMR")]);
    assert!(r.api.downloads.lock().unwrap().is_empty() && io.notes.lock().unwrap().is_empty() && r.agent.sends().is_empty());
}

#[tokio::test]
async fn an_audio_file_is_capped_like_a_note_and_never_goes_to_the_gemini_fallback() {
    use crate::bots::fakes::FakeTranscriber;
    let r = rig(FakeVoice::new("x"));
    let mut long = audio(1, CHAT, "a1", Some("audio/mpeg"), None);
    long.message.as_mut().unwrap().audio.as_mut().unwrap().duration = 301;
    r.bot.handle(&long, now(0)).await;
    assert_eq!(texts(&r.api), ["That audio file is longer than 5 minutes. Send a shorter one, or type it."]);
    // No provider set: a note may still go to the Gemini model, a file may not.
    let r = with(FakeAgent { transcriber: Some(Arc::new(FakeTranscriber("From Gemini."))), ..Default::default() });
    r.bot.pair(Pairing { bot_username: "kagent_bot".into(), chat_id: CHAT, user_id: 42, first_name: "Marko".into(), paired_at: String::new() }).unwrap();
    r.bot.handle(&audio(1, CHAT, "a1", Some("audio/ogg"), None), now(0)).await;
    assert_eq!(texts(&r.api), ["Voice notes need a speech-to-text provider: Settings -> Voice -> Speech."]);
    assert!(r.api.downloads.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_stranger_gets_no_file_fetched_for_any_kind_of_clip() {
    let io = FakeVoice::new("x");
    let r = rig(io.clone());
    for (n, update) in [voice(1, 99, "f"), audio(2, 99, "a", Some("audio/mpeg"), None), document(3, 99, "d", "audio/mpeg", "a.mp3")].iter().enumerate() {
        r.bot.handle(update, now(n as u64)).await;
    }
    assert!(r.api.sent().is_empty() && r.api.downloads.lock().unwrap().is_empty() && io.notes.lock().unwrap().is_empty() && r.api.file_requests.lock().unwrap().is_empty(), "no getFile, no download, no provider");
}

#[tokio::test]
async fn a_document_that_is_not_audio_is_still_an_attachment_and_a_forwarded_clip_is_not_read() {
    let io = FakeVoice::new("x");
    let r = rig(io.clone());
    r.bot.handle(&document(1, CHAT, "d1", "application/pdf", "a.pdf"), now(0)).await;
    assert_eq!(texts(&r.api), ["I cannot read attachments here yet. Photos, voice notes and audio files work."]);
    let mut forwarded = audio(2, CHAT, "a1", Some("audio/mpeg"), None);
    forwarded.message.as_mut().unwrap().forward_date = Some(1700000000);
    r.bot.handle(&forwarded, now(30)).await;
    assert!(texts(&r.api)[1].starts_with("I do not read forwarded files"), "{:?}", texts(&r.api));
    assert!(io.notes.lock().unwrap().is_empty());
}
#[tokio::test]
async fn cards_alerts_and_the_bots_own_lines_are_never_spoken() {
    let io = FakeVoice::new("Show the alerts.");
    let r = rig(io.clone());
    r.agent.ends_with(TurnStatus::Completed, "ok");
    r.bot.handle(&voice(1, CHAT, "f1"), now(0)).await;
    assert!(eventually(|| !r.api.voices.lock().unwrap().is_empty()).await);
    // Only the answer was made into speech: the echo and the placeholder were not.
    assert_eq!(*io.spoken.lock().unwrap(), ["ok"]);
}

#[tokio::test]
async fn an_audio_file_is_answered_by_voice_too_and_never_when_the_setting_is_never() {
    let io = FakeVoice::new("What is the load?");
    let r = rig(io.clone());
    r.agent.ends_with(TurnStatus::Completed, "Low.");
    r.bot.handle(&audio(1, CHAT, "a1", Some("audio/mpeg"), Some("q.mp3")), now(0)).await;
    assert!(eventually(|| !r.api.voices.lock().unwrap().is_empty()).await, "{:?}", r.api.texts());
    assert!(r.api.texts().contains(&"Low.".to_string()), "the text stays");
    assert_eq!(*io.spoken.lock().unwrap(), ["Low."]);
}
