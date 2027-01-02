//! Work the owner stopped stays stopped until the owner asks (agent-loop.md H.2a). The pause is `lastTurn.paused`, set when the OWNER
//! stopped a turn (`Agent::stop_by_owner`, stop-all) in a conversation of theirs. The next turn is judged by who sent it first: a turn
//! that is not the owner's (a task, a report, a mailbox message) is words only and never ends the pause; the owner's small talk is words
//! only too; anything else the owner says gets tools and the note, and ends it.

use std::sync::atomic::Ordering;

use super::notes::HEADER;
use super::state::{SessionState, TurnInput};
use crate::protocol::{Message, Via};
use crate::session::last_turn::LastTurn;
use crate::session::SessionOrigin;
use crate::unasked::is_small_talk;

/// The pause of the running turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Pause {
    /// Nothing was stopped, or the owner went on (a retry).
    #[default]
    Off,
    /// The work was stopped; the turn has not judged who sent it yet.
    Stopped,
    /// A turn that is not the owner's: words only with the note, the pause goes on after it.
    Kept,
    /// The owner wrote something that is not small talk: the note, tools as always; the pause ends.
    Told,
    /// The owner's small talk: the note, no tools, every call refused; the pause goes on.
    WordsOnly,
}

/// The owner's own channels: only words that came this way can end or change a pause.
fn owners(via: Via) -> bool {
    matches!(via, Via::Text | Via::Voice | Via::Telegram)
}

impl Pause {
    /// When a turn begins: the turn before it left the work paused.
    pub(super) fn at_start(last: Option<&LastTurn>) -> Self {
        if last.is_some_and(|l| l.paused) {
            Pause::Stopped
        } else {
            Pause::Off
        }
    }

    /// What this turn does with a pause: who sent it first, then the owner's words.
    pub(super) fn of_turn(self, input: &TurnInput) -> Self {
        if self != Pause::Stopped {
            return self;
        }
        if !owners(input.via) {
            return Pause::Kept;
        }
        if input.resume {
            return Pause::Off;
        }
        if is_small_talk(&input.text) {
            Pause::WordsOnly
        } else {
            Pause::Told
        }
    }

    /// A message queued into a running words-only turn, read at the next request: the owner's words are judged again.
    pub(super) fn on_queued(self, input: &TurnInput) -> Self {
        if !matches!(self, Pause::WordsOnly | Pause::Kept) || !owners(input.via) {
            return self;
        }
        if is_small_talk(&input.text) {
            Pause::WordsOnly
        } else {
            Pause::Told
        }
    }

    /// No tools are offered and every call is refused.
    pub(super) fn words_only(self) -> bool {
        matches!(self, Pause::Kept | Pause::WordsOnly)
    }

    /// The pause goes on after this turn (`lastTurn.paused`).
    pub(super) fn carries(self) -> bool {
        matches!(self, Pause::Stopped | Pause::Kept | Pause::WordsOnly)
    }

    /// The note at the turn's first request.
    pub(super) fn note(self) -> Option<Message> {
        matches!(self, Pause::Told | Pause::WordsOnly | Pause::Kept).then(|| {
            Message::user(format!("{HEADER}\n- The owner stopped the previous turn of this conversation. That work is paused: do not continue it, and do not act on the task file or the todo list, unless this message asks for it. If this message is a greeting or does not ask for anything, answer it in words and add one line that the stopped work can be resumed when the owner asks.")).with_via(Via::Note)
        })
    }
}

/// The pause of a running turn and its note, stored once a turn.
pub(super) struct TurnPause {
    pause: Pause,
    told: bool,
}

impl TurnPause {
    /// At the turn's start: the pause `turn_began` read, judged by who sent the turn and the owner's words.
    pub(super) fn begin(state: &SessionState, input: &TurnInput) -> Self {
        let mut p = state.pause.lock().unwrap();
        *p = p.of_turn(input);
        Self { pause: *p, told: false }
    }

    /// The owner's message read into a words-only turn is judged again: a task turns the tools on from this request.
    pub(super) fn queued(&mut self, state: &SessionState, input: &TurnInput) {
        self.pause = self.pause.on_queued(input);
        *state.pause.lock().unwrap() = self.pause;
    }

    /// No tools are offered and every call is refused.
    pub(super) fn words_only(&self) -> bool {
        self.pause.words_only()
    }

    /// The note before the first request, once: a retry of that request (`iteration -= 1`) does not store it again.
    pub(super) fn note_due(&mut self, iteration: usize) -> Option<Message> {
        let note = self.pause.note().filter(|_| iteration == 1 && !self.told)?;
        self.told = true;
        Some(note)
    }
}

/// Only the owner's conversations are paused (a task's, an alert's, a subagent's or a workflow's session never is).
pub(super) fn pausable(origin: &SessionOrigin) -> bool {
    matches!(origin, SessionOrigin::Chat | SessionOrigin::Voice | SessionOrigin::Telegram)
}

impl super::Agent {
    /// The owner's Stop of a conversation (`POST /api/sessions/:id/cancel`): the turn is cancelled and its work is paused.
    /// A Stop that cancelled nothing leaves no mark, so a later cancel that is not the owner's pauses nothing.
    pub async fn stop_by_owner(&self, session_id: &str) -> bool {
        let Ok(state) = self.state(session_id).await else { return false };
        let marked = pausable(&state.meta.lock().await.origin);
        if marked {
            state.owner_stop.store(true, Ordering::Relaxed);
        }
        let cancelled = self.cancel(session_id).await;
        if marked && !cancelled {
            state.owner_stop.store(false, Ordering::Relaxed);
        }
        cancelled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::last_turn::LastStatus;

    fn input(text: &str, via: Via) -> TurnInput {
        TurnInput { text: text.into(), via, system_suffix: None, images: Vec::new(), resume: false, after_limit: false, by_owner: false, diagram_edit: None, remote: None, words: None }
    }

    fn last(status: LastStatus, paused: bool) -> LastTurn {
        LastTurn { turn_id: "t".into(), status, error: None, class: None, model: String::new(), at: chrono::Utc::now(), paused, by_owner: false, started_by: None }
    }

    #[test]
    fn only_the_mark_pauses_not_a_cancel_by_itself() {
        assert_eq!(Pause::at_start(Some(&last(LastStatus::Cancelled, true))), Pause::Stopped);
        assert_eq!(Pause::at_start(Some(&last(LastStatus::Failed, true))), Pause::Stopped, "a restart keeps a carried pause");
        for s in [LastStatus::Cancelled, LastStatus::Failed, LastStatus::Completed, LastStatus::Running] {
            assert_eq!(Pause::at_start(Some(&last(s, false))), Pause::Off, "{s:?}: a cancel that was not the owner's Stop");
        }
        assert_eq!(Pause::at_start(None), Pause::Off);
    }

    #[test]
    fn who_sent_it_decides_first_then_the_owners_words() {
        let s = Pause::Stopped;
        assert_eq!(s.of_turn(&input("sup", Via::Text)), Pause::WordsOnly);
        assert_eq!(s.of_turn(&input("hey", Via::Telegram)), Pause::WordsOnly);
        for told in ["continue with the task", "do not continue that, just tell me what happened", "should we continue?", "fix the build"] {
            assert_eq!(s.of_turn(&input(told, Via::Voice)), Pause::Told, "{told}");
        }
        for via in [Via::Task, Via::Agent, Via::Watch, Via::Note] {
            assert_eq!(s.of_turn(&input("Continue monitoring the disk", via)), Pause::Kept, "{via:?}: not the owner's words");
            assert_eq!(s.of_turn(&TurnInput { resume: true, ..input("go on", via) }), Pause::Kept, "{via:?}");
        }
        assert_eq!(s.of_turn(&TurnInput { resume: true, ..input("sup", Via::Text) }), Pause::Off, "the owner's retry goes on");
        assert_eq!(Pause::Off.of_turn(&input("sup", Via::Text)), Pause::Off);
        assert!(Pause::WordsOnly.carries() && Pause::Kept.carries() && !Pause::Told.carries() && !Pause::Off.carries());
        assert!(Pause::WordsOnly.words_only() && Pause::Kept.words_only() && !Pause::Told.words_only());
        assert!(Pause::Told.note().is_some() && Pause::WordsOnly.note().is_some() && Pause::Kept.note().is_some() && Pause::Off.note().is_none());
    }

    #[test]
    fn a_queued_message_is_judged_again_and_only_the_owners_counts() {
        assert_eq!(Pause::WordsOnly.on_queued(&input("delete the build folder", Via::Text)), Pause::Told);
        assert_eq!(Pause::WordsOnly.on_queued(&input("thanks", Via::Text)), Pause::WordsOnly);
        assert_eq!(Pause::Kept.on_queued(&input("go on with the build", Via::Telegram)), Pause::Told);
        assert_eq!(Pause::WordsOnly.on_queued(&input("Continue the job", Via::Agent)), Pause::WordsOnly, "not the owner's");
        assert_eq!(Pause::Told.on_queued(&input("sup", Via::Text)), Pause::Told, "tools stay on");
        assert!(pausable(&SessionOrigin::Chat) && !pausable(&SessionOrigin::Task) && !pausable(&SessionOrigin::Subagent));
    }
}
