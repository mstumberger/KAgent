//! What the owner is told and what is audited (pr-readiness.md section 8): fixed sentences made from validated parts and KAgent's own
//! words, never GitHub's. Notices are keyed so one toast merges; the audit lines hold fixed codes only.

use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};

use super::store::{code, Watch};
use super::verdict::{headline, Status, Verdict};

/// The key every global pause cause shares (`readiness:gh`): one toast, and a recovery that replaces it.
pub const GLOBAL_KEY: &str = "readiness:gh";

fn who(w: &Watch) -> String {
    format!("{} #{}", w.repo.shown(), w.number)
}

fn key(w: &Watch) -> String {
    format!("readiness:{}", w.id)
}

fn with_open(ev: AgentEvent, w: &Watch) -> AgentEvent {
    ev.with_action("Open run", "/runs", json!({"open": w.run}))
}

/// A `ready` or `blocked` verdict that is news. `None` for any other verdict (waiting never notifies).
pub fn status_notice(w: &Watch, s: &Status) -> Option<AgentEvent> {
    let level = match s.verdict {
        Verdict::Ready => "info",
        Verdict::Blocked => "warn",
        _ => return None,
    };
    Some(with_open(AgentEvent::keyed_notice(level, headline(&w.repo, w.number, s), key(w)), w))
}

/// The end of a watch, told unless the owner ended it himself.
pub fn end_notice(w: &Watch, end: &str) -> Option<AgentEvent> {
    let text = match end {
        code::MERGED => format!("{} was merged. KAgent stopped watching it.", who(w)),
        code::CLOSED => format!("{} was closed without a merge.", who(w)),
        code::TIME_LIMIT => format!("KAgent stopped watching {} after {} days.", who(w), (w.ends_at - w.started).num_days()),
        code::NOT_KAGENTS => format!("{} is not for KAgent's branch {}: it is not watched.", who(w), w.branch),
        code::NOT_FOUND => format!("GitHub says {} is not there for your gh login. KAgent stopped watching it.", who(w)),
        _ => return None,
    };
    Some(with_open(AgentEvent::keyed_notice("warn", text, key(w)), w))
}

/// The not-logged-in pause when the daemon's `GH_CONFIG_DIR` is not passed to `gh` (its value is never shown).
pub const CONFIG_DIR_TEXT: &str = "Pull request watching is paused: gh found no login, and GH_CONFIG_DIR in KAgent's environment is not passed to gh because it is not an absolute path without control characters. Fix it in KAgent's environment; KAgent never logs in.";

/// Why every watch waits (one notice per cause), `None` for a cause that is not a reason to bother the owner (the setting is off).
/// `config_dir_refused`: the daemon's `GH_CONFIG_DIR` was not passed, which is the likelier reason of a failed login.
pub fn pause_text(cause: &str, config_dir_refused: bool) -> Option<&'static str> {
    Some(match cause {
        code::NOT_LOGGED_IN if config_dir_refused => CONFIG_DIR_TEXT,
        code::GH_MISSING => "Pull request watching is paused: KAgent cannot use gh (it is missing, others can change it, or KAgent could not make its folder for it). See Settings -> Workflows -> Publishing for why.",
        code::NOT_LOGGED_IN => "Pull request watching is paused: gh is not logged in. Log in with gh yourself; KAgent never does.",
        code::RATE_LIMITED => "Pull request watching is paused: GitHub's rate limit is reached. KAgent waits for it to reset.",
        _ => return None,
    })
}

pub fn pause_notice(cause: &str, config_dir_refused: bool) -> Option<AgentEvent> {
    pause_text(cause, config_dir_refused).map(|t| AgentEvent::keyed_notice("warn", t, GLOBAL_KEY))
}

pub fn recovery_notice() -> AgentEvent {
    AgentEvent::recovery("Pull request watching works again.", GLOBAL_KEY)
}

/// One watch paused after too many failed readings.
pub fn errors_notice(w: &Watch) -> AgentEvent {
    with_open(AgentEvent::keyed_notice("warn", format!("KAgent could not read {} after {} tries and paused it. Press Check now to try again.", who(w), super::poll::ERRORS_PAUSE), key(w)), w)
}

/// The audit data of the owner's start and stop and of every end: fixed codes, never GitHub's words.
pub fn audit_data(w: &Watch, state: &str, why: &str) -> Value {
    json!({"readiness": {"run": w.run, "task": w.task, "repo": w.repo.shown(), "number": w.number.get(), "state": state, "code": why}})
}
