//! The daemon's shared state for every handler (`AppState`); moved from main.rs.

use std::sync::Arc;

use tokio::sync::broadcast;

use kagent_core::agent::Agent;
use kagent_core::protocol::AgentEvent;

use crate::remote;
use crate::{agent_api, allow_list, appwin, audio, bots, browser, calendar, capture, code_graph, coders, footprint_growth, home, hooks, import};
use crate::decider;
use crate::{listen_start, live, local_models, markets, mcp_client, media, memory, net, notify, ocr, projects, readiness, research, review, routes};
use crate::{runs, screen_watch, self_queue, sentinel, settings, skills, skills_sources, socket_ticket, speech, subagents, tasks, tickets};
use crate::{diagrams, tracker, training, triggers, ui, usage, voice_levels, watch, web, widgets};

/// Shared daemon state for all handlers.
pub struct AppState {
    pub agent: Arc<Agent>,
    pub providers: Arc<kagent_providers::ProviderStore>,
    pub settings: Arc<std::sync::RwLock<settings::Settings>>,
    pub events: broadcast::Sender<AgentEvent>,
    pub token: String,
    pub machine: serde_json::Value,
    pub version: &'static str,
    pub levels: Arc<voice_levels::LevelHub>,
    pub services: Arc<kagent_core::tool::ToolServices>,
    /// Sessions with an open voice connection (one per session): a page's socket or the daemon's own audio.
    pub live_sessions: std::sync::Mutex<std::collections::HashMap<String, live::peer::Kind>>,
    /// The one-time marker and the session started at login (voice.md section 14).
    pub listen_start: Arc<listen_start::ListenStart>,
    /// The voice session whose audio is the daemon's, if one runs (voice-audio.md).
    pub voice_audio: audio::session::Daemon,
    pub alerts: Arc<watch::AlertManager>,
    pub sentinel: Arc<sentinel::Sentinel>,
    pub net: Arc<net::Net>,
    pub ui: Arc<ui::UiHub>,
    /// KAgent's own app windows (main UI, orb widget).
    pub windows: Arc<appwin::AppWindows>,
    /// The one-time tickets that open `/ws` and `/live` (token-guard.md section 4.2).
    pub socket_tickets: Arc<socket_ticket::SocketTickets>,
    pub tasks: Arc<tasks::TaskStore>,
    /// Desktop (and later Telegram) notifications, one path for every caller.
    pub notifier: Arc<notify::Notifier>,
    /// The Telegram bot (bots.md): its routes, its polling task and the Telegram channel.
    pub bots: Arc<bots::Bots>,
    /// Google Calendar (calendar.md): the connection, the tools, the morning report.
    pub calendar: Arc<calendar::Calendar>,
    /// Recommended local models and their downloads (local-models.md).
    pub local_models: Arc<local_models::LocalModels>,
    /// Local OCR (ocr.md section 10): the engines, their install and the read.
    pub ocr: Arc<ocr::Ocr>,
    /// Training a local model (training.md): the runs, behind `/api/training`; started by the owner's click only.
    pub training: Arc<training::Training>,
    /// Training datasets from the Hugging Face Hub (datasets.md): previews, downloads by the owner's click, rows, behind `/api/training/hub`.
    pub hub_datasets: Arc<training::hub::HubDatasets>,
    /// The counters and limits of the providers (usage.md): behind `/api/usage` and the `usage` tool.
    pub usage: Arc<usage::UsageHub>,
    /// The decision model behind its checks (decision.md section 3).
    pub decider: Arc<decider::Decider>,
    /// The routes (routes.md): which models a turn may use now.
    pub routes: Arc<routes::RouteBook>,
    /// The voice providers (voice-providers.md): speech to text and text to speech, their keys and counters.
    pub speech: Arc<speech::Speech>,
    /// Workflow runs (workflows.md): the engine, the definitions, behind `/api/runs` and the `workflow_*` tools.
    pub runs: Arc<runs::Runs>,
    /// The tickets of the projects (tickets.md): behind `/api/tickets` and the `tickets` tool.
    pub tickets: Arc<tickets::Tickets>,
    /// The desk (factory.md section 5): the plan of a ready ticket by Claude Code, and the owner's go.
    pub desk: Arc<tickets::desk::Desk>,
    /// The session review (factory.md section 9): findings of finished sessions, the owner decides.
    pub review: Arc<review::Review>,
    /// The self queue (factory.md section 10): the weekend plans of KAgent's own tickets, and the bar of a self build.
    pub self_queue: Arc<self_queue::SelfQueue>,
    /// What the owner waits for and how he hears it (factory.md section 6): notes, toasts, the live voice.
    pub outcomes: Arc<tickets::outcome::Outcomes>,
    /// The browser extension's capture keys and routes (extension.md).
    pub capture: Arc<capture::Capture>,
    /// What outside agents may ask (agent-integration.md): their tokens, the routes of `/api/agent/*`, the proposals.
    pub agent_api: Arc<agent_api::AgentApi>,
    /// The screen watch (screen-watch.md): the one watch, its tool and its routes.
    pub screen_watch: Arc<screen_watch::ScreenWatch>,
    /// The growth sweep (footprint.md section 7.2) and the audit log it seals by size.
    pub growth: Arc<footprint_growth::Growth>,
    pub keeper: Arc<local_models::keeper::Keeper>,
    pub audit: Arc<kagent_core::audit::AuditLog>,
    /// The watches of pushed pull requests (pr-readiness.md): the owner's `gh` login, read only, off by default.
    pub readiness: Arc<readiness::Readiness>,
    /// Event triggers (triggers.md): behind `/api/triggers`, the owner's only.
    pub triggers: Arc<triggers::fire::Triggers>,
    /// The mailbox watches (mail-watch.md): behind `/api/mail-watches`, the owner's only.
    pub mail_watches: Arc<crate::mailwatch::service::MailWatches>,
    /// Market watch (markets.md): off until the owner switches it on, on the screen.
    pub markets: Arc<markets::Markets>,
    /// The time tracker (time-tracker.md): off until the owner switches it on, on the screen.
    pub tracker: Arc<tracker::Tracker>,
    /// Home Assistant (home-assistant.md): off until the owner switches it on, on the screen; the token behind its owner routes.
    pub home: Arc<home::Home>,
    pub skills: Arc<skills::SkillHub>,
    /// Models that make pictures and speech (media.md): the budgets and the recipes behind `/api/media`.
    pub media: Arc<media::Media>,
    /// The memory store, behind the routes and the memory tools (memory.md).
    pub memory: Arc<memory::MemoryHub>,
    /// Git sources of skills; its lock serializes every change to imported skills.
    pub skill_sources: Arc<skills_sources::SourceStore>,
    /// The `browser` tool: also the routes of the attached browser (browser.md).
    pub browser: Arc<browser::Browser>,
    /// The `web_fetch` and `web_search` tools: also the Brave key behind its route (web.md).
    pub web: Arc<web::Web>,
    /// Deep research (research.md): the jobs behind `/api/sessions/:id/research` and the `research` tool.
    pub research: Arc<research::Research>,
    /// The goals of conversations (session-goal.md).
    pub goals: Arc<crate::goal::Goals>,
    /// The agent's requests for a secret and the values the keyring keeps for it (secret-request.md).
    pub secret_requests: Arc<crate::secret_request::SecretRequests>,
    /// The subagent profiles behind `/api/agents` (agents.md).
    pub subagents: Arc<subagents::Subagents>,
    /// The coding agents (coders.md): the launcher of `coder_run` and the routes of Settings -> Coding agents.
    pub coders: Arc<coders::Coders>,
    /// The owner's hooks (hooks.md): behind `/api/hooks`, and plugged into the agent and the alerts.
    pub hooks: Arc<hooks::HookHub>,
    /// The inline widgets of the chat (widgets.md): the `widget_show` tool and the route that serves a fragment.
    pub widgets: Arc<widgets::Widgets>,
    /// The diagrams of the chat (diagrams.md): the `diagram_show` tool and the route that serves one.
    pub diagrams: Arc<diagrams::Diagrams>,
    /// The MCP servers of the owner (mcp-client.md): behind `/api/mcp`; their tools are the registry's second source.
    pub mcp: Arc<mcp_client::Mcp>,
    /// The code graph per project (mcp-client.md section 10): behind `/api/code-graph`; its tools are in the registry's source.
    pub code_graph: Arc<code_graph::CodeGraph>,
    /// The jobs of Settings -> Import (import.md): behind `/api/import`.
    pub import_jobs: import::http::Jobs,
    /// The allow list of commands of the shell tool (allow-list.md): behind `/api/allow-list`, the owner's only.
    pub allow_list: Arc<allow_list::AllowStore>,
    /// Security checks of the owner's own targets (security-checks.md).
    pub seccheck: Arc<crate::seccheck::SecCheck>,
    /// Remote access (remote.md): the Gateway key, the Paired devices, the door for a phone. Off until the owner turns it on.
    pub remote: Arc<remote::Remote>,
    /// The projects the owner added (sidebar.md section 12): behind `/api/projects`.
    pub projects: Arc<projects::Registry>,
}

/// The names of the tools the daemon has now.
pub fn tool_names(agent: &Agent) -> Vec<String> {
    agent.tools().contracts().into_iter().map(|c| c.name).collect()
}

impl AppState {
    pub fn tool_names(&self) -> Vec<String> {
        tool_names(&self.agent)
    }

    /// What of the owner's guards cannot be read (config.md section 2.1): of `settings.json` as it is in force, and of the allow list.
    pub fn problems(&self) -> Vec<settings::Problem> {
        let mut out = self.settings.read().unwrap().problems(&self.tool_names());
        out.extend(self.allow_list.problems());
        out
    }
}
