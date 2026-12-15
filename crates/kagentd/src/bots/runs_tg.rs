//! What a run looks like in the chat (bots.md section 12), pure: the buttons' actions, the live message, the messages that
//! ask the owner something, and the end message.

use std::time::Duration;

use chrono::Utc;
use kagent_core::workflow::{Decision, RunState, TaskState};
use kagent_core::util::truncate_str;

use super::runs_api::{QuestionView, RunView, TaskView};

/// The live message of a run is edited at most this often (Telegram's limits).
pub const EDIT_GAP: Duration = Duration::from_secs(3);
/// A report sent to the chat is cut to this many characters.
pub const REPORT_MAX: usize = 3500;
/// At most this many tasks are listed in the live message.
const TASKS_SHOWN: usize = 12;

/// What a button of a run does. Kept in the daemon, never in the button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunAction {
    /// Show the list of runs (a page).
    Runs(usize),
    /// Send the live message of this run again, as the newest message.
    Open(String),
    /// `/run`: pick a workflow.
    New,
    /// The workflow is picked: the projects (a page) are next.
    Workflow { workflow: String, page: usize },
    /// The project is picked: the goal is next.
    Project { workflow: String, project: String },
    /// Start the run: the owner saw the summary.
    Start { workflow: String, project: String, goal: String },
    /// Leave a question.
    Dismiss,
    Pause(String),
    Resume(String),
    /// Stop asks first.
    StopAsk(String),
    StopYes(String),
    Details(String),
    Approve(String),
    /// The plan goes back, with the reason the owner sends next.
    Changes(String),
    Decide { run: String, task: String, choice: Decision },
    /// An option of a worker's question.
    Answer { run: String, question: String, text: String },
}

fn mark(state: TaskState) -> &'static str {
    match state {
        TaskState::Done => "[x]",
        TaskState::Implementing | TaskState::InReview | TaskState::Changes | TaskState::Joining => "[~]",
        TaskState::NeedsOwner => "[?]",
        TaskState::Parked => "[z]",
        TaskState::Failed | TaskState::Blocked => "[!]",
        TaskState::Dropped | TaskState::Stopped => "[-]",
        TaskState::Waiting => "[ ]",
    }
}

fn task_note(t: &TaskView) -> String {
    match t.state {
        TaskState::Implementing => format!("  -  working, round {}", t.round.max(1)),
        TaskState::InReview => format!("  -  review, round {}", t.round.max(1)),
        TaskState::Changes => format!("  -  changes, round {}", t.round.max(1)),
        TaskState::NeedsOwner => "  -  needs you".to_string(),
        TaskState::Parked => "  -  parked for a usage limit".to_string(),
        TaskState::Joining => "  -  joining the run's branch".to_string(),
        TaskState::Failed => format!("  -  failed{}", if t.error.is_empty() { String::new() } else { format!(": {}", truncate_str(&t.error, 80)) }),
        TaskState::Blocked => "  -  blocked".to_string(),
        TaskState::Dropped => "  -  dropped".to_string(),
        TaskState::Stopped => "  -  stopped".to_string(),
        TaskState::Done | TaskState::Waiting => String::new(),
    }
}

/// How long the run has been going (or went), in words.
pub fn elapsed(run: &RunView) -> String {
    let end = if run.state.is_final() { run.updated_at } else { Utc::now() };
    let minutes = (end - run.created_at).num_minutes().max(0);
    if minutes < 60 { format!("{minutes}m") } else { format!("{}h{:02}m", minutes / 60, minutes % 60) }
}

/// The line of a run in a list, and the head of its live message.
pub fn head(run: &RunView) -> String {
    format!("{}  -  {}  -  {}/{}", truncate_str(&run.title, 80), run.state.word(), run.done(), run.tasks.len())
}

/// The live message (bots.md section 12).
pub fn live_text(run: &RunView) -> String {
    let mut text = format!("> {}", head(run));
    for t in run.tasks.iter().take(TASKS_SHOWN) {
        text.push_str(&format!("\n{} {} {}{}", mark(t.state), t.id, truncate_str(&t.title, 60), task_note(t)));
    }
    if run.tasks.len() > TASKS_SHOWN {
        text.push_str(&format!("\n... and {} more", run.tasks.len() - TASKS_SHOWN));
    }
    if run.state.is_final() && !run.reason.is_empty() {
        text.push_str(&format!("\n{}", truncate_str(&run.reason, 200)));
    }
    text.push_str(&format!("\n{}  -  {}", run.workflow, elapsed(run)));
    text
}

/// The buttons under the live message; none once the run is over.
pub fn live_rows(run: &RunView) -> Vec<Vec<(String, RunAction)>> {
    if run.state.is_final() {
        return Vec::new();
    }
    let first = if run.state == RunState::Paused { ("Continue".to_string(), RunAction::Resume(run.id.clone())) } else { ("Pause".to_string(), RunAction::Pause(run.id.clone())) };
    vec![vec![first, ("Stop".to_string(), RunAction::StopAsk(run.id.clone())), ("Details".to_string(), RunAction::Details(run.id.clone()))]]
}

/// A short word for the shape of the live keyboard: the same word keeps the same buttons.
pub fn live_shape(run: &RunView) -> &'static str {
    match (run.state.is_final(), run.state == RunState::Paused) {
        (true, _) => "none",
        (false, true) => "paused",
        (false, false) => "running",
    }
}

/// The plan to approve: its summary and the titles of the tasks.
pub fn plan_text(run: &RunView) -> String {
    let mut text = format!("Plan to approve: {}\n", truncate_str(&run.title, 80));
    if !run.plan_summary.trim().is_empty() {
        text.push_str(&format!("\n{}\n", truncate_str(run.plan_summary.trim(), 800)));
    }
    for t in run.tasks.iter().take(20) {
        text.push_str(&format!("\n{}. {}", t.id, truncate_str(&t.title, 80)));
    }
    if run.tasks.len() > 20 {
        text.push_str(&format!("\n... and {} more", run.tasks.len() - 20));
    }
    text
}

pub fn plan_rows(run: &RunView) -> Vec<Vec<(String, RunAction)>> {
    vec![vec![("Approve".into(), RunAction::Approve(run.id.clone())), ("Changes".into(), RunAction::Changes(run.id.clone())), ("Stop".into(), RunAction::StopAsk(run.id.clone()))]]
}

/// A worker's question for the owner.
pub fn question_text(run: &RunView, q: &QuestionView) -> String {
    let who = if q.task.is_empty() { "a worker".to_string() } else { format!("the worker of task {}", q.task) };
    let mut text = format!("Run {}: {} asks:\n\n{}", truncate_str(&run.title, 60), who, truncate_str(&q.text, 1000));
    text.push_str(if q.options.is_empty() { "\n\nReply to this message with your answer." } else { "\n\nPick an option, or reply to this message with your own answer." });
    text
}

pub fn question_rows(run: &RunView, q: &QuestionView) -> Vec<Vec<(String, RunAction)>> {
    q.options.iter().map(|o| vec![(truncate_str(o, 60).to_string(), RunAction::Answer { run: run.id.clone(), question: q.id.clone(), text: o.clone() })]).collect()
}

/// A task that needs the owner after its rounds: both sides' last words.
pub fn decision_text(run: &RunView, t: &TaskView) -> String {
    let mut text = format!("Run {}: task {} {} needs your decision after {} round(s).", truncate_str(&run.title, 60), t.id, truncate_str(&t.title, 80), t.round);
    if !t.report.trim().is_empty() {
        text.push_str(&format!("\n\nWorker said:\n{}", truncate_str(t.report.trim(), 900)));
    }
    if !t.findings.is_empty() {
        text.push_str("\n\nReviewer still asks for:");
        for f in t.findings.iter().take(5) {
            text.push_str(&format!("\n- {}", truncate_str(f, 200)));
        }
    }
    text
}

pub fn decision_rows(run: &RunView, t: &TaskView) -> Vec<Vec<(String, RunAction)>> {
    let one = |label: &str, choice| (label.to_string(), RunAction::Decide { run: run.id.clone(), task: t.id.clone(), choice });
    vec![vec![one("One more round", Decision::MoreRound), one("Accept", Decision::Accept), one("Drop", Decision::Drop)]]
}

/// The end: the state, the report's summary and the tickets.
pub fn end_text(run: &RunView) -> String {
    let mut text = format!("Run {}: {}", truncate_str(&run.title, 80), run.state.word());
    if !run.reason.is_empty() {
        text.push_str(&format!(" ({})", truncate_str(&run.reason, 200)));
    }
    text.push_str(&format!("\n{}/{} tasks done in {}", run.done(), run.tasks.len(), elapsed(run)));
    if !run.report.trim().is_empty() {
        text.push_str(&format!("\n\n{}", truncate_str(run.report.trim(), REPORT_MAX - 400)));
    }
    let mut tickets: Vec<String> = run.ticket.iter().cloned().collect();
    tickets.extend(run.tasks.iter().filter_map(|t| t.ticket.clone()));
    if !tickets.is_empty() {
        text.push_str(&format!("\n\nTickets: {}", tickets.join(", ")));
    }
    text
}

/// What Details sends: the report of the task that is working, else the last one that has a report.
pub fn details_text(run: &RunView) -> String {
    let active = run.tasks.iter().find(|t| matches!(t.state, TaskState::Implementing | TaskState::InReview | TaskState::Changes | TaskState::NeedsOwner) && !t.report.trim().is_empty());
    let task = active.or_else(|| run.tasks.iter().rev().find(|t| !t.report.trim().is_empty()));
    match task {
        Some(t) => {
            let mut text = format!("Task {} {} ({}, round {}):\n\n{}", t.id, truncate_str(&t.title, 80), t.state.word(), t.round, t.report.trim());
            if !t.findings.is_empty() {
                text.push_str(&format!("\n\nOpen findings:\n- {}", t.findings.join("\n- ")));
            }
            if text.len() > REPORT_MAX {
                format!("{}\n[cut: the full report is on the board]", truncate_str(&text, REPORT_MAX))
            } else {
                text
            }
        }
        None => "No worker has reported yet.".to_string(),
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    use kagent_core::workflow::model::QuestionState;

    pub fn task(id: &str, title: &str, state: TaskState, round: u32) -> TaskView {
        TaskView { id: id.into(), title: title.into(), state, round, report: String::new(), findings: Vec::new(), ticket: None, error: String::new() }
    }

    pub fn run(id: &str, state: RunState, tasks: Vec<TaskView>) -> RunView {
        let now = Utc::now();
        RunView { id: id.into(), title: "Set up agent skill".into(), workflow: "plan-implement-review".into(), project: "/home/u/proj".into(), state, reason: String::new(), plan_summary: String::new(), tasks, questions: Vec::new(), report: String::new(), ticket: None, rejections: 0, created_at: now, updated_at: now }
    }

    pub fn question(id: &str, options: &[&str], state: QuestionState) -> QuestionView {
        QuestionView { id: id.into(), task: "M.2".into(), text: "Which database?".into(), options: options.iter().map(|o| o.to_string()).collect(), state }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;
    use kagent_core::workflow::model::QuestionState;

    #[test]
    fn the_live_message_shows_the_head_the_tasks_and_the_buttons_of_the_state() {
        let mut r = run("run_1", RunState::Working, vec![task("M.1", "Service core", TaskState::Done, 1), task("M.2", "cfo_run", TaskState::Done, 1), task("M.3", "cfo plot", TaskState::InReview, 2), task("M.4", "cybernoc bid", TaskState::Waiting, 0)]);
        let text = live_text(&r);
        assert!(text.starts_with("> Set up agent skill  -  working  -  2/4\n[x] M.1 Service core\n[x] M.2 cfo_run\n[~] M.3 cfo plot  -  review, round 2\n[ ] M.4 cybernoc bid\nplan-implement-review  -  0m"), "{text}");
        let labels = |r: &RunView| live_rows(r).iter().flatten().map(|(l, _)| l.clone()).collect::<Vec<_>>();
        assert_eq!(labels(&r), ["Pause", "Stop", "Details"]);
        r.state = RunState::Paused;
        assert_eq!(labels(&r), ["Continue", "Stop", "Details"]);
        assert_eq!((live_shape(&r), live_shape(&run("x", RunState::Working, vec![])), live_shape(&run("x", RunState::Done, vec![]))), ("paused", "running", "none"));
        r.state = RunState::Failed;
        r.reason = "a task failed".into();
        assert!(labels(&r).is_empty(), "no buttons once it is over");
        assert!(live_text(&r).contains("\na task failed\n"));
        let many = run("r", RunState::Working, (0..15).map(|i| task(&format!("T{i}"), "t", TaskState::Waiting, 0)).collect());
        assert!(live_text(&many).contains("\n... and 3 more\n"));
    }

    #[test]
    fn what_asks_the_owner_has_its_buttons() {
        let mut r = run("run_1", RunState::AwaitingApproval, vec![task("M.1", "Service core", TaskState::Waiting, 0)]);
        r.plan_summary = "Three steps.".into();
        let plan = plan_text(&r);
        assert!(plan.contains("Three steps.") && plan.contains("M.1. Service core"), "{plan}");
        assert_eq!(plan_rows(&r)[0].iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["Approve", "Changes", "Stop"]);
        let q = question("q1", &["Postgres", "SQLite"], QuestionState::Escalated);
        assert!(question_text(&r, &q).contains("Which database?") && question_text(&r, &q).contains("reply to this message"));
        assert_eq!(question_rows(&r, &q).len(), 2);
        assert!(question_text(&r, &question("q2", &[], QuestionState::Escalated)).ends_with("Reply to this message with your answer."));
        let mut t = task("M.3", "plot", TaskState::NeedsOwner, 3);
        t.report = "I did it.".into();
        t.findings = vec!["a.rs:3 missing test".into()];
        let d = decision_text(&r, &t);
        assert!(d.contains("after 3 round(s)") && d.contains("I did it.") && d.contains("- a.rs:3 missing test"), "{d}");
        assert_eq!(decision_rows(&r, &t)[0].iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["One more round", "Accept", "Drop"]);
    }

    #[test]
    fn the_end_has_the_result_and_the_tickets_and_details_are_cut() {
        let mut r = run("run_1", RunState::Done, vec![task("M.1", "a", TaskState::Done, 1)]);
        r.report = "All done.".into();
        r.ticket = Some("KA-1".into());
        r.tasks[0].ticket = Some("KA-2".into());
        let end = end_text(&r);
        assert!(end.starts_with("Run Set up agent skill: done\n1/1 tasks done") && end.contains("All done.") && end.ends_with("Tickets: KA-1, KA-2"), "{end}");
        assert_eq!(details_text(&r), "No worker has reported yet.");
        r.tasks[0].report = "x".repeat(5000);
        let d = details_text(&r);
        assert!(d.len() < 3700 && d.ends_with("[cut: the full report is on the board]"), "{}", d.len());
    }
}
