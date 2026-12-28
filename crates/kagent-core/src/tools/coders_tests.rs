//! The assessment and the next step of `coder_run` (coders.md section 4). Part of `coders.rs`.

use std::path::{Path, PathBuf};

use super::*;
use crate::agent::children::{CoderJob, CoderLauncher, CoderProfile, CoderTool};

/// The launcher of the tests; `.0` is `coders.worktree`.
struct Launcher(bool);

impl CoderLauncher for Launcher {
    fn profiles(&self) -> Vec<CoderProfile> {
        let p = |name: &str, mode, skip| CoderProfile { name: name.into(), description: String::new(), tool: CoderTool::Claude, mode, model: String::new(), skip_permissions: skip };
        vec![p("claude-plan", CoderMode::Plan, false), p("claude-edit", CoderMode::Edit, false), p("claude-yolo", CoderMode::Edit, true), p("claude-research", CoderMode::Research, false)]
    }
    fn default_profile(&self) -> String {
        "claude-edit".into()
    }
    fn worktree_default(&self) -> bool {
        self.0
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
    assess_call(tool.contract(), Some(&Launcher(false)), &input, None)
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
        assert!(a.signed_from_phone(), "{profile}: remote.md section 9.2");
    }
    let checked = assess(json!({"description": "d", "prompt": "p", "project": "app", "profile": "claude-edit"}));
    assert!(!checked.signed_from_phone(), "a profile with its checks is asked as ever");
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
    let profiles = Launcher(false).profiles();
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
    let next = next_step(&Launcher(false).profiles()[3]).unwrap();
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

#[test]
fn the_worktree_of_the_call_and_the_setting_decide_the_isolation() {
    // coders.md section 8.1: the call decides, else the owner's setting (the core keeps plan, research and resume in the folder).
    for (call, setting, want) in [
        (Some(true), true, CoderIsolation::Required),
        (Some(true), false, CoderIsolation::Required),
        (Some(false), true, CoderIsolation::None),
        (Some(false), false, CoderIsolation::None),
        (None, true, CoderIsolation::IfRepo),
        (None, false, CoderIsolation::None),
    ] {
        assert_eq!(isolation_for(call, setting), want, "{call:?} {setting}");
    }
}

#[test]
fn a_run_outside_a_worktree_while_the_setting_is_on_is_asked_for_by_name() {
    // Security review 2026-12-18: the model turning the worktree off is said on the card and is not covered by the ordinary rule.
    let tool = CoderRun::new(AgentAccess::default());
    let rule = crate::permission::AllowRule { tool: "coder_run".into(), prefix: "coder_run claude-edit app".into() };
    let engine = crate::permission::PermissionEngine::new(crate::permission::PermissionMode::Ask, vec![rule]);
    let decide = |a: &CallAssessment| engine.evaluate_from("s", "coder_run", a, crate::permission::Origin::Chat);
    let call = |worktree: Option<bool>, setting: bool, extra: Value| {
        let mut input = json!({"description": "d", "prompt": "add a test", "project": "app", "profile": "claude-edit"});
        if let Some(w) = worktree {
            input["worktree"] = json!(w);
        }
        for (k, v) in extra.as_object().unwrap() {
            input[k] = v.clone();
        }
        assess_call(tool.contract(), Some(&Launcher(setting)), &input, None)
    };
    let in_place = call(Some(false), true, json!({}));
    assert!(in_place.summary.contains("in your own checkout, no worktree"), "{}", in_place.summary);
    assert_eq!(in_place.rule_key, "coder_run in-place claude-edit app");
    assert!(matches!(decide(&in_place), crate::permission::Decision::Ask { .. }), "the ordinary Always does not cover it");
    // It asks in every mode: full control and a tool override `allow` too (second review 2026-12-18).
    assert!(in_place.full_asks, "{in_place:?}");
    let full = crate::permission::PermissionEngine::new(crate::permission::PermissionMode::Full, vec![crate::permission::AllowRule { tool: "coder_run".into(), prefix: String::new() }]);
    assert!(matches!(full.evaluate_from("s", "coder_run", &in_place, crate::permission::Origin::Chat), crate::permission::Decision::Ask { .. }));
    assert!(matches!(full.evaluate_from("s", "coder_run", &call(None, true, json!({})), crate::permission::Origin::Chat), crate::permission::Decision::Allow { .. }), "an ordinary run in full control is not asked");
    for (worktree, setting) in [(None, true), (Some(true), true), (None, false), (Some(false), false), (Some(true), false)] {
        let a = call(worktree, setting, json!({}));
        assert!(!a.summary.contains("own checkout") && a.rule_key == "coder_run claude-edit app", "{worktree:?} {setting}: {a:?}");
        assert!(matches!(decide(&a), crate::permission::Decision::Allow { .. }), "{worktree:?} {setting}");
    }
    // A plan run, a research run and a resume are in their folder whatever the call says: nothing to name.
    for extra in [json!({"profile": "claude-plan"}), json!({"profile": "claude-research", "project": null}), json!({"resume": "0199a213-81c0-7800-8aa1-bbab2a035a53"})] {
        let a = call(Some(false), true, extra.clone());
        assert!(!a.summary.contains("own checkout") && !a.rule_key.contains("in-place"), "{extra}: {a:?}");
    }
}
