//! The rig of the team's tests (workflows.md section 26): a fake launcher with two programs (`claude`, `codex`) that write files in the
//! folder each job is given and answer what the test scripted, per profile; a temporary repository. No real coding tool is started.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kagent_core::agent::children::{ChildStatus, CoderEnd, CoderJob, CoderLauncher, CoderMode, CoderProfile, CoderTool};
use kagent_core::agent::Agent;
use serde_json::{json, Value};

use super::rig::*;

/// What a fake program does on one run.
#[derive(Clone)]
pub enum Act {
    /// Writes these files (path relative to its folder, content), then reports.
    Write(Vec<(&'static str, String)>, &'static str),
    /// Answers this text (a plan, a verdict).
    Say(String),
    /// Ends failed with this error.
    Fail(&'static str),
}

pub const REPORT: &str = "Result: made the file\nVerified: the file is there\nNot verified: nothing else\nOpen questions: none";

#[derive(Default)]
pub struct TeamCoder {
    pub agent: Mutex<Option<Arc<Agent>>>,
    acts: Mutex<HashMap<String, VecDeque<Act>>>,
    /// Every job, with the profile it ran.
    pub started: Mutex<Vec<CoderJob>>,
    /// Programs that are "not installed".
    pub missing: Mutex<HashSet<&'static str>>,
}

impl TeamCoder {
    pub fn act(&self, profile: &str, act: Act) {
        self.acts.lock().unwrap().entry(profile.to_string()).or_default().push_back(act);
    }

    pub fn jobs_of(&self, profile: &str) -> Vec<CoderJob> {
        self.started.lock().unwrap().iter().filter(|j| j.profile.name == profile).cloned().collect()
    }
}

fn profile(name: &str, tool: CoderTool, mode: CoderMode) -> CoderProfile {
    CoderProfile { name: name.into(), description: String::new(), tool, mode, model: String::new(), skip_permissions: false }
}

impl CoderLauncher for TeamCoder {
    fn profiles(&self) -> Vec<CoderProfile> {
        vec![
            profile("claude-plan", CoderTool::Claude, CoderMode::Plan),
            profile("claude-edit", CoderTool::Claude, CoderMode::Edit),
            profile("codex-plan", CoderTool::Codex, CoderMode::Plan),
            profile("codex-edit", CoderTool::Codex, CoderMode::Edit),
        ]
    }
    fn default_profile(&self) -> String {
        "claude-edit".into()
    }
    fn resolve_project(&self, _: &str, _: Option<&Path>) -> Result<PathBuf, String> {
        Err("not used".into())
    }
    fn outside_projects(&self, _: &str) -> bool {
        false
    }
    fn available(&self, p: &CoderProfile) -> Result<(), String> {
        if self.missing.lock().unwrap().contains(p.tool.id()) {
            return Err(format!("{} is not installed: install it (https://example.test/{}) and log in as in a terminal; KAgent never installs it", p.tool.label(), p.tool.id()));
        }
        Ok(())
    }
    fn admit(&self, p: &CoderProfile) -> Result<(), String> {
        self.available(p)
    }
    fn start(&self, job: CoderJob) -> Result<(), String> {
        let act = self.acts.lock().unwrap().get_mut(&job.profile.name).and_then(|q| q.pop_front()).unwrap_or(Act::Say(format!("no act left for {}", job.profile.name)));
        let agent = self.agent.lock().unwrap().clone().expect("the launcher knows the agent");
        let (id, folder) = (job.id.clone(), job.project.clone());
        self.started.lock().unwrap().push(job);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            let end = |text: String| CoderEnd { status: ChildStatus::Done, text, detail: "fake".into(), error: None, usage: Default::default() };
            match act {
                Act::Write(files, report) => {
                    for (path, content) in files {
                        std::fs::write(folder.join(path), content).unwrap();
                        agent.coder_call(&id, "Edit", &format!("Edit: {path}"), Some((path.to_string(), true)), None);
                    }
                    agent.coder_ended(&id, end(report.into())).await;
                }
                Act::Say(text) => agent.coder_ended(&id, end(text)).await,
                Act::Fail(error) => agent.coder_ended(&id, CoderEnd { status: ChildStatus::Failed, text: String::new(), detail: String::new(), error: Some(error.into()), usage: Default::default() }).await,
            }
        });
        Ok(())
    }
    fn stop(&self, _: &str) {}
}

/// A team of `members` (YAML lines of the roster) with Claude Code planning.
pub fn team_yaml(name: &str, members: &str, parallel: u32) -> String {
    format!("name: {name}\ndescription: d\nteam:\n{members}steps:\n  - id: plan\n    role: planner\n    worker: {{kind: coder, profile: claude-plan}}\n    gate: owner\n  - id: build\n    role: implementer\n    for_each: task\n    isolation: worktree\n    write_set: required\n    parallel: {parallel}\n  - id: review\n    role: reviewer\n    for_each: task\n    on_changes: {{back_to: build, max_rounds: 3, then: owner}}\n  - id: wrap\n    role: orchestrator\n    do: summary\n")
}

pub const CLAUDE: &str = "  - name: claude\n    worker: {kind: coder, profile: claude-edit}\n    good_for: \"design and anything that needs judgment\"\n";
pub const CODEX: &str = "  - name: codex\n    worker: {kind: coder, profile: codex-edit}\n    good_for: \"mechanical edits and tests\"\n";
pub const LOCAL: &str = "  - name: local\n    worker: {kind: subagent, profile: implementer}\n    model: \"test::local\"\n    good_for: \"boilerplate\"\n";

/// The plan block Claude Code answers: (id, depends_on, file it may change, assignee).
pub fn team_plan(tasks: &[(&str, &[&str], &str, Value)]) -> String {
    let items: Vec<Value> = tasks
        .iter()
        .map(|(id, deps, file, who)| json!({"id": id, "title": format!("Title {id}"), "description": format!("do {id}"), "done_when": [format!("{id} works")], "depends_on": deps, "files": [file], "may_change": [file], "assignee": who}))
        .collect();
    format!("The plan.\n```json\n{}\n```", json!({"summary": "the summary", "tasks": items}))
}

pub fn pass_text() -> String {
    format!("```json\n{}\n```", serde_json::json!({"axes": super::rig::axes(), "findings": []}))
}

/// The rig with the fake launcher and the team definition `name` of `members`.
pub async fn team(name: &str, members: &str, parallel: u32) -> (Wf, Arc<TeamCoder>) {
    let w = wf().await;
    let fake = Arc::new(TeamCoder::default());
    *fake.agent.lock().unwrap() = Some(w.agent.clone());
    w.agent.set_coder_launcher(fake.clone());
    w.defs.lock().unwrap().insert(name.into(), team_yaml(name, members, parallel));
    (w, fake)
}
