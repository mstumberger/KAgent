//! Work the owner stopped stays stopped until asked (agent-loop.md H.2a). The pause is `lastTurn`: a `cancelled` turn, or one that
//! carried `paused`. The owner's next message decides: words that go on end it, small talk is answered in words only (no tools, a
//! call refused) and keeps it, anything else ends it with a note that says the work was stopped.

use super::notes::HEADER;
use super::state::TurnInput;
use crate::protocol::{Message, Via};
use crate::session::last_turn::{LastStatus, LastTurn};
use crate::unasked::{asks_to_go_on, is_small_talk};

/// The pause of the running turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Pause {
    /// Nothing was stopped, or the owner asked to go on.
    #[default]
    Off,
    /// The work was stopped; the turn has not judged the owner's words yet.
    Stopped,
    /// A turn that is not the owner's (a task, an agent's message): it changes nothing, the pause goes on after it.
    Kept,
    /// The owner wrote something that is not small talk: the note, tools as always; the pause ends.
    Told,
    /// Small talk: the note, no tools, every call refused; the pause goes on.
    WordsOnly,
}

impl Pause {
    /// When a turn begins: the turn before it was stopped by a cancel, or carried the pause.
    pub(super) fn at_start(last: Option<&LastTurn>) -> Self {
        if last.is_some_and(|l| l.status == LastStatus::Cancelled || l.paused) {
            Pause::Stopped
        } else {
            Pause::Off
        }
    }

    /// What this turn does with a pause, from the owner's words.
    pub(super) fn of_turn(self, input: &TurnInput) -> Self {
        if self != Pause::Stopped {
            return self;
        }
        if input.resume || asks_to_go_on(&input.text) {
            return Pause::Off;
        }
        if !matches!(input.via, Via::Text | Via::Voice | Via::Telegram) {
            return Pause::Kept;
        }
        if is_small_talk(&input.text) {
            Pause::WordsOnly
        } else {
            Pause::Told
        }
    }

    /// The pause goes on after this turn (`lastTurn.paused`).
    pub(super) fn carries(self) -> bool {
        matches!(self, Pause::Stopped | Pause::Kept | Pause::WordsOnly)
    }

    /// The note at the turn's first request.
    pub(super) fn note(self) -> Option<Message> {
        matches!(self, Pause::Told | Pause::WordsOnly).then(|| {
            Message::user(format!("{HEADER}\n- The owner stopped the previous turn of this conversation. That work is paused: do not continue it, and do not act on the task file or the todo list, unless this message asks for it. If this message is a greeting or does not ask for anything, answer it in words and add one line that the stopped work can be resumed when the owner asks.")).with_via(Via::Note)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(text: &str, via: Via) -> TurnInput {
        TurnInput { text: text.into(), via, system_suffix: None, images: Vec::new(), resume: false }
    }

    fn last(status: LastStatus, paused: bool) -> LastTurn {
        LastTurn { turn_id: "t".into(), status, error: None, class: None, model: String::new(), at: chrono::Utc::now(), paused }
    }

    #[test]
    fn only_a_cancel_or_a_carried_pause_pauses() {
        assert_eq!(Pause::at_start(Some(&last(LastStatus::Cancelled, false))), Pause::Stopped);
        assert_eq!(Pause::at_start(Some(&last(LastStatus::Failed, true))), Pause::Stopped, "a restart keeps a carried pause");
        for s in [LastStatus::Failed, LastStatus::Completed, LastStatus::Running] {
            assert_eq!(Pause::at_start(Some(&last(s, false))), Pause::Off, "{s:?}");
        }
        assert_eq!(Pause::at_start(None), Pause::Off);
    }

    #[test]
    fn the_owners_words_decide() {
        let s = Pause::Stopped;
        assert_eq!(s.of_turn(&input("sup", Via::Text)), Pause::WordsOnly);
        assert_eq!(s.of_turn(&input("hey", Via::Telegram)), Pause::WordsOnly);
        assert_eq!(s.of_turn(&input("continue with the task", Via::Text)), Pause::Off);
        assert_eq!(s.of_turn(&input("fix the build", Via::Text)), Pause::Told);
        assert_eq!(s.of_turn(&input("sup", Via::Task)), Pause::Kept, "not the owner's words");
        assert_eq!(s.of_turn(&TurnInput { resume: true, ..input("sup", Via::Text) }), Pause::Off, "a retry goes on");
        assert_eq!(Pause::Off.of_turn(&input("sup", Via::Text)), Pause::Off);
        assert!(Pause::WordsOnly.carries() && Pause::Kept.carries() && !Pause::Told.carries() && !Pause::Off.carries());
        assert!(Pause::Told.note().is_some() && Pause::WordsOnly.note().is_some() && Pause::Kept.note().is_none());
    }
}
