//! What a pipeline session says at a pause, and the owner's answers to it (voice.md section 12, amendment 2026-12-16): a card of another
//! origin with the queue of live voice (`announce.rs`) and the rules of `card_voice.rs`. Only the card said last is answered by voice,
//! here and nowhere else (`approve::pending` does not offer it to a pipeline session's words).

use std::sync::Arc;

use serde_json::Value;
use tokio::sync::mpsc;

use super::voice::Ctl;
use crate::live::announce::{self, Announce};
use crate::live::approve;
use crate::live::card_voice::{answer, voice_of, Engine};
use crate::AppState;

/// The tick of a pipeline session's pause (the tick of live voice).
pub const TICK: std::time::Duration = std::time::Duration::from_millis(300);

/// The pause side of one pipeline session.
pub(super) struct Side {
    announce: Arc<Announce>,
}

impl Side {
    pub fn start(st: Arc<AppState>, session: String) -> Self {
        Self { announce: Announce::start_for(st, session, Engine::Pipeline) }
    }

    /// One tick: `quiet` when neither the owner nor KAgent made a sound for `announce::QUIET_FOR`.
    pub fn tick(&self, st: &AppState, session: &str, quiet: bool, ctl: &Ctl) {
        if let Some(text) = self.announce.next_say(st, quiet) {
            // A card is another question: an outcome told before is no longer what his answer is about.
            crate::live::hand_off::subject::global().end(session);
            ctl.say(text);
        }
    }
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
