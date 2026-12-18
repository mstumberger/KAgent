//! The end of a turn at its request limit (context.md section 5): the model is told what is left at three quarters of the limit; at
//! the limit the loop stores a note and makes one more request with no tools, asks once more with why when that answer is empty, and
//! then adds the daemon's own account of the turn (what ran, what failed, what is open) to the answer, so the owner never gets only
//! an error; the turn then fails with the limit's error. A subagent's report is the model's answer with that account.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use super::notes::HEADER;
use super::state::SessionState;
use super::Agent;
use crate::protocol::{AgentEvent, Message, Role, ToolCallStatus, Via};

/// The smallest limit that gets the requests-left note: a job of a few requests knows its limit from its block.
const LEFT_FROM: usize = 8;
/// The open todo items the account names.
const OPEN_SHOWN: usize = 5;

/// The note before the last request.
pub(super) fn note(limit: usize) -> Message {
    Message::user(format!(
        "{HEADER}\n- You reached the limit of {limit} model requests for this turn. Make no more tool calls: answer now with what is done and how it was checked, what is not done, and what should happen next."
    ))
    .with_via(Via::Note)
}

/// The note before request `iteration` (counted from 1) when three quarters of the limit are used: once a turn.
pub(super) fn left_note(iteration: usize, limit: usize) -> Option<Message> {
    let used = limit * 3 / 4;
    (limit >= LEFT_FROM && iteration == used + 1).then(|| {
        Message::user(format!(
            "{HEADER}\n- You have used {used} of the {limit} model requests of this turn: {} more with tools, counting this one, then one last answer without tools. If the work will not be finished in them, stop looking further: finish the step you are on, then answer with what you found, what is not done and what is needed next.",
            limit - used
        ))
        .with_via(Via::Note)
    })
}

/// The note before the one retry of an empty answer at the limit; `dropped`: the answer held a tool call, which was not run.
pub(super) fn empty_note(dropped: bool) -> Message {
    let why = if dropped { " (tool calls are off for this request; the call in it was not run)" } else { "" };
    Message::user(format!("{HEADER}\n- That answer had no text{why}. Write the answer in words now.")).with_via(Via::Note)
}

/// The error of a turn that stopped at its request limit (`error`), as `lastTurn.error` keeps it.
pub(super) fn is_limit_error(e: &str) -> bool {
    short_ending(e).is_some()
}

/// The note before a turn that goes on after the limit ("Continue", api.md section 21).
pub(super) fn continue_note() -> Message {
    Message::user(format!("{HEADER}\n- The owner asked to go on after the request limit of the last turn: go on with the work from where it stopped. This turn has a new budget of requests.")).with_via(Via::Note)
}

/// What pipeline voice and Telegram say for a turn that stopped at its request limit, instead of the account (context.md section 5).
pub fn short_ending(error: &str) -> Option<String> {
    let n = error.strip_prefix("stopped after ")?.strip_suffix(" model requests (max iterations)")?;
    Some(format!("Stopped at the request limit of {n} model requests; what was done and what is open is in the conversation."))
}

/// How the turn ends after the last request.
pub(super) fn error(limit: usize) -> anyhow::Error {
    anyhow::anyhow!("stopped after {limit} model requests (max iterations)")
}

/// What ran in this turn against its limit: per tool, the calls and the failures. Names and counts only: a tool's output is
/// untrusted data and never becomes the assistant's words.
pub(super) struct Tally {
    limit: usize,
    /// Per tool: the calls, the failures, the refusals ("not executed": a rule, a permission, the owner).
    ran: BTreeMap<String, (usize, usize, usize)>,
}

impl Tally {
    pub(super) fn new(limit: usize) -> Self {
        Self { limit, ran: BTreeMap::new() }
    }

    /// `statuses` are the calls' own, in the order of `results`: a refusal is counted by its status (denied, not done), never by its words.
    pub(super) fn add(&mut self, results: &[Message], statuses: &[ToolCallStatus]) {
        for (r, status) in results.iter().zip(statuses).filter(|(m, _)| m.role == Role::Tool) {
            let entry = self.ran.entry(r.tool_name.clone().unwrap_or_default()).or_default();
            let refused = matches!(status, ToolCallStatus::Denied | ToolCallStatus::NotDone);
            entry.0 += 1;
            entry.1 += usize::from(r.is_error && !refused);
            entry.2 += usize::from(refused);
        }
    }
}

/// Whether a streamed piece of text is the daemon's account at the request limit (its first line, as `account` writes it): pipeline
/// voice does not speak it (it says `short_ending`), the page shows it.
pub fn is_limit_account(delta: &str) -> bool {
    let first = delta.trim_start().lines().next().unwrap_or_default();
    first.starts_with("Stopped at the limit of ") && first.ends_with(ACCOUNT_IS_OURS)
}

/// The end of the account's first line: whose account it is.
const ACCOUNT_IS_OURS: &str = "before the work was finished (this account is KAgent's, not the model's).";

/// The daemon's account of a turn stopped at its limit (context.md section 5).
pub(super) fn account(tally: &Tally, open: &[String], answered: bool) -> String {
    let limit = tally.limit;
    let ran: Vec<String> = tally
        .ran
        .iter()
        .map(|(name, &(n, failed, refused))| {
            let times = if n == 1 { "once".to_string() } else { format!("{n} times") };
            let why: Vec<String> = [(failed, "failed"), (refused, "refused")].iter().filter(|(k, _)| *k > 0).map(|(k, w)| format!("{k} {w}")).collect();
            let why = if why.is_empty() { String::new() } else { format!(" ({})", why.join(", ")) };
            format!("{name} {times}{why}")
        })
        .collect();
    let mut out = format!("Stopped at the limit of {limit} model requests of this turn, {ACCOUNT_IS_OURS}\n");
    out.push_str(&if ran.is_empty() { "- Ran: no tool calls.\n".to_string() } else { format!("- Ran: {}.\n", ran.join(", ")) });
    if !open.is_empty() {
        let more = if open.len() > OPEN_SHOWN { format!(" and {} more", open.len() - OPEN_SHOWN) } else { String::new() };
        out.push_str(&format!("- Still open: {}{more}.\n", open.iter().take(OPEN_SHOWN).map(String::as_str).collect::<Vec<_>>().join("; ")));
    }
    if !answered {
        out.push_str("- The model gave no answer at the limit.\n");
    }
    out.push_str("What was done is kept: a new message goes on from here; a narrower request or another model may finish sooner.");
    out
}

/// The end of a turn at its limit, kept by the loop: what ran, the limit's own retry of an empty answer, the requests-left note once.
pub(super) struct Wrap {
    pub(super) tally: Tally,
    retried: bool,
    told_left: bool,
}

impl Wrap {
    pub(super) fn new(limit: usize) -> Self {
        Self { tally: Tally::new(limit), retried: false, told_left: false }
    }

    /// The limit's retry was used.
    pub(super) fn retried(&self) -> bool {
        self.retried
    }

    /// The requests-left note before request `iteration`, once a turn, never with the last request.
    pub(super) fn left_due(&mut self, iteration: usize, limit: usize, last: bool) -> Option<Message> {
        let note = left_note(iteration, limit).filter(|_| !last && !self.told_left)?;
        self.told_left = true;
        Some(note)
    }
}

impl Agent {
    /// An empty answer at the last request: asked again once with why (`Ok`: the loop makes the request again); a second one ends the
    /// turn with the account and the limit's error.
    pub(super) async fn limit_empty(&self, ids: (&str, &str), state: &SessionState, via: Via, wrap: &mut Wrap, dropped: bool, cell: &Arc<Mutex<String>>) -> anyhow::Result<()> {
        if wrap.retried {
            return Err(self.limit_end(ids, state, via, None, &wrap.tally, cell).await);
        }
        wrap.retried = true;
        self.push_messages(ids.0, state, vec![empty_note(dropped)]).await
    }

    /// The answer at the last request, stored with the daemon's account; the limit's error.
    pub(super) async fn limit_answer(&self, ids: (&str, &str), state: &SessionState, via: Via, answer: Message, wrap: &Wrap, cell: &Arc<Mutex<String>>) -> anyhow::Error {
        self.limit_end(ids, state, via, Some(answer), &wrap.tally, cell).await
    }

    /// The turn stopped at its limit: the account is added to the model's answer at the limit (one message, so a subagent's report,
    /// its last answer, holds both), or is the answer when there was none; it is stored and streamed, and the limit's error is returned.
    async fn limit_end(&self, ids: (&str, &str), state: &SessionState, via: Via, answer: Option<Message>, tally: &Tally, cell: &Arc<Mutex<String>>) -> anyhow::Error {
        let (session_id, turn_id) = ids;
        let open: Vec<String> = state.meta.lock().await.todo.iter().filter(|t| t.status != crate::todo::TodoStatus::Completed).map(|t| t.content.clone()).collect();
        let text = account(tally, &open, answer.is_some());
        let message = match answer {
            Some(mut m) => {
                m.content = format!("{}\n\n{text}", m.content.trim_end());
                m
            }
            None => Message::assistant(text.clone(), vec![]).with_via(via),
        };
        if let Err(e) = self.push_messages(session_id, state, vec![message]).await {
            tracing::warn!(session_id, "the account at the limit was not stored: {e:#}");
        }
        // The model's words, if any, are already in the cell and on the screen: the account follows them after a blank line.
        let delta = if cell.lock().unwrap().is_empty() { text } else { format!("\n\n{text}") };
        // Voice and Telegram say the model's words and then one short line in place of the account (`short_ending`, kagentd): their
        // turn's text keeps the words only. The page gets the account live in every case; pipeline voice skips it (`is_limit_account`).
        if !matches!(via, Via::Voice | Via::Telegram) {
            cell.lock().unwrap().push_str(&delta);
        }
        let _ = self.events.send(AgentEvent::TextDelta { session_id: session_id.into(), turn_id: turn_id.into(), text: delta });
        error(tally.limit)
    }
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

    #[test]
    fn the_requests_left_note_comes_once_at_three_quarters_and_not_for_a_small_limit() {
        let at: Vec<usize> = (1..=41).filter(|&i| left_note(i, 40).is_some()).collect();
        assert_eq!(at, [31], "before the 31st request: 30 of 40 used");
        // Requests 31 to 40 have tools (10, this one counted), request 41 is the answer.
        assert!(left_note(31, 40).unwrap().content.contains("You have used 30 of the 40 model requests of this turn: 10 more with tools, counting this one, then one last answer without tools."));
        assert!((1..=8).all(|i| left_note(i, 7).is_none()), "a limit under 8 gets none");
        assert_eq!((1..=9).filter(|&i| left_note(i, 8).is_some()).collect::<Vec<_>>(), [7]);
        assert!(left_note(7, 8).unwrap().content.contains("used 6 of the 8 model requests of this turn: 2 more with tools"), "requests 7 and 8");
        assert_eq!((1..=10).filter(|&i| left_note(i, 9).is_some()).collect::<Vec<_>>(), [7]);
        assert!(left_note(7, 9).unwrap().content.contains("used 6 of the 9 model requests of this turn: 3 more with tools"), "requests 7, 8 and 9");
    }

    #[test]
    fn the_account_names_counts_failures_and_open_items_and_says_when_there_was_no_answer() {
        use ToolCallStatus::{Denied, Error, NotDone, Ok};
        let said = |name: &str, text: &str, err: bool| Message::tool_result(&crate::protocol::ToolCall { id: "id".into(), name: name.into(), input: serde_json::json!({}) }, text, err);
        let result = |name: &str, err: bool| said(name, "output that must not show", err);
        let mut t = Tally::new(40);
        t.add(&[result("shell", false), result("shell", true), result("todo_write", false)], &[Ok, Error, Ok]);
        // Refused by the call's status, whatever its words: a project rule's refusal has its own words (review of 2026-12-18, finding 4).
        t.add(&[said("shell", "The rule of this project refuses this command.", true), said("web_fetch", "not executed: the owner only acknowledged what you said", true)], &[Denied, NotDone]);
        // A tool whose own output begins with those words ran.
        t.add(&[said("read_file", "not executed yet: the build has not run (a line of the file)", false)], &[Ok]);
        t.add(&[Message::assistant("not a result", vec![])], &[Ok]);
        let open: Vec<String> = (1..=7).map(|i| format!("item {i}")).collect();
        let a = account(&t, &open, false);
        assert!(a.contains("- Ran: read_file once, shell 3 times (1 failed, 1 refused), todo_write once, web_fetch once (1 refused).\n"), "{a}");
        assert!(a.contains("- Still open: item 1; item 2; item 3; item 4; item 5 and 2 more.\n"), "{a}");
        assert!(a.contains("- The model gave no answer at the limit.\n") && !a.contains("must not show"), "{a}");
        let b = account(&Tally::new(40), &[], true);
        assert_eq!(b, "Stopped at the limit of 40 model requests of this turn, before the work was finished (this account is KAgent's, not the model's).\n- Ran: no tool calls.\nWhat was done is kept: a new message goes on from here; a narrower request or another model may finish sooner.");
    }
}
