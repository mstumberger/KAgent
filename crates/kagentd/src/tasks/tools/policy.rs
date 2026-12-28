//! A schedule policy set through the `tasks` tool (automations.md section 10, rule 9): it decides what runs unattended, so it asks
//! the owner every time, is never remembered, and is refused where no owner can answer. The same marks as the sensitive actions of
//! `home` (home-assistant.md section 6.2).

use kagent_core::tool::CallAssessment;
use serde_json::Value;

use crate::tasks::store::policy::Policy;
use crate::tasks::store::{chars, TaskStore, WORKFLOW_FIXED};

/// The reason on the card, and in the refusal where nobody can answer.
pub const REASON: &str = "a schedule policy decides what runs unattended: setting one asks every time";

/// The policy this call sets, if it sets one. `pause`, `resume` and `done` take no fields.
fn asked(input: &Value) -> Option<&Value> {
    matches!(input.get("action").and_then(Value::as_str), Some("add" | "update")).then(|| input.get("policy")).flatten().filter(|p| !p.is_null())
}

fn text<'a>(input: &'a Value, key: &str) -> &'a str {
    input.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Turn the assessment of a call that sets a policy into one that asks the owner, present, every time.
pub fn mark(assessment: &mut CallAssessment, store: &TaskStore, input: &Value) {
    let Some(policy) = asked(input) else { return };
    let words = serde_json::from_value::<Policy>(policy.clone()).map(|p| p.describe()).unwrap_or_else(|_| "one that is refused".into());
    let named = if text(input, "action") == "add" {
        let title = if text(input, "title").is_empty() { text(input, "what") } else { text(input, "title") };
        format!("add the task \"{}\"", chars(title, 60))
    } else {
        let id = text(input, "id");
        format!("change the task \"{}\"", store.get(id).map_or_else(|| id.to_string(), |t| chars(&t.title, 60).to_string()))
    };
    assessment.summary = format!("tasks: {named}, with the schedule policy: {words}");
    assessment.rule_key = "tasks policy".into();
    assessment.read_only = false;
    (assessment.needs_approval, assessment.always_ask, assessment.full_asks, assessment.owner_only) = (true, true, true, true);
    assessment.ask_reason = Some(REASON.into());
}

/// Why a call that sets a policy would be refused anyway: said before the owner is asked.
pub fn refusal(store: &TaskStore, input: &Value) -> Option<String> {
    let policy = asked(input)?;
    let why = match serde_json::from_value::<Policy>(policy.clone()).map_err(|e| format!("invalid policy: {e}")).and_then(|p| p.check()) {
        Err(why) => Some(why),
        Ok(()) if text(input, "action") == "update" => match store.get(text(input, "id")) {
            None => Some(format!("no task {}", text(input, "id"))),
            Some(t) if t.builtin.is_some() => Some("a built-in task has no schedule policy".into()),
            Some(t) if t.workflow.is_some() => Some(WORKFLOW_FIXED.into()),
            Some(_) => None,
        },
        Ok(()) => None,
    };
    why.map(|why| format!("not executed: {why}"))
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
