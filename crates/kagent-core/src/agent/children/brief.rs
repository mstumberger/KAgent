//! A worker's brief (agent-loop.md section F): one template for what a subagent, a workflow worker or a coding agent is told, as a
//! typed struct that renders to text, and the shape of what it returns, parsed back into parts the parent can read.

use serde::{Deserialize, Serialize};

/// What the parent reads for a part the worker did not say.
pub const NOT_STATED: &str = "not stated";

/// The first line of the fixed "What to return" shape: a job whose text holds it is answered in that shape, and its answer is parsed
/// (`Returned::parse`).
pub const SHAPE_MARK: &str = "End your final answer with these four parts, each starting a line with its label:";

/// The fixed shape of "What to return".
pub const RETURN_SHAPE: &str = "End your final answer with these four parts, each starting a line with its label:\nResult: what you found or did\nVerified: what you checked and how (the command and what it printed)\nNot verified: what you did not check\nOpen questions: what the owner or the agent that started you must decide, or none";

/// A fact the worker is told, and where it comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub text: String,
    pub source: Option<String>,
}

impl Known {
    /// One line as the Brain writes it: `the port is 8080 (source: /etc/app.conf)`; without a source it is `not stated`.
    pub fn parse(line: &str) -> Option<Self> {
        let line = line.trim().trim_start_matches("- ").trim();
        if line.is_empty() {
            return None;
        }
        if let Some(open) = line.rfind("(source:") {
            if let Some(source) = line[open + 8..].strip_suffix(')') {
                let text = line[..open].trim();
                if !text.is_empty() {
                    return Some(Self { text: text.to_string(), source: Some(source.trim().to_string()).filter(|s| !s.is_empty()) });
                }
            }
        }
        Some(Self { text: line.to_string(), source: None })
    }
}

/// What a worker may spend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Budget {
    pub calls: Option<u32>,
    /// Model requests (a workflow's unit, workflows.md section 17), not tool calls.
    pub requests: Option<u64>,
    pub minutes: Option<u32>,
}

/// What the worker returns: the fixed four parts, or a format of the role's own (a plan, a verdict).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Returns {
    Report,
    Format(String),
}

/// The template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brief {
    pub goal: String,
    pub known: Vec<Known>,
    pub done_when: Vec<String>,
    pub constraints: Vec<String>,
    pub returns: Returns,
    pub budget: Budget,
}

fn lines(items: &[String]) -> Vec<String> {
    items.iter().map(|l| l.trim().trim_start_matches("- ").trim().to_string()).filter(|l| !l.is_empty()).collect()
}

impl Brief {
    /// A brief with the fixed shape of what to return and no more than a goal.
    pub fn new(goal: impl Into<String>) -> Self {
        Self { goal: goal.into(), known: Vec::new(), done_when: Vec::new(), constraints: Vec::new(), returns: Returns::Report, budget: Budget::default() }
    }

    pub fn known(mut self, lines: &[String]) -> Self {
        self.known = lines.iter().filter_map(|l| Known::parse(l)).collect();
        self
    }

    pub fn done_when(mut self, items: &[String]) -> Self {
        self.done_when = lines(items);
        self
    }

    pub fn constraints(mut self, items: &[String]) -> Self {
        self.constraints = lines(items);
        self
    }

    pub fn returns(mut self, returns: Returns) -> Self {
        self.returns = returns;
        self
    }

    pub fn budget(mut self, calls: Option<u32>, minutes: Option<u32>) -> Self {
        self.budget = Budget { calls, requests: None, minutes };
        self
    }

    /// The limits of a workflow run's task, in the engine's unit: model requests and minutes.
    pub fn budget_requests(mut self, requests: Option<u64>, minutes: Option<u64>) -> Self {
        self.budget = Budget { calls: None, requests, minutes: minutes.map(|m| m.min(u32::MAX as u64) as u32) };
        self
    }

    /// The fields that must be there and are not (agent-loop.md F.1): the goal, and what done means.
    pub fn missing(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.goal.trim().is_empty() {
            out.push("the goal (`prompt`)");
        }
        if self.done_when.iter().all(|l| l.trim().is_empty()) {
            out.push("what done means (`done_when`)");
        }
        out
    }

    /// The refusal of a brief that lacks something, as a result for the model: what is missing and what to do.
    pub fn refusal(&self) -> Option<crate::tool::ToolOutput> {
        let missing = self.missing();
        (!missing.is_empty()).then(|| {
            crate::tool::ToolOutput::not_done(&format!("the brief lacks {}", missing.join(" and ")), "add one or more checkable lines for what done means (`done_when`: what the worker must show to be finished), then call again")
        })
    }

    /// The text the worker gets.
    pub fn render(&self) -> String {
        let mut out = format!("Goal: {}\n\n", self.goal.trim());
        if self.known.is_empty() {
            out.push_str("What is already known: nothing stated.\n\n");
        } else {
            out.push_str("What is already known:\n");
            for k in &self.known {
                out.push_str(&format!("- {} (source: {})\n", k.text, k.source.as_deref().unwrap_or(NOT_STATED)));
            }
            out.push('\n');
        }
        out.push_str("What done means (each line is checkable):\n");
        for line in &self.done_when {
            out.push_str(&format!("- {line}\n"));
        }
        out.push('\n');
        if self.constraints.is_empty() {
            out.push_str("Constraints (what must not be touched, what needs the owner): none stated.\n\n");
        } else {
            out.push_str("Constraints (what must not be touched, what needs the owner):\n");
            for line in &self.constraints {
                out.push_str(&format!("- {line}\n"));
            }
            out.push('\n');
        }
        out.push_str(&format!("What to return:\n{}\n\n", match &self.returns {
            Returns::Report => RETURN_SHAPE.to_string(),
            Returns::Format(text) => text.trim().to_string(),
        }));
        out.push_str("Budget: ");
        match (self.budget.calls.map(u64::from).or(self.budget.requests), self.budget.minutes) {
            (None, None) => out.push_str("the limits of your profile."),
            (calls, minutes) => {
                let mut parts = Vec::new();
                if let Some(n) = calls {
                    parts.push(format!("at most {n} {}", if self.budget.calls.is_some() { "tool calls" } else { "model requests" }));
                }
                if let Some(m) = minutes {
                    parts.push(format!("about {m} minutes"));
                }
                out.push_str(&parts.join(", "));
                out.push('.');
            }
        }
        out.push_str("\n\nYou know nothing else about this project: read what you need.");
        out
    }
}

/// Whether a job's text asks for the fixed shape (its answer is parsed).
pub fn wants_report(job_text: &str) -> bool {
    job_text.contains(SHAPE_MARK)
}

/// A worker's answer, in the parts of "What to return".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Returned {
    pub result: String,
    pub verified: String,
    pub not_verified: String,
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
}

/// The label a line starts with, and what follows it: `Result: x`, `**Verified:** x`, `- Not verified: x`.
fn label_of(line: &str) -> Option<(Part, &str)> {
    let s = line.trim_start().trim_start_matches(['*', '#', '-', ' ']);
    let lower = s.to_lowercase();
    for (label, part) in [("not verified", Part::NotVerified), ("verified", Part::Verified), ("open questions", Part::Open), ("result", Part::Result)] {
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
    /// The parts of `text`: a part that is not there reads `not stated`; an answer with none of the labels is the result, whole.
    pub fn parse(text: &str) -> Self {
        let raw = text.trim().to_string();
        let mut parts: [Option<String>; 4] = [None, None, None, None];
        let mut current: Option<usize> = None;
        for line in raw.lines() {
            if let Some((part, rest)) = label_of(line) {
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
        let take = |i: usize| parts[i].as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        if parts.iter().all(Option::is_none) {
            return Self { result: raw.clone(), verified: NOT_STATED.into(), not_verified: NOT_STATED.into(), open_questions: NOT_STATED.into(), raw };
        }
        Self {
            result: take(Part::Result as usize).unwrap_or_else(|| NOT_STATED.into()),
            verified: take(Part::Verified as usize).unwrap_or_else(|| NOT_STATED.into()),
            not_verified: take(Part::NotVerified as usize).unwrap_or_else(|| NOT_STATED.into()),
            open_questions: take(Part::Open as usize).unwrap_or_else(|| NOT_STATED.into()),
            raw,
        }
    }

    /// What the parent reads: the four parts, one label each, `not stated` in plain sight.
    pub fn render(&self) -> String {
        format!("Result: {}\nVerified: {}\nNot verified: {}\nOpen questions: {}", self.result, self.verified, self.not_verified, self.open_questions)
    }

    /// The worker did not say what it verified.
    pub fn unverified(&self) -> bool {
        self.verified == NOT_STATED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Brief {
        Brief::new("find what fills the disk")
            .known(&["/var is 80 percent full (source: df -h)".into(), "the owner thinks it is the journal".into()])
            .done_when(&["the biggest three directories are named with their sizes".into()])
            .constraints(&["delete nothing".into()])
            .budget(Some(15), Some(5))
    }

    #[test]
    fn a_brief_renders_every_section_in_its_place() {
        let text = full().render();
        let order = ["Goal: find what fills the disk", "What is already known:\n- /var is 80 percent full (source: df -h)\n- the owner thinks it is the journal (source: not stated)", "What done means (each line is checkable):\n- the biggest three directories", "Constraints (what must not be touched, what needs the owner):\n- delete nothing", "What to return:\nEnd your final answer with these four parts", "Budget: at most 15 tool calls, about 5 minutes.", "You know nothing else about this project: read what you need."];
        let mut from = 0;
        for part in order {
            let at = text[from..].find(part).unwrap_or_else(|| panic!("`{part}` is missing or out of order in:\n{text}"));
            from += at + part.len();
        }
        assert!(wants_report(&text));
        let bare = Brief::new("g").done_when(&["d".into()]).render();
        assert!(bare.contains("What is already known: nothing stated.") && bare.contains("none stated.") && bare.contains("Budget: the limits of your profile."), "{bare}");
        let plan = Brief::new("g").done_when(&["d".into()]).returns(Returns::Format("ONE json block".into())).render();
        assert!(plan.contains("What to return:\nONE json block\n") && !wants_report(&plan), "a role's own format is not the fixed shape");
    }

    #[test]
    fn a_brief_without_what_done_means_is_refused_with_what_is_missing() {
        assert!(full().missing().is_empty() && full().refusal().is_none());
        let no_done = Brief::new("g").done_when(&["  ".into(), "".into()]);
        assert_eq!(no_done.missing(), vec!["what done means (`done_when`)"]);
        let out = no_done.refusal().unwrap();
        assert_eq!(out.kind, crate::tool::ResultKind::NotDone);
        assert!(out.content.starts_with("not done: the brief lacks what done means (`done_when`). Next: add one or more checkable lines"), "{}", out.content);
        assert_eq!(Brief::new(" ").missing(), vec!["the goal (`prompt`)", "what done means (`done_when`)"]);
        assert!(Brief::new("g").done_when(&["- a line".into()]).missing().is_empty(), "a leading dash is not part of the line");
    }

    #[test]
    fn the_answer_is_parsed_into_its_parts() {
        let r = Returned::parse("I looked.\n\nResult: /var/log is 12 GB, the journal 9 GB\nVerified: du -sh /var/*, it printed 12G for log\nsecond line of it\nNot verified: the docker folder\nOpen questions: none");
        assert_eq!(r.result, "/var/log is 12 GB, the journal 9 GB");
        assert_eq!(r.verified, "du -sh /var/*, it printed 12G for log\nsecond line of it");
        assert_eq!((r.not_verified.as_str(), r.open_questions.as_str()), ("the docker folder", "none"));
        assert!(r.raw.starts_with("I looked.") && !r.unverified());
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
    fn a_known_line_has_its_source_or_not_stated() {
        assert_eq!(Known::parse("- the port is 8080 (source: /etc/app.conf)"), Some(Known { text: "the port is 8080".into(), source: Some("/etc/app.conf".into()) }));
        assert_eq!(Known::parse("it is slow"), Some(Known { text: "it is slow".into(), source: None }));
        assert_eq!(Known::parse("  "), None);
    }
}
