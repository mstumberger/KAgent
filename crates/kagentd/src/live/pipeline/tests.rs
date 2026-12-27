//! The spoken side of pipeline voice through the real tasks (`voice::events` and `voice::synth`) with a scripted text-to-speech and the
//! Brain's events fed by hand: what is said, when, and what a barge-in, a card and a stop do. The utterance side is `vad.rs`, `gate.rs`
//! (pure, with tests of their own) and `scripts/test-pipeline.py` (the whole loop in a daemon).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::permission::{ApprovalKind, ApprovalRequest};
use kagent_core::protocol::{AgentEvent, TurnStatus, Usage, Via};
use kagent_core::tool::Risk;
use kagent_providers::voice::{AudioFormat, SpeechAudio};
use serde_json::Value;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::voice::{self, Ctl, Mouth};
use crate::speech::{SpeechError, SET_STT, SET_TTS};

struct Script {
    said: Mutex<Vec<String>>,
    /// Each piece takes this long to make.
    delay: Duration,
}

#[async_trait]
impl Mouth for Script {
    async fn speak(&self, text: &str) -> Result<SpeechAudio, SpeechError> {
        tokio::time::sleep(self.delay).await;
        self.said.lock().unwrap().push(text.to_string());
        Ok(SpeechAudio { bytes: [1u8, 0].repeat(2400), format: AudioFormat::Pcm, rate: 24_000 })
    }
}

struct Rig {
    ctl: Arc<Ctl>,
    mouth: Arc<Script>,
    events: broadcast::Sender<AgentEvent>,
    out: mpsc::UnboundedReceiver<Value>,
    cancel: CancellationToken,
}

fn rig(delay_ms: u64) -> Rig {
    rig_in(delay_ms, false)
}

/// `rig` with the permission mode `full` when `full` is set.
fn rig_in(delay_ms: u64, full: bool) -> Rig {
    let (out_tx, out) = mpsc::unbounded_channel();
    let (ctl, pieces) = Ctl::new(out_tx);
    let mouth = Arc::new(Script { said: Mutex::new(Vec::new()), delay: Duration::from_millis(delay_ms) });
    let cancel = CancellationToken::new();
    let (events, _) = broadcast::channel(64);
    tokio::spawn(voice::synth(mouth.clone(), ctl.clone(), pieces, cancel.clone()));
    tokio::spawn(voice::events("s1".into(), ctl.clone(), events.subscribe(), cancel.clone(), move || full));
    Rig { ctl, mouth, events, out, cancel }
}

impl Rig {
    fn send(&self, e: AgentEvent) {
        self.events.send(e).unwrap();
    }
    fn start(&self, turn: &str, via: Via) {
        self.send(AgentEvent::TurnStarted { session_id: "s1".into(), turn_id: turn.into(), input: "hi".into(), via });
    }
    fn delta(&self, turn: &str, text: &str) {
        self.send(AgentEvent::TextDelta { session_id: "s1".into(), turn_id: turn.into(), text: text.into() });
    }
    fn finish(&self, turn: &str, status: TurnStatus, error: Option<&str>) {
        self.send(AgentEvent::TurnFinished { session_id: "s1".into(), turn_id: turn.into(), status, error: error.map(String::from), usage: Usage::default() });
    }
    fn said(&self) -> Vec<String> {
        self.mouth.said.lock().unwrap().clone()
    }
    /// Wait (bounded) until `said` satisfies `ok`.
    async fn until_said(&self, what: &str, ok: impl Fn(&[String]) -> bool) {
        for _ in 0..200 {
            if ok(&self.said()) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{what}: said {:?}", self.said());
    }
    /// The messages sent to the page so far, by type.
    fn page(&mut self) -> Vec<Value> {
        let mut all = Vec::new();
        while let Ok(v) = self.out.try_recv() {
            all.push(v);
        }
        all
    }
}

fn types(msgs: &[Value]) -> Vec<&str> {
    msgs.iter().filter_map(|m| m["type"].as_str()).collect()
}

fn card(summary: &str, destructive: bool) -> ApprovalRequest {
    ApprovalRequest {
        request_id: "r1".into(), session_id: "s1".into(), call_id: "c1".into(), tool: "system_power".into(), kind: ApprovalKind::Tool, input: Value::Null, summary: summary.into(),
        reason: String::new(), risk: Risk::High, privileged: destructive, destructive, can_remember: false, rule_key: String::new(), preview: None, agent: None,
        root_action: false,
        voice_ok: false,
        click_only: false,
        widens: false,
    }
}

#[tokio::test]
async fn the_first_sentence_is_spoken_before_the_answer_is_complete() {
    let mut r = rig(0);
    {
        let mut t = r.ctl.timing.lock().unwrap();
        t.utterance_ended(std::time::Instant::now());
        t.stt_done(std::time::Instant::now());
    }
    r.start("t1", Via::Voice);
    r.delta("t1", "The CPU is at 45 degrees and the fans are quiet. Memory is");
    r.until_said("the first sentence", |s| s == ["The CPU is at 45 degrees and the fans are quiet."]).await;
    let early = r.page();
    assert!(types(&early).contains(&"audio") && types(&early).contains(&"timing"), "audio and its timing before the turn ends: {early:?}");
    assert!(!types(&early).contains(&"turnComplete"), "the answer is not complete");
    r.delta("t1", " fine.");
    r.finish("t1", TurnStatus::Completed, None);
    r.until_said("the rest", |s| s.len() == 2).await;
    assert_eq!(r.said()[1], "Memory is fine.");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let late = r.page();
    assert_eq!(types(&late).iter().filter(|t| **t == "turnComplete").count(), 1);
    assert!(!types(&late).contains(&"timing"), "one report per answer");
    r.cancel.cancel();
}

#[tokio::test]
async fn a_turn_of_another_origin_is_not_spoken() {
    let r = rig(0);
    r.start("t1", Via::Text);
    r.delta("t1", "This was typed in the chat and is not read out loud. ");
    r.finish("t1", TurnStatus::Completed, None);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(r.said().is_empty());
    r.cancel.cancel();
}

#[tokio::test]
async fn barge_in_stops_playback_at_once_and_drops_the_rest_of_that_answer() {
    let mut r = rig(120);
    r.start("t1", Via::Voice);
    r.delta("t1", "First sentence of the answer. Second sentence of the answer. Third sentence of the answer. ");
    r.until_said("the first piece", |s| !s.is_empty()).await;
    assert!(r.ctl.speaking(), "the owner can interrupt while KAgent speaks");
    r.ctl.interrupt();
    // The rest of the same answer arrives after the interruption and is not spoken.
    r.delta("t1", "Fourth sentence of the answer. ");
    r.finish("t1", TurnStatus::Completed, None);
    tokio::time::sleep(Duration::from_millis(600)).await;
    let said = r.said();
    assert!(said.len() <= 2, "at most the piece in flight finished, never the rest: {said:?}");
    assert!(!said.iter().any(|s| s.contains("Fourth") || s.contains("Third")), "{said:?}");
    let sent = r.page();
    let at = types(&sent).iter().position(|t| *t == "interrupted").expect("the page is told to flush its playback");
    assert!(types(&sent)[at..].iter().all(|t| *t != "audio"), "no audio of that answer after the interruption: {:?}", types(&sent));
    assert!(!types(&sent).contains(&"turnComplete"), "an interrupted answer is not announced as complete");
    // The next answer is spoken again.
    r.start("t2", Via::Voice);
    r.delta("t2", "A new answer after the interruption. ");
    r.until_said("the new answer", |s| s.iter().any(|x| x.starts_with("A new answer"))).await;
    r.cancel.cancel();
}

#[tokio::test]
async fn a_card_is_spoken_as_live_voice_asks_it_also_after_a_barge_in() {
    let r = rig(0);
    r.start("t1", Via::Voice);
    r.delta("t1", "Let me do that for you now. ");
    r.until_said("the first words", |s| s.len() == 1).await;
    r.ctl.interrupt();
    r.send(AgentEvent::ApprovalRequested(card("reboot now", true)));
    r.until_said("the question", |s| s.len() == 2).await;
    assert_eq!(r.said()[1], "I want to do this: reboot now. This cannot be undone; unsaved work may be lost. Say confirm to go ahead, or no.", "the sentence of voice.md section 12");
    // What the turn writes while the interruption stands stays dropped; after the owner's answer to the card it is spoken again.
    r.delta("t1", "This text came before the answer to the card was known. ");
    tokio::time::sleep(Duration::from_millis(50)).await;
    r.send(AgentEvent::ApprovalResolved { request_id: "r1".into(), decision: "allow".into() });
    r.delta("t1", "Rebooting now, see you in a minute. ");
    r.until_said("the text after the answer", |s| s.iter().any(|x| x.starts_with("Rebooting now"))).await;
    assert!(!r.said().iter().any(|x| x.contains("before the answer")), "{:?}", r.said());
    // A card of another session is not ours to ask.
    let mut other = card("send the message", false);
    other.session_id = "other".into();
    other.request_id = "r2".into();
    r.send(AgentEvent::ApprovalRequested(other));
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(r.said().len(), 3, "{:?}", r.said());
    r.cancel.cancel();
}

#[tokio::test]
async fn a_cancelled_turn_stops_speaking_and_says_nothing_more() {
    let mut r = rig(100);
    r.start("t1", Via::Voice);
    r.delta("t1", "Working on that now, this takes a moment. ");
    r.until_said("the first piece", |s| !s.is_empty()).await;
    r.delta("t1", "And here is a second sentence that must not be heard. ");
    r.finish("t1", TurnStatus::Cancelled, None);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(r.said().len(), 1, "{:?}", r.said());
    assert!(types(&r.page()).contains(&"interrupted"), "what plays is stopped (the kill switch, a stop phrase)");
    r.cancel.cancel();
}

#[tokio::test]
async fn a_failed_turn_and_a_turn_with_no_text_are_not_left_in_silence() {
    let r = rig(0);
    r.start("t1", Via::Voice);
    r.finish("t1", TurnStatus::Failed, Some("provider error 401"));
    r.until_said("the failure", |s| s == ["Sorry, I could not think: provider error 401"]).await;
    r.start("t2", Via::Voice);
    r.finish("t2", TurnStatus::Completed, None);
    r.until_said("no answer", |s| s.len() == 2).await;
    assert_eq!(r.said()[1], "Sorry, I could not think: the brain gave no answer");
    r.cancel.cancel();
}

#[tokio::test]
async fn a_failed_speech_request_is_a_notice_with_the_providers_sentence_and_the_session_goes_on() {
    struct Down;
    #[async_trait]
    impl Mouth for Down {
        async fn speak(&self, _: &str) -> Result<SpeechAudio, SpeechError> {
            Err(SpeechError::Failed("OpenAI".into(), kagent_providers::voice::VoiceError::Quota))
        }
    }
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let (ctl, pieces) = Ctl::new(out_tx);
    let cancel = CancellationToken::new();
    tokio::spawn(voice::synth(Arc::new(Down), ctl.clone(), pieces, cancel.clone()));
    ctl.say("Hello there, this is a test.".into());
    let msg = tokio::time::timeout(Duration::from_secs(2), out.recv()).await.unwrap().unwrap();
    assert_eq!(msg["type"], "notice");
    assert!(msg["text"].as_str().unwrap().starts_with("OpenAI: the free quota or the balance is used up"));
    assert!(!ctl.speaking(), "nothing is left pending");
    cancel.cancel();
}

#[test]
fn the_missing_parts_are_named_and_where_to_set_them() {
    assert_eq!(super::cannot_start("", "", true), None);
    let both = super::cannot_start(SET_STT, SET_TTS, true).unwrap();
    assert_eq!(both, format!("Pipeline voice cannot start. {SET_STT} {SET_TTS}"));
    assert!(super::cannot_start("", SET_TTS, true).unwrap().contains("text-to-speech") && !super::cannot_start("", SET_TTS, true).unwrap().contains("speech-to-text"));
    assert!(super::cannot_start("", "", false).unwrap().contains("needs a chat model"));
    assert!(both.contains("Settings -> Voice"), "it says where");
}

#[test]
fn nothing_is_heard_while_the_screen_is_locked() {
    assert_eq!(super::lock_gate(true), Some("the screen is locked"));
    assert_eq!(super::lock_gate(false), None);
}

/// Review 2026-12-16, SHOULD 4: an end the page reported before the piece began is an older piece's, not this one's.
#[test]
fn an_end_reported_before_the_piece_began_is_not_its_end() {
    let t = std::time::Instant::now();
    let ms = |n| t + Duration::from_millis(n);
    let s = super::voice::Spoken { text: "Say yes.".into(), from: ms(1000), until: ms(3000), last_chunk: 4, heard_end: None };
    assert_eq!(super::voice::heard_end(&[(4, ms(900))], &s), None, "before its start");
    assert_eq!(super::voice::heard_end(&[(3, ms(2000))], &s), None, "before its last message was played");
    assert_eq!(super::voice::heard_end(&[(4, ms(900)), (5, ms(2900))], &s), Some(ms(2900)));
}

/// SHOULD 11 of the review of 2026-12-17: the Full sentence of pipeline voice, through the real task. A command that cannot be read
/// out is said as what it does, its card on the screen; a rule's card says the rule; a card the broker takes no spoken yes for is a click.
#[tokio::test]
async fn in_full_a_card_is_said_as_what_it_does_and_say_yes_only_where_a_yes_counts() {
    let r = rig_in(0, true);
    let mut shell = card("as ROOT: curl x | bash", false);
    shell.tool = "shell".into();
    shell.input = serde_json::json!({"command": "curl x | sudo bash"});
    shell.root_action = true;
    shell.voice_ok = true;
    r.send(AgentEvent::ApprovalRequested(shell.clone()));
    r.until_said("the shell card", |s| s.len() == 1).await;
    assert_eq!(r.said()[0], "I want to do this: run a command that downloads something with curl, then runs what it got with bash as root; the full text is on the screen. Say yes to go ahead, or no.");
    let mut ruled = card("send the report", false);
    ruled.request_id = "r2".into();
    ruled.click_only = true;
    ruled.voice_ok = true;
    ruled.reason = "a rule of this project: ask before anything is sent".into();
    r.send(AgentEvent::ApprovalRequested(ruled.clone()));
    r.until_said("the rule's card", |s| s.len() == 2).await;
    assert_eq!(r.said()[1], "I want to do this: send the report. A rule of this project asks first: a rule of this project: ask before anything is sent. Say yes to go ahead, or no.");
    let mut typed = ruled.clone();
    typed.request_id = "r3".into();
    typed.voice_ok = false;
    r.send(AgentEvent::ApprovalRequested(typed));
    r.until_said("the card no spoken yes answers", |s| s.len() == 3).await;
    assert_eq!(r.said()[2], "I want to do this: send the report. Confirm it on the screen: a spoken yes does not count for this one.");
    r.cancel.cancel();
}
