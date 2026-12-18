//! The notice at the end of a coder run (coders.md section 8.4): a run that ended `done` after `coders.notifyAfterMin` minutes, or
//! failed, tells the owner once: a toast, and `notify.rs` on the channels its keys switch on. The text holds no output and no error
//! text of the run (the tool's words: untrusted, perhaps secret), only KAgent's words, the job's title and the folder's name.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kagent_core::agent::children::{ChildStatus, CoderEnd, CoderTool};
use kagent_core::agent::Agent;
use kagent_core::protocol::AgentEvent;
use kagent_core::session::SessionOrigin;

use super::settings::CodersSection;
use crate::notify::{Channel, Notification, Urgency};

/// Where a notification of the desktop and Telegram channels goes (the daemon's `Notifier`; a test's fake).
pub type Sink = Arc<dyn Fn(Notification) + Send + Sync>;

impl super::Coders {
    /// Where the notices of a run's end go besides the toast (coders.md section 8.4).
    pub fn attach_notifier(&self, sink: Sink) {
        let _ = self.notifier.set(sink);
    }
}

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
/// workflow (its parent is a run's session) or of a scheduled task is not: the run and the task have their own.
pub fn decide(cfg: &CodersSection, end: &CoderEnd, ran: Duration, parent: SessionOrigin) -> Option<Outcome> {
    if matches!(parent, SessionOrigin::Run | SessionOrigin::Task) {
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

/// The failures of each conversation's runs within a window (a minute): the first is noticed at once, the others together when the
/// window ends (coders.md section 8.4).
pub struct Bursts {
    window: Mutex<Duration>,
    open: Mutex<HashMap<String, (Instant, u32)>>,
}

impl Default for Bursts {
    fn default() -> Self {
        Self { window: Mutex::new(Duration::from_secs(60)), open: Mutex::default() }
    }
}

/// What a failure does now.
enum Step {
    Now,
    /// Held for the window's end; the first held one starts the timer.
    Held { timer: Option<Instant> },
}

impl Bursts {
    /// A test's shorter window.
    #[cfg(test)]
    pub fn set_window(&self, window: Duration) {
        *self.window.lock().unwrap() = window;
    }

    fn step(&self, parent: &str) -> Step {
        let (now, window) = (Instant::now(), *self.window.lock().unwrap());
        let mut open = self.open.lock().unwrap();
        match open.get_mut(parent) {
            Some((since, held)) if now < *since + window => {
                *held += 1;
                Step::Held { timer: (*held == 1).then_some(*since + window) }
            }
            _ => {
                open.insert(parent.to_string(), (now, 0));
                Step::Now
            }
        }
    }

    /// How many were held for `parent`; the window is closed.
    fn take(&self, parent: &str) -> u32 {
        self.open.lock().unwrap().remove(parent).map_or(0, |(_, held)| held)
    }
}

/// The channels its keys switch on.
fn channels(cfg: &CodersSection) -> Vec<Channel> {
    let mut out = Vec::new();
    if cfg.notify_desktop {
        out.push(Channel::Desktop);
    }
    if cfg.notify_telegram {
        out.push(Channel::Telegram);
    }
    out
}

/// Tell the owner when the rule says so: one toast (key `coder:<id>:ended`, with the parent) and one notification on the channels
/// that are on. Called after the end is recorded: a run that ended stopped (a Stop during the end commit) is not noticed.
pub async fn at_end(sink: Option<Sink>, cfg: &CodersSection, bursts: &Arc<Bursts>, agent: &Arc<Agent>, run: &RunEnd<'_>, end: &CoderEnd) {
    let (id, parent) = (run.id, run.parent);
    if agent.child_of(parent, id).is_none_or(|(view, _, _)| view.status == ChildStatus::Cancelled) {
        return;
    }
    let origin = agent.store().meta(parent).await.map(|m| m.origin).unwrap_or_default();
    let Some(outcome) = decide(cfg, end, run.ran, origin) else { return };
    let project = agent.store().meta(id).await.ok().and_then(|m| m.coder).map(|c| c.project).unwrap_or_default();
    if outcome != Outcome::Done {
        if let Step::Held { timer } = bursts.step(parent) {
            if let Some(at) = timer {
                held_later(sink, channels(cfg), bursts.clone(), agent.clone(), parent.to_string(), project, at);
            }
            return;
        }
    }
    let (head, body) = text(run.tool, run.title, &project, outcome, run.ran);
    let level = if outcome == Outcome::Done { "info" } else { "warn" };
    agent.emit(AgentEvent::keyed_notice(level, format!("{head} ({body})"), format!("coder:{id}:ended")).in_session(parent));
    let channels = channels(cfg);
    if let (Some(sink), false) = (sink, channels.is_empty()) {
        sink(Notification { title: head, body, urgency: Urgency::Normal, channels });
    }
}

/// When the window ends: one notice for the failures held in it ("2 more coder runs failed").
fn held_later(sink: Option<Sink>, channels: Vec<Channel>, bursts: Arc<Bursts>, agent: Arc<Agent>, parent: String, project: String, at: Instant) {
    tokio::spawn(async move {
        tokio::time::sleep_until(at.into()).await;
        let n = bursts.take(&parent);
        if n == 0 {
            return;
        }
        let folder = std::path::Path::new(&project).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or(project);
        let head = format!("{n} more coder run{} failed", if n == 1 { "" } else { "s" });
        let body = format!("{}, within a minute", plain(&folder, 80));
        agent.emit(AgentEvent::keyed_notice("warn", format!("{head} ({body})"), format!("coder:{parent}:failed")).in_session(&parent));
        if let (Some(sink), false) = (sink, channels.is_empty()) {
            sink(Notification { title: head, body, urgency: Urgency::Normal, channels });
        }
    });
}
