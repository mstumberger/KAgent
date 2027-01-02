//! The run's report (`do: summary`, workflows.md section 3.3): written by the engine from the tasks, no model.

use super::budget;
use super::model::{Run, TaskState};
use crate::agent::children::{cut, cut_marked};

pub fn summary(run: &Run) -> String {
    // The outcome first, from the records (workflows.md section 27.8), then only what needs the owner.
    let mut out = format!("Run {} of {}. Outcome: {}\n", run.id, run.workflow, super::ladder_words::outcome(run));
    if let Some(needs) = super::ladder_words::needs_you(run) {
        out.push_str(&format!("{needs}\n"));
    }
    out.push_str(&usage_lines(run, "Usage"));
    out.push_str(&budget_lines(run));
    if !run.plan_summary.is_empty() {
        out.push_str(&format!("\nPlan: {}\n", run.plan_summary));
    }
    out.push_str("\nTasks:\n");
    for t in &run.tasks {
        let rounds = if t.rounds.len() > 1 { format!(", {} rounds", t.rounds.len()) } else { String::new() };
        out.push_str(&format!("- {} {}: {}{rounds}\n", t.id, t.title, super::ladder_words::task_line(run, t)));
        if let Some(note) = super::ladder_words::claim_note(run, t) {
            out.push_str(&format!("    {note}\n"));
        }
        if !t.error.is_empty() {
            out.push_str(&format!("    {}\n", cut(&t.error, 300)));
        }
        out.push_str(&class_lines(run, t));
        out.push_str(&task_usage(t));
        out.push_str(&task_budget(run, t));
        // The engine's own facts (workflows.md section 16.5): names and outcomes, never the output.
        if let Some((round, results)) = t.last_checks() {
            out.push_str(&super::checks::facts::report_line(results, round));
        }
        if t.state == TaskState::Done || t.state == TaskState::NeedsOwner {
            let report = t.last_report().trim();
            if !report.is_empty() {
                out.push_str(&format!("    report: {}\n", cut(report, 400).replace('\n', " ")));
            }
        }
        for f in t.open_findings().into_iter().filter(|_| t.state == TaskState::Done && t.rounds.last().is_some_and(|r| r.verdict == Some(super::model::Verdict::Changes))) {
            out.push_str(&format!("    must (not fixed, no implementer): {}\n", f.what));
        }
        out.push_str(&answered_lines(t));
    }
    let should: Vec<String> = run.tasks.iter().flat_map(|t| t.should_findings().into_iter().map(move |f| format!("- {} {}{}: {}", t.id, f.file, if f.line > 0 { format!(":{}", f.line) } else { String::new() }, f.what))).collect();
    if !should.is_empty() {
        out.push_str(&format!("\nFindings to look at later (should):\n{}\n", should.join("\n")));
    }
    let mut files: Vec<&str> = run.tasks.iter().flat_map(|t| t.changed_files.iter().map(String::as_str)).collect();
    files.sort_unstable();
    files.dedup();
    if !files.is_empty() {
        out.push_str(&format!("\nFiles changed: {}\n", files.join(", ")));
    }
    out
}

/// The run's budget line and the limits an answer or a stream went past (workflows.md section 17.8). Numbers made by the engine.
pub(super) fn budget_lines(run: &Run) -> String {
    let mut out = String::new();
    let limits = budget::run_limits(run);
    if !limits.is_none() {
        out.push_str(&format!("Budget of the run: {}{}\n", budget::describe(&limits, &budget::Used::of(&run.usage, 0)), warned_note(run, "", &limits)));
    }
    for o in &run.over {
        let who = if o.scope == budget::Scope::Run { "the run".to_string() } else { format!("task {}", o.task) };
        out.push_str(&format!("Over its limit: {who}, {}: {} of {} (the last answer passed the limit)\n", o.unit.word(), o.used, o.limit));
    }
    out
}

/// " (notices sent: requests 70%, minutes 90%)": the thresholds announced for the limits shown (section 17.12).
fn warned_note(run: &Run, task: &str, limits: &budget::Limits) -> String {
    let said: Vec<String> = budget::Unit::ALL.iter().filter_map(|u| super::budget_warn::level_of(run, task, *u, limits.get(*u)?).map(|l| format!("{} {l}%", u.word()))).collect();
    if said.is_empty() { String::new() } else { format!(" (notices sent: {})", said.join(", ")) }
}

/// What a task has used against its limits, and what it waits for.
fn task_budget(run: &Run, t: &super::model::Task) -> String {
    let role = if t.state == TaskState::InReview { super::definition::Role::Reviewer } else { super::definition::Role::Implementer };
    let limits = budget::task_limits(run, &t.id, role);
    let mut out = String::new();
    if !limits.is_none() {
        out.push_str(&format!("    budget: {}{}\n", budget::describe(&limits, &budget::Used::of(&t.usage, 0)), warned_note(run, &t.id, &limits)));
    }
    if let Some(h) = super::engine::Engine::hold_of(t) {
        out.push_str(&format!("    waiting for the owner: {}\n", h.reason()));
    }
    out
}

/// A routine task that took this many rounds or more is said so in the report (a fact: nothing is promoted by it, workflows.md section 19.6).
pub const MANY_ROUNDS: usize = 4;

/// The class of a task and the worker it got (workflows.md section 19.5). Engine-made words; the note of an unreadable class holds a few characters
/// of the planner's value, so it stands on a line that starts with `|` (data, section 13.8).
fn class_lines(run: &Run, t: &super::model::Task) -> String {
    use super::class::{ClassBy, TaskClass};
    // Who wrote it and who reviewed it, in a team (workflows.md section 26.9): names of the owner's roster.
    let mut out = super::engine::Engine::team_line(run, t).map(|l| format!("    {l}\n")).unwrap_or_default();
    let Some(a) = run.definition.assigned_to(t) else { return out };
    if a.by_class {
        let model = a.model.as_deref().map(|m| format!(" ({m})")).unwrap_or_default();
        let by = if t.class_by == ClassBy::Owner { ", set by the owner" } else { "" };
        out.push_str(&format!("    class: {}, implementer {}{model}{by}\n", t.class.word(), a.worker));
    } else if t.class == TaskClass::Hard {
        out.push_str("    class: hard (not used: this workflow has one implementer worker)\n");
    }
    if let Some(note) = &t.class_note {
        out.push_str(&format!("|     {note}\n"));
    }
    if t.class == TaskClass::Routine && a.by_class && t.rounds.len() >= MANY_ROUNDS {
        out.push_str(&format!("    this routine task needed {} rounds\n", t.rounds.len()));
    }
    out
}

/// The run's total, and the planner's share. Numbers made by the engine; empty when nothing was counted.
pub(super) fn usage_lines(run: &Run, title: &str) -> String {
    if run.usage.is_empty() {
        return String::new();
    }
    let planner = if run.planner_usage.is_empty() { String::new() } else { format!("\n  of which the planner: {}", run.planner_usage.line()) };
    format!("{title}: {}{planner}\n", run.usage.line())
}

/// A task's usage and, when it had more than one attempt, each of them. The reasons are words of workers or tools (data): their lines
/// start with `|` (workflows.md section 13.8).
fn task_usage(t: &super::model::Task) -> String {
    let mut out = String::new();
    if !t.usage.is_empty() {
        out.push_str(&format!("    usage: {}\n", t.usage.line()));
    }
    if t.attempts.len() > 1 {
        out.push_str(&format!("    attempts: {}\n", t.attempts.len()));
        for a in &t.attempts {
            let how = a.outcome.as_deref().unwrap_or("open");
            let transient = if a.transient { " (transient)" } else { "" };
            let reason = if a.reason.is_empty() { String::new() } else { format!(": {}", a.reason) };
            let auto = if a.auto { ", started by itself" } else { "" };
            out.push_str(&format!("|     attempt {}{auto}: {how}{transient}{reason}\n", a.n));
        }
    }
    out
}

/// ", comparison cmp_1234abcd, candidate B" for a candidate of a comparison, else nothing. The label is neutral: no worker, no model, and never
/// the mapping (workflows.md section 22.4).
pub fn candidate_note(run: &Run) -> String {
    run.compare.as_ref().map(|c| format!(", comparison {}, candidate {}", c.comparison, c.label)).unwrap_or_default()
}

/// What `workflow_status` says about one run, for the Brain.
pub fn status(run: &Run) -> String {
    let (done, total) = run.counts();
    let mut out = format!("Run {} \"{}\" ({}{}): {}", run.id, run.title, run.workflow, candidate_note(run), run.state.word());
    if !run.reason.is_empty() {
        out.push_str(&format!(" ({})", run.reason));
    }
    out.push_str(&format!(", {done} of {total} tasks done.\n"));
    for t in &run.tasks {
        let round = if t.round > 0 && matches!(t.state, TaskState::Implementing | TaskState::InReview | TaskState::Changes) { format!(", round {}", t.round) } else { String::new() };
        out.push_str(&format!("- {} {}: {}{round}\n", t.id, t.title, super::ladder_words::task_line(run, t)));
        out.push_str(&class_lines(run, t));
        out.push_str(&task_usage(t));
        out.push_str(&task_budget(run, t));
        if let Some(p) = t.park.as_ref().filter(|_| t.state == TaskState::Parked && t.park.as_ref().is_some_and(|p| p.hold.is_none())) {
            let until = p.until.map_or("no reset time known; parked until the owner continues it".to_string(), |u| format!("until {}", super::park::when(u, chrono::Utc::now())));
            out.push_str(&format!("    parked {until}: {}\n", cut(&p.reason, 200)));
        }
    }
    out.push_str(&super::conflict_text::status_lines(&run.conflicts));
    out.push_str(&usage_lines(run, "Usage so far"));
    out.push_str(&budget_lines(run));
    for q in run.questions.iter().filter(|q| q.answer.is_none()) {
        out.push_str(&format!("Open question {} from task {}: {}\n", q.id, q.task, cut(&q.text, 300)));
    }
    if run.state == super::RunState::AwaitingApproval {
        out.push_str("The plan waits for the owner's approval.\n");
    }
    if run.state == super::RunState::AwaitingChecks {
        out.push_str(&format!("The run waits for the owner to approve {} check command(s) for this project on the Runs page; nothing else can approve them.\n", run.pending_checks.len()));
    }
    out
}

/// What `workflow_run` asks the owner: the workflow, the project and the workers.
pub fn card(def: &super::Definition, project: &str, goal: &str) -> String {
    let workers: Vec<String> = def
        .steps
        .iter()
        .filter_map(|s| {
            s.worker.as_ref().map(|w| {
                let hard = s.hard.as_ref().map(|h| format!("; hard tasks: {}{}", h.worker.profile, h.model.as_deref().map(|m| format!(", {m}")).unwrap_or_default())).unwrap_or_default();
                format!("{} ({}{}{hard})", s.role.word(), w.profile, s.model.as_deref().map(|m| format!(", {m}")).unwrap_or_default())
            })
        })
        .collect();
    format!("run the workflow {} in {} with {}: {}", def.name, project.rsplit('/').next().unwrap_or(project), workers.join(", "), cut_marked(goal, 100))
}

/// The preview of the card of `workflow_run` and `flow_run`: what the summary cuts, whole.
pub fn whole_goal(project: &str, goal: &str) -> String {
    format!("Project: {project}\nGoal:\n{}", goal.trim())
}

/// The findings the implementer declined and the repeats that were held (workflows.md section 27): words of workers, on lines that start
/// with `|` (section 13.8).
fn answered_lines(t: &super::model::Task) -> String {
    let mut out = String::new();
    for f in t.rounds.iter().flat_map(|r| r.findings.iter()) {
        if let Some(a) = f.answer.as_ref().filter(|a| a.kind == super::findings::AnswerKind::Declined) {
            out.push_str(&format!("|     declined {}: {} - {}\n", f.id, cut(f.what.trim(), 200).replace('\n', " "), cut(a.why.trim(), 300).replace('\n', " ")));
        } else if f.held.is_some() {
            out.push_str(&format!("|     held {} (repeats declined {} without evidence KAgent could verify): {}\n", f.id, f.repeats.as_deref().unwrap_or("?"), cut(f.what.trim(), 200).replace('\n', " ")));
        }
    }
    out
}
