//! The notice at the end of a coder run (coders.md section 8.4): a run that ended `done` after `coders.notifyAfterMin` minutes, or
//! failed, tells the owner once: a toast, and `notify.rs` on the channels its keys switch on. The text holds no output and no error
//! text of the run (the tool's words: untrusted, perhaps secret), only KAgent's words, the job's title and the folder's name.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::agent::children::{ChildStatus, CoderEnd, CoderTool};
use kagent_core::agent::Agent;
use kagent_core::protocol::AgentEvent;
use kagent_core::session::SessionOrigin;

use super::settings::CodersSection;
use crate::notify::{Channel, Notification, Urgency};

/// Where a notification of the desktop and Telegram channels goes (the daemon's `Notifier`; a test's fake).
pub type Sink = Arc<dyn Fn(Notification) + Send + Sync>;

/// How a run ended, in KAgent's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Failed,
    TimedOut,
    UsageLimit,
}

impl Outcome {
    fn words(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
            Self::TimedOut => "timed out",
            Self::UsageLimit => "stopped at its usage limit",
        }
    }
}

/// Whether the end of a run is noticed: `done` after at least `notify_after_min` minutes (0: always), a failure always. A run of a
/// workflow (its parent is a run's session) is not: the run has its own notices.
pub fn decide(cfg: &CodersSection, end: &CoderEnd, ran: Duration, parent: SessionOrigin) -> Option<Outcome> {
    if parent == SessionOrigin::Run {
        return None;
    }
    let error = end.error.as_deref().unwrap_or("");
    match end.status {
        ChildStatus::Done if error.is_empty() => (ran.as_secs() >= u64::from(cfg.notify_after_min) * 60).then_some(Outcome::Done),
        ChildStatus::Cancelled => None,
        _ if error.starts_with("timed out") => Some(Outcome::TimedOut),
        _ if error.starts_with("usage limit reached") => Some(Outcome::UsageLimit),
        _ => Some(Outcome::Failed),
    }
}

/// A title or a folder name for the desktop and Telegram, which read markup: no control characters, no `<`, `>` or `&`, one line, cut.
pub fn plain(text: &str, max: usize) -> String {
    let one: String = text.chars().map(|c| if c.is_control() || matches!(c, '<' | '>' | '&') { ' ' } else { c }).collect();
    let squeezed = one.split_whitespace().collect::<Vec<_>>().join(" ");
    kagent_core::agent::children::cut(&squeezed, max).to_string()
}

/// The title and the body: "Claude Code finished: <job>", "<folder>, done after N min".
pub fn text(tool: CoderTool, title: &str, project: &str, outcome: Outcome, ran: Duration) -> (String, String) {
    let verb = if outcome == Outcome::Done { "finished" } else { "failed" };
    let folder = std::path::Path::new(project).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| project.to_string());
    let minutes = ran.as_secs() / 60;
    (format!("{} {verb}: {}", tool.label(), plain(title, 80)), format!("{}, {} after {minutes} min", plain(&folder, 80), outcome.words()))
}

/// The run that ended, as the notice names it.
pub struct RunEnd<'a> {
    pub id: &'a str,
    pub parent: &'a str,
    pub tool: CoderTool,
    pub title: &'a str,
    pub ran: Duration,
}

/// Tell the owner when the rule says so: one toast (key `coder:<id>:ended`, with the parent) and one notification on the channels
/// that are on.
pub async fn at_end(sink: Option<Sink>, cfg: &CodersSection, agent: &Arc<Agent>, run: &RunEnd<'_>, end: &CoderEnd) {
    let (id, parent) = (run.id, run.parent);
    let origin = agent.store().meta(parent).await.map(|m| m.origin).unwrap_or_default();
    let Some(outcome) = decide(cfg, end, run.ran, origin) else { return };
    let project = agent.store().meta(id).await.ok().and_then(|m| m.coder).map(|c| c.project).unwrap_or_default();
    let (head, body) = text(run.tool, run.title, &project, outcome, run.ran);
    let level = if outcome == Outcome::Done { "info" } else { "warn" };
    agent.emit(AgentEvent::keyed_notice(level, format!("{head} ({body})"), format!("coder:{id}:ended")).in_session(parent));
    let mut channels = Vec::new();
    if cfg.notify_desktop {
        channels.push(Channel::Desktop);
    }
    if cfg.notify_telegram {
        channels.push(Channel::Telegram);
    }
    if let (Some(sink), false) = (sink, channels.is_empty()) {
        sink(Notification { title: head, body, urgency: Urgency::Normal, channels });
    }
}
