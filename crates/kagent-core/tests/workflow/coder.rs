//! W4: a step that is a coding agent (workflows.md section 2, coders.md section 12), on the scripted model for the subagents and a
//! fake launcher for the coder: the core never starts a process, so a test is the launcher and plays the tool.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kagent_core::agent::children::live::ActionStatus;
use kagent_core::agent::children::{ChildStatus, CoderEnd, CoderJob, CoderLauncher, CoderMode, CoderProfile, CoderTool};
use kagent_core::agent::Agent;
use kagent_core::workflow::{RunState, StartRequest, TaskState};

use super::rig::*;

/// What the fake tool does on its next run.
pub enum Play {
    /// Edits these files, then reports.
    Report(&'static [&'static str], &'static str),
    /// As `Report`, and the tool says what it used (H1: the tool's numbers, data to range-check).
    ReportUsage(&'static [&'static str], &'static str, kagent_core::workflow::usage::Reported),
    /// Ends failed with this error.
    Fail(&'static str),
    /// Never ends by itself (Stop does).
    Hold,
    /// Streams what the tool has counted so far (requests, input tokens, output tokens; sums), one event after the other, then holds.
    Streaming(&'static [(u64, Option<u64>, Option<u64>)]),
}

#[derive(Default)]
pub struct FakeCoder {
    pub agent: Mutex<Option<Arc<Agent>>>,
    plays: Mutex<VecDeque<Play>>,
    pub started: Mutex<Vec<CoderJob>>,
    pub stopped: Mutex<Vec<String>>,
    unavailable: AtomicBool,
    /// The profiles as the owner has them today (a test narrows one between two workers); none: the built-in three.
    pub today: Mutex<Option<Vec<CoderProfile>>>,
}

impl FakeCoder {
    pub fn play(&self, play: Play) {
        self.plays.lock().unwrap().push_back(play);
    }
}

pub fn profile(name: &str, mode: CoderMode) -> CoderProfile {
    CoderProfile { name: name.into(), description: String::new(), tool: CoderTool::Claude, mode, model: String::new(), skip_permissions: false }
}

impl CoderLauncher for FakeCoder {
    fn profiles(&self) -> Vec<CoderProfile> {
        if let Some(today) = self.today.lock().unwrap().clone() {
            return today;
        }
        vec![profile("claude-plan", CoderMode::Plan), profile("claude-edit", CoderMode::Edit), CoderProfile { skip_permissions: true, ..profile("claude-yolo", CoderMode::Edit) }]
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
    fn available(&self, _: &CoderProfile) -> Result<(), String> {
        if self.unavailable.load(Ordering::SeqCst) {
            return Err("Claude Code is not installed: install it (https://docs.claude.com/en/docs/claude-code/setup) and log in as in a terminal; KAgent never installs it".into());
        }
        Ok(())
    }
    fn admit(&self, p: &CoderProfile) -> Result<(), String> {
        self.available(p)
    }
    fn start(&self, job: CoderJob) -> Result<(), String> {
        let play = self.plays.lock().unwrap().pop_front().unwrap_or(Play::Report(&[], "no play left"));
        let agent = self.agent.lock().unwrap().clone().expect("the launcher knows the agent");
        let id = job.id.clone();
        self.started.lock().unwrap().push(job);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            match play {
                Play::Report(files, text) => {
                    for f in files {
                        agent.coder_call(&id, "Edit", &format!("Edit: {f}"), Some((f.to_string(), true)), None);
                        agent.coder_call(&id, "Edit", &format!("Edit: {f}"), None, Some(ActionStatus::Done));
                    }
                    agent.coder_said(&id, text);
                    agent.coder_ended(&id, CoderEnd { status: ChildStatus::Done, text: text.into(), detail: "claude in project, 2 turns".into(), error: None, usage: Default::default() }).await;
                }
                Play::ReportUsage(files, text, usage) => {
                    for f in files {
                        agent.coder_call(&id, "Edit", &format!("Edit: {f}"), Some((f.to_string(), true)), None);
                    }
                    agent.coder_ended(&id, CoderEnd { status: ChildStatus::Done, text: text.into(), detail: "claude in project, 2 turns".into(), error: None, usage }).await;
                }
                Play::Fail(error) => agent.coder_ended(&id, CoderEnd { status: ChildStatus::Failed, text: String::new(), detail: String::new(), error: Some(error.into()), usage: Default::default() }).await,
                Play::Hold => {}
                Play::Streaming(events) => {
                    for (requests, input_tokens, output_tokens) in events {
                        agent.coder_streamed(&id, kagent_core::agent::Streamed { requests: *requests, input_tokens: *input_tokens, output_tokens: *output_tokens });
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                }
            }
        });
        Ok(())
    }
    fn stop(&self, id: &str) {
        self.stopped.lock().unwrap().push(id.to_string());
    }
}

pub const CODED: &str = "name: coded\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    worker: {kind: coder, profile: claude-edit}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n  - id: wrap\n    role: orchestrator\n    do: summary\n";

pub async fn coded() -> (Wf, Arc<FakeCoder>) {
    let w = wf().await;
    let fake = Arc::new(FakeCoder::default());
    *fake.agent.lock().unwrap() = Some(w.agent.clone());
    w.agent.set_coder_launcher(fake.clone());
    w.defs.lock().unwrap().insert("coded".into(), CODED.into());
    (w, fake)
}

#[tokio::test]
async fn a_coder_implements_a_task_through_the_same_loop_and_its_card_shows_what_it_did() {
    let (w, fake) = coded().await;
    fake.play(Play::Report(&["src/a.rs", "src/b.rs"], "changed a.rs and b.rs; cargo test passes"));
    w.model.script("Review T1: build the thing", vec![pass()]);
    let run = w.start("coded", "build the thing").await;
    let run = w.until_state(&run.id, RunState::Done).await;
    let task = &run.tasks[0];
    assert_eq!(task.state, TaskState::Done);
    assert_eq!(task.rounds[0].report, "changed a.rs and b.rs; cargo test passes", "the coder's final message is the task's report");
    assert_eq!(task.changed_files, ["src/a.rs", "src/b.rs"], "the files its calls changed, read from its stream");
    // The job: the goal and the task, as a subagent implementer is given them, and the rules of a coder.
    let job = fake.started.lock().unwrap().remove(0);
    assert!(job.text.contains("build the thing") && job.text.contains("T1") && job.text.ends_with(kagent_core::agent::children::JOB_RULES), "{}", job.text);
    // The coder step is briefed with the same template as every worker (agent-loop.md F.2): the task, what done means, the fixed
    // shape of what to return, and then the rules of a coder.
    assert!(job.text.contains("Goal: Your task T1: build the thing") && job.text.contains("What done means (each line is checkable):\n- ") && job.text.contains("End your final answer with these four parts"), "{}", job.text);
    assert!(job.text.find("What to return:").unwrap() < job.text.find(kagent_core::agent::children::JOB_RULES).unwrap());
    assert_eq!((job.profile.name.as_str(), job.project.as_path()), ("claude-edit", std::fs::canonicalize(&w.project).unwrap().as_path()));
    // The coder is a worker of the run: a child of the run's session, shown with its tool, its action, its files and its tail.
    let workers = w.workers(&run.id);
    let coder = workers.iter().find(|c| c.tool.is_some()).expect("the coder is a worker");
    assert_eq!((coder.tool.as_deref(), coder.profile.as_str(), coder.status), (Some("claude"), "claude-edit", ChildStatus::Done));
    assert_eq!(coder.files.iter().map(|f| (f.path.as_str(), f.changed)).collect::<Vec<_>>(), [("src/a.rs", true), ("src/b.rs", true)]);
    assert_eq!(coder.tail, ["changed a.rs and b.rs; cargo test passes"]);
    assert_eq!(coder.last_action.as_ref().map(|a| (a.tool.as_str(), a.status)), Some(("Edit", ActionStatus::Done)));
    assert_eq!(workers.len(), 2, "the coder and the reviewer");
    // The reviewer is a subagent and was told the coder's report.
    assert!(w.model.of("Review T1: build the thing")[0].users[0].contains("changed a.rs and b.rs; cargo test passes"));
}

#[tokio::test]
async fn round_two_starts_a_new_coder_run_with_the_findings_because_a_coder_cannot_go_on() {
    let (w, fake) = coded().await;
    fake.play(Play::Report(&["a.rs"], "first try"));
    fake.play(Play::Report(&["a.rs"], "second try\nf1: fixed - the loop ends after three tries"));
    w.model.script("Review T1: build the thing", vec![changes("the loop never ends"), pass()]);
    let run = w.start("coded", "build the thing").await;
    let run = w.until_state(&run.id, RunState::Done).await;
    assert_eq!(run.tasks[0].rounds.len(), 2);
    let started = fake.started.lock().unwrap();
    assert_eq!(started.len(), 2, "two runs of the tool, not one that goes on");
    assert_ne!(started[0].id, started[1].id);
    let job = started[1].text.split("Your job:").nth(1).unwrap();
    assert!(job.contains("the loop never ends") && !job.contains("a nit"), "only the must findings go back: {job}");
}

#[tokio::test]
async fn a_coder_limit_with_no_reset_time_parks_the_task_without_a_wake_time() {
    // A reset in the past is no reset (W5, workflows.md section 13.1): the task parks and waits for Continue (section 13.2).
    let (w, fake) = coded().await;
    fake.play(Play::Fail("usage limit reached: Claude AI usage limit reached|1764500000"));
    let run = w.start("coded", "build the thing").await;
    let run = w.until_state(&run.id, RunState::Parked).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].parks, run.parked_until), (TaskState::Parked, 1, None));
    let park = run.tasks[0].park.as_ref().unwrap();
    assert_eq!(park.until, None);
    assert!(park.reason.contains("Claude AI usage limit"), "{}", park.reason);
    assert!(w.model.of("Review T1: build the thing").is_empty(), "nothing was reviewed");
}

#[tokio::test]
async fn stop_ends_the_run_and_kills_the_coder() {
    let (w, fake) = coded().await;
    fake.play(Play::Hold);
    let run = w.start("coded", "build the thing").await;
    until(10, "the coder starts", || !fake.started.lock().unwrap().is_empty()).await;
    let id = fake.started.lock().unwrap()[0].id.clone();
    w.engine.stop_run(&run.id).await.unwrap();
    let run = w.until_state(&run.id, RunState::Stopped).await;
    assert_eq!(run.tasks[0].state, TaskState::Stopped);
    until(10, "the coder is killed", || fake.stopped.lock().unwrap().contains(&id)).await;
    assert_eq!(w.agent.child_of(&run.run_session, &id).unwrap().0.status, ChildStatus::Cancelled);
}

#[tokio::test]
async fn a_run_whose_tool_is_not_installed_is_refused_at_start_with_the_install_link() {
    let (w, fake) = coded().await;
    fake.unavailable.store(true, Ordering::SeqCst);
    let err = w.engine.start_run(StartRequest { workflow: "coded".into(), project: w.project.to_string_lossy().to_string(), goal: "g".into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true, desk: false, trigger: None, event: None }).await.unwrap_err();
    let text = err.to_string();
    assert!(text.contains("the implementer step needs claude-edit") && text.contains("Claude Code is not installed") && text.contains("https://docs.claude.com"), "{text}");
    assert!(w.engine.list(None).is_empty(), "no run was made");
}

#[tokio::test]
async fn a_planner_or_a_reviewer_that_is_a_coder_needs_a_plan_profile_and_never_a_profile_that_skips_checks() {
    let (w, _fake) = coded().await;
    let start = |name: &str| StartRequest { workflow: name.into(), project: w.project.to_string_lossy().to_string(), goal: "g".into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true, desk: false, trigger: None, event: None };
    w.defs.lock().unwrap().insert("coded-reviewer".into(), CODED.replace("name: coded", "name: coded-reviewer").replace("kind: subagent, profile: reviewer", "kind: coder, profile: claude-edit").replace("kind: coder, profile: claude-edit}\n    for_each: task\n    worker: {kind: coder, profile: claude-edit}", "x"));
    // Both steps name claude-edit: the reviewer step changes things, and the reviewer equals the implementer.
    let err = w.engine.start_run(start("coded-reviewer")).await.unwrap_err().to_string();
    assert!(err.contains("review"), "{err}");
    let yaml = CODED.replace("name: coded", "name: coded-plan").replace("kind: subagent, profile: reviewer", "kind: coder, profile: claude-plan");
    w.defs.lock().unwrap().insert("coded-plan".into(), yaml);
    assert!(w.engine.start_run(start("coded-plan")).await.is_ok(), "a plan profile reviews");
    let yolo = CODED.replace("name: coded", "name: coded-yolo").replace("profile: claude-edit", "profile: claude-yolo");
    w.defs.lock().unwrap().insert("coded-yolo".into(), yolo);
    let err = w.engine.start_run(start("coded-yolo")).await;
    assert!(err.is_err(), "claude-yolo is not a profile of the rig's definitions");
}

#[tokio::test]
async fn the_shipped_workflow_with_a_coder_is_valid_and_has_a_subagent_reviewer() {
    let defs = kagent_core::workflow::shipped::all(&known_profile);
    let d = defs.iter().find(|d| d.name == "implement-review-coder").expect("shipped");
    let build = d.step(kagent_core::workflow::Role::Implementer).unwrap().worker.as_ref().unwrap();
    assert_eq!((build.kind, build.profile.as_str()), (kagent_core::workflow::Kind::Coder, "claude-edit"));
    let review = d.step(kagent_core::workflow::Role::Reviewer).unwrap().worker.as_ref().unwrap();
    assert_eq!(review.kind, kagent_core::workflow::Kind::Subagent);
    // And a run of it is refused with a clear message when Claude Code is not installed.
    let (w, fake) = coded().await;
    fake.unavailable.store(true, Ordering::SeqCst);
    let err = w.engine.start_run(StartRequest { workflow: "implement-review-coder".into(), project: w.project.to_string_lossy().to_string(), goal: "g".into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true, desk: false, trigger: None, event: None }).await.unwrap_err();
    assert!(err.to_string().contains("not installed"), "{err}");
}

#[tokio::test]
async fn the_steps_model_goes_to_every_run_of_the_coder_and_a_step_without_one_names_none() {
    for (definition, want) in [(CODED.replace("profile: claude-edit}", "profile: claude-edit}\n    model: made-up-model"), Some("made-up-model")), (CODED.to_string(), None)] {
        let (w, fake) = coded().await;
        w.defs.lock().unwrap().insert("coded".into(), definition);
        fake.play(Play::Report(&["a.rs"], "first try"));
        fake.play(Play::Report(&["a.rs"], "second try\nf1: fixed - done"));
        w.model.script("Review T1: build the thing", vec![changes("the loop never ends"), pass()]);
        let run = w.start("coded", "build the thing").await;
        w.until_state(&run.id, RunState::Done).await;
        let models: Vec<Option<String>> = fake.started.lock().unwrap().iter().map(|j| j.model.clone()).collect();
        assert_eq!(models, vec![want.map(String::from); 2]);
    }
}

/// A run's `models` entry for a coder step is checked like the definition's.
#[tokio::test]
async fn a_model_given_at_the_start_for_a_coder_step_is_checked() {
    let (w, fake) = coded().await;
    let request = |m: &str| StartRequest { workflow: "coded".into(), project: w.project.to_string_lossy().to_string(), goal: "build the thing".into(), origin_session: None, ticket: None, models: [("implementer".to_string(), m.to_string())].into(), schedule: None, attended: true, desk: false, trigger: None, event: None };
    let e = w.engine.start_run(request("--x")).await.unwrap_err();
    assert!(format!("{e:?}").contains("is not a model name of a coding agent"), "{e:?}");
    assert!(fake.started.lock().unwrap().is_empty());
}
