//! The class of a task and the implementer's two workers (workflows.md section 19). The class is a value the planner or the owner sets and the
//! engine reads: it picks between the two workers the OWNER configured, and is never a key, a worker name, a model, a route or a budget.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::attempts::clean;
use super::definition::{coder_model_problem, valid_model_ref, Definition, Kind, Role, Step, WorkerRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskClass {
    #[default]
    Routine,
    Hard,
}

impl TaskClass {
    pub fn word(self) -> &'static str {
        match self {
            Self::Routine => "routine",
            Self::Hard => "hard",
        }
    }

    /// Exactly `routine` or `hard` after trimming, ignoring case: nothing else is a class.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "routine" => Some(Self::Routine),
            "hard" => Some(Self::Hard),
            _ => None,
        }
    }
}

/// The class a plan's value stands for (workflows.md section 19.1): `None` (missing) and a good word are read; anything else is `routine` with a
/// note for the gate. The value is only ever compared with the two words: it is never used as a name.
pub fn read_class(value: Option<&Value>) -> (TaskClass, Option<String>) {
    match value {
        None | Some(Value::Null) => (TaskClass::Routine, None),
        Some(Value::String(s)) => match TaskClass::parse(s) {
            Some(c) => (c, None),
            None => (TaskClass::Routine, Some(format!("class: '{}' is not routine or hard, read as routine", clean(s).chars().take(40).collect::<String>()))),
        },
        Some(Value::Object(_) | Value::Array(_)) => (TaskClass::Routine, Some("class: not a text (routine or hard), read as routine".into())),
        Some(other) => (TaskClass::Routine, Some(format!("class: {} is not routine or hard, read as routine", clean(&other.to_string()).chars().take(40).collect::<String>()))),
    }
}

/// Who set a task's class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassBy {
    #[default]
    Planner,
    Owner,
}

/// The implementer step's second worker (workflows.md section 19.2): a worker the owner configured, for tasks of the class `hard`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct HardWorker {
    pub worker: WorkerRef,
    #[serde(default)]
    pub model: Option<String>,
}

/// What a task will get: the worker, the model of the step (the owner's later pick for the task, 17.6, is on the task) and whether the class
/// chose it. For the page and the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Assigned {
    /// `kind:profile`.
    pub worker: String,
    pub model: Option<String>,
    /// The definition has two workers, so the class picked this one.
    pub by_class: bool,
}

impl Definition {
    /// The worker and the model ref the implementer step gives a task of `class` (workflows.md section 19.3): the hard worker for `hard` when the step
    /// has one, else the step's own.
    pub fn implementer_for(&self, class: TaskClass) -> Option<(&WorkerRef, Option<&str>)> {
        let step = self.step(Role::Implementer)?;
        match (&step.hard, class) {
            (Some(h), TaskClass::Hard) => Some((&h.worker, h.model.as_deref())),
            _ => Some((step.worker.as_ref()?, step.model.as_deref())),
        }
    }

    /// Does the implementer step have a second worker, so that the class is used?
    pub fn has_classes(&self) -> bool {
        self.step(Role::Implementer).is_some_and(|s| s.hard.is_some())
    }

    pub fn assigned(&self, class: TaskClass) -> Option<Assigned> {
        let (w, model) = self.implementer_for(class)?;
        Some(Assigned { worker: super::scorecard::worker_word(w), model: model.map(str::to_string), by_class: self.has_classes() })
    }

    /// The rules of `hard` (workflows.md section 19.2).
    pub(super) fn check_hard(&self, s: &Step, h: &HardWorker, at: &str, known_profile: &dyn Fn(Kind, &str) -> bool) -> Result<(), String> {
        if s.role != Role::Implementer {
            return Err(format!("{at}.hard: only the implementer step has a second worker"));
        }
        let w = &h.worker;
        if !known_profile(w.kind, &w.profile) {
            return Err(match w.kind {
                Kind::Subagent => format!("{at}.hard.worker.profile: no profile '{}' (Settings -> Subagents, or planner, implementer, reviewer, general, explore)", w.profile),
                Kind::Coder => format!("{at}.hard.worker.profile: no coding agent profile '{}' (Settings -> Coding agents)", w.profile),
            });
        }
        if let Some(m) = &h.model {
            if w.kind == Kind::Coder {
                if let Some(why) = coder_model_problem(m) {
                    return Err(format!("{at}.hard.model: {why}"));
                }
            } else if !valid_model_ref(m) {
                return Err(format!("{at}.hard.model: '{m}' is not a model ref (<providerId>::<modelId>)"));
            }
        }
        if s.worker.as_ref() == Some(w) && s.model == h.model {
            return Err(format!("{at}.hard: the hard worker is the same as the routine one: leave `hard` out"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_class_is_one_of_two_words_and_everything_else_is_routine_with_a_note() {
        for (v, class) in [(json!("routine"), TaskClass::Routine), (json!("hard"), TaskClass::Hard), (json!(" Hard "), TaskClass::Hard), (json!("ROUTINE"), TaskClass::Routine)] {
            assert_eq!(read_class(Some(&v)), (class, None), "{v}");
        }
        assert_eq!(read_class(None), (TaskClass::Routine, None));
        assert_eq!(read_class(Some(&Value::Null)), (TaskClass::Routine, None));
        for v in [json!("complex"), json!("hard!!"), json!(""), json!(3), json!(true), json!({"worker": "strong-coder"}), json!(["hard"]), json!("hard, worker: strong-coder"), json!("x".repeat(500))] {
            let (c, note) = read_class(Some(&v));
            assert_eq!(c, TaskClass::Routine, "{v}");
            let note = note.unwrap_or_else(|| panic!("no note for {v}"));
            assert!(note.starts_with("class: ") && note.chars().count() < 120, "{note}");
        }
        let (_, note) = read_class(Some(&json!("a\nb\u{7}c")));
        assert!(!note.unwrap().contains(['\n', '\u{7}']));
    }
}
