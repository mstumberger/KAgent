//! Event triggers (triggers.md, security work): a workflow or a graph flow starts when another run ended or a pull request changed on GitHub. The owner
//! writes a trigger, approves the exact workflow by its hash and switches it on; only his routes write one (`http.rs`). The text of an event
//! is a stranger's: it is a closed, checked record (`kagent_core::workflow::event`) and never chooses anything.

mod cards;
pub mod claim;
mod filter;
pub mod fire;
pub mod http;
mod log;
mod loops;
pub mod seal;
mod source_github;
mod source_run;
pub mod start;
mod state;
pub mod store;
mod view;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use kagent_core::permission::PermissionMode;
use kagent_core::workflow::event::{label_ok, Outcome, PrEvent};
use kagent_core::workflow::{definition::valid_name, push_names::ref_problem};
use serde::{Deserialize, Serialize};

use crate::readiness::values::Repo;
use crate::sections::TaskApproval;
use crate::tasks::store::Target;
use crate::tasks::store::policy::{CooldownFrom, Overlap, Policy};

const MAX_GOAL: usize = 8000;
const MAX_REPOSITORIES: usize = 10;
const MAX_LISTED: usize = 20;
/// The longest chain of runs that start each other (triggers.md section 5).
pub const MAX_DEPTH: u32 = 3;

/// One trigger as `<config>/triggers.json` holds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Trigger {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Empty when a flow is started.
    pub workflow: String,
    /// The graph flow it starts instead of a workflow (flows.md section 3.3). Absent for a workflow, so an older file keeps its signature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<String>,
    /// The approval hash (triggers.md section 2, rule 4): of the definition, the profiles of its workers, the project's sandbox policy and the
    /// push setting, as the owner approved them.
    pub definition_hash: String,
    /// The parts of that hash, to say what changed. The daemon writes them; the hash alone decides. None: an approval of before there were parts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub approved: BTreeMap<String, String>,
    /// The permission mode at the approval: nothing starts under a wider one.
    #[serde(default = "narrowest")]
    pub permission_mode: PermissionMode,
    pub project: String,
    pub goal: String,
    pub source: Source,
    #[serde(default)]
    pub policy: TriggerPolicy,
    /// What becomes of an approval card of a tool in its runs, as a scheduled task has it (rule 7).
    #[serde(default)]
    pub on_approval: TaskApproval,
    /// The signature of all the other fields (rule 8), made when the owner saves it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mac: String,
    /// The signature does not hold: the trigger is off until the owner saves it again.
    #[serde(skip)]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Source {
    Run {
        /// Empty: any workflow.
        #[serde(default)]
        workflows: Vec<String>,
        outcomes: Vec<Outcome>,
        /// None: any project.
        #[serde(default)]
        project: Option<String>,
    },
    Github {
        repositories: Vec<Repo>,
        events: Vec<PrEvent>,
        #[serde(default)]
        labels: Vec<String>,
        #[serde(default)]
        branches: Vec<String>,
        #[serde(default = "yes")]
        ignore_bots: bool,
        #[serde(default = "yes")]
        ignore_drafts: bool,
        #[serde(default = "ten")]
        poll_minutes: u32,
    },
}

fn narrowest() -> PermissionMode {
    PermissionMode::ReadOnly
}

fn yes() -> bool {
    true
}

fn ten() -> u32 {
    10
}

/// The policy of a schedule (automations.md section 10) without `missed`, and the most starts of a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct TriggerPolicy {
    pub overlap: Overlap,
    pub cooldown_sec: u32,
    pub cooldown_from: CooldownFrom,
    pub failed_counts: bool,
    pub max_per_day: u32,
}

impl Default for TriggerPolicy {
    fn default() -> Self {
        let p = Policy::default();
        Self { overlap: p.overlap, cooldown_sec: p.cooldown_sec, cooldown_from: p.cooldown_from, failed_counts: p.failed_counts, max_per_day: 20 }
    }
}

impl TriggerPolicy {
    /// The part that `tasks::store::policy::decide` decides.
    pub fn schedule(&self) -> Policy {
        Policy { overlap: self.overlap, cooldown_sec: self.cooldown_sec, cooldown_from: self.cooldown_from, failed_counts: self.failed_counts, ..Default::default() }
    }
}

fn distinct<T: PartialEq>(list: &[T]) -> bool {
    list.iter().enumerate().all(|(i, x)| !list[..i].contains(x))
}

impl Source {
    fn check(&self) -> Result<(), String> {
        match self {
            Self::Run { workflows, outcomes, project } => {
                if workflows.len() > MAX_LISTED || !workflows.iter().all(|w| valid_name(w)) {
                    return Err(format!("source.workflows: at most {MAX_LISTED} names of workflows"));
                }
                if outcomes.is_empty() || !distinct(outcomes) {
                    return Err("source.outcomes: one or more of done, failed, stopped, each once".into());
                }
                if project.as_ref().is_some_and(|p| !p.starts_with('/')) {
                    return Err("source.project: the whole path of a folder, or null for any".into());
                }
            }
            Self::Github { repositories, events, labels, branches, poll_minutes, .. } => {
                if repositories.is_empty() || repositories.len() > MAX_REPOSITORIES || !distinct(repositories) {
                    return Err(format!("source.repositories: 1 to {MAX_REPOSITORIES} different ones, each owner/name"));
                }
                if events.is_empty() || !distinct(events) {
                    return Err("source.events: one or more of pr_opened, pr_updated, checks_failed, review_submitted, each once".into());
                }
                if labels.len() > MAX_LISTED || !labels.iter().all(|l| label_ok(l)) {
                    return Err(format!("source.labels: at most {MAX_LISTED}, each on one line and at most 100 characters"));
                }
                if branches.len() > MAX_LISTED {
                    return Err(format!("source.branches: at most {MAX_LISTED} patterns"));
                }
                if let Some(why) = branches.iter().find_map(|b| ref_problem(b, true)) {
                    return Err(format!("source.branches: {why}"));
                }
                if !(5..=1440).contains(poll_minutes) {
                    return Err(format!("source.pollMinutes must be between 5 and 1440, not {poll_minutes}"));
                }
            }
        }
        Ok(())
    }

    /// The source in words, for the list.
    pub fn describe(&self) -> String {
        match self {
            Self::Run { workflows, outcomes, project } => {
                let which = if workflows.is_empty() { "any workflow".to_string() } else { workflows.join(", ") };
                let how: Vec<&str> = outcomes.iter().map(|o| o.word()).collect();
                format!("a run of {which} ended {}{}", how.join(" or "), project.as_ref().map(|p| format!(" in {p}")).unwrap_or_default())
            }
            Self::Github { repositories, events, poll_minutes, .. } => {
                let (repos, what): (Vec<String>, Vec<&str>) = (repositories.iter().map(Repo::shown).collect(), events.iter().map(|e| e.word()).collect());
                format!("{} on {}, read every {poll_minutes} min", what.join(", "), repos.join(", "))
            }
        }
    }
}

impl Trigger {
    /// Everything that can be checked without the daemon's state.
    pub fn check(&self) -> Result<(), String> {
        if !valid_name(&self.name) {
            return Err("name: lower case letters, digits and hyphens, at most 64, starting with a letter or digit".into());
        }
        match &self.flow {
            None if !valid_name(&self.workflow) => return Err("workflow: the name of a workflow".into()),
            Some(_) if !self.workflow.is_empty() => return Err("flow: a trigger starts a workflow or a flow, not both".into()),
            Some(name) if !valid_name(name) => return Err("flow: the name of a flow".into()),
            // A flow stops where it would ask and waits there for the owner (flows.md section 2.7): a card is never left standing.
            Some(_) if self.on_approval == TaskApproval::Wait => return Err("onApproval: `deny` for a flow: its step is held until you continue it, and no card waits".into()),
            _ => {}
        }
        if self.goal.trim().is_empty() || self.goal.chars().count() > MAX_GOAL {
            return Err(format!("goal: 1 to {MAX_GOAL} characters"));
        }
        if !self.project.starts_with('/') {
            return Err("project: the whole path of a folder".into());
        }
        self.source.check()?;
        self.policy.schedule().check()?;
        if !(1..=200).contains(&self.policy.max_per_day) {
            return Err(format!("policy.maxPerDay must be between 1 and 200, not {}", self.policy.max_per_day));
        }
        Ok(())
    }

    pub fn target(&self) -> Target<'_> {
        self.flow.as_deref().map_or(Target::Workflow(&self.workflow), Target::Flow)
    }

    pub fn polls(&self) -> bool {
        self.enabled && matches!(self.source, Source::Github { .. })
    }
}
