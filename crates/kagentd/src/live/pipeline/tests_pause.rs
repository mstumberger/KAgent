//! The pause side of pipeline voice (voice.md section 12, amendment 2026-12-16, and section 15.7) through the real `Ctl` and `synth`
//! with a scripted text to speech and an outcome hub in a temporary folder: a card at a free pause only, the away block first, an
//! outcome told and made his subject when its audio begins (not when it is queued), held while a question is open, and an outcome cut
//! off before it was heard answers nothing.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use kagent_providers::voice::{AudioFormat, SpeechAudio};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::asked::{Lost, Question};
use super::pause::{stopping, Held, Telling};
use super::voice::{self, Ctl, Mouth};
use crate::live::returns::Gate;
use crate::speech::SpeechError;
use crate::tickets::outcome::{Event, Outcome, Outcomes};

/// Each piece is made in `delay` and is half a second of audio.
struct Slow {
    delay: Duration,
    said: Mutex<Vec<String>>,
}

#[async_trait]
impl Mouth for Slow {
    async fn speak(&self, text: &str) -> Result<SpeechAudio, SpeechError> {
        tokio::time::sleep(self.delay).await;
        self.said.lock().unwrap().push(text.to_string());
        Ok(SpeechAudio { bytes: [1u8, 0].repeat(12_000), format: AudioFormat::Pcm, rate: 24_000 })
    }
}

fn outcome(key: &str, toasted: bool) -> Outcome {
    Outcome {
        id: format!("{key}:plan_ready:1"),
        key: key.into(),
        event: Event::PlanReady,
        kind: None,
        project: None,
        ruled: false,
        sentences: [format!("The plan of {key} is ready."), "Not checked.".into(), "Say go to build it.".into()],
        plan_hash: None,
        security: false,
        run: None,
        at: chrono::Utc::now(),
        told: false,
        toasted,
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    hub: Arc<Outcomes>,
    ctl: Arc<Ctl>,
    mouth: Arc<Slow>,
    cancel: CancellationToken,
}

fn rig(list: &[Outcome], delay_ms: u64) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("outcomes.json");
    std::fs::write(&file, serde_json::to_vec(list).unwrap()).unwrap();
    let (events, _) = tokio::sync::broadcast::channel(16);
    let hub = Outcomes::new(crate::tickets::Tickets::new(dir.path().join("tickets"), events.clone()), events, file);
    let (out, _) = mpsc::unbounded_channel();
    let (ctl, pieces) = Ctl::new(out);
    let mouth = Arc::new(Slow { delay: Duration::from_millis(delay_ms), said: Mutex::new(Vec::new()) });
    let cancel = CancellationToken::new();
    tokio::spawn(voice::synth(mouth.clone(), ctl.clone(), pieces, cancel.clone()));
    Rig { _dir: dir, hub, ctl, mouth, cancel }
}

async fn wait_for(what: impl Fn() -> bool) {
    for _ in 0..200 {
        if what() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("it did not happen in time");
}

/// Review fault 2: a card is never said while a Brain turn runs or a "Did you mean ...?" waits, since his yes would answer the card.
#[test]
fn a_card_is_said_only_at_a_pause_with_no_turn_and_no_question_of_the_gate() {
    let held = |quiet, busy, holding| Held { quiet, busy, holding };
    assert!(held(true, false, false).free());
    for h in [held(false, false, false), held(true, true, false), held(true, false, true), held(true, true, true)] {
        assert!(!h.free(), "{h:?}");
    }
}

/// Review fault 3 and the away block: the outcome is told and becomes his subject when its audio begins, not when it is queued; a word
/// he began before that audio is no answer to it; the block of "while you were away" comes first.
#[tokio::test]
async fn the_away_block_comes_first_and_an_outcome_is_told_and_his_subject_when_its_audio_begins() {
    let r = rig(&[outcome("KA-1", true), outcome("KA-2", true), outcome("KA-3", false)], 60);
    let telling = Telling::start(r.hub.clone(), "pause-away".into());
    telling.step(Gate::open(), &r.ctl);
    let queued = Instant::now();
    assert!(telling.heard(&r.ctl).is_none(), "queued, not heard");
    assert_eq!(r.ctl.answers(Some(queued)), None, "his yes before the audio answers nothing");
    wait_for(|| telling.heard(&r.ctl).is_some_and(|subject| subject.is_none())).await;
    assert!(r.mouth.said.lock().unwrap()[0].starts_with("While you were away:"), "{:?}", r.mouth.said.lock().unwrap());
    assert_eq!(r.ctl.answers(Some(Instant::now() + Duration::from_millis(600))), Some(Question::Outcome));
    // KA-3 follows at the next pause; its subject is the outcome itself.
    r.ctl.answered();
    tokio::time::sleep(Duration::from_millis(600)).await;
    telling.step(Gate::open(), &r.ctl);
    wait_for(|| r.mouth.said.lock().unwrap().len() == 2).await;
    let subject = loop {
        if let Some(s) = telling.heard(&r.ctl) {
            break s;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    assert_eq!(subject.map(|o| o.key), Some("KA-3".to_string()));
    r.cancel.cancel();
}

/// Nothing is told while a question is open, over speech, or while a Brain turn runs.
#[tokio::test]
async fn an_outcome_is_held_while_a_question_is_open_or_the_session_is_not_quiet() {
    let r = rig(&[outcome("KA-1", false)], 0);
    let telling = Telling::start(r.hub.clone(), "pause-held".into());
    for gate in [Gate { question_open: true, ..Gate::open() }, Gate { quiet: false, ..Gate::open() }, Gate { call_open: true, ..Gate::open() }] {
        telling.step(gate, &r.ctl);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(r.mouth.said.lock().unwrap().is_empty(), "{gate:?}");
    }
    telling.step(Gate::open(), &r.ctl);
    wait_for(|| r.mouth.said.lock().unwrap().len() == 1).await;
    r.cancel.cancel();
}

/// Review fault 3: a barge-in that cuts the outcome before its end leaves nothing for his words to answer, and the pause side is told
/// once (it ends the subject).
#[tokio::test]
async fn an_outcome_cut_off_before_it_was_heard_takes_none_of_his_words() {
    let r = rig(&[outcome("KA-1", false)], 0);
    let telling = Telling::start(r.hub.clone(), "pause-cut".into());
    telling.step(Gate::open(), &r.ctl);
    wait_for(|| telling.heard(&r.ctl).is_some()).await;
    let began = Instant::now();
    r.ctl.interrupt();
    assert_eq!(r.ctl.answers(Some(began)), None);
    assert_eq!(r.ctl.answers(None), None);
    assert_eq!(r.ctl.take_lost(), Some((Question::Outcome, Lost::Interrupted)));
    assert_eq!(r.ctl.take_lost(), None);
    r.cancel.cancel();
}

/// Review item 6: a stop word or "wait" while a Brain turn speaks stops the turn and denies no card.
#[test]
fn a_stop_word_while_a_turn_runs_stops_it_and_answers_nothing_else() {
    for word in ["stop", "cancel", "Stop that!", "never mind", "ustavi", "wait", "Wait.", "počakaj"] {
        assert!(stopping(true, word), "{word}");
        assert!(!stopping(false, word), "{word}: with no turn it may answer the question");
    }
    assert!(!stopping(true, "yes") && !stopping(true, "approve") && !stopping(true, "wait for the build to finish"));
}

/// Review item 6: the outcome's audio began, but a newer question was said before the tick saw it: it is told, and his words are not
/// about it (its subject is not set).
#[tokio::test]
async fn an_outcome_overtaken_before_the_tick_is_told_but_is_no_subject() {
    let r = rig(&[outcome("KA-1", false)], 0);
    let telling = Telling::start(r.hub.clone(), "pause-overtaken".into());
    telling.step(Gate::open(), &r.ctl);
    wait_for(|| r.mouth.said.lock().unwrap().len() == 1).await;
    wait_for(|| r.ctl.answers(None) == Some(Question::Outcome) && r.ctl.spoken().len() == 1).await;
    r.ctl.say("A newer question?".into());
    let told = telling.heard(&r.ctl).expect("its audio began: told");
    assert!(told.is_none(), "overtaken: no subject");
    r.cancel.cancel();
}
