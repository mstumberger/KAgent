//! The end of a turn at its request limit (context.md section 5): the loop stores a note and makes one more request with no
//! tools, so the turn ends with an answer that says where the work stands; then it fails with the limit's error. A subagent's
//! report is that answer.

use super::notes::HEADER;
use crate::protocol::{Message, Via};

/// The note before the last request.
pub(super) fn note(limit: usize) -> Message {
    Message::user(format!(
        "{HEADER}\n- You reached the limit of {limit} model requests for this turn. Make no more tool calls: answer now with what is done and how it was checked, what is not done, and what should happen next."
    ))
    .with_via(Via::Note)
}

/// How the turn ends after the last request.
pub(super) fn error(limit: usize) -> anyhow::Error {
    anyhow::anyhow!("stopped after {limit} model requests (max iterations)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_note_is_a_note_of_the_daemon_and_the_error_keeps_its_words() {
        let n = note(25);
        assert_eq!((n.via, n.is_user_turn()), (Via::Note, false), "a note never starts a turn");
        assert!(n.content.starts_with(HEADER) && n.content.contains("limit of 25 model requests") && n.content.contains("Make no more tool calls"), "{}", n.content);
        assert_eq!(error(25).to_string(), "stopped after 25 model requests (max iterations)");
    }
}
