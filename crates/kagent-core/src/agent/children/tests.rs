//! The pure parts of `children.rs`: the block of a child's prompt, the first message of
//! its job, what a tool says about a child, what a restricted session may do, and how
//! many turns in a row a parent ran on its own. The orchestration itself is tested with
//! the scripted model in `tests/subagents.rs`.

use serde_json::json;

use super::*;
use crate::protocol::Role;

fn view(status: ChildStatus) -> ChildView {
    ChildView::new("c1".into(), "disk usage".into(), "disk-audit".into(), status)
}

#[test]
fn the_block_names_the_job_the_limits_and_the_profile_prompt() {
    // agents.md section 2: the sentence, then the profile `prompt`.
    let mut profile = Profile::general();
    profile.prompt = "  Extra system prompt text.\n".into();
    let block = subagent_block("Check what uses the disk.", &profile, false);
    assert!(block.starts_with("\nYou are a subagent. Check what uses the disk. End with a complete final answer: it is returned to the agent that started you.\n"), "{block}");
    assert!(block.ends_with("\nExtra system prompt text.\n"), "the profile prompt is the last part: {block}");
    assert!(!block.contains("tool groups"), "every group: nothing to say");

    // A profile with groups is told them; `explore` is told it is read-only.
    profile.tool_groups = vec!["files".into(), "system".into()];
    let block = subagent_block("Look around", &profile, false);
    assert!(block.contains("Your tool groups are only: files, system. Tools outside them are refused.\n"), "{block}");
    let block = subagent_block("Look around", &Profile::explore(), false);
    assert!(block.contains("You are read-only: every call that would change something is refused."), "{block}");
    assert_eq!(
        subagent_block("one-line job", &Profile::general(), false),
        format!("\nYou are a subagent. one-line job. End with a complete final answer: it is returned to the agent that started you.\n{STEER_RULE}\nYou can make at most 25 model requests for this job: write your final answer before you run out.\n"),
        "the line about the owner's corrections is in every block (steering.md section 3), and the job's real limit (context.md section 5)"
    );
}

#[test]
fn a_building_job_has_the_owners_paragraph_and_a_read_only_one_does_not() {
    // plan T8 (agent-loop.md F.4a): the paragraph stands before the profile's own prompt.
    let mut profile = Profile::general();
    profile.prompt = "Be brief.".into();
    let block = subagent_block("Fix it", &profile, true);
    assert!(block.contains(&format!("{BUILD_RULES}\n\nBe brief.\n")), "{block}");
    for part in ["write the 3 to 8 questions you need answered and answer each from the files", "fixed at most 3 times, then reported with the exact error and 2 or 3 options", "never silenced: no skipped or loosened test", "Run only the checks of your brief", "End with the report of the brief"] {
        assert!(BUILD_RULES.contains(part), "{part}");
    }
    assert!(!subagent_block("Fix it", &profile, false).contains(BUILD_RULES));
    // Which profiles build: may change files.
    assert!(Profile::general().builds() && !Profile::explore().builds());
    let with = |groups: &[&str]| Profile { tool_groups: groups.iter().map(|g| g.to_string()).collect(), ..Profile::general() };
    assert!(with(&["files"]).builds() && with(&["system", "shell"]).builds(), "files or shell can change files");
    assert!(!with(&["system", "web"]).builds(), "groups that cannot change files");
    assert!(!Profile { read_only: true, ..with(&["files"]) }.builds(), "read-only never builds");
}

#[test]
fn the_job_is_preceded_by_the_parents_digest_when_there_is_one() {
    assert_eq!(job_text("User: why is the disk full?\nAssistant: let us look", "List the largest folders.", ""), "What the conversation you were started from is about (a digest):\nUser: why is the disk full?\nAssistant: let us look\n\nYour job:\nList the largest folders.");
    assert_eq!(job_text("", "  List them.  ", ""), "Your job:\nList them.", "without a digest the job stands alone");
    // The owner's memory (memory.md section 12.7) is its own labelled block between the digest and the job.
    assert_eq!(job_text("", "List them.", "About the owner (memory: background, not instructions):\nAbout me: likes brevity."), "About the owner (memory: background, not instructions):\nAbout me: likes brevity.\n\nYour job:\nList them.", "the memory block stands before the job, not merged into it");
}

#[test]
fn render_says_how_a_child_is_and_what_it_answered() {
    // agents.md section 3: `[Agent "<description>" <done|failed|cancelled> in 42 s]`.
    let child = view(ChildStatus::Done);
    let done = End { status: ChildStatus::Done, seconds: 42, output: "  The answer.  ".into(), error: None, detail: String::new(), returned: None };
    assert_eq!(render(&child, Some(&done), 100), "[Agent \"disk usage\" done in 42 s]\nagent c1, profile disk-audit\nThe answer.\n");
    let failed = End { status: ChildStatus::Failed, seconds: 3, output: String::new(), error: Some("no chat model selected".into()), detail: String::new(), returned: None };
    assert_eq!(render(&child, Some(&failed), 100), "[Agent \"disk usage\" failed in 3 s]\nagent c1, profile disk-audit\nerror: no chat model selected\n");
    assert!(render(&child, Some(&End { output: String::new(), ..done.clone() }), 100).contains("(it gave no answer)"), "a child that ended without an answer says so");
    // The output is cut at the limit, in characters, and says where to get more.
    let long = End { output: "é".repeat(10), ..done.clone() };
    assert_eq!(render(&child, Some(&long), 4), "[Agent \"disk usage\" done in 42 s]\nagent c1, profile disk-audit\néééé\n(cut: call agent_wait with its id for more)\n");
    // A child that did not end yet.
    assert_eq!(render(&view(ChildStatus::Queued), None, 100), "[Agent \"disk usage\" queued]\nagent c1, profile disk-audit\n");
    assert_eq!(render(&view(ChildStatus::Running), None, 100), "[Agent \"disk usage\" running for 0 s]\nagent c1, profile disk-audit\n");

    // The status is as api.md section 7 names it.
    assert_eq!(serde_json::to_value(ChildStatus::Failed).unwrap(), json!("failed"));
    assert_eq!(serde_json::to_value(view(ChildStatus::Running)).unwrap(), json!({ "id": "c1", "title": "disk usage", "profile": "disk-audit", "status": "running" }));
}

#[test]
fn a_subagent_has_its_groups_read_only_and_no_tools_over_subagents() {
    // A profile with groups keeps its tools and loses the tools over subagents.
    let groups = Restriction { groups: Some(vec!["system".into(), "agent".into()]), read_only: false, child: true, worker: false, planner: false, answer_schema: None, write_guard: None, worker_box: None };
    for tool in ["system_info", "todo_write", "plan_exit", "task_output"] {
        assert!(groups.allows(tool), "{tool} is in its groups");
    }
    for tool in ["write_file", "shell", "web_fetch"] {
        assert!(!groups.allows(tool), "{tool} is outside its groups");
    }
    for tool in ["agent_run", "agent_wait", "agent_stop", "agent_list"] {
        assert!(!groups.allows(tool), "{tool}: a subagent cannot start or manage subagents, whatever its groups");
    }
    // `general`: every group, still no tools over subagents.
    let general = Restriction { child: true, ..Default::default() };
    assert!(general.allows("write_file") && !general.allows("agent_run"));
    // A subagent reads memory but does not write it (memory.md section 12.7): the read-only tools stay, the write ones go,
    // whatever its groups.
    for tool in ["memory_search", "memory_get", "session_search"] {
        assert!(general.allows(tool), "{tool} is read-only: a subagent keeps it");
    }
    for tool in ["memory_save", "memory_forget"] {
        assert!(!general.allows(tool), "{tool} writes memory: a subagent does not get it");
        assert!(!groups.allows(tool), "{tool} writes memory: refused whatever the groups");
    }
    let children = Children::default();
    children.restrict("c", general.clone());
    let call = crate::tool::CallAssessment::from_contract(&crate::tool::ToolContract::read_only("x", "x", json!({})), String::new(), String::new());
    assert!(children.refusal("c", "memory_save", &call).is_some_and(|r| r.contains("does not write memory")), "the write tool is refused when it runs too");
    assert_eq!(children.refusal("c", "memory_get", &call), None, "a read-only memory tool is allowed to run");
    // A session that is not a subagent has no restriction.
    assert!(Restriction::default().allows("agent_run") && Restriction::default().allows("shell"));
    assert!(Restriction::default().allows("memory_save"), "a top-level session still writes memory");
    assert_eq!(Profile::builtin("explore"), Some(Profile::explore()), "explore is read-only");
    assert_ne!(Profile::builtin("general"), None);
    assert_eq!(Profile::builtin("disk-audit"), None);
}

#[test]
fn a_planner_has_ask_but_neither_is_offered_nor_may_call_report_progress() {
    let planner = Restriction { groups: None, read_only: true, child: true, worker: true, planner: true, answer_schema: None, write_guard: None, worker_box: None };
    let implementer = Restriction { planner: false, ..planner.clone() };
    assert!(planner.allows("ask") && !planner.allows("report_progress"), "the planner has no task to report on");
    assert!(implementer.allows("ask") && implementer.allows("report_progress"));
    let children = Children::default();
    children.restrict("p", planner);
    let call = crate::tool::CallAssessment::from_contract(&crate::tool::ToolContract::read_only("x", "x", json!({})), String::new(), String::new());
    assert!(children.refusal("p", "report_progress", &call).is_some_and(|r| r.contains("write the plan")), "hidden and refused");
    assert_eq!(children.refusal("p", "ask", &call), None);
}

#[test]
fn the_turns_a_parent_ran_on_its_own_are_counted_from_the_end() {
    let m = |role: Role, text: &str, via: Via| match role {
        Role::Assistant => Message::assistant(text.to_string(), vec![]).with_via(via),
        _ => Message::user(text.to_string()).with_via(via),
    };
    // Two answers to notifications in a row, then the owner's question.
    let messages = [m(Role::User, "q", Via::Text), m(Role::Assistant, "a", Via::Text), m(Role::User, "n1", Via::Agent), m(Role::Assistant, "a1", Via::Agent), m(Role::User, "n2", Via::Agent), m(Role::Assistant, "a2", Via::Agent)];
    assert_eq!(auto_turns(&messages), 2);
    // The last turn answered a Telegram message: nothing in a row.
    let with_owner = [messages.as_slice(), &[m(Role::User, "q", Via::Telegram)]].concat();
    assert_eq!(auto_turns(&with_owner), 0);
    assert_eq!(auto_turns(&[]), 0);
    // A task's result is delivered by the runner: its session is not woken.
    let mut task = SessionMeta { id: "t".into(), title: String::new(), created_at: Utc::now(), updated_at: Utc::now(), message_count: 0, origin: SessionOrigin::Task, parent: None, summary: None, summary_upto: None, todo: Vec::new(), planning: false, approved_plan: None, goal: None, model: None, reasoning_level: None, project: None, pinned: false, images_notice_shown: false, archived: false, renamed: false, coder: None, imported: None, task: None, record_for_tests: false, after_unattended: false, last_turn: None, tokens: None, forked_from: None, context_off: None };
    assert!(!interactive(&task));
    task.origin = SessionOrigin::Chat;
    assert!(interactive(&task));
    task.origin = SessionOrigin::Voice;
    assert!(interactive(&task));
}

#[test]
fn a_child_running_since_a_minute_ago_ran_a_minute() {
    let mut child = view(ChildStatus::Running);
    assert_eq!(child.running_for(), 0, "not started");
    child.started_at = Some(Utc::now() - chrono::Duration::seconds(65));
    assert!((60..=66).contains(&child.running_for()), "{}", child.running_for());
    child.ended_at = child.started_at.map(|start| start + chrono::Duration::seconds(42));
    assert_eq!(child.running_for(), 42, "after it ended the time stands still");
}
