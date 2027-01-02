//! The implementer answers every finding id (workflows.md section 27.2): one line per id, `f2: declined - <reason>`, in the text of a
//! subagent or of a coding agent alike. A return that misses an id is sent back once; a second miss is not accepted.

use std::sync::{Arc, OnceLock};

use regex::Regex;
use tokio_util::sync::CancellationToken;

use super::definition::Role;
use super::engine::Engine;
use super::findings::AnswerKind;
use super::worker::{Outcome, Prompt, Stop};

/// The longest reason kept.
pub const WHY_MAX: usize = 400;

/// What the implementer is told about answering (the prompt explains the check, the engine enforces it).
pub const ANSWER_RULE: &str = "answer EVERY finding id on its own line, exactly `fN: fixed - <what you changed>`, `fN: partly - <what is left and why>` or `fN: declined - <why>`, one or two sentences each; fix only a demonstrated defect in what the task asked for or a regression the task introduced, with the smallest complete change; decline a suggestion, a naming preference or a hypothetical case with the reason; a return that skips an id is refused";

fn line() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?im)^[ \t]*(?:[-*][ \t]*)?\**(f\d{1,4})\**[ \t]*[:\-\u{2013}][ \t]*\**(fixed|partly|declined)\**[ \t]*(?:[-:\u{2013}][ \t]*)?(.*)$").expect("a valid pattern"))
}

/// The answers in `text` to the ids `sent`, or the problem in words for the implementer.
pub fn parse(text: &str, sent: &[String]) -> Result<Vec<(String, AnswerKind, String)>, String> {
    let mut out: Vec<(String, AnswerKind, String)> = Vec::new();
    let mut problems: Vec<String> = Vec::new();
    for c in line().captures_iter(text) {
        let id = c[1].to_ascii_lowercase();
        let kind = AnswerKind::parse(&c[2]).expect("the pattern names the three words");
        let why = c[3].trim().trim_matches('*').trim().to_string();
        if !sent.contains(&id) {
            problems.push(format!("{id} is not a finding of this round"));
        } else if out.iter().any(|(i, _, _)| *i == id) {
            problems.push(format!("{id} is answered twice"));
        } else if why.is_empty() {
            problems.push(format!("the answer to {id} has no reason"));
        } else {
            out.push((id, kind, crate::agent::children::cut(&why, WHY_MAX).to_string()));
        }
    }
    let missing: Vec<&str> = sent.iter().filter(|s| !out.iter().any(|(i, _, _)| i == *s)).map(String::as_str).collect();
    if !missing.is_empty() {
        problems.insert(0, format!("your answer has no line for {}", missing.join(", ")));
    }
    if problems.is_empty() { Ok(out) } else { Err(format!("{}; answer every finding id with `fN: fixed | partly | declined - <reason>`", problems.join("; "))) }
}

/// The ids not answered in `text` (for the record of a refused return).
pub fn missing(text: &str, sent: &[String]) -> Vec<String> {
    let answered: Vec<String> = line().captures_iter(text).map(|c| c[1].to_ascii_lowercase()).collect();
    sent.iter().filter(|s| !answered.contains(s)).cloned().collect()
}

pub fn retry_text(problem: &str) -> String {
    format!("Your answer could not be used: {problem}. End again with your report and one line per finding id.")
}

/// What the implementer's round gave: its outcome and the answers, or the ids it did not answer after the one retry.
pub(super) enum Answered {
    Kept(Outcome, Vec<(String, AnswerKind, String)>),
    Missing(Outcome, Vec<String>),
}

/// The implementer's round whose answers are checked: its run, task, worker title, first text and round.
pub(super) struct Asked<'a> {
    pub run: &'a str,
    pub task: &'a str,
    pub what: &'a str,
    pub fresh: &'a str,
    pub round: u32,
}

impl Engine {
    /// Check the implementer's answers to `sent`; a return that misses goes back once (a coder: a new run with `fresh` and the problem).
    pub(super) async fn implementer_answers(self: &Arc<Self>, asked: Asked<'_>, sent: &[String], out: Outcome, cancel: &CancellationToken) -> Result<Answered, Stop> {
        let Asked { run: run_id, task: task_id, what, fresh, round } = asked;
        if sent.is_empty() {
            return Ok(Answered::Kept(out, Vec::new()));
        }
        let problem = match parse(&out.text, sent) {
            Ok(a) => return Ok(Answered::Kept(out, a)),
            Err(p) => p,
        };
        let retry = retry_text(&problem);
        let again = self.run_worker(run_id, task_id, Role::Implementer, what, Prompt { fresh: format!("{fresh}\n{retry}"), resume: Some((out.session.clone(), retry)), skill: None }, round, cancel).await?;
        // The files of both answers are the round's.
        let mut changed = out.changed;
        changed.extend(again.changed.iter().filter(|f| !changed.contains(f)).cloned().collect::<Vec<_>>());
        let again = Outcome { changed, ..again };
        match parse(&again.text, sent) {
            Ok(a) => Ok(Answered::Kept(again, a)),
            Err(_) => {
                let gone = missing(&again.text, sent);
                Ok(Answered::Missing(again, if gone.is_empty() { sent.to_vec() } else { gone }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn every_id_is_answered_in_the_one_shape() {
        let text = "What changed: x\nf1: fixed - the parser refuses an empty name\n- f2: Declined: the cache is another task\n* **f3** - partly \u{2013} the error is returned\n";
        let a = parse(text, &ids(&["f1", "f2", "f3"])).unwrap();
        assert_eq!(a.iter().map(|(i, k, _)| (i.as_str(), k.word())).collect::<Vec<_>>(), [("f1", "fixed"), ("f2", "declined"), ("f3", "partly")]);
        assert_eq!(a[1].2, "the cache is another task");
    }

    #[test]
    fn a_skipped_unknown_double_or_bare_answer_is_refused_with_why() {
        let sent = ids(&["f1", "f2"]);
        assert!(parse("f1: fixed - done it", &sent).unwrap_err().starts_with("your answer has no line for f2"));
        assert!(parse("f1: fixed - a\nf2: fixed - b\nf9: declined - c", &sent).unwrap_err().contains("f9 is not a finding of this round"));
        assert!(parse("f1: fixed - a\nf1: declined - b\nf2: fixed - c", &sent).unwrap_err().contains("f1 is answered twice"));
        assert!(parse("f1: fixed\nf2: fixed - c", &sent).unwrap_err().contains("the answer to f1 has no reason"));
        // A word that is not one of the three is no answer.
        assert!(parse("f1: wontfix - x\nf2: fixed - c", &sent).unwrap_err().contains("no line for f1"));
        assert_eq!(missing("f1: fixed - a", &sent), ["f2"]);
    }

    #[test]
    fn a_long_reason_is_cut() {
        let long = "x".repeat(900);
        let a = parse(&format!("f1: declined - {long}"), &ids(&["f1"])).unwrap();
        assert!(a[0].2.len() <= WHY_MAX + 3);
    }
}
