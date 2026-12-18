//! The assessment and the next step of `coder_run` (coders.md section 4). Part of `coders.rs`.

use std::path::{Path, PathBuf};

use super::*;
use crate::agent::children::{CoderJob, CoderLauncher, CoderProfile, CoderTool};

struct Launcher;

impl CoderLauncher for Launcher {
    fn profiles(&self) -> Vec<CoderProfile> {
        let p = |name: &str, mode, skip| CoderProfile { name: name.into(), description: String::new(), tool: CoderTool::Claude, mode, model: String::new(), skip_permissions: skip };
        vec![p("claude-plan", CoderMode::Plan, false), p("claude-edit", CoderMode::Edit, false), p("claude-yolo", CoderMode::Edit, true), p("claude-research", CoderMode::Research, false)]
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
    assess_call(tool.contract(), Some(&Launcher), &input, None)
}

#[test]
fn every_run_asks_first_and_its_risk_follows_the_mode() {
    let plan = assess(json!({"description": "look", "prompt": "read it", "project": "app", "profile": "claude-plan"}));
    assert!((plan.ask_first, plan.needs_approval, plan.read_only, plan.always_ask, plan.destructive) == (true, true, false, false, false));
    assert_eq!((plan.risk, plan.rule_key.as_str(), plan.research), (Risk::Low, "coder_run claude-plan app", true));
    let edit = assess(json!({"description": "add a test", "prompt": ["a", "b"], "project": "app"}));
    assert_eq!((edit.risk, edit.rule_key.as_str(), edit.always_ask, edit.research), (Risk::Medium, "coder_run claude-edit app", false, false), "the default profile");
    assert!(edit.summary.contains("claude-edit") && edit.summary.contains("add a test") && edit.summary.contains("app"), "{}", edit.summary);
}

#[test]
fn a_profile_that_skips_the_tools_checks_or_is_unknown_always_asks_with_a_high_risk() {
    for profile in ["claude-yolo", "claude-nothing"] {
        let a = assess(json!({"description": "d", "prompt": "p", "project": "app", "profile": profile}));
        assert!(a.always_ask && a.ask_first && a.risk == Risk::High && !a.research, "{profile}: {a:?}");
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
fn a_plan_run_says_that_the_edit_profile_of_the_same_tool_carries_the_plan_out() {
    let profiles = Launcher.profiles();
    let next = next_step(&profiles[0]).expect("a plan profile");
    assert!(next.contains("changes nothing") && next.contains("claude-edit") && next.contains("`known`") && next.contains("not you"), "{next}");
    assert!(next_step(&profiles[1]).is_none(), "an edit run has no next step");
}

#[test]
fn a_research_run_reads_this_machine_asks_first_and_says_where_its_reads_go() {
    let a = assess(json!({"description": "why is it slow", "prompt": "find out why the machine is slow since yesterday", "profile": "claude-research"}));
    assert!((a.ask_first, a.research, a.always_ask, a.destructive) == (true, true, false, false), "{a:?}");
    assert_eq!((a.risk, a.rule_key.as_str()), (Risk::Low, "coder_run claude-research this machine"));
    assert!(a.summary.contains("this machine") && a.summary.ends_with(RESEARCH_CARD) && RESEARCH_CARD.contains("goes to Anthropic"), "{}", a.summary);
    let next = next_step(&Launcher.profiles()[3]).unwrap();
    assert!(next.contains("changes nothing") && next.contains("your own tools") && next.contains("never by Claude Code"), "{next}");
    assert!(DESCRIPTION.contains("claude-research") && DESCRIPTION.contains("this computer"), "{DESCRIPTION}");
}

#[test]
fn the_description_sends_project_research_and_plans_to_a_coder() {
    assert!(DESCRIPTION.contains("what was built lately") && DESCRIPTION.contains("Plan first, then build") && DESCRIPTION.contains("research outside a project (agent_run)"), "{DESCRIPTION}");
    assert!(!DESCRIPTION.contains("plain research"), "research about a project is a coder's job");
}

#[test]
fn a_resume_that_does_not_resolve_asks_in_every_mode_with_its_folder_unknown() {
    // coders.md section 7.3 (review of 2026-12-16): a stored rule or full control never lets it through.
    let a = assess(json!({"description": "d", "prompt": "p", "profile": "claude-edit", "resume": "0199a213-81c0-7800-8aa1-bbab2a035a53"}));
    let engine = crate::permission::PermissionEngine::new(crate::permission::PermissionMode::Full, vec![crate::permission::AllowRule { tool: "coder_run".into(), prefix: String::new() }]);
    assert!(matches!(engine.evaluate_from("s", "coder_run", &a, crate::permission::Origin::Chat), crate::permission::Decision::Ask { .. }), "{a:?}");
    assert!(!a.destructive && !a.unsayable && a.always_ask && a.risk == Risk::High, "a plain yes answers it by voice (the owner, 2026-12-16): {a:?}");
    assert!(a.summary.contains("folder unknown") && !a.summary.contains("this conversation's folder"), "{}", a.summary);
}

#[test]
fn without_a_launcher_the_call_still_assesses_as_the_highest_bar() {
    let tool = CoderRun::new(AgentAccess::default());
    let a = assess_call(tool.contract(), None, &json!({"description": "d", "prompt": "p"}), None);
    assert!(a.always_ask && a.ask_first && a.risk == Risk::High);
}
