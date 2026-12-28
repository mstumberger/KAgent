//! The work block of the morning report (calendar.md section 6 item 5, workflows.md section 24): the runs that ended since the last report,
//! the runs that wait for the owner and the approval cards nobody answered. Text only, made by code. It names the kind of a card and where
//! to answer it, never a command, a path, a failure reason or a worker's report.

use chrono::{DateTime, Utc};
use kagent_core::permission::{ApprovalKind, ApprovalRequest};
use kagent_core::workflow::model::QuestionState;
use kagent_core::workflow::{Engine, Run, RunState, TaskState};

use super::report::Lang;

/// Run lines in the report; the rest is counted.
pub const MAX_RUNS: usize = 5;
/// Characters of a run's title.
const TITLE_CHARS: usize = 60;
/// With no earlier report, the runs of this many hours count.
pub const FIRST_HOURS: i64 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    Plan,
    Checks,
    Task,
    Question,
    Limit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Finished,
    Stopped,
    Failed,
    Waits(Wait),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunLine {
    pub title: String,
    pub kind: Kind,
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cards {
    pub tool: usize,
    pub plan: usize,
    pub root: usize,
    pub agent: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkData {
    pub runs: Vec<RunLine>,
    pub cards: Cards,
    /// Replays of backtests that ended since the last report: counted, never listed as runs.
    pub replays: usize,
}

/// What a run waits for, when it is the owner's turn (the rule of `runs/http.rs` `summary`).
fn wait_of(run: &Run) -> Option<Wait> {
    match run.state {
        RunState::AwaitingApproval => return Some(Wait::Plan),
        RunState::AwaitingChecks => return Some(Wait::Checks),
        s if s.is_final() => return None,
        _ => {}
    }
    if run.tasks.iter().any(|t| t.state == TaskState::NeedsOwner) {
        Some(Wait::Task)
    } else if run.questions.iter().any(|q| q.state == QuestionState::Escalated) {
        Some(Wait::Question)
    } else if run.tasks.iter().any(|t| Engine::hold_of(t).is_some()) {
        Some(Wait::Limit)
    } else {
        None
    }
}

fn title_of(run: &Run) -> String {
    let one: String = run.title.split_whitespace().collect::<Vec<_>>().join(" ").replace('"', "'");
    one.chars().take(TITLE_CHARS).collect()
}

/// The runs and cards that count: waiting runs first, then the ended ones since `since`, newest first.
pub fn gather(runs: &[Run], cards: &[ApprovalRequest], since: DateTime<Utc>) -> WorkData {
    let mut waiting = Vec::new();
    let mut ended: Vec<(DateTime<Utc>, RunLine)> = Vec::new();
    let mut replays = 0;
    for r in runs {
        if r.backtest.is_some() {
            replays += usize::from(r.state.is_final() && r.updated_at > since);
            continue;
        }
        let (done, total) = r.counts();
        if let Some(w) = wait_of(r) {
            waiting.push(RunLine { title: title_of(r), kind: Kind::Waits(w), done, total });
        } else if r.state.is_final() && r.updated_at > since {
            let kind = match r.state {
                RunState::Done => Kind::Finished,
                RunState::Stopped => Kind::Stopped,
                _ => Kind::Failed,
            };
            ended.push((r.updated_at, RunLine { title: title_of(r), kind, done, total }));
        }
    }
    ended.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    waiting.extend(ended.into_iter().map(|(_, l)| l));
    let mut c = Cards::default();
    for card in cards {
        // A guard change carded from voice is a root-like card, but runs nothing as root (network-guard.md section 13.4).
        if card.root_action && card.privileged {
            c.root += 1;
        } else if card.agent.is_some() {
            c.agent += 1;
        } else if card.kind == ApprovalKind::Plan {
            c.plan += 1;
        } else {
            c.tool += 1;
        }
    }
    WorkData { runs: waiting, cards: c, replays }
}

fn run_line(l: &RunLine, sl: bool) -> String {
    let t = &l.title;
    let counts = |en: bool| if en { format!("{} of {} tasks done", l.done, l.total) } else { format!("{} od {} nalog opravljenih", l.done, l.total) };
    match (l.kind, sl) {
        (Kind::Finished, false) => format!("- Run \"{t}\" finished: {}.", counts(true)),
        (Kind::Stopped, false) => format!("- Run \"{t}\" was stopped: {}.", counts(true)),
        (Kind::Failed, false) => format!("- Run \"{t}\" failed: {}. Reason on the Runs page.", counts(true)),
        (Kind::Finished, true) => format!("- Tek \"{t}\" je končan: {}.", counts(false)),
        (Kind::Stopped, true) => format!("- Tek \"{t}\" je bil ustavljen: {}.", counts(false)),
        (Kind::Failed, true) => format!("- Tek \"{t}\" ni uspel: {}. Razlog je na strani Teki.", counts(false)),
        (Kind::Waits(w), false) => {
            let what = match w {
                Wait::Plan => "the plan needs your approval",
                Wait::Checks => "its check commands need your approval",
                Wait::Task => "a task needs you",
                Wait::Question => "a worker asked you a question",
                Wait::Limit => "a task stopped at a limit and waits for your decision",
            };
            format!("- Run \"{t}\" waits for you: {what}. Answer it on the Runs page.")
        }
        (Kind::Waits(w), true) => {
            let what = match w {
                Wait::Plan => "načrt čaka na tvojo odobritev",
                Wait::Checks => "njeni ukazi za preverjanje čakajo na tvojo odobritev",
                Wait::Task => "naloga te potrebuje",
                Wait::Question => "delavec ti je postavil vprašanje",
                Wait::Limit => "naloga se je ustavila pri omejitvi in čaka na tvojo odločitev",
            };
            format!("- Tek \"{t}\" čaka nate: {what}. Odgovori na strani Teki.")
        }
    }
}

fn cards_line(c: &Cards, sl: bool) -> Option<String> {
    let mut parts = Vec::new();
    let mut add = |n: usize, en: &str, en_many: &str, sl_one: &str, sl_two: &str, sl_many: &str| {
        if n == 0 {
            return;
        }
        parts.push(if !sl {
            format!("{n} {}", if n == 1 { en } else { en_many })
        } else {
            format!("{n} {}", match n { 1 => sl_one, 2 => sl_two, _ => sl_many })
        });
    };
    add(c.tool, "tool request", "tool requests", "zahteva za orodje", "zahtevi za orodje", "zahtev za orodje");
    add(c.plan, "plan", "plans", "načrt", "načrta", "načrtov");
    add(c.root, "root action", "root actions", "korenski ukrep", "korenska ukrepa", "korenskih ukrepov");
    add(c.agent, "request from an outside agent", "requests from an outside agent", "zahteva zunanjega agenta", "zahtevi zunanjega agenta", "zahtev zunanjega agenta");
    if parts.is_empty() {
        return None;
    }
    Some(if sl {
        format!("Kartice, ki čakajo nate: {}. Odgovori nanje v pogovoru, ki jih je sprožil (okno klepeta); dokler ne odgovoriš, se ne zgodi nič.", parts.join(", "))
    } else {
        format!("Cards waiting for you: {}. Answer them in the conversation that raised them (the chat window); nothing happens until you do.", parts.join(", "))
    })
}

/// The block, or `None` when there is nothing to say.
pub fn text(lang: Lang, d: &WorkData) -> Option<String> {
    let sl = lang == Lang::Sl;
    let mut lines: Vec<String> = Vec::new();
    for l in d.runs.iter().take(MAX_RUNS) {
        lines.push(run_line(l, sl));
    }
    if d.runs.len() > MAX_RUNS {
        let more = d.runs.len() - MAX_RUNS;
        lines.push(if sl { format!("In še {more} tekov na strani Teki.") } else { format!("And {more} more run{} on the Runs page.", if more == 1 { "" } else { "s" }) });
    }
    lines.extend(cards_line(&d.cards, sl));
    if d.replays > 0 {
        let n = d.replays;
        lines.push(if sl { format!("Ponovitve tekov v backtestu: {n}.") } else { format!("A backtest ran {n} replay{}.", if n == 1 { "" } else { "s" }) });
    }
    if lines.is_empty() {
        return None;
    }
    Some(format!("{}\n{}", if sl { "Delo, od zadnjega poročila:" } else { "Work, since the last report:" }, lines.join("\n")))
}
