//! The fake agent of the bots tests: what it is asked is recorded, and what it answers is scripted.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::permission::{ApprovalDecision, ApprovalRequest};
use kagent_core::protocol::TurnStatus;
use tokio::sync::Notify;

use crate::bots::desk::{AlertRow, BotDesk, DoctorLine, ModelRow, SessionRow, TicketRow};
use crate::bots::runs_api::{BotRuns, RunView};
use crate::bots::settings::VoiceReplies;
use crate::bots::unanswered::Source;
use crate::bots::voice::Transcriber;
use crate::bots::voice_io::{Heard, NoVoice, VoiceFile, VoiceIo};
use kagent_core::workflow::model::QuestionState;
use kagent_core::workflow::{Decision, RunState, TaskState};
use crate::bots::{BotAgent, Status, TurnEnd};

/// The agent as the bot sees it: what it was asked is recorded, and it is scripted.
#[derive(Default)]
pub struct FakeAgent {
    /// Every session it made: (id, title).
    pub sessions: Mutex<Vec<(String, String)>>,
    /// Every message of a turn: (session, text).
    pub sends: Mutex<Vec<(String, String)>>,
    /// Every message with pictures: (session, text, the size of each picture).
    pub image_sends: Mutex<Vec<(String, String, Vec<usize>)>>,
    pub resolved: Mutex<Vec<(String, ApprovalDecision)>>,
    pub acked: Mutex<Vec<String>>,
    pub stopped: AtomicUsize,
    pub status: Mutex<Status>,
    pub pending: Mutex<Vec<ApprovalRequest>>,
    pub transcriber: Option<Arc<dyn Transcriber>>,
    /// The speech providers (bots.md section 3.1); `None`: none is set.
    pub voice_io: Option<Arc<dyn VoiceIo>>,
    pub voice_replies: Mutex<VoiceReplies>,
    /// `telegram.pinRunMessage` is off (it is on by default).
    pub no_pin: AtomicBool,
    /// What `wait_idle` answers, turn by turn; `None`: the turn completed with that text.
    pub ends: Mutex<VecDeque<(Option<TurnStatus>, String)>>,
    /// While set, a turn runs and `wait_idle` does not return.
    pub running: AtomicBool,
    pub release: Notify,
    /// What the menu reads (`BotDesk`).
    pub desk: Desk,
    /// The runs (`BotRuns`).
    pub flows: Flows,
    /// The sessions whose project's rule keeps them off Telegram.
    pub withheld: Mutex<Vec<String>>,
    /// Who raised the cards of a session (default: a conversation).
    pub sources: Mutex<Vec<(String, Source)>>,
}

/// The runs as the bot sees them: scripted, and changed as the engine would change them.
#[derive(Default)]
pub struct Flows {
    pub workflows: Mutex<Vec<(String, String)>>,
    pub projects: Mutex<Vec<String>>,
    pub runs: Mutex<Vec<RunView>>,
    /// Every change asked of the engine, as a line.
    pub calls: Mutex<Vec<String>>,
    /// Set: every change is refused with this reason.
    pub refuse: Mutex<Option<String>>,
}

impl Flows {
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn change(&self, line: String, _then: impl FnOnce(&mut RunView)) -> Result<(), String> {
        if let Some(why) = self.refuse.lock().unwrap().clone() {
            return Err(why);
        }
        self.calls.lock().unwrap().push(line);
        Ok(())
    }

    /// Change run `id` the way the engine would.
    pub fn edit(&self, id: &str, f: impl FnOnce(&mut RunView)) {
        if let Some(run) = self.runs.lock().unwrap().iter_mut().find(|r| r.id == id) {
            f(run);
        }
    }
}

/// The data behind the menu, and what the menu changed.
#[derive(Default)]
pub struct Desk {
    pub sessions: Mutex<Vec<SessionRow>>,
    pub models: Mutex<Vec<ModelRow>>,
    /// The model of the default (and of every session until `set_model`).
    pub model: Mutex<String>,
    /// Set: `set_model` refuses with this reason.
    pub model_refusal: Mutex<Option<String>>,
    pub models_set: Mutex<Vec<(String, String)>>,
    pub alerts: Mutex<Vec<AlertRow>>,
    pub doctor: Mutex<(Option<u64>, Vec<DoctorLine>)>,
    pub tickets: Mutex<Vec<TicketRow>>,
    pub added: Mutex<Vec<String>>,
}

impl FakeAgent {
    /// How the next turn ends.
    pub fn ends_with(&self, status: TurnStatus, text: &str) {
        self.ends.lock().unwrap().push_back((Some(status), text.to_string()));
    }

    pub fn sends(&self) -> Vec<(String, String)> {
        self.sends.lock().unwrap().clone()
    }

    pub fn resolved(&self) -> Vec<(String, ApprovalDecision)> {
        self.resolved.lock().unwrap().clone()
    }
}

#[async_trait]
impl BotDesk for FakeAgent {
    async fn sessions(&self, limit: usize) -> Vec<SessionRow> {
        self.desk.sessions.lock().unwrap().iter().take(limit).cloned().collect()
    }

    async fn current_model(&self, _session: Option<&str>) -> String {
        self.desk.model.lock().unwrap().clone()
    }

    fn models(&self) -> Vec<ModelRow> {
        self.desk.models.lock().unwrap().clone()
    }

    async fn set_model(&self, session: &str, model_ref: &str) -> Result<(), String> {
        if let Some(why) = self.desk.model_refusal.lock().unwrap().clone() {
            return Err(why);
        }
        self.desk.models_set.lock().unwrap().push((session.to_string(), model_ref.to_string()));
        *self.desk.model.lock().unwrap() = model_ref.to_string();
        Ok(())
    }

    fn alerts(&self) -> Vec<AlertRow> {
        self.desk.alerts.lock().unwrap().clone()
    }

    fn investigation(&self, alert: &str) -> Option<(String, String)> {
        self.desk.alerts.lock().unwrap().iter().find(|a| a.id == alert).map(|a| (format!("Alert: {}", a.title), format!("Investigate {}", a.title)))
    }

    async fn doctor(&self) -> (Option<u64>, Vec<DoctorLine>) {
        self.desk.doctor.lock().unwrap().clone()
    }

    fn tickets(&self) -> Vec<TicketRow> {
        self.desk.tickets.lock().unwrap().clone()
    }

    fn add_ticket(&self, title: &str) -> Result<String, String> {
        let mut added = self.desk.added.lock().unwrap();
        added.push(title.to_string());
        Ok(format!("KA-{}", added.len()))
    }
}

#[async_trait]
impl BotAgent for FakeAgent {
    async fn new_session(&self, title: &str) -> anyhow::Result<String> {
        let mut sessions = self.sessions.lock().unwrap();
        let id = format!("s{}", sessions.len() + 1);
        sessions.push((id.clone(), title.to_string()));
        Ok(id)
    }

    async fn session_exists(&self, session: &str) -> bool {
        self.sessions.lock().unwrap().iter().any(|(id, _)| id == session)
    }

    async fn send(&self, session: &str, text: &str) -> anyhow::Result<()> {
        self.sends.lock().unwrap().push((session.to_string(), text.to_string()));
        Ok(())
    }

    async fn send_images(&self, session: &str, text: &str, photos: Vec<Vec<u8>>) -> anyhow::Result<()> {
        self.image_sends.lock().unwrap().push((session.to_string(), text.to_string(), photos.iter().map(Vec::len).collect()));
        Ok(())
    }

    async fn wait_idle(&self, _session: &str) -> TurnEnd {
        while self.running.load(Ordering::SeqCst) {
            if tokio::time::timeout(Duration::from_millis(20), self.release.notified()).await.is_ok() {
                break;
            }
        }
        let (status, text) = self.ends.lock().unwrap().pop_front().unwrap_or((None, String::new()));
        match status {
            None => TurnEnd { status: TurnStatus::Completed, error: None, text },
            Some(TurnStatus::Failed) => TurnEnd { status: TurnStatus::Failed, error: Some(text), text: String::new() },
            Some(status) => TurnEnd { status, error: None, text },
        }
    }

    async fn stop_all(&self) -> usize {
        let stopped = self.stopped.load(Ordering::SeqCst);
        self.running.store(false, Ordering::SeqCst);
        self.release.notify_waiters();
        stopped
    }

    fn resolve(&self, request: &str, decision: ApprovalDecision) -> bool {
        let mut pending = self.pending.lock().unwrap();
        if !pending.iter().any(|card| card.request_id == request) {
            return false;
        }
        pending.retain(|card| card.request_id != request);
        self.resolved.lock().unwrap().push((request.to_string(), decision));
        true
    }

    fn pending(&self) -> Vec<ApprovalRequest> {
        self.pending.lock().unwrap().clone()
    }

    async fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    fn ack_alert(&self, id: &str) -> bool {
        self.acked.lock().unwrap().push(id.to_string());
        true
    }

    fn transcriber(&self) -> Option<Arc<dyn Transcriber>> {
        self.transcriber.clone()
    }

    fn voice_io(&self) -> Arc<dyn VoiceIo> {
        self.voice_io.clone().unwrap_or_else(|| Arc::new(NoVoice))
    }

    fn voice_replies(&self) -> VoiceReplies {
        *self.voice_replies.lock().unwrap()
    }

    fn pin_run_message(&self) -> bool {
        !self.no_pin.load(std::sync::atomic::Ordering::SeqCst)
    }

    async fn withheld(&self, session: &str) -> bool {
        self.withheld.lock().unwrap().iter().any(|s| s == session)
    }

    async fn source_of(&self, session: &str) -> Source {
        self.sources.lock().unwrap().iter().find(|(s, _)| s == session).map_or(Source::Conversation, |(_, k)| *k)
    }
}

/// Speech scripted by a test: what a voice note says, what a reply sounds like, and what each was asked.
pub struct FakeVoice {
    pub heard: Mutex<Result<Heard, String>>,
    pub said: Mutex<Result<VoiceFile, String>>,
    /// The texts `say` was given, in order.
    pub spoken: Mutex<Vec<String>>,
    /// The (size, seconds) of every clip `hear` was given.
    pub notes: Mutex<Vec<(usize, f64)>>,
    /// The type of every clip `hear` was given.
    pub mimes: Mutex<Vec<String>>,
    pub stt: bool,
    pub tts: bool,
}

impl FakeVoice {
    pub fn new(text: &str) -> Arc<Self> {
        Arc::new(Self {
            heard: Mutex::new(Ok(Heard { text: text.into(), language: Some("en".into()), low_confidence: false })),
            said: Mutex::new(Ok(VoiceFile { bytes: vec![79, 103, 103, 83, 1, 2, 3], mime: "audio/ogg" })),
            spoken: Mutex::new(Vec::new()),
            notes: Mutex::new(Vec::new()),
            mimes: Mutex::new(Vec::new()),
            stt: true,
            tts: true,
        })
    }
}

#[async_trait]
impl VoiceIo for FakeVoice {
    fn stt_set(&self) -> bool {
        self.stt
    }
    fn tts_set(&self) -> bool {
        self.tts
    }
    async fn hear(&self, audio: Vec<u8>, mime: &str, seconds: f64) -> Result<Heard, String> {
        self.notes.lock().unwrap().push((audio.len(), seconds));
        self.mimes.lock().unwrap().push(mime.to_string());
        self.heard.lock().unwrap().clone()
    }
    async fn say(&self, text: &str) -> Result<VoiceFile, String> {
        self.spoken.lock().unwrap().push(text.to_string());
        self.said.lock().unwrap().clone()
    }
}

/// A transcriber with a fixed answer.
pub struct FakeTranscriber(pub &'static str);

#[async_trait]
impl Transcriber for FakeTranscriber {
    async fn transcribe(&self, _audio: Vec<u8>) -> anyhow::Result<String> {
        Ok(self.0.to_string())
    }
}

#[async_trait]
impl BotRuns for FakeAgent {
    fn workflows(&self) -> Vec<(String, String)> {
        self.flows.workflows.lock().unwrap().clone()
    }

    async fn projects(&self) -> Vec<String> {
        self.flows.projects.lock().unwrap().clone()
    }

    fn runs(&self) -> Vec<RunView> {
        self.flows.runs.lock().unwrap().clone()
    }

    fn run(&self, id: &str) -> Option<RunView> {
        self.flows.runs.lock().unwrap().iter().find(|r| r.id == id).cloned()
    }

    async fn start_run(&self, workflow: &str, project: &str, goal: &str) -> Result<String, String> {
        self.flows.change(format!("start {workflow} {project} {goal}"), |_| {})?;
        let mut runs = self.flows.runs.lock().unwrap();
        let id = format!("run_{}", runs.len() + 1);
        let mut run = crate::bots::runs_tg::fixtures::run(&id, RunState::Planning, Vec::new());
        run.title = goal.to_string();
        run.workflow = workflow.to_string();
        run.project = project.to_string();
        runs.insert(0, run);
        Ok(id)
    }

    async fn pause_run(&self, id: &str) -> Result<(), String> {
        self.flows.change(format!("pause {id}"), |_| {})?;
        self.flows.edit(id, |r| r.state = RunState::Paused);
        Ok(())
    }

    async fn continue_run(&self, id: &str) -> Result<(), String> {
        self.flows.change(format!("continue {id}"), |_| {})?;
        self.flows.edit(id, |r| r.state = RunState::Working);
        Ok(())
    }

    async fn stop_run(&self, id: &str) -> Result<(), String> {
        self.flows.change(format!("stop {id}"), |_| {})?;
        self.flows.edit(id, |r| {
            r.state = RunState::Stopped;
            r.reason = "stopped by the owner".into();
        });
        Ok(())
    }

    fn approve_plan(&self, id: &str) -> Result<(), String> {
        let state = self.run(id).map(|r| r.state);
        if state != Some(RunState::AwaitingApproval) {
            return Err("there is no plan to approve".into());
        }
        self.flows.change(format!("approve {id}"), |_| {})?;
        self.flows.edit(id, |r| r.state = RunState::Working);
        Ok(())
    }

    fn reject_plan(&self, id: &str, reason: &str) -> Result<(), String> {
        if self.run(id).map(|r| r.state) != Some(RunState::AwaitingApproval) {
            return Err("there is no plan to reject".into());
        }
        self.flows.change(format!("reject {id} {reason}"), |_| {})?;
        self.flows.edit(id, |r| {
            r.state = RunState::Planning;
            r.rejections += 1;
        });
        Ok(())
    }

    fn decide(&self, id: &str, task: &str, choice: Decision) -> Result<(), String> {
        let needs = self.run(id).and_then(|r| r.tasks.iter().find(|t| t.id == task).map(|t| t.state == TaskState::NeedsOwner));
        if needs != Some(true) {
            return Err(format!("task {task} does not need a decision"));
        }
        self.flows.change(format!("decide {id} {task} {choice:?}"), |_| {})?;
        self.flows.edit(id, |r| {
            if let Some(t) = r.tasks.iter_mut().find(|t| t.id == task) {
                t.state = match choice {
                    Decision::MoreRound => TaskState::Changes,
                    Decision::Accept => TaskState::Done,
                    Decision::Drop => TaskState::Dropped,
                };
            }
        });
        Ok(())
    }

    fn answer(&self, id: &str, question: &str, text: &str) -> Result<(), String> {
        let open = self.run(id).and_then(|r| r.questions.iter().find(|q| q.id == question).map(|q| q.state != QuestionState::Answered));
        if open != Some(true) {
            return Err("the question was answered already".into());
        }
        self.flows.change(format!("answer {id} {question} {text}"), |_| {})?;
        self.flows.edit(id, |r| {
            if let Some(q) = r.questions.iter_mut().find(|q| q.id == question) {
                q.state = QuestionState::Answered;
            }
        });
        Ok(())
    }
}
