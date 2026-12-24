//! kagentd: the daemon. `kagentd serve` (default) starts the API; the other
//! subcommands arrive with their stages (S6 audit, S8 sudoers, S12 mcp).

mod agent_api;
mod audio;
// The client of the agent routes, shared with the `kagent` binary (used here by `kagentd mcp`).
#[allow(dead_code)]
mod agent_cli;
mod api;
mod build_info;
mod cli;
mod code_graph;
mod bots;
mod calendar;
mod local_models;
mod training;
mod markets;
mod home;
mod tracker;
mod usage;
mod whats_new;
mod media;
mod speech;
mod diff;
mod gitref;
mod tickets;
mod review;
mod self_queue;
#[cfg(test)]
mod tool_catalog;
mod background_api;
mod compact_api;
mod context_api;
mod credentials_api;
mod rounded;
mod root_api;
mod routes;
mod tasks;
mod task_api;
mod recording_api;
mod replay_cli;
#[cfg(test)]
mod replay_tests;
mod todo_api;
mod screen;
mod screen_watch;
mod appwin;
mod tray;
mod turn_config;
mod ui;
mod browser;
mod capture;
mod hooks;
mod image_readers;
mod import;
mod instance;
mod krunner;
mod listen_start;
mod provider_migration;
mod live;
mod machine;
mod mcp;
mod mcp_client;
mod memory;
mod net;
mod notify;
mod allow_list;
mod ocr;
mod paths;
mod model_api;
mod plan_api;
mod fork_api;
mod project_api;
mod projects;
mod readiness;
mod project_rules;
mod prompt;
mod seams;
mod secrets;
mod sections;
mod disk_api;
mod disk_cleanup_api;
mod disk_dupes_api;
mod footprint_api;
mod footprint_growth;
mod footprint_settings;
mod power_loop;
#[cfg(test)]
mod power_consumers;
mod health_api;
mod health_weekly;
mod sentinel;
mod server;
mod socket_ticket;
mod settings;
mod settings_apply;
mod settings_tool;
mod skills;
mod skills_api;
mod skills_import;
mod spend;
mod skills_sources;
mod skills_sources_api;
mod startup;
mod startup_order;
mod startup_unit;
mod runs;
mod coders;
mod subagents;
mod voice_levels;
mod watch;
mod web;
mod widgets;
mod ws;

use std::sync::Arc;

use tokio::sync::broadcast;

use kagent_core::agent::{Agent, AgentDeps, TurnContext};
use kagent_core::permission::{PermissionBroker, PermissionEngine};
use kagent_core::protocol::AgentEvent;
use kagent_core::session::SessionStore;
use kagent_core::tools::builtin_registry;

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
    /// The subagent profiles behind `/api/agents` (agents.md).
    pub subagents: Arc<subagents::Subagents>,
    /// The coding agents (coders.md): the launcher of `coder_run` and the routes of Settings -> Coding agents.
    pub coders: Arc<coders::Coders>,
    /// The owner's hooks (hooks.md): behind `/api/hooks`, and plugged into the agent and the alerts.
    pub hooks: Arc<hooks::HookHub>,
    /// The inline widgets of the chat (widgets.md): the `widget_show` tool and the route that serves a fragment.
    pub widgets: Arc<widgets::Widgets>,
    /// The MCP servers of the owner (mcp-client.md): behind `/api/mcp`; their tools are the registry's second source.
    pub mcp: Arc<mcp_client::Mcp>,
    /// The code graph per project (mcp-client.md section 10): behind `/api/code-graph`; its tools are in the registry's source.
    pub code_graph: Arc<code_graph::CodeGraph>,
    /// The jobs of Settings -> Import (import.md): behind `/api/import`.
    pub import_jobs: import::http::Jobs,
    /// The allow list of commands of the shell tool (allow-list.md): behind `/api/allow-list`, the owner's only.
    pub allow_list: Arc<allow_list::AllowStore>,
    /// The projects the owner added (sidebar.md section 12): behind `/api/projects`.
    pub projects: Arc<projects::Registry>,
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    startup_order::mark_start();
    let arg = std::env::args().nth(1).unwrap_or_else(|| "serve".into());
    match arg.as_str() {
        "serve" => {
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            let r = rt.block_on(run());
            // Do not wait for slow blocking work (SUID scan, journalctl) on shutdown.
            rt.shutdown_timeout(std::time::Duration::from_secs(2));
            if let Err(e) = r {
                eprintln!("kagentd: {e:#}");
                std::process::exit(1);
            }
        }
        "--version" | "-V" | "version" => println!("{}", build_info::line("kagentd")),
        "replay" => replay_cli::run(&std::env::args().skip(2).collect::<Vec<_>>()),
        // The helper that opens a PDF with its password, read from standard input (ocr.md section 12.10).
        "pdf-unlock" => std::process::exit(ocr::unlock::main(&std::env::args().skip(2).collect::<Vec<_>>())),
        other => cli::run(other),
    }
}

async fn run() -> anyhow::Result<()> {
    let paths = paths::Paths::resolve();
    std::fs::create_dir_all(&paths.config)?;
    std::fs::create_dir_all(&paths.data)?;
    std::fs::create_dir_all(paths.sessions())?;

    // Logs: stderr + <data>/logs/kagentd.log.YYYY-MM-DD (7 days kept).
    let file = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("kagentd.log")
        .max_log_files(7)
        .build(paths.data.join("logs"))?;
    let (file_writer, _log_guard) = tracing_appender::non_blocking(file);
    {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
            .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
            .with(tracing_subscriber::fmt::layer().with_ansi(false).with_writer(file_writer))
            .init();
    }

    // Token: 32 random bytes hex, 0600, printed once per start.
    let token = match std::fs::read_to_string(paths.token()) {
        Ok(t) if !t.trim().is_empty() => t.trim().to_string(),
        _ => {
            use rand::RngCore;
            let mut bytes = [0u8; 32];
            rand::rng().fill_bytes(&mut bytes);
            let t: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            use std::io::Write;
            use std::os::unix::fs::PermissionsExt;
            let mut f = std::fs::File::create(paths.token())?;
            writeln!(f, "{t}")?;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            t
        }
    };

    let mut settings = settings::Settings::load(&paths.settings())?;
    // Keep the systemd user unit in sync with settings.startup.autostart (user
    // level only; enabling never starts a second copy of this daemon). A daemon
    // started under KAGENT_HOME or from target/ leaves the owner's unit alone.
    startup::sync_at_start(settings.startup.autostart);
    let catalog = kagent_providers::ProviderStore::builtin_catalog()?;
    // A model the settings name keeps its roles when the rows of an old fetch are corrected (models.md section 3).
    let named: Vec<String> = api::named_models(&settings).into_iter().map(|(_, r)| r).collect();
    let providers = Arc::new(kagent_providers::ProviderStore::load(paths.providers(), catalog, &named)?);
    let keyring = secrets::attach(providers.clone()).await;
    tracing::info!("provider keys: {}", if keyring { "Secret Service (desktop keyring)" } else { "providers.json (0600)" });
    // Schema 3 (models.md section 15.1): the split OpenCode providers become one, now that the keys are in memory; the settings and the
    // profiles that named a model of an old one follow. The file is copied to providers.json.v2.bak first.
    match providers.migrate() {
        Ok(moved) if !moved.moved.is_empty() => {
            let file = providers.providers();
            let lines = provider_migration::settings(&file, &moved, &mut settings, &paths.settings()).into_iter().chain(provider_migration::profiles(&file, &moved, &paths.config.join("agents")));
            lines.for_each(|l| tracing::info!("opencode migration: {l}"));
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("providers.json could not be migrated to version 3: {e:#}"),
    }

    let snapshot = machine::MachineSnapshot::system().await;
    let machine = snapshot.current();
    let (events, _) = broadcast::channel(1024);
    let audit = std::sync::Arc::new(kagent_core::audit::AuditLog::open(&paths.data.join("audit.jsonl"))?);
    audit.append_start(VERSION).ok();
    // One skills library for the prompt, `load_skill` and the skills API, rescanned between turns.
    let skill_sources = Arc::new(skills_sources::SourceStore::load(paths.config.join("skill-sources.json"), paths.data.join("skill-sources")).map_err(anyhow::Error::msg)?);
    // What a turn may receive of a project (routes.md section 12.11): one decision and one record of the turns' scopes, shared by
    // memory recall, the sessions tools, the skills and the tickets.
    let content_rules = Arc::new(kagent_core::content_rule::ContentRules::default());
    let skills = Arc::new(skills::SkillHub::new(&paths.skills_roots(), &settings.skills_config().disabled, events.clone(), paths.skill_usage()).with_sources(skill_sources.clone())
        .with_guard(content_rules.clone(), Arc::new(kagent_core::skills::SkillProjects::at(paths.config.join("skill-projects.json")))));
    let alerts = watch::AlertManager::new(paths.data.join("alerts.json"), events.clone(), Some(audit.clone()), std::env::var_os("KAGENT_NO_NOTIFY").is_none());
    if let Some(q) = settings.extra.get("watchers").and_then(|w| w.get("quietHours")).and_then(serde_json::Value::as_str) {
        alerts.set_quiet_hours(q);
    }
    let mut registry = builtin_registry();
    registry.register(Arc::new(watch::ListAlerts::new(alerts.clone())));
    // MikroTik router + traffic (S15): idle until configured in settings.mikrotik.
    let router_cfg: net::mikrotik::RouterConfig = settings
        .extra
        .get("mikrotik")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let net = net::Net::new(router_cfg, &paths.config, &paths.data, alerts.clone());
    net.set_blocking(net::guard::settings::blocking(&settings));
    net.set_detect(net::guard::settings::detect(&settings));
    for t in net::tools::all(net.clone()) {
        registry.register(t);
    }
    registry.register(Arc::new(skills.tool()));
    for tool in skills.author_tools() {
        registry.register(tool);
    }
    let task_store = tasks::TaskStore::load(&paths.data, events.clone(), settings.tasks_config());
    registry.register(Arc::new(tasks::TasksTool::new(task_store.clone())));
    // The `settings` tool (voice-control.md) changes settings through the route's function; the
    // daemon's state exists only later, so the tool gets it through this cell.
    let settings_host: settings_tool::HostCell = Default::default();
    registry.register(Arc::new(settings_tool::SettingsTool::new(settings_host.clone())));
    let ui_hub = ui::UiHub::new(events.clone());
    registry.register(Arc::new(ui::UiTool::new(ui_hub.clone())));
    // `archive` and `move` of the `sessions` tool reach the agent through this handle (tools.md section 15).
    let sessions_access = kagent_core::tools::sessions::SessionsAccess::default();
    registry.register(Arc::new(kagent_core::tools::sessions::Sessions::new(paths.sessions())?.with_access(sessions_access.clone()).with_rules(content_rules.clone())));
    // The todo lists of the sessions (plan-todo.md section 1): the tools reach the agent's sessions through this handle.
    let todo_access = kagent_core::todo::TodoAccess::default();
    registry.register(Arc::new(kagent_core::todo::TodoWrite::new(todo_access.clone())));
    registry.register(Arc::new(kagent_core::todo::TodoRead::new(todo_access.clone())));
    // Plan mode (plan-todo.md section 2): the same kind of handle, and the folder of the approved plans.
    let plan_access = kagent_core::plan::PlanAccess::default();
    registry.register(Arc::new(kagent_core::plan::PlanEnter::new(plan_access.clone())));
    registry.register(Arc::new(kagent_core::plan::PlanExit::new(plan_access.clone(), paths.data.join("plans"))));
    // Questions to the owner (tools.md section 19b): the same kind of handle.
    let ask_access = kagent_core::ask::AskAccess::default();
    registry.register(Arc::new(kagent_core::ask::AskOwner::new(ask_access.clone())));
    // Subagents and background tasks (agents.md): the four subagent tools reach the agent
    // and its profiles through this handle; the tasks use the daemon's one registry.
    let agent_access = kagent_core::tools::agents::AgentAccess::default();
    agent_access.register(&mut registry);
    // Workflow runs (workflows.md): the tools reach the engine through this handle.
    let workflow_access = kagent_core::tools::workflow::WorkflowAccess::default();
    workflow_access.register(&mut registry);
    // `tool_search` (agent-loop.md section D): finds the tools a model is not shown.
    let search_access = kagent_core::tools::discover::SearchAccess::default();
    search_access.register(&mut registry);
    let background = kagent_core::tools::background::Background::shared();
    registry.register(Arc::new(kagent_core::tools::tasktools::TaskOutput::new(background.clone())));
    registry.register(Arc::new(kagent_core::tools::tasktools::TaskStop::new(background)));
    let browser = Arc::new(browser::Browser::from_settings(&paths.data, &settings));
    registry.register(browser.clone());
    let settings_cell = Arc::new(std::sync::OnceLock::new());
    let read_text_cell: ocr::tool::ReadTextCell = Default::default();
    registry.register(Arc::new(screen::Screen::new(providers.clone(), settings_cell.clone(), &paths.data, read_text_cell.clone())));
    // The web tools (web.md): they read settings.search from the same cell.
    let web = Arc::new(web::Web::new(settings_cell.clone(), &paths.config, &paths.data, events.clone()));
    // A reader browser left by a daemon that crashed holds the profile: end it before anything is read (web.md section 8).
    web::reader::sweep::at_start(&paths.data).await;
    registry.register(web.fetch_tool());
    registry.register(web.search_tool());
    // Google Calendar (calendar.md): the tools are registered now and find the module once it exists.
    let calendar_cell: calendar::tools::CalendarCell = Default::default();
    for tool in calendar::tools::all(&calendar_cell) {
        registry.register(tool);
    }
    // Recommended local models (local-models.md): the tool finds the module once it exists.
    let local_models_cell: local_models::tool::LocalModelsCell = Default::default();
    registry.register(Arc::new(local_models::tool::LocalModelsTool::new(local_models_cell.clone())));
    // Usage and limits (usage.md): the tool finds the hub once it exists.
    let time_cell: tracker::tool::TimeCell = Default::default();
    registry.register(Arc::new(tracker::tool::TimeTool::new(time_cell.clone())));
    let market_cell: markets::tool::MarketCell = Default::default();
    registry.register(Arc::new(markets::tool::MarketTool::new(market_cell.clone())));
    // Home Assistant (home-assistant.md): reads `settings.home` from the same cell; the token from its keyring slot.
    let home = home::Home::new(settings_cell.clone(), secrets::TokenStore::slot(&paths.config, secrets::HOME_ASSISTANT));
    registry.register(Arc::new(home::tool::HomeTool::new(home.clone()).with_sessions(SessionStore::new(paths.sessions())?)));
    let usage_cell: usage::tool::UsageCell = Default::default();
    registry.register(Arc::new(usage::tool::UsageTool::new(usage_cell.clone())));
    // Tickets (tickets.md): the tool finds the store once it exists.
    let tickets_cell: tickets::tool::TicketsCell = Default::default();
    registry.register(Arc::new(tickets::tool::TicketsTool::new(tickets_cell.clone()).with_rules(content_rules.clone())));
    // The screen watch (screen-watch.md): the tool finds the watch once it exists.
    let screen_watch_cell: screen_watch::tool::WatchCell = Default::default();
    registry.register(Arc::new(screen_watch::tool::ScreenWatchTool::new(screen_watch_cell.clone())));
    // Inline widgets (widgets.md): the fragments live under <data>/widgets.
    let widgets = Arc::new(widgets::Widgets::new(paths.data.clone()));
    registry.register(Arc::new(widgets::WidgetShow::new(widgets.clone())));
    // Models that make pictures and speech (media.md): the tools find the services once they exist.
    let media_cell: media::MediaCell = Default::default();
    registry.register(Arc::new(media::image::CreateImage::new(media_cell.clone())));
    registry.register(Arc::new(media::audio::CreateAudio::new(media_cell.clone())));
    registry.register(Arc::new(media::audio::Transcribe::new(media_cell.clone())));
    registry.register(Arc::new(media::recipe_run::RecipeRun::new(media_cell.clone())));
    registry.register(Arc::new(media::video::CreateVideo::new(media_cell.clone())));
    registry.register(Arc::new(media::music::CreateMusic::new(media_cell.clone())));
    registry.register(Arc::new(ocr::tool::ReadText::new(read_text_cell.clone())));
    // Memory (memory.md): one store for the prompt, the tools and the API. The tools read the
    // settings from the cell the screen tool uses, set once the settings are loaded.
    let memory = Arc::new(
        memory::MemoryHub::new(memory::MemoryStore::new(paths.config.join("memory")), paths.sessions(), settings_cell.clone(), events.clone())
            .with_vectors(memory::vectors::VectorIndex::new(Some(paths.data.join("memory-vectors.json"))))
            .with_content_rules(content_rules.clone()),
    );
    memory.set_embedder(Arc::new(memory::ProviderEmbedder::new(providers.clone())));
    // A memory of a ruled project is recalled only into turns its rule allows (memory.md section 12.3).
    memory.set_gate(Arc::new(memory::ProviderGate(providers.clone())));
    memory.register(&mut registry);
    // (name, group) of every registered tool, for the per-turn prompt.
    let tool_index: Vec<(String, &'static str)> = registry
        .contracts()
        .iter()
        .map(|c| (c.name.clone(), kagent_core::tools::group_of(&c.name)))
        .collect();

    // Change journal + root helper, shared by every mutating tool.
    let journal = Arc::new(kagent_core::journal::ChangeJournal::new(paths.data.join("changes"))?);
    {
        let (events, audit) = (events.clone(), audit.clone());
        journal.set_listener(move |c| {
            let v = serde_json::to_value(c).unwrap_or_default();
            let kind = if c.undone_at.is_some() { kagent_core::audit::AuditKind::Undo } else { kagent_core::audit::AuditKind::Change };
            let data = serde_json::json!({"id": c.id, "tool": c.tool, "summary": c.summary, "status": v["status"], "privileged": c.privileged});
            if let Err(e) = audit.append(kind, &c.session_id, data) {
                tracing::warn!("audit append failed: {e:#}");
            }
            let _ = events.send(AgentEvent::ChangeRecorded { change: v });
        });
    }
    let priv_client = Arc::new(kagent_core::tools::privop::PrivClient::new());
    tracing::info!("root helper {}: {}", priv_client.helper().display(), priv_client.status());
    let services = Arc::new(kagent_core::tool::ToolServices::new(journal.clone(), priv_client.clone()));
    // Every router change of the network guard is journaled and audited (network-guard.md S-10); its blocks undo through it.
    net.guard.attach(journal.clone(), audit.clone());
    services.undo.write().unwrap().push(net.clone());
    *services.desktop.write().unwrap() = settings.desktop_prefs();
    // The progress of an update or upgrade goes to the conversation (`toolProgress`, priv-ops.md section 6.5).
    {
        let events = events.clone();
        *services.progress.write().unwrap() = Some(Arc::new(move |ev| {
            let _ = events.send(ev);
        }));
    }
    // The allow list of commands (allow-list.md): the engine matches the shell tool's calls against its active entries. The
    // Always rules of the shell tool are carried over once, before the engine reads the rules (section 7); when that fails
    // they stay in the file, and the engine ignores a shell rule anyway.
    let allow_store = allow_list::AllowStore::open(&paths.config);
    match allow_store.migrate_once(&paths.config, &settings.rules) {
        Ok(Some(stay)) if stay != settings.rules => {
            settings.rules = stay;
            if let Err(e) = settings.save(&paths.settings()) {
                tracing::warn!("allow list: the settings without the shell rules not saved: {e:#}");
            }
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("allow list: the Always rules were not carried over: {e}"),
    }
    let engine = Arc::new(PermissionEngine::new(settings.permission_mode, settings.rules.clone()));
    allow_store.attach(engine.clone());
    let broker = PermissionBroker::new(events.clone(), std::time::Duration::from_secs(settings.approval_timeout_sec));
    let store = SessionStore::new(paths.sessions())?;

    engine.set_overrides(settings::parse_overrides(&settings.tool_overrides));
    let settings_arc = Arc::new(std::sync::RwLock::new(settings));
    let _ = settings_cell.set(settings_arc.clone());
    // The vectors of the memories are made again when the embedding model in the settings is not the one that made them.
    memory.sync_in_background();
    {
        let providers = providers.clone();
        tokio::spawn(async move { api::refresh_unlisted(&providers).await });
    }
    // Usage and limits (usage.md): the providers client reports every answer to the hub.
    let usage = usage::UsageHub::open(&paths.data, providers.clone(), settings_arc.clone(), events.clone());
    // The quota endpoints of the providers in use are asked now and then (usage.md section 15.2).
    usage.quota_tick();
    usage.start_quota_timer();
    let _ = usage_cell.set(usage.clone());
    // Routes (routes.md): `route::<name>` resolves in the providers, and the loop walks the entries of a turn.
    let route_book = routes::RouteBook::new(settings_arc.clone(), providers.clone());
    route_book.install();
    // A provider rule per project (routes.md section 12): the providers refuse a request of a project its rule does not allow.
    project_rules::install(&providers, settings_arc.clone());
    // What a call may receive of a project at the doors of routes.md section 12.12: the ruled folders, the sessions' projects, and
    // the tools (time, list_changes, the file tools) reach the decision through the tool services.
    project_rules::install_content(&content_rules, settings_arc.clone(), paths.config.clone(), paths.data.clone());
    *services.content.write().unwrap() = Some(content_rules.clone());
    route_book.set_gate(usage.clone());
    // The voice providers (voice-providers.md): their keys are read into memory now.
    let speech = speech::Speech::new(settings_arc.clone(), usage.clone(), paths.config.clone());
    speech.load_keys().await;
    // The local engines (local-speech.md): files under <data>/speech/, nothing downloaded or run until the owner's click.
    speech.set_local(speech::local::LocalSpeech::new(paths.config.clone(), paths.data.clone(), settings_arc.clone()));
    let media_svc = media::Media::new(providers.clone(), settings_arc.clone(), SessionStore::new(paths.sessions())?, usage.clone(), speech.clone(), web.transport.clone());
    let _ = media_svc.skills.set(skills.clone());
    let _ = media_svc.events.set(events.clone());
    let _ = media_cell.set(media_svc.clone());
    let tickets = tickets::Tickets::new(paths.data.join("tickets"), events.clone());
    let _ = tickets_cell.set(tickets.clone());
    // Hooks (hooks.md): the owner's own commands at the points of the agent's life. The agent
    // cannot write them (hooks.md section 5); a change applies from the next event.
    let hooks = Arc::new(hooks::HookHub::new(settings_arc.clone(), paths.settings(), audit.clone(), events.clone()));
    *services.hooks.write().unwrap() = Some(hooks.clone());
    // Token guard (token-guard.md): the daemon's API token never reaches the model, whatever a
    // tool read it from (a file, the journal, a browser profile on disk).
    {
        let token = token.clone();
        *services.redact.write().unwrap() = Some(Arc::new(move |text: &str| {
            if token.is_empty() {
                text.to_string()
            } else {
                text.replace(token.as_str(), "<redacted: KAgent API token>")
            }
        }));
    }
    alerts.set_alert_hooks(hooks.clone());
    // MCP servers (mcp-client.md): their tools are the registry's second source, behind the permission engine like any tool.
    let mcp = {
        let settings = settings_arc.clone();
        let redact_services = services.clone();
        mcp_client::Mcp::new(mcp_client::Deps {
            config_path: paths.config.join("mcp.json"),
            secret_path: paths.config.join("mcp.secret"),
            log_dir: paths.data.join("mcp-logs"),
            home: dirs::home_dir().unwrap_or_else(|| "/".into()),
            daemon_env: std::env::vars().collect(),
            systemd_run: appwin::scope::under_systemd().then(|| kagent_core::tools::xdg::which("systemd-run")).flatten(),
            events: events.clone(),
            master: Arc::new(move || settings.read().unwrap().extra.get("mcp").and_then(|m| m.get("enabled")).and_then(serde_json::Value::as_bool).unwrap_or(true)),
            redact: Some(Arc::new(move |text: &str| match redact_services.redact.read().ok().and_then(|r| r.clone()) {
                Some(f) => f(text),
                None => text.to_string(),
            })),
            admit: Arc::new(mcp_client::address::Guarded::new(Arc::new(web::guard::SystemResolver))),
            oauth_vault: Arc::new(secrets::TokenStore::slot(&paths.config, secrets::MCP_OAUTH)),
            oauth_http_loopback: seams::seam("KAGENT_FAKE_OAUTH_HTTP").is_some(),
            limits: Default::default(),
        })
    };
    // The code graph (mcp-client.md section 10): coograph's server per project, its read tools beside the servers' tools.
    let code_graph = {
        let settings = settings_arc.clone();
        let redact_services = services.clone();
        code_graph::CodeGraph::new(code_graph::Deps {
            settings: Arc::new(move || settings.read().unwrap().section::<code_graph::setup::CodeGraphSection>(code_graph::setup::KEY).unwrap_or_default()),
            data_dir: paths.data.clone(),
            log_dir: paths.data.join("mcp-logs"),
            daemon_env: std::env::vars().collect(),
            systemd_run: appwin::scope::under_systemd().then(|| kagent_core::tools::xdg::which("systemd-run")).flatten(),
            events: events.clone(),
            redact: Some(Arc::new(move |text: &str| match redact_services.redact.read().ok().and_then(|r| r.clone()) {
                Some(f) => f(text),
                None => text.to_string(),
            })),
            own_dirs: kagent_core::agent::hooks::protect::dirs(),
            limits: Default::default(),
        })
    };
    registry.with_source(Arc::new(code_graph::tools::Joined { mcp: Arc::new(mcp_client::tools::Source(mcp.clone())), graph: code_graph.clone() }));
    // Built for every turn (turn_config.rs).
    let turn_config = turn_config::TurnConfig {
        settings: settings_arc.clone(),
        providers: providers.clone(),
        machine: snapshot,
        skills: skills.clone(),
        memory: memory.clone(),
        tool_index,
        code_graph: Some(code_graph.clone()),
    };
    let cfg = move |turn: TurnContext| turn_config.build(turn);
    // How long a local Ollama model stays loaded, and its unload after idle (footprint.md section 7.4).
    let keeper = local_models::keeper::Keeper::system(settings_arc.clone());
    keeper.start();
    keeper.set_battery(Arc::new(kagent_core::power::on_battery));

    // The chat client; the facts of the llama.cpp servers on this machine are read once in the background, so the first turn after a start is sized
    // by them (local-models.md section 13E.2a). Start-up neither waits for it nor fails with it.
    let chat_client = Arc::new(kagent_providers::ProvidersClient::new(providers.clone()).with_usage(usage.clone()).with_keep_alive(keeper.handle()).with_server_facts());
    {
        let client = chat_client.clone();
        tokio::spawn(async move { client.read_facts_at_start().await });
    }
    let agent = Agent::new(AgentDeps {
        services: Some(services.clone()),
        hooks: Some(hooks.clone()),
        audit: Some(audit.clone()),
        model: chat_client,
        tools: Arc::new(registry),
        permissions: engine,
        broker,
        store,
        events: events.clone(),
        config: Arc::new(cfg),
        on_rules_changed: {
            let settings = settings_arc.clone();
            let paths = paths.clone();
            Some(Arc::new(move |rules| {
                let mut s = settings.write().unwrap();
                s.rules = rules;
                let _ = s.save(&paths.settings());
            }))
        },
    });
    agent.set_tool_groups(Some(settings_arc.read().unwrap().tool_groups.clone()));
    // Off, the tool of Home Assistant is neither offered nor run (home-assistant.md section 1): read at every check.
    home::gate(&agent, home.clone());
    agent.set_routes(route_book.clone());
    agent.set_project_rules(Arc::new(project_rules::Policy { settings: settings_arc.clone(), providers: providers.clone() }));
    // The spend guard (spend.md): prices, caps and what was spent, all the daemon's own.
    agent.set_spend(Arc::new(spend::Guard { settings: settings_arc.clone(), providers: providers.clone(), usage: usage.clone() }));
    // The memories recalled for a turn come as a stored note, under the project rule (memory.md sections 2 and 12.3).
    agent.set_recall(Arc::new(memory::HubRecall(memory.clone())));
    // The owner's memory a subagent or a coder starts with, under the project rule (memory.md section 12.7).
    agent.set_child_memory(Arc::new(memory::ChildMemorySource { memory: memory.clone(), settings: settings_arc.clone(), providers: providers.clone() }));
    // A turn that was running when the daemon stopped is over: its conversation says so (api.md section 21).
    let cut = agent.mark_interrupted_turns().await;
    if cut > 0 {
        tracing::warn!("{cut} turn(s) were cut off by the last stop of the daemon");
    }
    mcp.start_all();
    // Media jobs (media.md section 9.2): the end of a job tells its conversation as a background task does, and the runner goes on with the
    // jobs a restart left.
    {
        let tell = agent.clone();
        let _ = media_svc.job_notify.set(Arc::new(move |session: String, text: String| {
            let tell = tell.clone();
            tokio::spawn(async move {
                // A conversation whose record is gone is not told: a line stored in it would make its log again (review 4, S1).
                if matches!(media::jobs::record(tell.store(), &session).await, media::jobs::Record::Gone) {
                    return;
                }
                let _ = tell.notify(&session, &text).await;
            });
        }));
        media_svc.start_job_runner();
    }
    code_graph.attach(&agent);
    code_graph.start_reaper();
    todo_access.attach(&agent);
    sessions_access.attach(&agent);
    tickets.attach(&agent);
    // The first start with the registry (no projects.json): the folders that already have a session or tickets are added.
    let project_registry = Arc::new(projects::Registry::open(&paths.config));
    tickets.attach_projects(project_registry.clone());
    tickets.attach_rules(content_rules.clone());
    projects::adopt_existing(&project_registry, &agent, &tickets).await;
    let capture = capture::Capture::new(
        paths.config.join("capture-keys.json"),
        paths.data.join("capture-items.json"),
        capture::Deps {
            settings: settings_arc.clone(),
            events: events.clone(),
            world: Arc::new(capture::world::DaemonWorld { tickets: tickets.clone(), settings: settings_arc.clone(), providers: providers.clone() }),
            tickets: tickets.clone(),
            memory: memory.clone(),
            agent: agent.clone(),
        },
    );
    let agent_api = agent_api::AgentApi::new(agent_api::Deps { agent: agent.clone(), settings: settings_arc.clone(), events: events.clone(), version: VERSION, tokens_path: paths.config.join("agent-tokens.json") });
    plan_access.attach(&agent);
    ask_access.attach(&agent);
    // Subagents (agents.md): the profiles, the model windows, the background tasks and the limit.
    let max_concurrent = settings_arc.read().unwrap().subagents_config().max_concurrent;
    let subagents = subagents::Subagents::start(
        agent.clone(),
        agent_access,
        subagents::ProfileHub::new(paths.config.join("agents")),
        providers.clone(),
        paths.data.join("task-out"),
        max_concurrent,
        events.clone(),
    )
    .await;
    // The worker model and the minutes of silence of the subagents (agents.md section 2a).
    agent.set_worker_rules(settings_arc.read().unwrap().agents_config().worker_rules());
    // Coding agents (coders.md): the launcher the agent starts runs through; runs that a daemon before this one left are settled.
    let coders = {
        let services = services.clone();
        let redact: coders::Redact = Arc::new(move |text: &str| match services.redact.read().ok().and_then(|r| r.clone()) {
            Some(f) => f(text),
            None => text.to_string(),
        });
        coders::Coders::new(settings_arc.clone(), paths.config.clone(), paths.data.clone(), redact)
    };
    coders.attach(&agent);
    // Machine research (coders.md section 14): a research run gets a run token of the agent routes, dead with the run.
    coders.attach_run_tokens(agent_api.clone());
    coders.recover().await;
    // Workflow runs (workflows.md): the engine over <data>/runs, the definitions of <config>/workflows.
    let project_check: kagent_core::tools::workflow::ProjectCheck = {
        let settings = settings_arc.clone();
        Arc::new(move |path: &str| {
            let roots = settings.read().unwrap().desktop_prefs().project_roots;
            let wanted = std::fs::canonicalize(path).ok()?;
            kagent_core::tools::xdg::projects(&roots).into_iter().filter_map(|p| std::fs::canonicalize(p).ok()).find(|p| *p == wanted).map(|p| p.to_string_lossy().to_string())
        })
    };
    let runs = runs::Runs::start(agent.clone(), workflow_access.clone(), subagents.profiles.clone(), coders.clone(), paths.data.join("runs"), paths.config.join("workflows"), settings_arc.read().unwrap().workflows_config().max_runs, settings_arc.read().unwrap().workflows_config().continue_after_limit, project_check);
    // A run belongs to its project: what the Brain and the conversation that started it receive of it follows the rule (routes.md 12.11).
    runs.engine.set_content_rules(content_rules.clone());
    // Pushing is the owner's switch, off by default (workflows.md section 30.3).
    runs.set_push(settings_arc.read().unwrap().workflows_config().push);
    // A run's tasks are tickets (workflows.md section 7).
    tickets.attach_workers(Arc::new(tickets::signals::worker_scope::OfRuns { engine: runs.engine.clone(), agent: Arc::downgrade(&agent) }));
    runs::tickets::TicketSync::new(tickets.clone(), runs.engine.clone()).spawn(events.subscribe());
    // The desk (factory.md section 5): after the coders' recovery, so a plan run a daemon before this one left is seen as gone.
    let desk = tickets::desk::Desk::new(tickets.clone(), agent.clone(), settings_arc.clone(), paths.data.join("desk"));
    desk.attach_engine(runs.engine.clone());
    // Outcomes (factory.md section 6): the end of a plan run and the states of a build, told once.
    let outcomes = tickets::outcome::Outcomes::new(tickets.clone(), events.clone(), paths.data.join("outcomes.json"));
    desk.attach_outcomes(outcomes.clone());
    outcomes.follow(runs.engine.clone(), events.subscribe());
    // The session review (factory.md section 9): reads finished sessions and their audit lines; Claude Code proposes, the owner decides.
    let review = {
        let services = services.clone();
        let redact: coders::Redact = Arc::new(move |text: &str| match services.redact.read().ok().and_then(|r| r.clone()) {
            Some(f) => f(text),
            None => text.to_string(),
        });
        review::Review::new(agent.clone(), tickets.clone(), settings_arc.clone(), paths.data.join("review"), paths.data.join("audit.jsonl"), redact)
    };
    // The self queue (factory.md section 10): plans on the weekend, builds nothing; the bar of every self build the owner starts.
    let self_queue = self_queue::SelfQueue::new(desk.clone(), review.clone(), tickets.clone(), settings_arc.clone(), paths.data.join("self"), Arc::new(chrono::Local::now), Arc::new(self_queue::bar::this_daemon));
    self_queue.attach_outcomes(outcomes.clone());
    self_queue.attach_engine(runs.engine.clone());
    let left = desk.recover().await;
    if left > 0 {
        tracing::info!("{left} plan run(s) of the desk were cut off by the restart");
    }
    // Compaction (compaction.md section 1) reads its settings before every model request.
    let (settings_for_compaction, providers_for_compaction) = (settings_arc.clone(), providers.clone());
    agent.set_compaction_source(Arc::new(move || {
        let s = settings_for_compaction.read().unwrap();
        let section = s.compaction_config();
        kagent_core::compact::CompactionConfig {
            enabled: section.enabled,
            threshold_pct: section.threshold_pct,
            // A fast model that is not set, or cannot be used, is none.
            fast_model_ref: if providers_for_compaction.usable(&s.fast_model).is_some() { s.fast_model.clone() } else { String::new() },
            max_context_tokens: usize::try_from(section.max_context_tokens).unwrap_or(usize::MAX),
            big_results_to_file: section.big_results_to_file,
            unchanged_reads: section.unchanged_reads,
            repeat_note: section.repeat_note,
            max_context_tokens_paid: usize::try_from(section.max_context_tokens_paid).unwrap_or(usize::MAX),
            restore_files: section.restore_files,
        }
    }));

    // Big tool results are saved here, one folder per session (context.md section 4.7).
    agent.set_results_dir(paths.data.join("task-out"));
    // "Record for tests" (agent-loop.md G.2): where the recordings of the conversations that switched it on are written.
    agent.set_recorder(Arc::new(kagent_core::recording::Recorder::new(paths.data.join("recordings"))));
    // Which tools a chat model is shown (agent-loop.md section D).
    {
        // The declare mode and the words after silent rounds (agent-loop.md I.1), read from the settings before each request.
        settings::read_by(&agent, &settings_arc);
        // The time of day is a note at the end of a request, not a clock in the system prompt (context.md section 6.3).
        agent.set_clock_notes(true);
        // A local chat completions server gets it once per turn, so its prompt cache is kept (local-models.md section 13E.2b).
        let store = providers.clone();
        agent.set_local_check(Arc::new(move |model_ref: &str| store.is_local_chat(model_ref)));
    }
    search_access.attach(&agent);

    // Who reads the images of a message (vision.md section 2).
    agent.set_vision_source(image_readers::source(settings_arc.clone(), providers.clone()));

    // Voice levels: activity follows the agent's event stream.
    let levels = Arc::new(voice_levels::LevelHub::new());
    {
        let (levels, mut rx) = (levels.clone(), events.subscribe());
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(ev) => {
                        kagent_core::idle::activity();
                        levels.on_event(&ev);
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        });
    }

    // Watchers: journal stream + periodic checks (S13).
    let watch_cancel = tokio_util::sync::CancellationToken::new();
    if settings_arc.read().unwrap().extra.get("watchers").and_then(|w| w.get("enabled")).and_then(serde_json::Value::as_bool) != Some(false) {
        watch::sources::start(alerts.clone(), watch_cancel.clone(), priv_client.status() == "installed", paths.data.clone());
    }

    // Intrusion detection: persistence baseline, honeytokens (opt-in), heartbeat (S14).
    let sentinel = sentinel::Sentinel::new(paths.data.clone(), alerts.clone());
    sentinel.start(watch_cancel.clone(), true);

    net.start();

    let notifier = notify::Notifier::new();
    {
        // The notice at a coder run's end goes out on the channels its keys switch on (coders.md section 8.4).
        let out = notifier.clone();
        coders.attach_notifier(Arc::new(move |n| {
            let out = out.clone();
            tokio::spawn(async move {
                let _ = out.send(n).await;
            });
        }));
    }
    let bots_redact: bots::outgoing::Redact = {
        let services = services.clone();
        Arc::new(move |text: &str| match services.redact.read().ok().and_then(|r| r.clone()) {
            Some(f) => f(text),
            None => text.to_string(),
        })
    };
    let bots = bots::Bots::daemon(agent.clone(), alerts.clone(), providers.clone(), settings_arc.clone(), &paths, events.clone(), bots::Deps { audit: Some(audit.clone()), redact: Some(bots_redact), tickets: tickets.clone(), runs: runs.clone(), speech: speech.clone() }).await;
    let calendar = calendar::Calendar::daemon(settings_arc.clone(), &paths, events.clone(), web.clone(), notifier.clone(), bots.clone(), task_store.clone()).await;
    let _ = calendar_cell.set(calendar.clone());
    calendar::change::register_undo(&calendar, &services);
    let local_models = local_models::LocalModels::new(providers.clone(), settings_arc.clone(), events.clone());
    local_models.restore();
    // A migration of Ollama's models the daemon stopped in is marked `interrupted` by `server::serve`, once the port is bound (local-models.md
    // section 13D.4): a second daemon on this data folder that cannot bind must change nothing of a live run.
    // A finished download of the llama.cpp setup completes it (local-models.md section 13F.7); only the owner's apply starts one. What a crash
    // left in the setup's folders is put right by `server::serve` too, once the port is bound (`recover_setup`).
    local_models.connect_setup();
    {
        let lm = local_models.clone();
        usage.on_answer(move |provider, model| lm.note_answer(provider, model));
        // The provider layer reaches KAgent's own llama.cpp router through this (local-models.md section 13.5).
        providers.set_local_router(Arc::new(local_models::router::Hook(Arc::downgrade(&local_models))));
        let lm = local_models.clone();
        tokio::spawn(async move {
            lm.stop_leftover_router().await;
            // `models.routerAtStart`: the router starts with the daemon instead of at the first local request.
            if lm.settings.read().unwrap().models_config().router_at_start && lm.llama_binary().is_some() {
                if let Err(e) = lm.ensure_router().await {
                    tracing::warn!("the llama.cpp router did not start with the daemon: {e}");
                }
            }
        });
    }
    let _ = local_models_cell.set(local_models.clone());
    // The Disk page's cleanup groups ask the settings what KAgent uses (health.md section 7.2); nothing is listed until the owner asks.
    disk_cleanup_api::install(settings_arc.clone(), paths.clone(), Arc::downgrade(&local_models));
    let ocr = ocr::Ocr::new(&paths.data, settings_arc.clone());
    ocr.connect(local_models.clone(), events.clone());
    // The local speech engines download through the same machinery (local-speech.md section 5).
    if let Some(local) = speech.local() {
        local.connect(local_models.clone());
    }
    ocr.passwords.connect(events.clone());
    agent.set_local_reader(ocr::reader::Reader::new(ocr.clone()));
    let open_cards: Arc<dyn Fn(&str) -> usize + Send + Sync> = {
        let agent = agent.clone();
        Arc::new(move |session: &str| screen::live::open_cards(agent.broker().pending().iter().map(|a| a.session_id.as_str()), session))
    };
    let _ = read_text_cell.set(ocr::tool::Deps { ocr: ocr.clone(), sessions: SessionStore::new(paths.sessions())?, providers: providers.clone(), open_cards });
    let training = training::Training::new(&paths.data, settings_arc.clone(), providers.clone(), events.clone(), Arc::new(kagent_providers::ProvidersClient::new(providers.clone()).with_usage(usage.clone()).with_keep_alive(keeper.handle())), Arc::new(training::host::RealHost { models: local_models.clone() }));
    // The datasets of the Hub: the viewer's own client (no token), and the downloader's done hook of the group `training-dataset`.
    let hub_datasets = training::hub::HubDatasets::new(local_models.clone(), local_models::hub::Hub::viewer(), training.clone());
    hub_datasets.connect();
    training.restore();
    let screen_watch = screen_watch::ScreenWatch::new(
        Arc::new(screen_watch::env::RealEnv { providers: providers.clone(), settings: settings_arc.clone(), local_models: local_models.clone(), agent: agent.clone(), notifier: notifier.clone(), ocr: ocr.clone() }),
        events.clone(),
        Some(&paths.data),
    );
    let _ = screen_watch_cell.set(screen_watch.clone());
    screen_watch.start_up().await;
    let tracker_redact: tracker::Redact = {
        let services = services.clone();
        Arc::new(move |text: &str| match services.redact.read().ok().and_then(|r| r.clone()) {
            Some(f) => f(text),
            None => text.to_string(),
        })
    };
    let tracker_env = Arc::new(tracker::env::RealEnv { tickets: tickets.clone(), notifier: notifier.clone(), speech: speech.clone(), providers: providers.clone(), settings: settings_arc.clone() });
    let tracker = tracker::Tracker::open(&paths.data, settings_arc.clone(), events.clone(), tracker_redact, tracker_env);
    {
        let hub = tracker::jira::hub::Hub::new(secrets::TokenStore::slot(&paths.config, secrets::JIRA));
        hub.set_dir(Arc::new(tracker::jira::hub::RealDir(mcp.clone())));
        tracker.set_jira(Arc::new(hub));
    }
    let _ = time_cell.set(tracker.clone());
    tracker.start();
    let markets = markets::Markets::daemon(markets::Daemon {
        settings: settings_arc.clone(),
        paths: &paths,
        transport: web.transport.clone(),
        providers: providers.clone(),
        local_models: local_models.clone(),
        bots: bots.clone(),
        notifier: notifier.clone(),
        speech: speech.clone(),
    });
    let _ = market_cell.set(markets.clone());
    bots.bot.set_markets(markets.clone());
    {
        let m = markets.clone();
        calendar.set_market_block(Arc::new(move || m.morning_block()));
    }
    {
        // The runs and the unanswered cards for the report's work block (calendar.md section 6 item 5): read only.
        let (engine, agent) = (runs.engine.clone(), agent.clone());
        calendar.set_work_data(Arc::new(move |since| calendar::work::gather(&engine.list(None), &agent.broker().pending(), since)));
    }
    markets.start();
    // Pull request readiness (pr-readiness.md): the owner's gh login, read only; off until the owner switches it on.
    let readiness = readiness::start_daemon(&paths.data, settings_arc.clone(), events.clone(), audit.clone(), services.clone());
    // `workflow_status` with `pull_requests` reads the stored lines (read only, no call to GitHub).
    workflow_access.set_readiness(readiness.tool_lines());
    let state = Arc::new(AppState {
        readiness,
        allow_list: allow_store,
        projects: project_registry,
        markets,
        home,
        net,
        ui: ui_hub,
        tasks: task_store,
        windows: Arc::new(appwin::AppWindows::new(&paths.data, paths::port())),
        socket_tickets: Default::default(),
        sentinel,
        alerts,
        notifier,
        bots,
        calendar,
        local_models,
        ocr,
        training,
        hub_datasets,
        usage,
        routes: route_book,
        speech,
        capture,
        agent_api,
        tickets,
        desk,
        review,
        self_queue,
        outcomes,
        runs,
        screen_watch,
        growth: footprint_growth::Growth::new(paths.data.clone(), settings_arc.clone()),
        keeper: keeper.clone(),
        audit: audit.clone(),
        tracker,
        skills: skills.clone(),
        media: media_svc,
        memory,
        skill_sources,
        browser,
        web,
        subagents,
        coders,
        hooks,
        widgets,
        mcp,
        code_graph: code_graph.clone(),
        import_jobs: Default::default(),
        live_sessions: Default::default(),
        listen_start: Default::default(),
        voice_audio: Default::default(),
        services,
        levels,
        agent,
        providers,
        settings: settings_arc,
        events,
        token,
        machine,
        version: VERSION,
    });

    kagent_core::safety::talk::set_hotkeys(&state.settings.read().unwrap().voice_hotkeys());
    let _ = settings_host.set(Arc::new(settings_apply::Host(state.clone())));

    // KRunner (Alt+Space "ka ..."): keep the connection alive for the daemon's lifetime.
    // KRunner is Plasma's launcher; other desktops have no consumer for it.
    // A daemon under KAGENT_HOME (tests) claims no session bus name: the owner's daemon may hold it (`instance.rs`).
    let _krunner = if instance::krunner_wanted(instance::second(), kagent_core::platform::desktop() == kagent_core::platform::Desktop::Kde) { krunner::serve(state.clone()).await } else { None };
    tracing::info!("platform: {}", kagent_core::platform::summary());
    tokio::spawn(audio::session::sweep_at_start());
    tasks::start(state.clone());
    state.bots.start(state.notifier.clone(), state.alerts.clone());
    state.calendar.start();
    rounded::watch(state.windows.clone(), appwin::RADIUS);
    {
        // Name old sessions that still have a placeholder title.
        let agent = state.agent.clone();
        tokio::spawn(async move { agent.backfill_titles().await });
    }
    let tray_ok = tray::start(state.clone()).await;
    // KAgent lives in the tray and starts as the small widget (settings.startWidget,
    // default on). A window left open by a previous daemon is reused. With Listen on start
    // (voice.md section 14) the window of a start after login is opened with the one-time marker instead.
    let listens = state.settings.read().unwrap().voice_config().listen_on_start;
    if listens || (tray_ok && state.settings.read().unwrap().start_widget()) {
        let st = state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            if listens && listen_start::start::at_daemon_start(st.clone()).await {
                return;
            }
            if !(tray_ok && st.settings.read().unwrap().start_widget()) {
                return;
            }
            // A window left open by the previous daemon keeps its layout (forcing the widget
            // here once squeezed the full window's content into widget mode at full size).
            if !st.windows.adopt_existing().await {
                tray::set_window(&st, appwin::Mode::Compact).await;
            }
        });
    }
    footprint_growth::after_settings(&state);
    footprint_growth::start(&state);
    state.windows.set_policy(state.settings.read().unwrap().footprint_config().window_policy());
    state.windows.watch_host();
    state.windows.set_notices(state.events.clone());
    let broker = state.agent.clone();
    let talking = state.clone();
    appwin::closing::start(state.windows.clone(), state.ui.clone(), std::sync::Arc::new(move || broker.broker().pending().len()), std::sync::Arc::new(move || live::peer::page_open(&talking.live_sessions.lock().unwrap())));
    appwin::card_notice::start(state.clone());
    power_loop::start(&state);
    let audit_on_exit = audit.clone();
    let web_on_exit = state.web.clone();
    let coders_on_exit = state.coders.clone();
    let local_models_on_exit = state.local_models.clone();
    let mcp_on_exit = state.mcp.clone();
    let code_graph_on_exit = state.code_graph.clone();
    let net_on_exit = state.net.clone();
    let audio_on_exit = state.clone();
    let r = server::serve(state).await;
    // The microphone and the speaker are closed with the daemon, and the echo-cancel module is unloaded (voice-audio.md section 4).
    audio_on_exit.voice_audio.stop_and_wait(std::time::Duration::from_secs(3)).await;
    // A DNS session of the router's sniffer ends with KAgent (FastTrack is off while it runs; network-guard.md section 23.4).
    net_on_exit.dns_shutdown().await;
    // The reader's browser is closed with the daemon (web.md section 8).
    web_on_exit.shutdown().await;
    // Every background task gets TERM, and KILL if it is still there 2 s later (agents.md section 4).
    kagent_core::tools::background::Background::shared().shutdown().await;
    coders_on_exit.shutdown().await;
    local_models_on_exit.shutdown().await;
    mcp_on_exit.stop_all().await;
    code_graph_on_exit.stop_all().await;
    watch_cancel.cancel();
    let _ = audit_on_exit.append(kagent_core::audit::AuditKind::Stop, "daemon", serde_json::json!({"version": VERSION}));
    tracing::info!("kagentd stopped");
    r
}
