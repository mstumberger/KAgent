//! `coder_run` (tools.md section 25, coders.md section 4): hand one programming job in one project folder to a coding tool
//! (Claude Code, Antigravity, OpenCode). The run is a child of the session like a subagent; `agent_wait`, `agent_stop` and
//! `agent_list` work on it. The profiles, the folder rule and the process are the daemon's, behind `CoderLauncher`.

use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::agents::{lines_of, text_or_lines, wait_for, AgentAccess};
use crate::agent::children::brief::Brief;
use crate::agent::children::{self, CoderMode, CoderRequest, MAX_DESCRIPTION_CHARS, MAX_OUTPUT_CHARS};
use crate::safety::looks_destructive;
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

/// How long `coder_run` with `background: false` waits (as `agent_run`).
const RUN_WAIT: Duration = children::RUN_WAIT;

const DESCRIPTION: &str = "Hand a programming job in one project folder to a coding agent (Claude Code, Antigravity, OpenCode): implement, fix a bug, refactor, add a test, review code. Call it whenever the request names Claude Code, Antigravity (agy) or OpenCode, or asks to write or change code in a project. Not for this machine's settings or apps (use the other tools), and not for plain research (agent_run). `prompt` is the goal; `done_when` (needed) are the checkable lines that say when it is finished, `known` the facts it starts from, `constraints` what it must not touch; `profile` says which tool and what it may do (claude-plan reads and answers, claude-edit edits and runs tests; agy-* for Antigravity, opencode-* for OpenCode). For N jobs make N calls in one answer. The report arrives later as a message that starts with [Agent ...]. The owner approves each run.";

pub struct CoderRun {
    contract: ToolContract,
    access: AgentAccess,
}

impl CoderRun {
    pub fn new(access: AgentAccess) -> Self {
        let mut contract = ToolContract::read_only(
            "coder_run",
            DESCRIPTION,
            json!({"type":"object","required":["description","prompt"],"properties":{
                "description":{"type":"string","description":"ONE job in a few words (at most 80 characters), shown to the user"},
                "prompt":{"description":"the goal of the job: what to build or fix, and the files. One text, or one line per item","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]},
                "done_when":{"description":"what done means: one or more checkable lines, for example the test that must pass (needed; a call without it is refused)","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]},
                "known":{"description":"what is already known, one fact per line, each may end with (source: where it comes from)","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]},
                "constraints":{"description":"what must not be touched, and what needs the owner, one per line","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]},
                "project":{"type":"string","description":"the project name, as the projects tool lists it; left out: the folder of this conversation. A folder that is not a project needs the owner's explicit approval"},
                "profile":{"type":"string","description":"claude-plan, claude-edit, agy-plan, agy-edit, opencode-plan or opencode-edit; default the owner's default"},
                "background":{"type":"boolean","description":"true (default): the report comes later; false: wait up to 120 s for it"}
            }}),
        )
        .mutating(SideEffect::Workspace, Risk::Medium);
        contract.default_timeout_ms = contract.default_timeout_ms.max(RUN_WAIT.as_millis() as u64 + 5_000);
        contract.max_timeout_ms = contract.default_timeout_ms;
        Self { contract, access }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunArgs {
    description: String,
    #[serde(deserialize_with = "text_or_lines")]
    prompt: String,
    #[serde(default, alias = "done_when", deserialize_with = "lines_of")]
    done_when: Vec<String>,
    #[serde(default, deserialize_with = "lines_of")]
    known: Vec<String>,
    #[serde(default, deserialize_with = "lines_of")]
    constraints: Vec<String>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    profile: Option<String>,
    #[serde(default)]
    background: Option<bool>,
}

/// The assessment of a call (coders.md section 4). Every run asks the first time in a conversation (the tool sees the folder),
/// and always from voice and from an outside agent; one that skips the tool's own checks, or whose profile is not known, always
/// asks with a high risk; a folder that is not a project, or a job that reads like a destructive command, needs the explicit
/// confirmation of its card.
pub fn assess_call(contract: &ToolContract, launcher: Option<&dyn children::CoderLauncher>, input: &Value) -> CallAssessment {
    let text = |key: &str| input.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
    let description = text("description").unwrap_or_default();
    let prompt = match input.get("prompt") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(lines)) => lines.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    };
    let name = text("profile").map(str::to_string).or_else(|| launcher.map(|l| l.default_profile())).unwrap_or_default();
    let profile = launcher.and_then(|l| l.profiles().into_iter().find(|p| p.name == name));
    let project = text("project").unwrap_or("this conversation's folder");
    let mut a = CallAssessment::from_contract(contract, format!("coding agent {name}: {} in {project}", children::cut(description, MAX_DESCRIPTION_CHARS)), format!("coder_run {name} {project}"));
    a.ask_first = true;
    match profile {
        Some(p) if !p.skip_permissions => a.risk = if p.mode == CoderMode::Plan { Risk::Low } else { Risk::Medium },
        // A profile that skips the tool's permission checks, or one that is not known: the highest bar, never remembered.
        _ => {
            a.always_ask = true;
            a.risk = Risk::High;
        }
    }
    if launcher.is_some_and(|l| text("project").is_some_and(|p| l.outside_projects(p))) || looks_destructive(&prompt) {
        a = a.destructive();
    }
    a
}

#[async_trait]
impl Tool for CoderRun {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let launcher = self.access.agent().ok().and_then(|a| a.coder_launcher());
        assess_call(&self.contract, launcher.as_deref(), input)
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let Ok(args) = serde_json::from_value::<RunArgs>(input) else {
            return Ok(ToolOutput::error("coder_run needs `description` (the job in a few words) and `prompt` (the whole job: one text, or one line per item)"));
        };
        // The same brief as `agent_run` (agent-loop.md F.2): refused before the run starts when it lacks what done means.
        let brief = Brief::new(args.prompt.trim()).known(&args.known).done_when(&args.done_when).constraints(&args.constraints);
        if let Some(refusal) = brief.refusal() {
            return Ok(refusal);
        }
        let agent = match self.access.agent() {
            Ok(agent) => agent,
            Err(e) => return Ok(ToolOutput::error(e.to_string())),
        };
        let Some(launcher) = agent.coder_launcher() else { return Ok(ToolOutput::error("coding agents are not available in this process")) };
        let profiles = launcher.profiles();
        let wanted = args.profile.as_deref().map(str::trim).filter(|p| !p.is_empty()).map(str::to_string).unwrap_or_else(|| launcher.default_profile());
        let Some(profile) = profiles.iter().find(|p| p.name == wanted).cloned() else {
            return Ok(ToolOutput::error(format!("unknown profile '{wanted}': {}", profiles.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", "))));
        };
        let session_folder = agent.project(&ctx.session_id).await.ok().flatten().map(PathBuf::from);
        let project = match launcher.resolve_project(args.project.as_deref().unwrap_or("").trim(), session_folder.as_deref()) {
            Ok(folder) => folder,
            Err(reason) => return Ok(ToolOutput::error(reason)),
        };
        let request = CoderRequest { parent: ctx.session_id.clone(), description: args.description, prompt: brief.render(), profile, project, model: None };
        let started = match agent.start_coder(request).await {
            Ok(view) => view,
            Err(e) => return Ok(ToolOutput::error(format!("the coder run was not started: {e:#}"))),
        };
        if args.background == Some(false) && !started.status.ended() {
            let waited = wait_for(&agent, &ctx.session_id, &started.id, RUN_WAIT, &ctx.cancel).await;
            if let Some((view, end)) = waited.or_else(|| agent.child_of(&ctx.session_id, &started.id).and_then(|(view, end, _)| end.map(|end| (view, end)))) {
                return Ok(ToolOutput::ok(children::render(&view, Some(&end), MAX_OUTPUT_CHARS)));
            }
            let note = if ctx.cancel.is_cancelled() { "" } else { "It is still running in the background: its report comes as a message that starts with [Agent], or call agent_wait with its id." };
            return Ok(ToolOutput::json(&json!({"agentId": started.id, "status": started.status.label(), "title": started.title, "profile": started.profile, "note": note})));
        }
        Ok(ToolOutput::json(&json!({"agentId": started.id, "status": started.status.label(), "title": started.title, "profile": started.profile})))
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::agent::children::{CoderJob, CoderLauncher, CoderProfile, CoderTool};

    struct Launcher;

    impl CoderLauncher for Launcher {
        fn profiles(&self) -> Vec<CoderProfile> {
            let p = |name: &str, mode, skip| CoderProfile { name: name.into(), description: String::new(), tool: CoderTool::Claude, mode, model: String::new(), skip_permissions: skip };
            vec![p("claude-plan", CoderMode::Plan, false), p("claude-edit", CoderMode::Edit, false), p("claude-yolo", CoderMode::Edit, true)]
        }
        fn default_profile(&self) -> String {
            "claude-edit".into()
        }
        fn resolve_project(&self, _: &str, _: Option<&Path>) -> Result<PathBuf, String> {
            Err("not used".into())
        }
        fn outside_projects(&self, wanted: &str) -> bool {
            wanted.starts_with('/')
        }
        fn admit(&self, _: &CoderProfile) -> Result<(), String> {
            Ok(())
        }
        fn start(&self, _: CoderJob) -> Result<(), String> {
            Ok(())
        }
        fn stop(&self, _: &str) {}
    }

    fn assess(input: Value) -> CallAssessment {
        let tool = CoderRun::new(AgentAccess::default());
        assess_call(tool.contract(), Some(&Launcher), &input)
    }

    #[test]
    fn every_run_asks_first_and_its_risk_follows_the_mode() {
        let plan = assess(json!({"description": "look", "prompt": "read it", "project": "app", "profile": "claude-plan"}));
        assert!((plan.ask_first, plan.needs_approval, plan.read_only, plan.always_ask, plan.destructive) == (true, true, false, false, false));
        assert_eq!((plan.risk, plan.rule_key.as_str()), (Risk::Low, "coder_run claude-plan app"));
        let edit = assess(json!({"description": "add a test", "prompt": ["a", "b"], "project": "app"}));
        assert_eq!((edit.risk, edit.rule_key.as_str(), edit.always_ask), (Risk::Medium, "coder_run claude-edit app", false), "the default profile");
        assert!(edit.summary.contains("claude-edit") && edit.summary.contains("add a test") && edit.summary.contains("app"), "{}", edit.summary);
    }

    #[test]
    fn a_profile_that_skips_the_tools_checks_or_is_unknown_always_asks_with_a_high_risk() {
        for profile in ["claude-yolo", "claude-nothing"] {
            let a = assess(json!({"description": "d", "prompt": "p", "project": "app", "profile": profile}));
            assert!(a.always_ask && a.ask_first && a.risk == Risk::High, "{profile}: {a:?}");
        }
    }

    #[test]
    fn a_folder_outside_the_projects_and_a_destructive_job_ask_in_every_mode() {
        assert!(assess(json!({"description": "d", "prompt": "p", "project": "/srv/other"})).destructive);
        assert!(assess(json!({"description": "d", "prompt": "rm -rf build && git push --force", "project": "app"})).destructive);
        assert!(!assess(json!({"description": "d", "prompt": "add a unit test", "project": "app"})).destructive);
        let a = assess(json!({"description": "d", "prompt": "p"}));
        assert!(a.summary.contains("this conversation's folder") && !a.destructive);
    }

    #[test]
    fn without_a_launcher_the_call_still_assesses_as_the_highest_bar() {
        let tool = CoderRun::new(AgentAccess::default());
        let a = assess_call(tool.contract(), None, &json!({"description": "d", "prompt": "p"}));
        assert!(a.always_ask && a.ask_first && a.risk == Risk::High);
    }
}
