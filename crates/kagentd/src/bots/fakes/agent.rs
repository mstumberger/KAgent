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
use crate::bots::runs_api::RunView;
use crate::bots::settings::VoiceReplies;
use crate::bots::unanswered::Source;
use crate::bots::voice::Transcriber;
use crate::bots::voice_io::{NoVoice, VoiceIo};
use crate::bots::{BotAgent, Status, TurnEnd};

mod runs;
mod voice;

pub use voice::{FakeTranscriber, FakeVoice};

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
