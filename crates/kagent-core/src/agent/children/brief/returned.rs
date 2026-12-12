//! A worker's answer, parsed back into the parts of "What to return" (agent-loop.md F.3): the four parts of a workflow worker and a
//! coder run, and the five of a subagent of `agent_run` ("Decisions taken" too, plan T8).

use serde::{Deserialize, Serialize};

use super::NOT_STATED;

/// A worker's answer, in the parts of "What to return".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Returned {
    pub result: String,
    pub verified: String,
    pub not_verified: String,
    /// What the worker decided itself: `None` for the four-part shape, `not stated` when the five-part answer lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decisions: Option<String>,
    pub open_questions: String,
    /// The answer as the worker wrote it.
    pub raw: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Result,
    Verified,
    NotVerified,
    Open,
    Decisions,
}

/// The label a line starts with, and what follows it: `Result: x`, `**Verified:** x`, `- Not verified: x`. "Decisions taken" is a
/// label only when the shape asked for it.
fn label_of(line: &str, decisions: bool) -> Option<(Part, &str)> {
    let s = line.trim_start().trim_start_matches(['*', '#', '-', ' ']);
    let lower = s.to_lowercase();
    let labels = [("not verified", Part::NotVerified), ("verified", Part::Verified), ("open questions", Part::Open), ("result", Part::Result), ("decisions taken", Part::Decisions)];
    for (label, part) in labels.into_iter().filter(|(_, p)| decisions || *p != Part::Decisions) {
        if lower.starts_with(label) {
            let rest = s[label.len()..].trim_start_matches('*');
            if let Some(rest) = rest.strip_prefix(':') {
                return Some((part, rest.trim_start_matches('*').trim()));
            }
        }
    }
    None
}

impl Returned {
    /// The four parts of `text`: a part that is not there reads `not stated`; an answer with none of the labels is the result, whole.
    pub fn parse(text: &str) -> Self {
        Self::parse_shape(text, false)
    }

    /// The five parts of a subagent's answer (`Returns::Subagent`).
    pub fn parse_subagent(text: &str) -> Self {
        Self::parse_shape(text, true)
    }

    fn parse_shape(text: &str, decisions: bool) -> Self {
        let raw = text.trim().to_string();
        let mut parts: [Option<String>; 5] = [None, None, None, None, None];
        let mut current: Option<usize> = None;
        for line in raw.lines() {
            if let Some((part, rest)) = label_of(line, decisions) {
                let i = part as usize;
                current = Some(i);
                parts[i].get_or_insert_with(String::new).push_str(rest);
            } else if let Some(i) = current {
                if let Some(buf) = parts[i].as_mut() {
                    buf.push('\n');
                    buf.push_str(line);
                }
            }
        }
        let take = |i: usize| parts[i].as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).unwrap_or_else(|| NOT_STATED.into());
        let decided = decisions.then(|| take(Part::Decisions as usize));
        if parts.iter().all(Option::is_none) {
            return Self { result: raw.clone(), verified: NOT_STATED.into(), not_verified: NOT_STATED.into(), decisions: decided, open_questions: NOT_STATED.into(), raw };
        }
        Self {
            result: take(Part::Result as usize),
            verified: take(Part::Verified as usize),
            not_verified: take(Part::NotVerified as usize),
            decisions: decided,
            open_questions: take(Part::Open as usize),
            raw,
        }
    }

    /// What the parent reads: the parts, one label each, `not stated` in plain sight.
    pub fn render(&self) -> String {
        let decisions = self.decisions.as_deref().map(|d| format!("Decisions taken: {d}\n")).unwrap_or_default();
        format!("Result: {}\nVerified: {}\nNot verified: {}\n{decisions}Open questions: {}", self.result, self.verified, self.not_verified, self.open_questions)
    }

    /// The worker did not say what it verified.
    pub fn unverified(&self) -> bool {
        self.verified == NOT_STATED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_parsed_into_its_parts() {
        let r = Returned::parse("I looked.\n\nResult: /var/log is 12 GB, the journal 9 GB\nVerified: du -sh /var/*, it printed 12G for log\nsecond line of it\nNot verified: the docker folder\nOpen questions: none");
        assert_eq!(r.result, "/var/log is 12 GB, the journal 9 GB");
        assert_eq!(r.verified, "du -sh /var/*, it printed 12G for log\nsecond line of it");
        assert_eq!((r.not_verified.as_str(), r.open_questions.as_str()), ("the docker folder", "none"));
        assert!(r.raw.starts_with("I looked.") && !r.unverified() && r.decisions.is_none());
        // Labels in any case, in markdown, and "Not verified" is not "Verified".
        let r = Returned::parse("**Result:** done\n- verified: ran the tests\n## Not Verified: the UI\n**Open questions**: which port?");
        assert_eq!((r.result.as_str(), r.verified.as_str(), r.not_verified.as_str(), r.open_questions.as_str()), ("done", "ran the tests", "the UI", "which port?"));
    }

    #[test]
    fn a_part_that_is_missing_reads_not_stated_and_a_label_in_a_sentence_is_none() {
        let r = Returned::parse("Result: the config is fixed");
        assert_eq!((r.verified.as_str(), r.not_verified.as_str(), r.open_questions.as_str()), (NOT_STATED, NOT_STATED, NOT_STATED));
        assert!(r.unverified() && r.render().contains("Verified: not stated\nNot verified: not stated"));
        let r = Returned::parse("The result: unclear. I verified: nothing. Everything is fine.");
        assert_eq!((r.result.as_str(), r.verified.as_str()), ("The result: unclear. I verified: nothing. Everything is fine.", NOT_STATED), "no label starts a line: the whole answer is the result");
        assert_eq!(Returned::parse("").result, "");
    }

    #[test]
    fn a_subagents_answer_has_decisions_taken_and_the_four_part_shape_does_not() {
        // plan T8: the owner's reports separate what was verified, what was not, and what the worker decided itself.
        let text = "Result: fixed\nVerified: cargo test, 12 passed\nNot verified: the UI\nDecisions taken: kept the old name\nfor the API\nOpen questions: none";
        let r = Returned::parse_subagent(text);
        assert_eq!((r.not_verified.as_str(), r.decisions.as_deref(), r.open_questions.as_str()), ("the UI", Some("kept the old name\nfor the API"), "none"));
        assert_eq!(r.render(), "Result: fixed\nVerified: cargo test, 12 passed\nNot verified: the UI\nDecisions taken: kept the old name\nfor the API\nOpen questions: none");
        // Left out: `not stated`, in plain sight.
        let r = Returned::parse_subagent("Result: fixed\nVerified: ran it");
        assert_eq!(r.decisions.as_deref(), Some(NOT_STATED));
        assert!(r.render().contains("Not verified: not stated\nDecisions taken: not stated\nOpen questions: not stated"), "{}", r.render());
        assert_eq!(Returned::parse_subagent("no labels at all").decisions.as_deref(), Some(NOT_STATED));
        // The four-part shape of a workflow worker reads as before: the label is no label there, its line stays in the part above.
        let r = Returned::parse(text);
        assert_eq!((r.decisions, r.not_verified.as_str()), (None, "the UI\nDecisions taken: kept the old name\nfor the API"));
        assert!(!Returned::parse("Result: x").render().contains("Decisions"));
    }
}
