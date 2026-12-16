//! What a pipeline session says at a pause, and the owner's answers to it (voice.md section 12, amendment 2026-12-16): a card of another
//! origin with the queue of live voice (`announce.rs`) and the rules of `card_voice.rs`, then the outcome of his work with the teller of
//! live voice (`returns.rs`), its fixed sentence spoken by text to speech. Only the card said last is answered by voice, here and nowhere
//! else (`approve::pending` does not offer it to a pipeline session's words); his words after an outcome go to its subject first.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kagent_core::protocol::{Message, Via};
use serde_json::Value;
use tokio::sync::mpsc;

use super::voice::Ctl;
use crate::live::announce::{self, Announce};
use crate::live::approve;
use crate::live::card_voice::{answer, voice_of, Engine};
use crate::live::hand_off::subject::{self, Said};
use crate::live::returns::{self, Gate, Returns, Step};
use crate::AppState;

/// How long the owner's stored words are looked for after an outcome (they are stored before, so at once).
const FIND_WORDS: Duration = Duration::from_secs(2);

/// The tick of a pipeline session's pause (the tick of live voice).
pub const TICK: std::time::Duration = std::time::Duration::from_millis(300);

/// The pause side of one pipeline session.
pub(super) struct Side {
    announce: Arc<Announce>,
    returns: Returns,
    /// The mark of the outcome's piece on its way (0: none): told when its audio begins.
    on_its_way: Mutex<u64>,
}

/// What else holds an outcome back in a tick.
pub(super) struct Held {
    /// No sound of the owner or of KAgent for `announce::QUIET_FOR`.
    pub quiet: bool,
    /// A Brain turn of the session runs.
    pub busy: bool,
    /// A noise fragment waits for his yes.
    pub holding: bool,
}

impl Side {
    pub fn start(st: Arc<AppState>, session: String) -> Self {
        let returns = Returns::start_spoken(st.outcomes.clone(), session.clone());
        Self { announce: Announce::start_for(st, session, Engine::Pipeline), returns, on_its_way: Mutex::new(0) }
    }

    /// One tick: a card at a pause, then an outcome when nothing holds it (the order of `returns::at_pause`).
    pub async fn tick(&self, st: &AppState, session: &str, h: Held, ctl: &Ctl) {
        {
            let mut mark = self.on_its_way.lock().unwrap();
            if ctl.audio_began(*mark) {
                self.returns.audio();
                *mark = 0;
            }
        }
        let card = self.announce.next_say(st, h.quiet);
        if let Some(text) = &card {
            // A card is another question: an outcome told before is no longer what his answer is about.
            subject::global().end(session);
            ctl.say(text.clone());
        }
        let question_open = returns::question_open(st, session, card.is_some(), &self.announce, h.holding);
        let gate = Gate { quiet: h.quiet && card.is_none(), call_open: h.busy, question_open };
        if let Step::Send { text, subject } = self.returns.tick(0, gate) {
            returns::set_subject(st, session, subject, "").await;
            *self.on_its_way.lock().unwrap() = ctl.say_marked(text);
        }
    }
}

/// Whether the owner's words are about the outcome told last (later, a question, a go): then they go to its subject, not the Brain.
/// Words of another subject end it.
pub fn about_outcome(session: &str, text: &str) -> bool {
    let subjects = subject::global();
    if !subjects.waits(session) {
        return false;
    }
    if subject::classify(text) == Said::Other {
        subjects.end(session);
        return false;
    }
    true
}

/// His words about the outcome, answered as `hand_off` answers them in live voice (factory.md section 6.6): stored as his voice turn
/// first, so only his own words after the outcome count; the reply is spoken and stored. The go is read back, and only his second go
/// starts the build.
pub async fn answer_outcome(st: &AppState, session: &str, text: &str, ctl: &Ctl) {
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
    ctl.say(say);
}

/// Whether the owner made no sound and KAgent said nothing for `announce::QUIET_FOR`.
pub fn quiet(owner_silent_for: std::time::Duration, ctl: &Ctl) -> bool {
    owner_silent_for >= announce::QUIET_FOR && ctl.quiet_for(announce::QUIET_FOR)
}

/// The owner's words answer the card of another origin this session said last: resolved as a click on it would, with the rules of
/// pipeline voice. True when they did. A card of the session's own that waits is the question asked after it: it goes first (the gate).
pub fn answer_card(st: &AppState, session: &str, text: &str, out: &mpsc::UnboundedSender<Value>) -> bool {
    let Some((id, Engine::Pipeline)) = announce::announced(session) else { return false };
    let pending = st.agent.broker().pending();
    if pending.iter().any(|a| a.session_id == session) {
        return false;
    }
    let Some(card) = pending.iter().find(|a| a.request_id == id) else { return false };
    // The rule is read again on the card itself: one only a click answers is never answered here, whatever was said.
    let Some(said) = answer(voice_of(Engine::Pipeline, card), text) else { return false };
    approve::resolve(st, card, said, text, out);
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

    /// His words after an outcome go to its subject when they are about it; anything else ends it and goes to the Brain.
    #[test]
    fn words_about_the_outcome_go_to_its_subject_and_others_end_it() {
        let s = "pause-about";
        assert!(!about_outcome(s, "later"), "no outcome was told");
        subject::global().set(s, outcome(), Default::default());
        for said in ["later", "no", "what did it change?", "go", "yes"] {
            assert!(about_outcome(s, said), "{said}");
        }
        assert!(!about_outcome(s, "open the weather for Ljubljana tomorrow morning please"), "a new wish");
        assert!(!subject::global().waits(s) && !about_outcome(s, "later"), "the subject is gone");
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
