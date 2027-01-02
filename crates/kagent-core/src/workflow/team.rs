//! The team of a definition (workflows.md section 26): a roster of members the planner assigns tasks to, the assignee of a task read
//! as a value and checked against the roster, and the worker a task gets. A member's name is only ever compared with the roster: it is
//! never a path, a branch or an argument of a command.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::attempts::clean;
use super::class::{Assigned, ClassBy};
use super::definition::{valid_model_ref, Definition, Kind, Role, WorkerRef};
use super::model::{PlanDoc, Task};

pub const MAX_MEMBERS: usize = 8;
pub const MAX_LIMIT: u32 = 8;
pub const MAX_GOOD_FOR: usize = 200;

/// One member of the roster (workflows.md section 26.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct Member {
    pub name: String,
    pub worker: WorkerRef,
    /// A subagent member's model ref (required for one: it is what the member is); none for a coder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// One line the planner reads to pick the member.
    pub good_for: String,
    /// Tasks of this member worked on at once (1..8, default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl Member {
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(1)
    }
}

/// Who a task of a team belongs to and what happened to it as a team's task (workflows.md section 26.2).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskTeam {
    /// The member's name (checked against the roster by the plan check; what the planner wrote, cut, until then).
    pub assignee: String,
    #[serde(default)]
    pub by: ClassBy,
    /// The owner's reassignments, oldest first (workflows.md section 26.6).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reassigned: Vec<Reassign>,
    /// The member that reviewed each round (section 26.4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<Review>,
    /// The task in the run's branch (section 26.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<super::join::JoinRecord>,
    /// How often its join conflicted (section 26.6): once goes back to the writer, twice to the owner.
    #[serde(default)]
    pub join_conflicts: u32,
    /// The run's branch moved under a join once already (section 26.5).
    #[serde(default)]
    pub join_moved: u32,
}

/// The owner gave a task to another member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reassign {
    pub from: String,
    pub to: String,
    pub at: chrono::DateTime<chrono::Utc>,
    /// The task's state when it was reassigned.
    pub state: String,
}

/// The member that reviewed a round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub round: u32,
    pub member: String,
}

/// `^[a-z0-9][a-z0-9-]{0,31}$`
pub fn valid_member_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 32 && chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The `team` of a file or of the form's JSON, each with its index in a serde error (`team[1]: unknown field ...`).
pub(super) fn parse_team(raw: Vec<Value>) -> Result<Vec<Member>, String> {
    raw.into_iter().enumerate().map(|(i, m)| serde_json::from_value::<Member>(m).map_err(|e| format!("team[{i}]: {e}"))).collect()
}

/// The assignee the planner wrote, as the value it is: a text (trimmed, control characters gone, cut to 40 characters) or empty for
/// anything that is not a text. Never a name until the plan check found it on the roster.
pub fn read_assignee(value: Option<&Value>) -> Option<String> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(clean(s.trim()).chars().take(40).collect()),
        Some(_) => Some(String::new()),
    }
}

impl Definition {
    pub fn has_team(&self) -> bool {
        !self.team.is_empty()
    }

    pub fn member(&self, name: &str) -> Option<&Member> {
        self.team.iter().find(|m| m.name == name)
    }

    /// The member a task is assigned to, when the definition has a team and the name is on it.
    pub fn member_of(&self, task: &Task) -> Option<&Member> {
        task.team.as_ref().and_then(|t| self.member(&t.assignee)).filter(|_| self.has_team())
    }

    /// The worker and the model ref that write a task (workflows.md section 26.4): its member with a team, else the one its class picks.
    pub fn worker_for(&self, task: &Task) -> Option<(&WorkerRef, Option<&str>)> {
        if self.has_team() {
            return self.member_of(task).map(|m| (&m.worker, m.model.as_deref()));
        }
        if self.per_node {
            return self.steps.iter().find(|s| s.id == task.id).and_then(|s| s.worker.as_ref().map(|w| (w, s.model.as_deref())));
        }
        self.implementer_for(task.class)
    }

    /// What a task will get, for the page and the report.
    pub fn assigned_to(&self, task: &Task) -> Option<Assigned> {
        if !self.has_team() && !self.per_node {
            return self.assigned(task.class);
        }
        let (w, model) = self.worker_for(task)?;
        Some(Assigned { worker: super::scorecard::worker_word(w), model: model.map(str::to_string), by_class: false })
    }

    /// The names of the roster, in its order.
    pub fn member_names(&self) -> Vec<String> {
        self.team.iter().map(|m| m.name.clone()).collect()
    }

    /// The rules of a roster (workflows.md section 26.1).
    pub(super) fn check_team(&self, known_profile: &dyn Fn(Kind, &str) -> bool) -> Result<(), String> {
        if self.team.is_empty() {
            return Ok(());
        }
        if self.team.len() > MAX_MEMBERS {
            return Err(format!("team: 1 to {MAX_MEMBERS} members, not {}", self.team.len()));
        }
        for (i, m) in self.team.iter().enumerate() {
            let at = format!("team[{i}]");
            if !valid_member_name(&m.name) {
                return Err(format!("{at}.name: lower case letters, digits and hyphens, at most 32, starting with a letter or digit"));
            }
            if self.team[..i].iter().any(|o| o.name == m.name) {
                return Err(format!("{at}.name: `{}` is used by an earlier member", m.name));
            }
            if !known_profile(m.worker.kind, &m.worker.profile) {
                return Err(match m.worker.kind {
                    Kind::Subagent => format!("{at}.worker.profile: no profile '{}' (Settings -> Subagents, or implementer, general)", m.worker.profile),
                    Kind::Coder => format!("{at}.worker.profile: no coding agent profile '{}' (Settings -> Coding agents: claude-edit, codex-edit, opencode-edit, agy-edit)", m.worker.profile),
                });
            }
            match (m.worker.kind, &m.model) {
                (Kind::Coder, Some(_)) => return Err(format!("{at}.model: a coding agent uses the model of its profile; leave `model` out of a coder member")),
                (Kind::Subagent, None) => return Err(format!("{at}.model: a member on one of KAgent's own models names its model ref (<providerId>::<modelId>): it is what the member is")),
                (Kind::Subagent, Some(model)) if !valid_model_ref(model) => return Err(format!("{at}.model: '{model}' is not a model ref (<providerId>::<modelId>)")),
                _ => {}
            }
            let good = m.good_for.trim();
            if good.is_empty() || good.chars().count() > MAX_GOOD_FOR || good.contains(['\n', '\r']) {
                return Err(format!("{at}.good_for: one line of 1 to {MAX_GOOD_FOR} characters"));
            }
            if let Some(l) = m.limit {
                if !(1..=MAX_LIMIT).contains(&l) {
                    return Err(format!("{at}.limit: 1 to {MAX_LIMIT}, not {l}"));
                }
            }
        }
        if !self.step(Role::Planner).is_some_and(|s| s.gate.is_some()) {
            return Err("team: a team needs a planner step with `gate: owner`: the owner sees who does what before anything is built".into());
        }
        if !self.isolated() || !self.write_sets() {
            return Err("team: a team needs `isolation: worktree` and `write_set: required` on the implementer step: each task in its own worktree with its own write-set".into());
        }
        if self.step(Role::Implementer).is_some_and(|s| s.hard.is_some()) {
            return Err("team: with a team the members are the workers: leave `hard` out of the implementer step".into());
        }
        if self.step(Role::Reviewer).is_none() {
            return Err("team: a team needs a reviewer step: another member reviews each task".into());
        }
        Ok(())
    }
}

/// The plan's assignees against the roster (workflows.md section 26.2), a problem per task. Without a team the assignee is not kept.
pub fn plan_problems(def: &Definition, plan: &mut PlanDoc) -> Result<(), String> {
    if !def.has_team() {
        plan.tasks.iter_mut().for_each(|t| t.team = None);
        return Ok(());
    }
    let names = def.member_names().join(", ");
    let mut problems = Vec::new();
    for (i, t) in plan.tasks.iter().enumerate() {
        match t.team.as_ref().map(|x| x.assignee.as_str()) {
            None | Some("") => problems.push(format!("tasks[{i}].assignee: name one member of the team: {names}")),
            Some(a) if def.member(a).is_none() => problems.push(format!("tasks[{i}].assignee: '{a}' is not a member of the team: {names}")),
            Some(_) => {}
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        problems.truncate(8);
        Err(problems.join("\n"))
    }
}

/// The plan's schema with `assignee` a required name of the roster (the repair pass).
pub fn schema_for(def: &Definition) -> Value {
    let mut s = super::plan::schema_for(def.write_sets());
    if def.has_team() {
        let items = &mut s["properties"]["tasks"]["items"];
        items["properties"]["assignee"] = serde_json::json!({"type": "string", "enum": def.member_names()});
        if let Some(req) = items["required"].as_array_mut() {
            req.push(serde_json::json!("assignee"));
        }
    }
    s
}

/// The planner's part of the brief about the team: who is there, what each is good for, and who cannot run now. `ready` gives the
/// reason a member cannot run (none: it can).
pub fn planner_lines(def: &Definition, ready: &dyn Fn(&Member) -> Option<String>) -> String {
    if !def.has_team() {
        return String::new();
    }
    let mut out = String::from("\nThe team: give EVERY task an \"assignee\", the name of one member below, picked by what it is good for. A member never reviews work of its own tool, so the team reviews itself. Each task also gets its own \"may_change\", so two members never edit the same file.\n");
    for m in &def.team {
        let worker = super::scorecard::worker_word(&m.worker);
        let model = m.model.as_deref().map(|x| format!(" on {x}")).unwrap_or_default();
        let not = ready(m).map(|why| format!(" [not available now: {why}; do not assign it]")).unwrap_or_default();
        out.push_str(&format!("- {}: {} ({worker}{model}){not}\n", m.name, m.good_for.trim()));
    }
    out.push_str("Write it in each task of the json block: \"assignee\": \"<name>\".\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_assignee_is_a_text_and_nothing_else_is_a_name() {
        assert_eq!(read_assignee(Some(&json!(" codex "))), Some("codex".into()));
        assert_eq!(read_assignee(None), None);
        assert_eq!(read_assignee(Some(&json!({"name": "codex"}))), Some(String::new()));
        assert_eq!(read_assignee(Some(&json!(["codex"]))), Some(String::new()));
        assert_eq!(read_assignee(Some(&json!("x".repeat(90)))).unwrap().chars().count(), 40);
        assert!(!read_assignee(Some(&json!("a\nb\u{7}"))).unwrap().contains(['\n', '\u{7}']));
        for good in ["claude", "a", "local-7b", "x2"] {
            assert!(valid_member_name(good), "{good}");
        }
        for bad in ["", "Claude", "-x", "a b", "a/b", "..", &"a".repeat(33)] {
            assert!(!valid_member_name(bad), "{bad}");
        }
    }
}
