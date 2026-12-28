//! The event that started a run (triggers.md section 3, security work): a closed record. Its text was written by strangers (a pull request's
//! title, a branch, a label) or can come from a model (the title of a run), so every field is checked by `check` before anything uses it,
//! and a worker reads the record only inside the fence of `prompts::event_block`. There is no field for a body, a comment or a log.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::push_names::ref_problem;
use super::worktree::hides;

/// What happened to a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrEvent {
    PrOpened,
    /// A new head commit.
    PrUpdated,
    ChecksFailed,
    ReviewSubmitted,
}

impl PrEvent {
    pub fn word(self) -> &'static str {
        match self {
            Self::PrOpened => "pr_opened",
            Self::PrUpdated => "pr_updated",
            Self::ChecksFailed => "checks_failed",
            Self::ReviewSubmitted => "review_submitted",
        }
    }
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Done,
    Failed,
    Stopped,
}

impl Outcome {
    pub fn word(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

/// The record. The order of the fields is the order of its canonical JSON: a change of it changes every payload hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "camelCase", deny_unknown_fields)]
pub enum Event {
    Github {
        repository: String,
        number: u32,
        event: PrEvent,
        branch: String,
        /// The head commit.
        commit: String,
        /// The id of the review, only of `review_submitted`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        review: Option<String>,
        /// Who made the event: of a review the reviewer, else the author of the pull request.
        author: String,
        bot: bool,
        draft: bool,
        /// The head branch is in another repository, or nobody said that it is not: no trigger fires on it (triggers.md section 7).
        #[serde(default = "unsaid")]
        fork: bool,
        /// A review by someone who is not known to have write access: no trigger fires on it either.
        #[serde(default = "unsaid")]
        stranger: bool,
        labels: Vec<String>,
        title: String,
    },
    Run {
        run: String,
        workflow: String,
        outcome: Outcome,
        project: String,
        title: String,
    },
}

/// A record that does not say it is one of a fork, or of a stranger.
fn unsaid() -> bool {
    true
}

const MAX_TITLE: usize = 300;
const MAX_LABEL: usize = 100;
const MAX_LABELS: usize = 20;
const MAX_PROJECT: usize = 4096;

/// 1 to `max` characters on one line, with nothing that hides or reorders text (the joiner inside an emoji may stand).
fn plain(text: &str, max: usize) -> bool {
    let bad = |c: char| (hides(c) && c != '\u{200D}') || matches!(c, '\u{2028}' | '\u{2029}');
    !text.trim().is_empty() && text.chars().count() <= max && !text.chars().any(bad)
}

/// 1 to `max` ASCII letters, digits and the characters of `more`, starting with a letter or digit.
fn word(text: &str, max: usize, more: &str) -> bool {
    text.len() <= max && text.starts_with(|c: char| c.is_ascii_alphanumeric()) && text.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c))
}

/// Whether a label may stand in a filter or a record.
pub fn label_ok(text: &str) -> bool {
    plain(text, MAX_LABEL)
}

impl Event {
    /// Every field against its rule. The error names the field and never holds its value: it is shown and logged.
    pub fn check(&self) -> Result<(), String> {
        let ok = |good: bool, field: &str| if good { Ok(()) } else { Err(format!("the field `{field}` of the event is not valid")) };
        match self {
            Self::Github { repository, number, event, branch, commit, review, author, labels, title, .. } => {
                ok(repository.split_once('/').is_some_and(|(o, n)| word(o, 39, "-") && !n.starts_with(['-', '.']) && !n.is_empty() && n.len() <= 100 && n.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))), "repository")?;
                ok((1..=999_999_999).contains(number), "number")?;
                ok(ref_problem(branch, false).is_none(), "branch")?;
                ok(commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "commit")?;
                ok((*event == PrEvent::ReviewSubmitted) == review.is_some() && review.as_ref().is_none_or(|r| word(r, 100, "_=-")), "review")?;
                ok(word(author, 60, "-_"), "author")?;
                ok(labels.len() <= MAX_LABELS && labels.iter().all(|l| label_ok(l)), "labels")?;
                ok(plain(title, MAX_TITLE), "title")
            }
            Self::Run { run, workflow, project, title, .. } => {
                ok(run.starts_with("run_") && word(run, 40, "_"), "run")?;
                ok(super::definition::valid_name(workflow), "workflow")?;
                ok(project.starts_with('/') && plain(project, MAX_PROJECT), "project")?;
                ok(plain(title, MAX_TITLE), "title")
            }
        }
    }

    /// What makes two events the same one (triggers.md section 3). Only of a checked record: its parts hold no separator.
    pub fn key(&self) -> String {
        match self {
            Self::Github { repository, number, event, commit, review, .. } => format!("github:{repository}#{number}:{}:{}", event.word(), review.as_deref().unwrap_or(commit)),
            Self::Run { run, outcome, .. } => format!("run:{run}:{}", outcome.word()),
        }
    }

    /// The SHA-256 of the record as canonical JSON (the fields in their order).
    pub fn payload_hash(&self) -> String {
        sha256_hex(&serde_json::to_vec(self).unwrap_or_default())
    }

    /// The record as `(field, value)` lines, for the fence.
    pub fn lines(&self) -> Vec<(&'static str, String)> {
        match self {
            Self::Github { repository, number, event, branch, commit, author, bot, draft, labels, title, review: _, fork: _, stranger: _ } => vec![
                ("source", "github".into()),
                ("repository", repository.clone()),
                ("number", number.to_string()),
                ("event", event.word().into()),
                ("branch", branch.clone()),
                ("commit", commit.clone()),
                ("author", format!("{author}{}", if *bot { " (a bot)" } else { "" })),
                ("draft", if *draft { "yes".into() } else { "no".into() }),
                ("labels", labels.join(", ")),
                ("title", title.clone()),
            ],
            Self::Run { run, workflow, outcome, project, title } => {
                vec![("source", "run".into()), ("run", run.clone()), ("workflow", workflow.clone()), ("outcome", outcome.word().into()), ("project", project.clone()), ("title", title.clone())]
            }
        }
    }
}

/// The SHA-256 of `data`, as hex: the name of a receipt is that of its key.
pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// Which trigger started a run (triggers.md section 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunTrigger {
    pub id: String,
    /// The key of the event.
    pub key: String,
    /// 1, or the depth of the run whose end was the event plus 1.
    pub depth: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr() -> Event {
        Event::Github {
            repository: "me/app".into(),
            number: 7,
            event: PrEvent::PrUpdated,
            branch: "kagent/run_1/t1".into(),
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
            review: None,
            author: "octo-cat".into(),
            bot: false,
            draft: false,
            fork: false,
            stranger: false,
            labels: vec!["good first issue".into()],
            title: "Fix the parser".into(),
        }
    }

    fn with(f: impl FnOnce(&mut serde_json::Value)) -> Result<Event, String> {
        let mut v = serde_json::to_value(pr()).unwrap();
        f(&mut v);
        let e: Event = serde_json::from_value(v).map_err(|e| e.to_string())?;
        e.check().map(|()| e)
    }

    #[test]
    fn an_event_with_a_field_that_fails_its_rule_is_not_valid_and_the_error_never_holds_the_value() {
        pr().check().unwrap();
        let bad = [
            ("branch", "a..b"), ("branch", "-x"), ("branch", "a b"), ("branch", "$(id)~1"), ("commit", "abc"), ("commit", "0123456789ABCDEF0123456789abcdef01234567"),
            ("author", ""), ("author", "a b"), ("author", "-x"), ("author", "x;id"), ("repository", "me"), ("repository", "me/app/x"), ("repository", "me/../x"),
            ("repository", "me/.x"), ("title", ""), ("title", "a\nb"), ("title", "a\u{202e}b"), ("title", "a\u{1b}[31m"), ("title", "a\u{2028}b"),
        ];
        for (field, value) in bad {
            let err = with(|v| v[field] = value.into()).unwrap_err();
            assert_eq!(err, format!("the field `{field}` of the event is not valid"), "{value:?}");
        }
        assert!(with(|v| v["title"] = "x".repeat(301).into()).is_err());
        assert!(with(|v| v["labels"] = serde_json::json!(["ok", "two\nlines"])).unwrap_err().contains("`labels`"));
        assert!(with(|v| v["labels"] = serde_json::json!(vec!["l"; 21])).is_err());
        assert!(with(|v| v["number"] = 0.into()).is_err());
        // A review has an id and nothing else has one.
        assert!(with(|v| v["event"] = "review_submitted".into()).unwrap_err().contains("`review`"));
        assert!(with(|v| v["review"] = "PRR_x".into()).is_err());
        assert_eq!(with(|v| { v["event"] = "review_submitted".into(); v["review"] = "PRR_kwDO=".into(); }).unwrap().key(), "github:me/app#7:review_submitted:PRR_kwDO=");
        // Characters nobody sees, in every place of a free text: a model would read what the owner cannot.
        for hidden in ['\u{200B}', '\u{2060}', '\u{2064}', '\u{00AD}', '\u{180E}', '\u{E0000}', '\u{E0041}', '\u{E007F}'] {
            let text = format!("Fix{hidden} it");
            assert!(with(|v| v["title"] = text.clone().into()).unwrap_err().contains("`title`"), "U+{:04X}", hidden as u32);
            assert!(!label_ok(&text), "U+{:04X}", hidden as u32);
            assert_eq!(crate::workflow::worktree::clean_line(&text, 300), "Fix it");
        }
        // What a title may hold: letters of any language, an emoji, a backtick (the fence changes it).
        with(|v| v["title"] = "Popravi šumnike 🐛 `x`".into()).unwrap();
    }

    #[test]
    fn the_record_is_closed() {
        for field in ["body", "comment", "log", "instructions"] {
            assert!(with(|v| v[field] = "x".into()).unwrap_err().contains("unknown field"), "{field}");
        }
    }

    #[test]
    fn a_record_that_does_not_say_where_its_branch_is_or_who_made_it_counts_as_a_strangers() {
        let said = |e: Event| matches!(e, Event::Github { fork: true, .. });
        assert!(!said(with(|_| {}).unwrap()));
        assert!(said(with(|v| { v.as_object_mut().unwrap().remove("fork"); }).unwrap()));
        let unsaid = with(|v| { v.as_object_mut().unwrap().remove("stranger"); }).unwrap();
        assert!(matches!(unsaid, Event::Github { stranger: true, .. }) && matches!(pr(), Event::Github { stranger: false, .. }));
    }

    #[test]
    fn the_key_says_which_event_it_is_and_the_payload_hash_changes_with_every_field() {
        assert_eq!(pr().key(), "github:me/app#7:pr_updated:0123456789abcdef0123456789abcdef01234567");
        let run = Event::Run { run: "run_12ab34cd".into(), workflow: "plan-only".into(), outcome: Outcome::Done, project: "/p".into(), title: "t".into() };
        run.check().unwrap();
        assert_eq!(run.key(), "run:run_12ab34cd:done");
        let other = with(|v| v["title"] = "Fix the parser!".into()).unwrap();
        assert_eq!(other.key(), pr().key());
        assert_ne!(other.payload_hash(), pr().payload_hash());
        assert_eq!(pr().payload_hash(), with(|_| {}).unwrap().payload_hash(), "the same record, read back");
        // Pinned: a reordered field would make every stored receipt a mismatch.
        assert!(serde_json::to_string(&pr()).unwrap().starts_with(r#"{"source":"github","repository":"me/app","number":7,"event":"pr_updated","branch":"#));
    }
}
