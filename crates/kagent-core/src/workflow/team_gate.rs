//! The engine's side of a team at the plan gate (workflows.md sections 26.3 and 26.4): which members can run now, what each member is
//! for the rule "never the same tool", who may review a task, and the problems that hold the approval.

use serde::Serialize;

use super::definition::{Kind, Role, WorkerRef};
use super::engine::Engine;
use super::model::{Run, Task};
use super::team::Member;
use crate::agent::children::CoderMode;

/// A member as the gate shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberView {
    pub name: String,
    /// `kind:profile`.
    pub worker: String,
    pub model: Option<String>,
    /// What the member is for "never the same tool": `coder:<program>` or `model:<ref>`.
    pub tool: String,
    pub good_for: String,
    pub limit: u32,
    pub ready: bool,
    pub why: String,
}

/// `teamView` of a run: the members and the sentences that hold the approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamView {
    pub members: Vec<MemberView>,
    pub problems: Vec<String>,
}

impl Engine {
    /// What a member is, for "never the same tool": its program for a coder (two profiles of one program are one tool), its model ref
    /// for a subagent.
    pub fn member_tool(&self, m: &Member) -> String {
        match m.worker.kind {
            Kind::Coder => self.agent.coder_profile(&m.worker.profile).map_or_else(|| format!("coder:{}", m.worker.profile), |p| format!("coder:{}", p.tool.id())),
            Kind::Subagent => format!("model:{}", m.model.as_deref().unwrap_or_default().trim()),
        }
    }

    /// Why a member cannot write now (none: it can): a coder's profile must be an `edit` one that keeps the tool's checks, and its program
    /// installed and supported (the launcher's own words); a subagent's profile must exist.
    pub fn member_unready(&self, m: &Member) -> Option<String> {
        match m.worker.kind {
            Kind::Subagent => (self.profiles)(&m.worker.profile).is_none().then(|| format!("no profile '{}'", m.worker.profile)),
            Kind::Coder => {
                let profile = match self.coder_profile_for(Role::Implementer, &m.worker) {
                    Ok(p) => p,
                    Err(e) => return Some(e),
                };
                if profile.mode != CoderMode::Edit {
                    return Some(format!("its profile '{}' only plans: a member writes, so it needs an edit profile", profile.name));
                }
                let Some(launcher) = self.agent.coder_launcher() else { return Some("coding agents are not available in this process".into()) };
                launcher.available(&profile).err()
            }
        }
    }

    /// The worker a member reviews with (workflows.md section 26.4): a subagent as the built-in `reviewer` on its own model, a coder as the
    /// built-in `plan` profile of its program. `Err`: why it cannot review now.
    pub fn review_worker(&self, m: &Member) -> Result<(WorkerRef, Option<String>), String> {
        match m.worker.kind {
            Kind::Subagent => {
                (self.profiles)(super::roles::REVIEWER).ok_or("no reviewer profile")?;
                Ok((WorkerRef { kind: Kind::Subagent, profile: super::roles::REVIEWER.into() }, m.model.clone()))
            }
            Kind::Coder => {
                let own = self.agent.coder_profile(&m.worker.profile).ok_or_else(|| format!("no coding agent profile '{}'", m.worker.profile))?;
                let worker = WorkerRef { kind: Kind::Coder, profile: format!("{}-plan", own.tool.id()) };
                let profile = self.coder_profile_for(Role::Reviewer, &worker)?;
                let launcher = self.agent.coder_launcher().ok_or("coding agents are not available in this process")?;
                launcher.available(&profile)?;
                Ok((worker, None))
            }
        }
    }

    /// The members that may review `task` now, in roster order: another tool than its writer's, able to review.
    pub(super) fn reviewers_for<'a>(&self, run: &'a Run, task: &Task) -> Vec<&'a Member> {
        let Some(writer) = run.definition.member_of(task) else { return Vec::new() };
        let tool = self.member_tool(writer);
        // A member whose review worker the project's provider rule refuses does not review there (workflows.md section 21).
        let allowed = |m: &Member| self.review_worker(m).is_ok_and(|(w, model)| self.worker_refusal(&run.project, &w, model.as_deref(), run.pins.as_ref()).is_none());
        run.definition.team.iter().filter(|m| self.member_tool(m) != tool && allowed(m)).collect()
    }

    /// The team at the gate: the members and every problem that holds the approval. None without a team.
    pub fn team_view(&self, run: &Run) -> Option<TeamView> {
        if !run.definition.has_team() {
            return None;
        }
        let members: Vec<MemberView> = run
            .definition
            .team
            .iter()
            .map(|m| {
                let why = self.member_unready(m);
                MemberView { name: m.name.clone(), worker: super::scorecard::worker_word(&m.worker), model: m.model.clone(), tool: self.member_tool(m), good_for: m.good_for.clone(), limit: m.limit(), ready: why.is_none(), why: why.unwrap_or_default() }
            })
            .collect();
        let mut problems = Vec::new();
        for t in &run.tasks {
            let Some(m) = run.definition.member_of(t) else {
                problems.push(format!("task {} has no member of the team: assign it", t.id));
                continue;
            };
            if let Some(v) = members.iter().find(|v| v.name == m.name && !v.ready) {
                problems.push(format!("task {} is assigned to {}, which cannot run ({}): assign it to another member", t.id, m.name, v.why));
            }
            if self.reviewers_for(run, t).is_empty() {
                problems.push(format!("no member can review task {} ({}): a member never reviews work of its own tool, and no other member is ready", t.id, m.name));
            }
        }
        Some(TeamView { members, problems })
    }

    /// The sentences that hold the approval of a team's plan; empty without a team.
    pub(super) fn team_problems(&self, run: &Run) -> Vec<String> {
        self.team_view(run).map(|v| v.problems).unwrap_or_default()
    }

    /// The team's lines of the planner's brief, with the members that cannot run named.
    pub(super) fn team_brief(&self, run: &Run) -> String {
        super::team::planner_lines(&run.definition, &|m| self.member_unready(m))
    }
}
