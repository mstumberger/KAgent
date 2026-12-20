//! What a pipeline session says at a pause, and the owner's answers to it (voice.md section 12, amendment 2026-12-16): a card of another
//! origin with the queue of live voice (`announce.rs`) and the rules of `card_voice.rs`, then the outcome of his work with the teller of
//! live voice (`returns.rs`), its fixed sentence spoken by text to speech. Only the card said last is answered by voice, here and nowhere
//! else (`approve::pending` does not offer it to a pipeline session's words); his words after an outcome go to its subject first.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kagent_core::protocol::{Message, Via};
use serde_json::Value;
use tokio::sync::mpsc;

use super::asked::{Lost, Question};
use super::voice::Ctl;
use crate::live::announce::{self, sentence, Announce};
use crate::live::approve;
use crate::live::card_voice::{answer_about, voice_of, Engine};
use crate::live::hand_off::subject::{self, Said};
use crate::live::returns::{self, Gate, Returns, Step};
use crate::tickets::outcome::{Outcome, Outcomes};
use crate::AppState;

/// How long the owner's stored words are looked for after an outcome (they are stored before, so at once).
const FIND_WORDS: Duration = Duration::from_secs(2);

/// The tick of a pipeline session's pause (the tick of live voice).
pub const TICK: Duration = Duration::from_millis(300);

/// The pause side of one pipeline session.
pub(super) struct Side {
    announce: Arc<Announce>,
    telling: Telling,
}

/// What else holds a card or an outcome back in a tick.
#[derive(Debug, Clone, Copy)]
pub(super) struct Held {
    /// No sound of the owner or of KAgent for `announce::QUIET_FOR`.
    pub quiet: bool,
    /// A Brain turn of the session runs.
    pub busy: bool,
    /// A noise fragment waits for his yes ("Did you mean ...?").
    pub holding: bool,
}

impl Held {
    /// A card of another origin may be said: a pause, no Brain turn and no question of the gate waiting (its yes would answer the card).
    pub fn free(self) -> bool {
        self.quiet && !self.busy && !self.holding
    }
}

impl Side {
    pub fn start(st: Arc<AppState>, session: String) -> Self {
        let telling = Telling::start(st.outcomes.clone(), session.clone());
        Self { announce: Announce::start_for(st, session, Engine::Pipeline), telling }
    }

    /// One tick: what was lost since the last one, an outcome whose audio began, a card when the session is free, then an outcome when
    /// nothing holds it (the order of `returns::at_pause`).
    pub async fn tick(&self, st: &AppState, session: &str, h: Held, ctl: &Ctl) {
        if let Some(subject) = self.telling.heard(ctl) {
            returns::set_subject(st, session, subject, "").await;
        }
        match ctl.take_lost() {
            Some((Question::Card(id), Lost::Superseded | Lost::Interrupted)) => self.announce.put_back(&id),
            Some((Question::Card(id), Lost::Failed)) => self.announce.forget(&id),
            // Not heard, or overtaken: his next words are not about it.
            Some((Question::Outcome, _)) => subject::global().end(session),
            None => {}
        }
        let card = self.announce.next_card(st, h.free());
        if let Some(w) = &card {
            // A card is another question: an outcome told before is no longer what his answer is about.
            subject::global().end(session);
            if w.click {
                ctl.say(sentence(w));
            } else {
                ctl.ask(Question::Card(w.request_id.clone()), sentence(w));
            }
        }
        let question_open = returns::question_open(st, session, card.is_some(), &self.announce, h.holding);
        self.telling.step(Gate { quiet: h.quiet && card.is_none(), call_open: h.busy, question_open }, ctl);
    }
}

/// The outcomes of one pipeline session: the teller of live voice, its fixed sentence asked as a question (`Question::Outcome`).
pub(super) struct Telling {
    returns: Returns,
    /// The mark of the outcome's piece on its way (0: none), and the outcome his next words are about once its audio begins.
    on_its_way: Mutex<(u64, Option<Box<Outcome>>)>,
}

impl Telling {
    pub fn start(hub: Arc<Outcomes>, session: String) -> Self {
        Self { returns: Returns::start_spoken(hub, session), on_its_way: Mutex::new((0, None)) }
    }

    /// The audio of the outcome on its way began: it is told, and its subject (`Some(None)` for a block of several, or for an outcome
    /// a newer question overtook before this tick: nothing) is to be set now, not before: an outcome nobody heard is nobody's subject,
    /// and his words answer only the question said last.
    pub fn heard(&self, ctl: &Ctl) -> Option<Option<Box<Outcome>>> {
        let mut way = self.on_its_way.lock().unwrap();
        if !ctl.audio_began(way.0) {
            return None;
        }
        self.returns.audio();
        let mark = std::mem::take(&mut way.0);
        let subject = way.1.take();
        Some(subject.filter(|_| ctl.still_asks(mark)))
    }

    /// The next outcome, when nothing holds it.
    pub fn step(&self, gate: Gate, ctl: &Ctl) {
        if let Step::Send { text, subject } = self.returns.tick(0, gate) {
            let mark = ctl.ask(Question::Outcome, text);
            *self.on_its_way.lock().unwrap() = (mark, subject);
        }
    }
}

/// Whether the owner's words (`began`: when he began to speak, `None` typed) are about the outcome told last (later, a question, a go):
/// then they go to its subject, not the Brain. Only when the outcome is the question said last and he began after its audio began.
/// Words of another subject end it.
pub fn about_outcome(session: &str, text: &str, began: Option<Instant>, ctl: &Ctl) -> bool {
    let subjects = subject::global();
    if !subjects.waits(session) || ctl.answers(began) != Some(Question::Outcome) {
        return false;
    }
    if subject::classify(text) == Said::Other {
        subjects.end(session);
        ctl.answered();
        return false;
    }
    true
}

/// His words about the outcome, answered as `hand_off` answers them in live voice (factory.md section 6.6): stored as his voice turn
/// first, so only his own words after the outcome count; the reply is spoken and stored, and is the outcome's question again (a go is
/// read back, and only his second go starts the build).
pub async fn answer_outcome(st: &AppState, session: &str, text: &str, ctl: &Ctl) {
    ctl.answered();
    if let Err(e) = st.agent.append_external(session, vec![Message::user(text.to_string()).with_via(Via::Voice)]).await {
        tracing::warn!("pipeline voice: the owner's words about an outcome were not stored: {e:#}");
        return;
    }
    let words = text.to_string();
    let Some(reply) = subject::global().resolve(&st.desk, &st.tickets, session, &words, &|| String::new(), FIND_WORDS).await else { return };
    let json = reply.json();
    let say = json.get("say").or_else(|| json.get("output")).and_then(Value::as_str).unwrap_or_default().to_string();
    if say.is_empty() {
        return;
    }
    if let Err(e) = st.agent.append_external(session, vec![Message::assistant(say.clone(), Vec::new()).with_via(Via::Voice)]).await {
        tracing::warn!("pipeline voice: the answer about an outcome was not stored: {e:#}");
    }
    if subject::global().waits(session) {
        ctl.ask(Question::Outcome, say);
    } else {
        ctl.say(say);
    }
}

/// "wait" said alone stops a Brain turn of pipeline voice like a stop phrase (it is a no to a card in `approve`).
const WAIT: [&str; 3] = ["wait", "počakaj", "pocakaj"];

/// A stop phrase of live voice ("stop", "cancel", "never mind", ...: `approve::is_stop`), or "wait" alone, while a Brain turn runs: it
/// stops that turn, and answers no card and no outcome.
pub fn stopping(turn_runs: bool, text: &str) -> bool {
    let word = text.trim().trim_end_matches(['.', '!', ',']).to_lowercase();
    turn_runs && (approve::is_stop(text) || WAIT.contains(&word.as_str()))
}

/// Whether the owner made no sound and KAgent said nothing for `announce::QUIET_FOR`.
pub fn quiet(owner_silent_for: std::time::Duration, ctl: &Ctl) -> bool {
    owner_silent_for >= announce::QUIET_FOR && ctl.quiet_for(announce::QUIET_FOR)
}

/// The owner's words answer the card of another origin this session said last: resolved as a click on it would, with the rules of
/// pipeline voice. True when they did. Only when that card is the question said last and he began to speak after its audio began
/// (`asked.rs`; `began` is `None` for typed words). A card of the session's own that waits is a newer question: it goes first (the gate).
pub fn answer_card(st: &AppState, session: &str, text: &str, began: Option<Instant>, ctl: &Ctl, out: &mpsc::UnboundedSender<Value>) -> bool {
    let Some((id, Engine::Pipeline)) = announce::announced(session) else { return false };
    if ctl.answers(began) != Some(Question::Card(id.clone())) {
        return false;
    }
    let pending = st.agent.broker().pending();
    if pending.iter().any(|a| a.session_id == session) {
        return false;
    }
    let Some(card) = pending.iter().find(|a| a.request_id == id) else { return false };
    // The rule is read again on the card itself: one only a click answers is never answered here, whatever was said.
    let Some(said) = answer_about(voice_of(Engine::Pipeline, card, approve::full(st)), text, &approve::about(card)) else { return false };
    approve::resolve(st, card, said, text, out);
    ctl.answered();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tickets::outcome::{Event, Outcome};

    fn outcome() -> Outcome {
        Outcome {
            id: "KA-7:plan_failed:1".into(),
            key: "KA-7".into(),
            event: Event::PlanFailed,
            kind: None,
            project: None,
            ruled: false,
            sentences: ["The plan run of KA-7 failed.".into(), "No plan came back.".into(), "Plan again on the ticket when you want.".into()],
            plan_hash: None,
            security: false,
            run: None,
            at: chrono::Utc::now(),
            told: false,
            toasted: false,
        }
    }

    /// His words after an outcome go to its subject when they are about it and the outcome is the question said last; anything else ends
    /// it and goes to the Brain. Spoken words begun before its audio are not about it (no synth here: its audio never begins).
    #[tokio::test]
    async fn words_about_the_outcome_go_to_its_subject_and_others_end_it() {
        let s = "pause-about";
        let (tx, _rx) = mpsc::unbounded_channel();
        let (ctl, _pieces) = Ctl::new(tx);
        assert!(!about_outcome(s, "later", None, &ctl), "no outcome was told");
        subject::global().set(s, outcome(), Default::default());
        assert!(!about_outcome(s, "later", None, &ctl), "the outcome is not the question said last");
        ctl.ask(Question::Outcome, "The plan run of KA-7 failed.".into());
        assert!(!about_outcome(s, "go", Some(Instant::now()), &ctl), "spoken before its audio began");
        for said in ["later", "no", "what did it change?", "go", "yes"] {
            assert!(about_outcome(s, said, None, &ctl), "{said}");
        }
        ctl.say("Something newer.".into());
        assert!(!about_outcome(s, "go", None, &ctl), "a newer question was said");
        ctl.ask(Question::Outcome, "The plan run of KA-7 failed.".into());
        assert!(!about_outcome(s, "open the weather for Ljubljana tomorrow morning please", None, &ctl), "a new wish");
        assert!(!subject::global().waits(s) && !about_outcome(s, "later", None, &ctl), "the subject is gone");
    }

    #[tokio::test]
    async fn a_pause_needs_the_owner_and_kagent_silent() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let (ctl, _pieces) = Ctl::new(tx);
        assert!(quiet(announce::QUIET_FOR, &ctl) && !quiet(Duration::from_millis(1400), &ctl));
        ctl.say("a sentence".into());
        assert!(!quiet(announce::QUIET_FOR, &ctl), "a piece is being made");
    }
}
