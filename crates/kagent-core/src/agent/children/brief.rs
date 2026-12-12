//! A worker's brief (agent-loop.md section F): one template for what a subagent, a workflow worker or a coding agent is told, as a
//! typed struct that renders to text, and the shape of what it returns, parsed back into parts the parent can read (`returned`).
//! The sections and their order are the owner's (plan T8): Goal, Out of scope, Read first, Done when, Checks, Constraints, Return,
//! Budget.

mod returned;

pub use returned::Returned;

/// What the parent reads for a part the worker did not say.
pub const NOT_STATED: &str = "not stated";

/// The first line of the fixed "What to return" shape: a job whose text holds it is answered in that shape, and its answer is parsed
/// (`Returned::parse`).
pub const SHAPE_MARK: &str = "End your final answer with these four parts, each starting a line with its label:";

/// The fixed shape of "What to return" (a workflow worker, a coder run).
pub const RETURN_SHAPE: &str = "End your final answer with these four parts, each starting a line with its label:\nResult: what you found or did\nVerified: what you checked and how (the command and what it printed)\nNot verified: what you did not check\nOpen questions: what the owner or the agent that started you must decide, or none";

/// The first line of a subagent's shape (`Returns::Subagent`): its answer is parsed with "Decisions taken".
pub const SUBAGENT_SHAPE_MARK: &str = "End your final answer with these five parts, each starting a line with its label:";

/// The shape of what a subagent of `agent_run` returns (plan T8): the four parts and what it decided itself.
pub const SUBAGENT_RETURN_SHAPE: &str = "End your final answer with these five parts, each starting a line with its label:\nResult: what you found or did\nVerified: what you checked and how (the command and what it printed)\nNot verified: what you did not check\nDecisions taken: what you decided yourself and why, or none\nOpen questions: what the owner or the agent that started you must decide, or none";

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

/// What the worker returns: the fixed four parts, the five of a subagent, or a format of the role's own (a plan, a verdict).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Returns {
    Report,
    Subagent,
    Format(String),
}

/// The template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brief {
    pub goal: String,
    /// What the neighbouring jobs own.
    pub out_of_scope: Vec<String>,
    /// The exact files to read first.
    pub read_first: Vec<String>,
    pub known: Vec<Known>,
    pub done_when: Vec<String>,
    /// The exact commands, and the counts that must pass.
    pub checks: Vec<String>,
    /// A building job (`Profile::builds`): `checks` must be there.
    pub needs_checks: bool,
    pub constraints: Vec<String>,
    pub returns: Returns,
    pub budget: Budget,
}

fn lines(items: &[String]) -> Vec<String> {
    items.iter().map(|l| l.trim().trim_start_matches("- ").trim().to_string()).filter(|l| !l.is_empty()).collect()
}

/// `Title:` and its lines; nothing when there are none.
fn section(out: &mut String, title: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    out.push_str(title);
    out.push('\n');
    for line in items {
        out.push_str(&format!("- {line}\n"));
    }
    out.push('\n');
}

impl Brief {
    /// A brief with the fixed shape of what to return and no more than a goal.
    pub fn new(goal: impl Into<String>) -> Self {
        Self { goal: goal.into(), out_of_scope: Vec::new(), read_first: Vec::new(), known: Vec::new(), done_when: Vec::new(), checks: Vec::new(), needs_checks: false, constraints: Vec::new(), returns: Returns::Report, budget: Budget::default() }
    }

    pub fn out_of_scope(mut self, items: &[String]) -> Self {
        self.out_of_scope = lines(items);
        self
    }

    pub fn read_first(mut self, items: &[String]) -> Self {
        self.read_first = lines(items);
        self
    }

    pub fn known(mut self, lines: &[String]) -> Self {
        self.known = lines.iter().filter_map(|l| Known::parse(l)).collect();
        self
    }

    pub fn done_when(mut self, items: &[String]) -> Self {
        self.done_when = lines(items);
        self
    }

    pub fn checks(mut self, items: &[String]) -> Self {
        self.checks = lines(items);
        self
    }

    /// The job may change files: a brief without `checks` is refused (plan T8).
    pub fn needs_checks(mut self, yes: bool) -> Self {
        self.needs_checks = yes;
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

    /// The fields that must be there and are not (agent-loop.md F.1): the goal, what done means, and the checks of a building job.
    pub fn missing(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.goal.trim().is_empty() {
            out.push("the goal (`prompt`)");
        }
        if self.done_when.iter().all(|l| l.trim().is_empty()) {
            out.push("what done means (`done_when`)");
        }
        if self.needs_checks && self.checks.is_empty() {
            out.push("the checks (`checks`)");
        }
        out
    }

    /// The refusal of a brief that lacks something, as a result for the model: what is missing and what to do.
    pub fn refusal(&self) -> Option<crate::tool::ToolOutput> {
        let missing = self.missing();
        let no_done = missing.iter().any(|m| m.contains("`done_when`"));
        let no_checks = missing.iter().any(|m| m.contains("`checks`"));
        let next = match (no_done, no_checks) {
            (true, false) => "add one or more checkable lines for what done means (`done_when`: what the worker must show to be finished), then call again",
            (true, true) => "add one or more checkable lines for what done means (`done_when`: what the worker must show to be finished) and the exact commands the subagent runs with the counts that must pass (`checks`), or give a read-only job to profile explore, then call again",
            (false, true) => "add the exact commands the subagent runs and the counts that must pass (`checks`), or give a read-only job to profile explore, then call again",
            (false, false) => "add the goal of the job (`prompt`), then call again",
        };
        (!missing.is_empty()).then(|| crate::tool::ToolOutput::not_done(&format!("the brief lacks {}", missing.join(" and ")), next))
    }

    /// The text the worker gets, in the owner's order; a section the caller did not fill is left out (a workflow worker's brief
    /// reads as before T8).
    pub fn render(&self) -> String {
        let mut out = format!("Goal: {}\n\n", self.goal.trim());
        section(&mut out, "Out of scope (what the neighbouring jobs own):", &self.out_of_scope);
        section(&mut out, "Read first (these files, nothing beyond unless they point you there):", &self.read_first);
        if self.known.is_empty() {
            out.push_str("What is already known: nothing stated.\n\n");
        } else {
            out.push_str("What is already known:\n");
            for k in &self.known {
                out.push_str(&format!("- {} (source: {})\n", k.text, k.source.as_deref().unwrap_or(NOT_STATED)));
            }
            out.push('\n');
        }
        section(&mut out, "What done means (each line is checkable):", &self.done_when);
        if self.done_when.is_empty() {
            out.push_str("What done means (each line is checkable):\n\n");
        }
        section(&mut out, "Checks (the exact commands, and the counts that must pass):", &self.checks);
        if self.constraints.is_empty() {
            out.push_str("Constraints (what must not be touched, what needs the owner): none stated.\n\n");
        } else {
            section(&mut out, "Constraints (what must not be touched, what needs the owner):", &self.constraints);
        }
        out.push_str(&format!("What to return:\n{}\n\n", match &self.returns {
            Returns::Report => RETURN_SHAPE.to_string(),
            Returns::Subagent => SUBAGENT_RETURN_SHAPE.to_string(),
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

/// Whether a job's text asks for a fixed shape (its answer is parsed).
pub fn wants_report(job_text: &str) -> bool {
    job_text.contains(SHAPE_MARK) || wants_decisions(job_text)
}

/// Whether a job's text asks for the subagent's shape (its answer has "Decisions taken").
pub fn wants_decisions(job_text: &str) -> bool {
    job_text.contains(SUBAGENT_SHAPE_MARK)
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

    /// Every part in `order` is in `text`, in that order.
    fn in_order(text: &str, order: &[&str]) {
        let mut from = 0;
        for part in order {
            let at = text[from..].find(part).unwrap_or_else(|| panic!("`{part}` is missing or out of order in:\n{text}"));
            from += at + part.len();
        }
    }

    #[test]
    fn a_brief_renders_every_section_in_its_place() {
        let text = full().render();
        in_order(&text, &["Goal: find what fills the disk", "What is already known:\n- /var is 80 percent full (source: df -h)\n- the owner thinks it is the journal (source: not stated)", "What done means (each line is checkable):\n- the biggest three directories", "Constraints (what must not be touched, what needs the owner):\n- delete nothing", "What to return:\nEnd your final answer with these four parts", "Budget: at most 15 tool calls, about 5 minutes.", "You know nothing else about this project: read what you need."]);
        assert!(wants_report(&text) && !wants_decisions(&text));
        assert!(!text.contains("Out of scope") && !text.contains("Read first") && !text.contains("Checks"), "a section nobody filled is left out: a workflow worker's brief reads as before: {text}");
        let bare = Brief::new("g").done_when(&["d".into()]).render();
        assert!(bare.contains("What is already known: nothing stated.") && bare.contains("none stated.") && bare.contains("Budget: the limits of your profile."), "{bare}");
        let plan = Brief::new("g").done_when(&["d".into()]).returns(Returns::Format("ONE json block".into())).render();
        assert!(plan.contains("What to return:\nONE json block\n") && !wants_report(&plan), "a role's own format is not the fixed shape");
    }

    #[test]
    fn the_owners_sections_render_in_his_order() {
        // plan T8: Goal, Out of scope, Read first, Done when, Checks, Constraints, Return, Budget ("What is already known" after Read first).
        let text = full()
            .out_of_scope(&["the UI (the other job owns it)".into()])
            .read_first(&["- crates/x/src/lib.rs".into(), " ".into()])
            .checks(&["cargo test -p x: 42 passed".into()])
            .returns(Returns::Subagent)
            .render();
        in_order(&text, &[
            "Goal: find what fills the disk\n\n",
            "Out of scope (what the neighbouring jobs own):\n- the UI (the other job owns it)\n\n",
            "Read first (these files, nothing beyond unless they point you there):\n- crates/x/src/lib.rs\n\n",
            "What is already known:\n",
            "What done means (each line is checkable):\n- the biggest three directories are named with their sizes\n\n",
            "Checks (the exact commands, and the counts that must pass):\n- cargo test -p x: 42 passed\n\n",
            "Constraints (what must not be touched, what needs the owner):\n- delete nothing\n\n",
            "What to return:\nEnd your final answer with these five parts, each starting a line with its label:\n",
            "Not verified: what you did not check\nDecisions taken: what you decided yourself and why, or none\nOpen questions:",
            "Budget: at most 15 tool calls, about 5 minutes.",
        ]);
        assert!(wants_report(&text) && wants_decisions(&text), "the subagent's shape is parsed, with its fifth part");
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
    fn a_building_brief_without_checks_is_refused_and_a_read_only_one_needs_none() {
        // plan T8: the same wording pattern as the refusal of a missing `done_when`.
        assert!(full().missing().is_empty(), "a read-only job needs no checks");
        let building = full().needs_checks(true);
        assert_eq!(building.missing(), vec!["the checks (`checks`)"]);
        let out = building.refusal().unwrap();
        assert_eq!(out.kind, crate::tool::ResultKind::NotDone);
        assert!(out.content.starts_with("not done: the brief lacks the checks (`checks`). Next: add the exact commands the subagent runs and the counts that must pass (`checks`), or give a read-only job to profile explore"), "{}", out.content);
        assert!(building.clone().checks(&["  ".into()]).refusal().is_some(), "a blank line is no check");
        assert!(building.checks(&["cargo test -p x: 12 passed".into()]).refusal().is_none());
        let both = Brief::new("g").needs_checks(true);
        assert_eq!(both.missing(), vec!["what done means (`done_when`)", "the checks (`checks`)"]);
        assert!(both.refusal().unwrap().content.starts_with("not done: the brief lacks what done means (`done_when`) and the checks (`checks`). Next: add one or more checkable lines"));
    }

    #[test]
    fn a_known_line_has_its_source_or_not_stated() {
        assert_eq!(Known::parse("- the port is 8080 (source: /etc/app.conf)"), Some(Known { text: "the port is 8080".into(), source: Some("/etc/app.conf".into()) }));
        assert_eq!(Known::parse("it is slow"), Some(Known { text: "it is slow".into(), source: None }));
        assert_eq!(Known::parse("  "), None);
    }
}
