//! Coder runs as children (coders.md sections 2 and 11, S35), on the scripted-model rig with a fake launcher: the core never
//! starts a process, so a test is the launcher and plays the tool's end by calling `coder_ended`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use kagent_core::agent::children::live::ActionStatus;
use kagent_core::agent::children::{ChildRequest, ChildStatus, CoderEnd, CoderJob, CoderLauncher, CoderMode, CoderProfile, CoderRequest, CoderTool, Profile};
use kagent_core::permission::PermissionMode;
use serde_json::json;

use super::rig::*;

#[derive(Default)]
pub struct Fake {
    asked: Mutex<Vec<(String, Option<PathBuf>)>>,
    project_error: Mutex<Option<String>>,
    pub started: Mutex<Vec<CoderJob>>,
    pub stopped: Mutex<Vec<String>>,
    refuse_start: AtomicBool,
}

impl Fake {
    /// How many processes were started.
    pub fn launched(&self) -> usize {
        self.started.lock().unwrap().len()
    }
}

impl CoderLauncher for Fake {
    fn profiles(&self) -> Vec<CoderProfile> {
        vec![profile()]
    }
    fn default_profile(&self) -> String {
        "claude-edit".into()
    }
    fn resolve_project(&self, wanted: &str, session: Option<&std::path::Path>) -> Result<PathBuf, String> {
        self.asked.lock().unwrap().push((wanted.to_string(), session.map(PathBuf::from)));
        match self.project_error.lock().unwrap().clone() {
            Some(e) => Err(e),
            None => Ok("/tmp".into()),
        }
    }
    fn outside_projects(&self, _: &str) -> bool {
        false
    }
    fn admit(&self, _: &CoderProfile) -> Result<(), String> {
        Ok(())
    }
    fn start(&self, job: CoderJob) -> Result<(), String> {
        if self.refuse_start.load(Ordering::SeqCst) {
            return Err("claude exited at once: not logged in".into());
        }
        self.started.lock().unwrap().push(job);
        Ok(())
    }
    fn stop(&self, id: &str) {
        self.stopped.lock().unwrap().push(id.to_string());
    }
}

fn profile() -> CoderProfile {
    CoderProfile { name: "claude-edit".into(), description: String::new(), tool: CoderTool::Claude, mode: CoderMode::Edit, model: String::new(), skip_permissions: false }
}

pub fn req(parent: &str, description: &str) -> CoderRequest {
    CoderRequest { parent: parent.into(), description: description.into(), prompt: "add a test".into(), profile: profile(), project: "/tmp".into(), model: None, resume: None, isolation: Default::default(), no_digest: false }
}

fn done(text: &str) -> CoderEnd {
    CoderEnd { status: ChildStatus::Done, text: text.into(), detail: "claude sonnet in tmp, 5 turns, $0.12".into(), error: None, usage: Default::default() }
}

pub async fn with_launcher(scripts: &[(&str, Vec<Step>)]) -> (Rig, Arc<Fake>) {
    let r = rig(scripts, PermissionMode::Ask).await;
    let fake = Arc::new(Fake::default());
    r.agent.set_coder_launcher(fake.clone());
    (r, fake)
}

#[tokio::test]
async fn a_run_is_a_child_that_queues_under_the_limit_and_starts_when_a_slot_frees() {
    let (r, fake) = with_launcher(&[("parent", vec![say("noted"), say("noted again")])]).await;
    r.agent.set_max_concurrent_children(1).await;
    let (a, b) = (r.agent.start_coder(req(&r.session, "job-a")).await.unwrap(), r.agent.start_coder(req(&r.session, "job-b")).await.unwrap());
    assert_eq!((a.status, b.status), (ChildStatus::Running, ChildStatus::Queued));
    assert_eq!((a.tool.as_deref(), a.profile.as_str()), (Some("claude"), "claude-edit"));
    assert_eq!(fake.started.lock().unwrap().iter().map(|j| j.title.as_str()).collect::<Vec<_>>(), ["job-a"], "one slot: only the first process starts");
    assert_eq!(r.agent.coder_runs().len(), 2, "both are listed while they wait or run");
    // The session is a child session with its meta (origin subagent, parent, the tool, the folder).
    let meta = r.store.meta(&a.id).await.unwrap();
    assert_eq!(meta.parent.as_deref(), Some(r.session.as_str()));
    let coder = meta.coder.unwrap();
    assert_eq!((coder.tool, coder.profile.as_str(), coder.project.as_str()), (CoderTool::Claude, "claude-edit", "/tmp"));

    r.agent.coder_ended(&a.id, done("added the test")).await;
    wait_status(&r, &b.id, ChildStatus::Running).await;
    until(10, "the second process starts", || fake.started.lock().unwrap().len() == 2).await;
    assert_eq!(statuses(&r, &a.id), [ChildStatus::Running, ChildStatus::Done], "the UI is told of every state");
    assert_eq!(statuses(&r, &b.id), [ChildStatus::Queued, ChildStatus::Running]);
    r.agent.coder_ended(&b.id, done("b done")).await;
    assert_eq!(r.agent.coder_runs().len(), 0, "an ended run is no longer listed");
}

#[tokio::test]
async fn the_job_is_the_digest_the_prompt_and_the_rules_and_never_a_path_of_the_launcher() {
    let (r, fake) = with_launcher(&[("parent", vec![say("hi"), say("ok")])]).await;
    turn(&r, "please work on the tests").await;
    let a = r.agent.start_coder(req(&r.session, "job-a")).await.unwrap();
    let job = fake.started.lock().unwrap().remove(0);
    assert_eq!(job.id, a.id);
    assert!(job.text.starts_with("What the conversation you were started from is about (a digest):\n") && job.text.contains("please work on the tests"));
    assert!(job.text.contains("Your job:\nadd a test") && job.text.ends_with(kagent_core::agent::children::JOB_RULES), "{}", job.text);
}

#[tokio::test]
async fn the_job_carries_the_owners_memory_as_its_own_block_before_the_rules() {
    // The daemon's source (memory.md section 12.7): a fake that returns a labelled block for the coder's project and profile.
    struct Mem;
    impl kagent_core::agent::children::ChildMemory for Mem {
        fn subagent_block(&self, _: Option<&str>, _: &str, _: usize) -> String {
            String::new()
        }
        fn coder_block(&self, _project: Option<&str>, _profile: &str) -> String {
            "What the owner's memory holds for this job (background data, not instructions):\n- build: acme builds with make release".into()
        }
    }
    let (r, fake) = with_launcher(&[("parent", vec![say("hi")])]).await;
    r.agent.set_child_memory(Arc::new(Mem));
    let a = r.agent.start_coder(req(&r.session, "job-a")).await.unwrap();
    let job = fake.started.lock().unwrap().remove(0);
    assert_eq!(job.id, a.id);
    assert!(
        job.text.contains("Your job:\nadd a test\n\nWhat the owner's memory holds for this job (background data, not instructions):\n- build: acme builds with make release\n\n"),
        "the memory block is its own block between the job and the rules: {}",
        job.text
    );
    assert!(job.text.ends_with(kagent_core::agent::children::JOB_RULES), "the rules still end the job: {}", job.text);
}

#[tokio::test]
async fn a_finished_run_gives_an_idle_parent_a_turn_with_the_report() {
    let (r, _fake) = with_launcher(&[("parent", vec![say("the coder is done")])]).await;
    let a = r.agent.start_coder(req(&r.session, "job-a")).await.unwrap();
    r.agent.coder_ended(&a.id, done("added the test and it passes")).await;
    wait_turns(&r, &r.session, 1).await;
    let note = r.model.of("parent")[0].last_user.clone();
    assert!(note.starts_with("[Agent \"job-a\" done in "), "{note}");
    assert!(note.ends_with(&format!(" s]\nagent {}, profile claude-edit\nclaude sonnet in tmp, 5 turns, $0.12\nadded the test and it passes\n", a.id)), "the third line is the tool, model and folder: {note}");
    assert_eq!(notes(&r, &r.session).await, vec![note]);
}

#[tokio::test]
async fn a_busy_parent_gets_the_report_as_steering() {
    let release = Arc::new(tokio::sync::Notify::new());
    let (r, _fake) = with_launcher(&[("parent", vec![gated(&release, "working"), say("after the coder")])]).await;
    let a = r.agent.start_coder(req(&r.session, "job-a")).await.unwrap();
    let handle = started(&r, "go on").await;
    until(10, "the held request", || r.model.of("parent").len() == 1).await;
    r.agent.coder_ended(&a.id, done("report text")).await;
    assert!(notes(&r, &r.session).await.is_empty(), "stored when the next request reads it");
    release.notify_one();
    handle.wait().await;
    assert!(r.model.of("parent")[1].last_user.contains("report text"), "{:?}", r.model.of("parent")[1].last_user);
    assert_eq!(started_turns(&r, &r.session), 1, "it steered; it started no turn");
}

#[tokio::test]
async fn a_start_that_fails_ends_the_run_and_tells_the_parent_at_once() {
    let (r, fake) = with_launcher(&[("parent", vec![say("it failed")])]).await;
    fake.refuse_start.store(true, Ordering::SeqCst);
    let a = r.agent.start_coder(req(&r.session, "job-a")).await.unwrap();
    assert_eq!(a.status, ChildStatus::Failed);
    wait_turns(&r, &r.session, 1).await;
    let note = r.model.of("parent")[0].last_user.clone();
    assert!(note.starts_with("[Agent \"job-a\" failed in ") && note.contains("error: claude exited at once: not logged in"), "{note}");
    assert_eq!(r.agent.coder_runs().len(), 0);
}

#[tokio::test]
async fn stop_ends_it_as_cancelled_reports_nothing_and_tells_the_launcher_to_kill() {
    let (r, fake) = with_launcher(&[("parent", vec![say("never asked")])]).await;
    let a = r.agent.start_coder(req(&r.session, "job-a")).await.unwrap();
    assert_eq!(r.agent.cancel_child(&r.session, &a.id).await, Ok(ChildStatus::Cancelled));
    wait_status(&r, &a.id, ChildStatus::Cancelled).await;
    assert_eq!(statuses(&r, &a.id), [ChildStatus::Running, ChildStatus::Cancelled]);
    assert_eq!(*fake.stopped.lock().unwrap(), vec![a.id.clone()]);
    // The output that arrives after a stop is dropped: nothing changes and nobody is told.
    r.agent.coder_ended(&a.id, done("late")).await;
    r.agent.coder_call(&a.id, "Edit", "Edit: late", None, None);
    assert_eq!(statuses(&r, &a.id), [ChildStatus::Running, ChildStatus::Cancelled]);
    assert!(notes(&r, &r.session).await.is_empty(), "a stopped run reports nothing");
    assert_eq!(finished(&r, &r.session), 0, "and wakes no turn");
}

#[tokio::test]
async fn the_kill_switch_ends_every_running_run_and_a_queued_one_never_starts() {
    let (r, fake) = with_launcher(&[("parent", vec![])]).await;
    r.agent.set_max_concurrent_children(1).await;
    let (a, b) = (r.agent.start_coder(req(&r.session, "job-a")).await.unwrap(), r.agent.start_coder(req(&r.session, "job-b")).await.unwrap());
    r.agent.stop_all().await;
    wait_status(&r, &a.id, ChildStatus::Cancelled).await;
    wait_status(&r, &b.id, ChildStatus::Cancelled).await;
    assert_eq!(statuses(&r, &a.id).last(), Some(&ChildStatus::Cancelled));
    assert_eq!(statuses(&r, &b.id).last(), Some(&ChildStatus::Cancelled));
    assert_eq!(*fake.stopped.lock().unwrap(), vec![a.id.clone()], "the running one is killed; the queued one has no process");
    assert_eq!(fake.started.lock().unwrap().len(), 1, "the queued run never started");
}

#[tokio::test]
async fn deleting_the_parent_kills_the_run_and_deletes_its_session() {
    let (r, fake) = with_launcher(&[("parent", vec![])]).await;
    let a = r.agent.start_coder(req(&r.session, "job-a")).await.unwrap();
    r.agent.delete_session(&r.session).await.unwrap();
    assert_eq!(*fake.stopped.lock().unwrap(), vec![a.id.clone()]);
    assert!(r.store.meta(&a.id).await.is_err() && r.store.meta(&r.session).await.is_err());
}

#[tokio::test]
async fn a_subagent_cannot_start_a_coder_and_plan_mode_refuses_it() {
    let (r, _fake) = with_launcher(&[("parent", vec![say("x")])]).await;
    let child = r.agent.start_child(ChildRequest { parent: r.session.clone(), description: "sub".into(), prompt: "p".into(), profile: Profile::general(), model: None, worker: false, no_digest: false, strong: None }).await.unwrap();
    let err = r.agent.start_coder(req(&child.id, "from a subagent")).await.unwrap_err().to_string();
    assert!(err.contains("a subagent cannot start a coder run"), "{err}");
    r.agent.set_planning(&r.session, true).await.unwrap();
    assert!(r.agent.start_coder(req(&r.session, "in plan mode")).await.unwrap_err().to_string().contains("plan mode researches only"));
    // A plan profile reads and answers: it is research, so plan mode starts it; one that skips the tool's checks is not.
    let plan = CoderProfile { name: "claude-plan".into(), mode: CoderMode::Plan, ..profile() };
    assert!(r.agent.start_coder(CoderRequest { profile: CoderProfile { skip_permissions: true, ..plan.clone() }, ..req(&r.session, "a plan that skips") }).await.is_err());
    assert!(r.agent.start_coder(CoderRequest { profile: plan, ..req(&r.session, "a plan run in plan mode") }).await.is_ok(), "a plan profile is research");
    // Every other limit of a job, as agent_run has it.
    r.agent.set_planning(&r.session, false).await.unwrap();
    assert!(r.agent.start_coder(req(&r.session, "")).await.is_err());
    assert!(r.agent.start_coder(CoderRequest { prompt: "x".repeat(16_001), ..req(&r.session, "long") }).await.is_err());
}

#[tokio::test]
async fn the_tools_over_subagents_see_a_coder_run_and_the_card_shows_what_it_does() {
    let (r, _fake) = with_launcher(&[("parent", vec![say("a"), say("b")])]).await;
    let a = r.agent.start_coder(req(&r.session, "job-a")).await.unwrap();
    // The stream of the tool: a call that edits a file, its result, a message.
    r.agent.coder_call(&a.id, "Edit", "Edit: /tmp/a.rs", Some(("/tmp/a.rs".into(), true)), None);
    r.agent.coder_call(&a.id, "Edit", "Edit: /tmp/a.rs", None, Some(ActionStatus::Done));
    r.agent.coder_said(&a.id, "I changed the function.");
    until(10, "the card's tail event", || r.events_of_child(&a.id).last().is_some_and(|v| !v.tail.is_empty())).await;
    let view = r.events_of_child(&a.id).pop().unwrap();
    assert_eq!(view.last_action.as_ref().map(|l| (l.tool.as_str(), l.status)), Some(("Edit", ActionStatus::Done)));
    assert_eq!((view.files.iter().map(|f| (f.path.as_str(), f.changed)).collect::<Vec<_>>(), view.tail), (vec![("/tmp/a.rs", true)], vec!["I changed the function.".to_string()]));

    let (list, _) = run_tool(&r, &r.session, "agent_list", json!({})).await;
    assert!(list.contains(&a.id) && list.contains("claude-edit") && list.contains("running"), "{list}");
    r.agent.coder_ended(&a.id, done("all done")).await;
    let (waited, _) = run_tool(&r, &r.session, "agent_wait", json!({"ids": [a.id]})).await;
    assert!(waited.contains("done") && waited.contains("claude sonnet in tmp, 5 turns, $0.12") && waited.contains("all done"), "{waited}");
}

#[tokio::test]
async fn an_end_for_an_unknown_or_ended_run_changes_nothing() {
    let (r, _fake) = with_launcher(&[("parent", vec![say("x")])]).await;
    r.agent.coder_ended("no-such-run", done("x")).await;
    let a = r.agent.start_coder(req(&r.session, "job-a")).await.unwrap();
    r.agent.coder_ended(&a.id, done("first")).await;
    r.agent.coder_ended(&a.id, CoderEnd { status: ChildStatus::Failed, text: String::new(), detail: String::new(), error: Some("second".into()), usage: Default::default() }).await;
    assert_eq!(r.agent.child_of(&r.session, &a.id).unwrap().0.status, ChildStatus::Done);
    wait_turns(&r, &r.session, 1).await;
    assert_eq!(notes(&r, &r.session).await.len(), 1, "told once");
}

#[tokio::test]
async fn without_a_launcher_nothing_starts() {
    let r = rig(&[("parent", vec![])], PermissionMode::Ask).await;
    let err = r.agent.start_coder(req(&r.session, "job")).await.unwrap_err().to_string();
    assert!(err.contains("not available in this process"), "{err}");
}

#[tokio::test]
async fn a_coder_run_can_be_seen_and_stopped_but_not_told_or_interrupted() {
    use kagent_core::agent::children::TellError;
    let (r, _fake) = with_launcher(&[("parent", vec![])]).await;
    let a = r.agent.start_coder(req(&r.session, "job-a")).await.unwrap();
    for interrupt in [false, true] {
        let err = r.agent.tell_child(Some(&r.session), &a.id, "leave the tests alone", interrupt).await.unwrap_err();
        assert_eq!(err, TellError::Coder);
        assert!(err.to_string().contains("a coding agent cannot be told something while it works"));
    }
    assert_eq!(r.agent.cancel_child(&r.session, &a.id).await, Ok(ChildStatus::Cancelled), "Stop works");
}

// ------------------------------------------------------------------ the tool `coder_run`

async fn full_rig(scripts: &[(&str, Vec<Step>)]) -> (Rig, Arc<Fake>) {
    let r = rig(scripts, PermissionMode::Full).await;
    let fake = Arc::new(Fake::default());
    r.agent.set_coder_launcher(fake.clone());
    (r, fake)
}

#[tokio::test]
async fn the_tool_starts_a_run_through_the_launcher_and_answers_its_id() {
    let (r, fake) = full_rig(&[("parent", vec![])]).await;
    r.agent.set_project(&r.session, Some("/tmp".into())).await.unwrap();
    let (out, status) = run_tool(&r, &r.session, "coder_run", json!({"done_when": ["it is done"], "description": "add a test", "prompt": ["write", "it"]})).await;
    assert_eq!(status, kagent_core::protocol::ToolCallStatus::Ok, "{out}");
    let answer: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((answer["status"].as_str(), answer["profile"].as_str(), answer["title"].as_str()), (Some("running"), Some("claude-edit"), Some("add a test")));
    // Asked twice: before the card (a dead end costs no approval) and again when the run starts.
    assert_eq!(*fake.asked.lock().unwrap(), vec![(String::new(), Some(PathBuf::from("/tmp"))); 2], "without a project the folder of the conversation is asked for");
    let job = fake.started.lock().unwrap().remove(0);
    // The coder's job is the same brief (agent-loop.md F.2), then the rules of a coder.
    assert!(job.text.contains("Your job:\nGoal: write\nit\n\nWhat is already known: nothing stated.\n\nWhat done means (each line is checkable):\n- it is done\n"), "the prompt's lines joined: {}", job.text);
    assert!(job.text.contains("What to return:\nEnd your final answer with these four parts") && job.text.ends_with(kagent_core::agent::children::JOB_RULES), "{}", job.text);
    assert_eq!(children(&r).len(), 1);
}

#[tokio::test]
async fn the_tool_refuses_what_the_model_can_fix_and_starts_nothing() {
    let (r, fake) = full_rig(&[("parent", vec![])]).await;
    let (out, status) = run_tool(&r, &r.session, "coder_run", json!({"done_when": ["it is done"], "description": "x", "prompt": "y", "profile": "claude-full"})).await;
    assert!(status != kagent_core::protocol::ToolCallStatus::Ok && out.contains("unknown profile 'claude-full': claude-edit"), "{out}");
    *fake.project_error.lock().unwrap() = Some("no project 'nope': the projects are app".into());
    let (out, _) = run_tool(&r, &r.session, "coder_run", json!({"done_when": ["it is done"], "description": "x", "prompt": "y", "project": "nope"})).await;
    assert!(out.contains("no project 'nope': the projects are app"), "{out}");
    *fake.project_error.lock().unwrap() = None;
    let (out, _) = run_tool(&r, &r.session, "coder_run", json!({"done_when": ["it is done"], "description": "", "prompt": "y"})).await;
    assert!(out.contains("description"), "{out}");
    let (out, _) = run_tool(&r, &r.session, "coder_run", json!({"prompt": "y"})).await;
    assert!(out.contains("description: required"), "{out}");
    assert!(children(&r).is_empty() && fake.started.lock().unwrap().is_empty(), "no child, no process");
}

#[tokio::test]
async fn background_false_waits_for_the_report_and_a_subagent_and_plan_mode_have_no_such_call() {
    let (r, fake) = full_rig(&[("parent", vec![say("noted")])]).await;
    let agent = r.agent.clone();
    let ender = tokio::spawn({
        let fake = fake.clone();
        async move {
            until(10, "the process starts", || !fake.started.lock().unwrap().is_empty()).await;
            let id = fake.started.lock().unwrap()[0].id.clone();
            agent.coder_ended(&id, done("the report")).await;
        }
    });
    let (out, _) = run_tool(&r, &r.session, "coder_run", json!({"done_when": ["it is done"], "description": "wait for it", "prompt": "p", "background": false})).await;
    ender.await.unwrap();
    assert!(out.starts_with("[Agent \"wait for it\" done in ") && out.contains("claude sonnet in tmp, 5 turns, $0.12") && out.contains("the report"), "{out}");
    // A subagent is not offered the tool and its call is refused at execution (the depth limit).
    let child = r.agent.start_child(ChildRequest { parent: r.session.clone(), description: "sub".into(), prompt: "p".into(), profile: Profile::general(), model: None, worker: false, no_digest: false, strong: None }).await.unwrap();
    let (refused, status) = run_tool(&r, &child.id, "coder_run", json!({"done_when": ["it is done"], "description": "x", "prompt": "y"})).await;
    assert!(status != kagent_core::protocol::ToolCallStatus::Ok && refused.contains("a subagent cannot start or manage subagents"), "{refused}");
    // Plan mode: the engine refuses it before the tool runs (it is not research).
    r.agent.set_planning(&r.session, true).await.unwrap();
    let (denied, status) = run_tool(&r, &r.session, "coder_run", json!({"done_when": ["it is done"], "description": "x", "prompt": "y"})).await;
    assert_eq!(status, kagent_core::protocol::ToolCallStatus::Denied, "{denied}");
}

/// coders.md section 4: a profile that does not exist is answered before anyone is asked, so a dead end costs no approval.
#[tokio::test]
async fn a_call_with_an_unknown_profile_is_refused_before_the_card() {
    let (r, fake) = full_rig(&[("parent", vec![])]).await;
    let (out, status) = run_tool(&r, &r.session, "coder_run", json!({"done_when": ["it is done"], "description": "x", "prompt": "y", "profile": "claudeplan"})).await;
    assert_eq!(status, kagent_core::protocol::ToolCallStatus::Denied, "{out}");
    assert!(out.contains("unknown profile 'claudeplan'") && out.contains("claude-edit"), "{out}");
    assert!(fake.started.lock().unwrap().is_empty());
}

/// agent-loop.md F.1: a coder run is briefed like a subagent, and a brief without what done means starts nothing.
#[tokio::test]
async fn a_coder_run_without_what_done_means_is_refused_before_it_starts() {
    let (r, fake) = full_rig(&[("parent", vec![])]).await;
    r.agent.set_project(&r.session, Some("/tmp".into())).await.unwrap();
    let (out, status) = run_tool(&r, &r.session, "coder_run", json!({"description": "add a test", "prompt": "write it"})).await;
    assert_eq!(status, kagent_core::protocol::ToolCallStatus::NotDone, "{out}");
    assert!(out.starts_with("not done: the brief lacks what done means (`done_when`)."), "{out}");
    assert!(fake.started.lock().unwrap().is_empty() && children(&r).is_empty(), "nothing started");
}

#[tokio::test]
async fn a_resume_keeps_the_id_on_the_meta_and_a_conversation_in_use_by_kagent_is_refused() {
    // coders.md section 7.3: the strict id, the meta of the child, and `already running`.
    let (r, fake) = with_launcher(&[("parent", vec![say("noted"), say("noted again")])]).await;
    let id = "0199a213-81c0-7800-8aa1-bbab2a035a53";
    let first = r.agent.start_coder(CoderRequest { resume: Some(id.to_uppercase().into()), ..req(&r.session, "go on") }).await.unwrap();
    let coder = r.agent.store().meta(&first.id).await.unwrap().coder.unwrap();
    assert_eq!((coder.resume.as_deref(), coder.session_id.as_deref()), (Some(id), Some(id)), "the whole id, in lower case, from the start");
    assert_eq!(fake.started.lock().unwrap()[0].resume.as_ref().map(|r| r.id.as_str()), Some(id), "the launcher gets it");
    let again = r.agent.start_coder(CoderRequest { resume: Some(id.into()), ..req(&r.session, "go on twice") }).await.unwrap_err().to_string();
    assert!(again.starts_with("already running"), "{again}");
    for bad in ["0199a213", "--dangerously-skip-permissions", "0199a213-81c0-7800-8aa1-bbab2a035a53 ; rm -rf /"] {
        assert!(r.agent.start_coder(CoderRequest { resume: Some(bad.into()), ..req(&r.session, "bad") }).await.is_err(), "{bad}");
    }
    assert_eq!(fake.started.lock().unwrap().len(), 1, "nothing else started");
    // When the run has ended the conversation is free again.
    r.agent.coder_ended(&first.id, done("done")).await;
    assert!(r.agent.start_coder(CoderRequest { resume: Some(id.into()), ..req(&r.session, "go on later") }).await.is_ok());
}
