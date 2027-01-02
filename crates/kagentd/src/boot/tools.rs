//! Start-up phase 3: the tool registry and the cells its tools find their modules through, the change journal, the root helper, the
//! tool services, the permission engine and the hubs the agent is built with. Moved from main.rs `run()`.

use std::sync::Arc;

use kagent_core::permission::{PermissionBroker, PermissionEngine};
use kagent_core::protocol::AgentEvent;
use kagent_core::session::SessionStore;
use kagent_core::tools::builtin_registry;

use super::stores::Stores;
use crate::{allow_list, api, appwin, browser, calendar, code_graph, home, hooks, kube, local_models, markets, mcp_client, media, memory, net};
use crate::{ocr, paths, project_rules, routes, screen, screen_watch, seams, secrets, settings, settings_tool, speech, tasks, tickets};
use crate::{diagrams, research, tracker, ui, usage, watch, web, widgets};

/// What the tools phase made; it is held by `run()` to its end, as the locals of `run()` were.
pub(super) struct Tools {
    pub(super) net: Arc<net::Net>,
    pub(super) task_store: Arc<tasks::TaskStore>,
    pub(super) settings_host: settings_tool::HostCell,
    pub(super) ui_hub: Arc<ui::UiHub>,
    pub(super) sessions_access: kagent_core::tools::sessions::SessionsAccess,
    pub(super) todo_access: kagent_core::todo::TodoAccess,
    pub(super) secret_requests: Arc<crate::secret_request::SecretRequests>,
    pub(super) plan_access: kagent_core::plan::PlanAccess,
    pub(super) ask_access: kagent_core::ask::AskAccess,
    pub(super) workflow_access: kagent_core::tools::workflow::WorkflowAccess,
    pub(super) search_access: kagent_core::tools::discover::SearchAccess,
    pub(super) browser: Arc<browser::Browser>,
    pub(super) settings_cell: Arc<std::sync::OnceLock<Arc<std::sync::RwLock<settings::Settings>>>>,
    pub(super) read_text_cell: ocr::tool::ReadTextCell,
    pub(super) web: Arc<web::Web>,
    pub(super) research_cell: research::ResearchCell,
    pub(super) calendar_cell: calendar::tools::CalendarCell,
    pub(super) local_models_cell: local_models::tool::LocalModelsCell,
    pub(super) time_cell: tracker::tool::TimeCell,
    pub(super) market_cell: markets::tool::MarketCell,
    pub(super) home: Arc<home::Home>,
    pub(super) kube: Arc<kube::Kube>,
    pub(super) seccheck: Arc<crate::seccheck::SecCheck>,
    pub(super) usage_cell: usage::tool::UsageCell,
    pub(super) tickets_cell: tickets::tool::TicketsCell,
    pub(super) screen_watch_cell: screen_watch::tool::WatchCell,
    pub(super) widgets: Arc<widgets::Widgets>,
    pub(super) diagrams: Arc<diagrams::Diagrams>,
    pub(super) media_cell: media::MediaCell,
    pub(super) memory: Arc<memory::MemoryHub>,
    pub(super) journal: Arc<kagent_core::journal::ChangeJournal>,
    pub(super) priv_client: Arc<kagent_core::tools::privop::PrivClient>,
    pub(super) services: Arc<kagent_core::tool::ToolServices>,
    pub(super) allow_store: Arc<allow_list::AllowStore>,
    pub(super) settings_arc: Arc<std::sync::RwLock<settings::Settings>>,
    pub(super) usage: Arc<usage::UsageHub>,
    pub(super) route_book: Arc<routes::RouteBook>,
    pub(super) speech: Arc<speech::Speech>,
    pub(super) media_svc: Arc<media::Media>,
    pub(super) tickets: Arc<tickets::Tickets>,
    pub(super) hooks: Arc<hooks::HookHub>,
    pub(super) mcp: Arc<mcp_client::Mcp>,
    pub(super) code_graph: Arc<code_graph::CodeGraph>,
}

/// What the agent phase takes by value (it moves them into the agent and the subagents).
pub(super) struct ToAgent {
    pub(super) registry: kagent_core::tool::ToolRegistry,
    pub(super) agent_access: kagent_core::tools::agents::AgentAccess,
    pub(super) tool_index: Vec<(String, &'static str)>,
    pub(super) engine: Arc<PermissionEngine>,
    pub(super) broker: Arc<PermissionBroker>,
    pub(super) store: SessionStore,
}

pub(super) async fn register(paths: &paths::Paths, stores: &Stores, mut settings: settings::Settings) -> anyhow::Result<(Tools, ToAgent)> {
    let Stores { token, providers, events, audit, content_rules, skills, alerts, .. } = stores;
    let mut registry = builtin_registry();
    registry.register(Arc::new(watch::ListAlerts::new(alerts.clone())));
    registry.register(Arc::new(watch::ack::AckAlerts::new(alerts.clone())));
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
    // The one tool of a conversation's goal (session-goal.md section 7): it can only end the goal.
    registry.register(Arc::new(kagent_core::goal::GoalEnd::new(todo_access.clone())));
    // The masked secret request (secret-request.md): the values live in the keyring only.
    let secret_requests = Arc::new(crate::secret_request::SecretRequests::new(Arc::new(crate::secret_request::Keyring), events.clone(), Some(audit.clone())));
    registry.register(Arc::new(crate::secret_request::tool::SecretRequestTool::new(secret_requests.clone(), SessionStore::new(paths.sessions())?)));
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
    // Deep research (research.md): the tool finds the jobs once the agent exists.
    let research_cell: research::ResearchCell = Default::default();
    registry.register(Arc::new(research::tool::ResearchTool::new(research_cell.clone())));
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
    // Kubernetes clusters (kubernetes.md): the tool reads `settings.kube` from the same cell and runs the owner's kubectl.
    let kube = kube::Kube::new(settings_cell.clone());
    registry.register(Arc::new(kube::tool::KubeTool::new(kube.clone())));
    // Security checks (security-checks.md): the module is made once the settings are shared, below.
    let seccheck_cell: crate::seccheck::tool::SecCell = Default::default();
    let local = {
        let providers = providers.clone();
        Arc::new(move |ctx: &kagent_core::tool::ToolContext| {
            let scope = ctx.content_rules().and_then(|r| r.scope_for_call(&ctx.session_id));
            crate::seccheck::tool::all_local(&providers, scope.as_ref())
        })
    };
    registry.register(Arc::new(crate::seccheck::tool::SecurityCheckTool::new(seccheck_cell.clone(), local).with_sessions(SessionStore::new(paths.sessions())?)));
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
    // Diagrams (diagrams.md): the checked data lives under <data>/diagrams.
    let diagrams = Arc::new(diagrams::Diagrams::new(paths.data.clone()));
    registry.register(Arc::new(diagrams::DiagramShow::new(diagrams.clone())));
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
    // A command that gets a stored secret (secret-request.md section 6): its card is its own, at the machine only.
    let secret_broker = crate::secret_request::run::BrokerCell::default();
    let _ = secret_broker.set(broker.clone());
    registry.register(Arc::new(crate::secret_request::run::SecretRun::new(secret_requests.clone(), SessionStore::new(paths.sessions())?, secret_broker)));
    let store = SessionStore::new(paths.sessions())?;

    engine.set_overrides(settings::parse_overrides(&settings.tool_overrides, &[]));
    let settings_arc = Arc::new(std::sync::RwLock::new(settings));
    let _ = settings_cell.set(settings_arc.clone());
    // The listed kubeconfig files are credentials from the first call on (kubernetes.md section 8).
    kube::after_settings(&settings_arc.read().unwrap());
    let seccheck = crate::seccheck::SecCheck::new(crate::seccheck::Deps {
        settings: settings_arc.clone(),
        settings_path: paths.settings(),
        data: paths.data.join(kagent_core::agent::hooks::protect::SECCHECK_FOLDER),
        home: std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default(),
        resolver: Arc::new(crate::web::guard::SystemResolver),
        fetcher: Arc::new(crate::seccheck::proof::PinnedFetcher::new()),
        clock: Arc::new(|| chrono::Utc::now().timestamp()),
        audit: audit.clone(),
        sandbox: Arc::new(kagent_core::sandbox::Cached::new()),
        site: Arc::new(crate::seccheck::site_fetch::Net::daemon()),
        ssh: crate::seccheck::server_ssh::Ssh::system(),
    })?;
    let _ = seccheck_cell.set(seccheck.clone());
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
    project_rules::install(providers, settings_arc.clone());
    // What a call may receive of a project at the doors of routes.md section 12.12: the ruled folders, the sessions' projects, and
    // the tools (time, list_changes, the file tools) reach the decision through the tool services.
    project_rules::install_content(content_rules, settings_arc.clone(), paths.config.clone(), paths.data.clone());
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
    // Token guard (token-guard.md section 3): no credential reaches the model, whatever a tool read it from. The Gateway key is
    // taken out by its shape first, because the daemon keeps no copy of it to compare with.
    let masked = secrets::redactor(token.clone(), providers.clone());
    let redactor: kagent_core::tool::Redactor = Arc::new(move |text: &str| masked(&crate::remote::key::redact(text)));
    kagent_core::tools::background::Background::shared().set_redactor(redactor.clone());
    *services.redact.write().unwrap() = Some(redactor);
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
    let tools = Tools {
        net,
        task_store,
        settings_host,
        ui_hub,
        sessions_access,
        todo_access,
        secret_requests,
        plan_access,
        ask_access,
        workflow_access,
        search_access,
        browser,
        settings_cell,
        read_text_cell,
        web,
        research_cell,
        calendar_cell,
        local_models_cell,
        time_cell,
        market_cell,
        home,
        kube,
        seccheck,
        usage_cell,
        tickets_cell,
        screen_watch_cell,
        widgets,
        diagrams,
        media_cell,
        memory,
        journal,
        priv_client,
        services,
        allow_store,
        settings_arc,
        usage,
        route_book,
        speech,
        media_svc,
        tickets,
        hooks,
        mcp,
        code_graph,
    };
    Ok((tools, ToAgent { registry, agent_access, tool_index, engine, broker, store }))
}
