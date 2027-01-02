//! The only words a text may use about a run (workflows.md section 27.8): each task by its highest recorded rung, with the lower rungs that
//! have no record said, and the run's outcome in one or two sentences. Used by the report, `workflow_status`, the end notice, the desk's
//! outcome and the ticket's note, so none of them says more than the records.

use std::sync::OnceLock;

use regex::Regex;

use super::ladder::{self, plain, short, Ladder, Rung};
use super::model::{Run, Task, TaskState, Verdict};


/// What the tests of a ladder allow to be said.
pub fn tests_words(l: &Ladder) -> String {
    if l.checks.is_empty() {
        return "tests not run".into();
    }
    let names: Vec<String> = l.checks.iter().map(|c| {
        let counts = c.counts.as_deref().map(|n| format!(": {n}")).unwrap_or_default();
        format!("{} {}{counts}", c.name, if c.passed { "passed" } else { "failed" })
    }).collect();
    let head = if l.tests_failed() { "tests failed" } else { "tests pass" };
    format!("{head} ({})", names.join("; "))
}

/// The state word of a task: "done" only for a task the reviewer passed or the owner accepted, with who said so.
pub fn state_words(t: &Task) -> String {
    match t.state {
        TaskState::Done if t.accepted => "done (accepted by the owner)".into(),
        TaskState::Done if t.rounds.last().is_some_and(|r| r.verdict == Some(Verdict::Pass)) => "done (reviewed)".into(),
        // A step of a flow: it ended, nobody reviewed it.
        TaskState::Done if t.rounds.is_empty() => "done".into(),
        TaskState::Done => "done (reviewed, findings listed)".into(),
        s => s.word().into(),
    }
}

/// The ladder of a task in words: its highest rung, the rungs below it that have no record, and the tests.
pub fn ladder_words(l: &Ladder) -> String {
    if l.waiting {
        return "waiting for its worker's return".into();
    }
    let files = if l.edited_count == 1 { "1 file".to_string() } else { format!("{} files", l.edited_count) };
    let rung = match l.rung {
        Rung::None => "nothing edited".to_string(),
        Rung::Edited => format!("edited ({files}), not committed"),
        Rung::Checked if l.edited_count > 0 => format!("edited ({files}) and checked, not committed"),
        Rung::Checked => "checked, nothing edited".to_string(),
        Rung::Committed => format!("committed {}", short(l.commit.as_deref().unwrap_or_default())),
        Rung::Joined => format!("joined {} into the run's branch", short(l.joined.as_deref().unwrap_or_default())),
        Rung::Pushed => format!("pushed {} at {}", l.pushed.as_deref().unwrap_or_default(), short(l.commit.as_deref().unwrap_or_default())),
        // No record reaches this one (section 27.11).
        Rung::MergedByOwner => l.rung.word().to_string(),
    };
    match (&l.pushed, &l.push_note) {
        (Some(_), _) => format!("{rung}, {}", tests_words(l)),
        (None, Some(why)) => format!("{rung}, {}; not pushed ({why})", tests_words(l)),
        (None, None) => format!("{rung}, {}; not pushed", tests_words(l)),
    }
}

/// One line of a task: its state, then what the records show.
pub fn task_line(run: &Run, t: &Task) -> String {
    format!("{}; recorded: {}", state_words(t), ladder_words(&ladder::of(run, t)))
}

/// A worker's report that claims a test result (it says a test, a check or a build passed).
pub fn claims_tested(report: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)\b(tests?|checks?|builds?|cargo test|pytest|clippy|lint)\b[^.\n]{0,40}\b(pass(es|ed|ing)?|green|succeed(s|ed)?|ok)\b").expect("a valid pattern"));
    re.is_match(report)
}

/// The note when a worker's report claims a test result that no record shows.
pub fn claim_note(run: &Run, t: &Task) -> Option<&'static str> {
    (claims_tested(t.last_report()) && ladder::of(run, t).checks.is_empty()).then_some("the worker's report says it tested; no test ran in its tool log")
}

/// The run's outcome in one or two sentences, from the ladders (section 27.8).
pub fn outcome(run: &Run) -> String {
    if let Some(flow) = &run.flow {
        return flow.outcome_words();
    }
    let (done, total) = run.counts();
    let ladders: Vec<(&Task, Ladder)> = run.tasks.iter().map(|t| (t, ladder::of(run, t))).collect();
    let of_done = |f: &dyn Fn(&Ladder) -> bool| ladders.iter().filter(|(t, l)| t.state == TaskState::Done && f(l)).count();
    let pushed = of_done(&|l| l.rung == Rung::Pushed);
    let joined = of_done(&|l| l.rung == Rung::Joined);
    let committed = of_done(&|l| l.rung == Rung::Committed);
    let edited = of_done(&|l| matches!(l.rung, Rung::Edited | Rung::Checked) && l.edited_count > 0);
    let mut parts = vec![format!("{done} of {total} tasks done (reviewed or accepted)")];
    if pushed > 0 {
        parts.push(format!("{pushed} pushed by KAgent's own record"));
    }
    if joined > 0 {
        parts.push(format!("{joined} joined into the run's branch"));
    }
    if committed > 0 {
        parts.push(format!("{committed} committed on their branches"));
    }
    if edited > 0 {
        parts.push(format!("{edited} edited and not committed"));
    }
    let not_run = of_done(&|l| l.checks.is_empty());
    let failed = of_done(&|l| l.tests_failed());
    if done > 0 {
        parts.push(match (not_run, failed) {
            (0, 0) => "tests pass on every one".to_string(),
            (n, 0) if n == done => "tests not run".to_string(),
            (n, 0) => format!("tests not run on {n}"),
            (0, f) => format!("tests failed on {f}"),
            (n, f) => format!("tests not run on {n}, failed on {f}"),
        });
    }
    let waiting = ladders.iter().filter(|(_, l)| l.waiting).count();
    if waiting > 0 {
        parts.push(format!("{waiting} waiting for a worker's return"));
    }
    format!("{}. {}", parts.join("; "), ending(run))
}

/// The closing sentence about pushes and merges, decided from KAgent's own push record (`run.pushes`), never from a rung alone: a task
/// can be below `pushed` while the record holds a finished push (asked again or failed after an earlier push, or a push of another commit).
/// Names and commit ids come only from the record, as plain text of a sane length. "Nothing was merged." is always true: KAgent never merges.
pub fn ending(run: &Run) -> String {
    if run.tasks.iter().any(|t| ladder::of(run, t).rung == Rung::Pushed) {
        return "Nothing was merged.".into();
    }
    let Some(e) = run.pushes.iter().find(|e| e.pushed.is_some()) else { return "Nothing was pushed or merged.".into() };
    match (e.facts.as_ref(), e.pushed.as_deref()) {
        (Some(f), Some(at)) => format!("A push of {} at {} is in KAgent's record, but not at the task's commit. Nothing was merged.", plain(&f.branch), plain(short(at))),
        _ => "A push is in KAgent's record (see the run's push cards). Nothing was merged.".into(),
    }
}

/// What waits for the owner now, in one line; none when nothing does.
pub fn needs_you(run: &Run) -> Option<String> {
    let mut what = Vec::new();
    let needs: Vec<&str> = run.tasks.iter().filter(|t| t.state == TaskState::NeedsOwner).map(|t| t.id.as_str()).collect();
    if !needs.is_empty() {
        what.push(format!("a decision about {}", needs.join(", ")));
    }
    if let Some(n) = run.flow.as_ref().and_then(|f| f.nodes.iter().find(|n| n.ask.is_some())) {
        what.push(format!("an answer at the step {}", n.id));
    }
    let asked = run.questions.iter().filter(|q| q.answer.is_none()).count();
    if asked > 0 {
        what.push(format!("{asked} open question(s)"));
    }
    if run.tasks.iter().all(|t| t.state.is_final()) && run.tasks.iter().any(|t| t.state == TaskState::Done && !t.changed_files.is_empty()) {
        what.push("reading the diff and merging it yourself".into());
    }
    (!what.is_empty()).then(|| format!("Needs you: {}.", what.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claim_of_a_test_is_found_and_plain_words_are_not() {
        assert!(claims_tested("Changed a.rs; cargo test passes."));
        assert!(claims_tested("Verified: all tests passed"));
        assert!(claims_tested("the build is green"));
        assert!(!claims_tested("Changed a.rs. Not verified: nothing was run"));
        assert!(!claims_tested("I wrote a test for the parser"));
    }
}
