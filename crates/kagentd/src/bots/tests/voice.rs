//! Voice notes through the whole bot (bots.md section 3.1, T2): what leaves the machine and what stays on it.

use super::*;
use crate::bots::fakes::{audio, voice, FakeVoice};

/// A key a provider might hold; it must never be in what the owner sees.
const KEY: &str = "gsk_fake_provider_key_0123456789";

#[tokio::test]
async fn the_bot_token_and_a_provider_key_are_in_no_message_and_no_clip_is_kept_on_disk() {
    let io = FakeVoice::new("x");
    // A provider's sentence that names the bot token; the key is never given to the bot at all (`Speech` keeps it).
    *io.heard.lock().unwrap() = Err(format!("The provider said no to https://api.telegram.org/bot{TOKEN}/getFile"));
    let r = rig_with(FakeAgent { voice_io: Some(io.clone()), ..Default::default() }).await.paired(json!({})).await;
    *r.api.file.lock().unwrap() = ("voice/file_1.oga".into(), vec![1, 2, 3]);
    r.api.update(voice(80, 42, "f1"));
    assert!(r.api.until(|s| s.text.contains("The provider said no")).await, "{:?}", r.api.sent());
    r.api.update(audio(81, 42, "a1", Some("audio/mpeg"), None));
    assert!(eventually(|| io.notes.lock().unwrap().len() == 2).await);
    for sent in r.api.sent() {
        assert!(!sent.text.contains(TOKEN) && !sent.text.contains(KEY), "{}", sent.text);
    }
    assert!(r.api.texts().iter().any(|t| t.contains("[redacted]")), "{:?}", r.api.texts());
    // Nothing of a clip is written under the bot's folder: the bytes stay in memory.
    let files: Vec<String> = std::fs::read_dir(r.dir.path()).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert!(files.iter().all(|f| !f.contains("ogg") && !f.contains("oga") && !f.contains("mp3") && !f.contains("voice") && !f.contains("audio")), "{files:?}");
}
