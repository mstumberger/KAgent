//! `AgentEvent`, the event stream the UI consumes, and its constructors; moved from protocol.rs.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::*;

/// Everything the UI needs to render a session live. One broadcast stream for all
/// sessions; clients filter by `session_id`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AgentEvent {
    #[serde(rename_all = "camelCase")]
    TurnStarted { session_id: String, turn_id: String, input: String, via: Via },
    #[serde(rename_all = "camelCase")]
    TextDelta { session_id: String, turn_id: String, text: String },
    #[serde(rename_all = "camelCase")]
    ReasoningDelta { session_id: String, turn_id: String, text: String },
    #[serde(rename_all = "camelCase")]
    MessageAppended { session_id: String, message: Message },
    #[serde(rename_all = "camelCase")]
    ToolCallStarted {
        session_id: String,
        turn_id: String,
        call_id: String,
        name: String,
        input: Value,
        summary: String,
    },
    #[serde(rename_all = "camelCase")]
    ToolCallFinished {
        session_id: String,
        turn_id: String,
        call_id: String,
        name: String,
        status: ToolCallStatus,
        output: String,
        duration_ms: u64,
    },
    /// A line of a long root operation (an update or upgrade, priv-ops.md section 6.5). `text` is the package manager's
    /// output: untrusted, shown escaped. `phase` `done` ends it.
    #[serde(rename_all = "camelCase")]
    ToolProgress { session_id: String, call_id: String, text: String, phase: String, stoppable: bool },
    #[serde(rename_all = "camelCase")]
    ApprovalRequested(crate::permission::ApprovalRequest),
    #[serde(rename_all = "camelCase")]
    ApprovalResolved { request_id: String, decision: String },
    #[serde(rename_all = "camelCase")]
    TurnFinished {
        session_id: String,
        turn_id: String,
        status: TurnStatus,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        usage: Usage,
    },
    #[serde(rename_all = "camelCase")]
    SessionUpdated { session_id: String, title: String },
    /// The todo list of a session was replaced (plan-todo.md section 1): `items` is the
    /// whole list, empty when it was cleared.
    #[serde(rename_all = "camelCase")]
    TodoUpdated { session_id: String, items: Vec<crate::todo::TodoItem> },
    /// The task file of a session was written (agent-loop.md E.5): its text, empty when the file was removed.
    #[serde(rename_all = "camelCase")]
    TaskUpdated { session_id: String, text: String },
    /// What the last model request of a session carried, with the answer's count (context.md section 2).
    #[serde(rename_all = "camelCase")]
    ContextUsage { session_id: String, usage: Box<crate::agent::context_view::ContextUsage> },
    /// The answer to a side question so far (side-question.md section 4): never part of the conversation, not a turn's text.
    #[serde(rename_all = "camelCase")]
    SideAnswer {
        session_id: String,
        side_id: String,
        state: crate::agent::side::SideStatus,
        /// The whole answer so far.
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cost: Option<crate::agent::spend::Charge>,
    },
    /// A deep research of a session moved on or ended (research.md section 7).
    #[serde(rename_all = "camelCase")]
    ResearchUpdated {
        session_id: String,
        id: String,
        state: crate::research::State,
        step: crate::research::Step,
        pages: usize,
        cost: crate::agent::spend::Charge,
    },
    /// The session entered (`active`) or left plan mode (plan-todo.md section 2).
    #[serde(rename_all = "camelCase")]
    PlanUpdated { session_id: String, active: bool },
    /// The session's meta changed (picker.md section 3): the whole meta, so a window applies it
    /// without reading anything.
    #[serde(rename_all = "camelCase")]
    SessionMetaChanged { session_id: String, meta: Box<crate::session::SessionMeta> },
    #[serde(rename_all = "camelCase")]
    SettingsChanged { settings: serde_json::Value },
    /// A change was journaled or its status changed (undo).
    ChangeRecorded { change: serde_json::Value },
    AlertRaised { alert: serde_json::Value },
    AlertUpdated { alert: serde_json::Value },
    #[serde(rename_all = "camelCase")]
    LiveStatus { session_id: String, status: String, detail: String },
    /// A frame of a voice session whose audio is the daemon's (voice-audio.md section 5): what the page shows of it (status, transcript,
    /// timing, ignored, notice, tool, turnComplete). The audio itself never goes on the bus.
    #[serde(rename_all = "camelCase")]
    VoiceFrame { session_id: String, frame: Value },
    #[serde(rename_all = "camelCase")]
    Notice {
        level: String,
        text: String,
        /// What makes two notices the same one (notices.md section 1): `provider:<id>:<class>`, `hook:<name>`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        /// The session whose turn the notice belongs to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        /// `error`, `recovery` or `info`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        /// A button of the toast: a request the window makes when it is pressed (notices.md section 1).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<NoticeAction>,
        /// More buttons after `action` (a question with three answers, time-tracker.md section 6).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        actions: Vec<NoticeAction>,
        /// How long the toast stays, in milliseconds, instead of the 6 s of an info toast.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ms: Option<u64>,
    },
    /// A command for the open web UI (from the `ui` tool or the tray).
    UiCommand { command: String, args: serde_json::Value },
    /// The skills library was rescanned: a skill added, removed or edited, or
    /// `skills.disabled` changed. `count` is the number of enabled skills.
    SkillsChanged { count: usize },
    /// A memory file was written, changed, reviewed or forgotten (memory.md section 7);
    /// `removed` when its file was deleted.
    MemoryChanged { name: String, removed: bool },
    /// The task list was saved: a task added, changed, claimed or finished
    /// (automations.md section 3).
    TasksChanged,
    /// A mailbox watch was saved, or its state changed (mail-watch.md section 8).
    MailWatchChanged,
    /// A reader's answer was stored in `session`.
    #[serde(rename_all = "camelCase")]
    MailRead { watch: String, session: String },
    /// A run of a task was recorded; `run` is a `TaskRun` (api.md section 6).
    #[serde(rename_all = "camelCase")]
    TaskRun { task_id: String, run: serde_json::Value },
    /// The Telegram bot changed state (bots.md section 6): `status` is `off`,
    /// `disabled`, `unpaired`, `polling` or `error`; `detail` says more.
    #[serde(rename_all = "camelCase")]
    TelegramStatus { status: String, detail: String },
    /// The Google Calendar connection changed state (calendar.md section 7): `state` is
    /// `off`, `connecting`, `connected`, `reconnect` or `error`.
    CalendarChanged { state: String },
    /// The downloads of local models changed (local-models.md section 3): `pulls` is the
    /// list of `GET /api/local-models` (queued, pulling or failed rows), at most twice a second.
    LocalModelsChanged { pulls: serde_json::Value },
    /// The downloads of model files from the Hub changed (local-models.md section 11): `downloads` is the list
    /// of `GET /api/local-models/downloads`, at most twice a second.
    ModelDownloadsChanged { downloads: serde_json::Value },
    /// A migration of Ollama's models to llama.cpp changed (local-models.md section 13D): `run` is the run as
    /// `GET /api/local-models/migrate/:id` answers it, at each change of state and at most twice a second while files are hashed.
    OllamaMigrationChanged { run: serde_json::Value },
    /// The llama.cpp setup changed (local-models.md section 13F.9): a download began, the install ran, a build was rolled back or removed. The
    /// page reads `GET /api/local-models` again.
    LlamaSetupChanged {},
    /// Something about the local OCR engines changed (ocr.md section 10.4): an install step, a download, a removal. The page asks `GET /api/ocr` again.
    OcrChanged {},
    /// The limits of a provider changed level, or (at most every 30 s while answers keep coming) its counters did (usage.md section 4).
    #[serde(rename_all = "camelCase")]
    UsageChanged { provider: String },
    /// The screen watch changed state, or (at most every 5 s) its `looks` and `lastNote` (screen-watch.md
    /// section 4): `watch` is the watch as `GET /api/screen-watch` shows it, with its final state when it ended.
    ScreenWatchChanged { watch: serde_json::Value },
    /// A subagent of `session_id` changed state (agents.md section 3): `child` is a
    /// `ChildView` (id, title, profile, startedAt) and `status` one of `queued`, `running`,
    /// `done`, `failed`, `cancelled`.
    #[serde(rename_all = "camelCase")]
    SubagentUpdated { session_id: String, child: crate::agent::children::ChildView, status: crate::agent::children::ChildStatus },
    /// A background shell task of `session_id` changed status (work-windows.md section 3):
    /// `running` at the start, `killed` on a stop, then the final `done`, `failed` or `killed`.
    #[serde(rename_all = "camelCase")]
    BackgroundTask { task_id: String, session_id: String, status: String },
    /// A media job of `session_id` changed state (media.md section 9.2); `artifact` is the id of the kept file, only with `done`.
    #[serde(rename_all = "camelCase")]
    MediaJob {
        job_id: String,
        session_id: String,
        state: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        artifact: Option<String>,
    },
    /// A ticket was created, changed or deleted (tickets.md section 4); `project` is the folder, `None` for the Inbox.
    #[serde(rename_all = "camelCase")]
    TicketChanged { key: String, project: Option<String>, removed: bool },
    /// A workflow run or one of its tasks changed (workflows.md section 6); a window reads the run again. `state` is the
    /// run's state word (`working`, `awaiting_approval`, ...), `done` and `total` count its tasks.
    #[serde(rename_all = "camelCase")]
    RunUpdated { run_id: String, project: String, state: String, done: usize, total: usize },
    /// A browser extension was paired or revoked, or its switch changed (extension.md section 5); a window reads `GET /api/extension` again.
    ExtensionChanged,
    /// An agent token was made, changed or revoked, or a proposal of an outside agent changed (agent-integration.md): a window reads `GET /api/agent-tokens` again.
    AgentsChanged,
    /// The Gateway key was made or ended, or something else of remote access changed (remote.md): a window reads `GET /api/remote` again.
    RemoteChanged,
    /// The time tracker started, stopped, paused or lost its session, or its current ticket or question changed (time-tracker.md): a window reads `GET /api/tracker` again.
    TrackerChanged,
    /// A PDF needs its password (ocr.md section 12.10): the window shows a card in the conversation (`state` `asked`) where the owner
    /// types it, and takes it away at `closed`. The event never carries the password.
    #[serde(rename_all = "camelCase")]
    DocumentPassword { session_id: String, id: String, name: String, attempt: u32, tries: u32, state: String },
    /// The agent asks for a secret (secret-request.md section 4): the window shows a masked card (`state` `asked`) and takes it away at
    /// `closed`. `name` and `reason` are the model's words. The event never carries the value, and a paired phone does not get it.
    #[serde(rename_all = "camelCase")]
    SecretRequest { session_id: String, id: String, name: String, reason: String, replace: bool, state: String },
}

impl AgentEvent {
    /// A notice with no key: it is never merged with another (notices.md section 1). `kind`
    /// follows the level: `error` and `warn` are `error`, `info` is `info`.
    pub fn notice(level: &str, text: impl Into<String>) -> Self {
        let kind = if level == "info" { "info" } else { "error" };
        AgentEvent::Notice { level: level.into(), text: text.into(), key: None, session_id: None, kind: Some(kind.into()), action: None, actions: Vec::new(), ms: None }
    }

    /// The same notice, merged by `key` while its toast is open.
    pub fn keyed_notice(level: &str, text: impl Into<String>, key: impl Into<String>) -> Self {
        match Self::notice(level, text) {
            AgentEvent::Notice { level, text, session_id, kind, action, actions, ms, .. } => AgentEvent::Notice { level, text, key: Some(key.into()), session_id, kind, action, actions, ms },
            other => other,
        }
    }

    /// The toast gets a button: `label` posts `body` to `path` of the daemon's API when pressed.
    pub fn with_action(mut self, label: &str, path: &str, body: serde_json::Value) -> Self {
        if let AgentEvent::Notice { action, .. } = &mut self {
            *action = Some(NoticeAction { label: label.into(), path: path.into(), body });
        }
        self
    }

    /// The toast gets more buttons, each posting its body to its path when pressed, and stays `ms` milliseconds.
    pub fn with_buttons(mut self, buttons: Vec<NoticeAction>, stay_ms: u64) -> Self {
        if let AgentEvent::Notice { actions, ms, .. } = &mut self {
            *actions = buttons;
            *ms = Some(stay_ms);
        }
        self
    }

    /// The notice belongs to a turn of this session.
    pub fn in_session(mut self, id: &str) -> Self {
        if let AgentEvent::Notice { session_id, .. } = &mut self {
            *session_id = Some(id.to_string());
        }
        self
    }

    /// The thing that went wrong works again: it closes the open error toast of the same `key`.
    pub fn recovery(text: impl Into<String>, key: impl Into<String>) -> Self {
        AgentEvent::Notice { level: "info".into(), text: text.into(), key: Some(key.into()), session_id: None, kind: Some("recovery".into()), action: None, actions: Vec::new(), ms: None }
    }
}
