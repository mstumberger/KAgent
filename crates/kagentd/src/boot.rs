//! The daemon's start (`kagentd serve`): the phases in their order (`logs`, `stores`, `tools`, `agent`, `services`), then the state, the
//! server and the stop. Moved from main.rs `run()`; the order is the start order of footprint.md and must not change.

mod agent;
mod logs;
mod services;
mod stores;
mod tools;

use std::sync::Arc;

use crate::remote::{self, Remote};
use crate::{appwin, audio, decider, footprint_growth, instance, krunner, listen_start, live, paths, power_loop, rounded, server, settings_apply, tasks, tray};
use crate::{AppState, VERSION};

pub(super) async fn run() -> anyhow::Result<()> {
    // Every phase takes what the earlier ones made; what a phase made lives in `run()` to its end (the log guard first, so it is dropped last).
    let logs::Logs { paths, guard: _log_guard } = logs::start()?;
    let (stores, settings, snapshot) = stores::open(&paths).await?;
    let (tools, to_agent) = tools::register(&paths, &stores, settings).await?;
    let agents = agent::start(&paths, &stores, &tools, to_agent, snapshot).await;
    let started = services::start(&paths, &stores, &tools, &agents).await?;
    let stores::Stores { token, providers, machine, events, audit, skill_sources, skills, alerts, .. } = stores;
    let tools::Tools { settings_cell: _settings_cell, usage_cell: _usage_cell, tickets_cell: _tickets_cell, media_cell: _media_cell, journal: _journal, net, task_store, settings_host, ui_hub, browser, web, home, widgets, diagrams, memory, services, allow_store, settings_arc, usage, route_book, speech, media_svc, tickets, hooks, mcp, code_graph, seccheck, secret_requests, .. } = tools;
    let agent::Agents { keeper, agent, project_registry, capture, agent_api, subagents, coders, runs, desk, outcomes, review, self_queue, levels, research, goals } = agents;
    let services::Started { watch_cancel, sentinel, notifier, bots, calendar, local_models, ocr, training, hub_datasets, screen_watch, tracker, markets, readiness, triggers, mail_watches } = started;
    let remote = Remote::open(&paths.config, settings_arc.clone(), audit.clone(), events.clone(), remote::Outside { unit: remote::unit::of_this_process(), notifier: Some(notifier.clone()) });
    remote.start();
    let decider = Arc::new(decider::Decider::new(providers.clone(), usage.clone()));
    markets.set_decision(Arc::new(crate::markets::decision::RealDecision { providers: providers.clone(), settings: settings_arc.clone(), decider: decider.clone() }));
    let state = Arc::new(AppState {
        remote,
        readiness,
        triggers,
        mail_watches,
        allow_list: allow_store,
        seccheck,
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
        decider,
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
        research,
        goals,
        secret_requests,
        subagents,
        coders,
        hooks,
        widgets,
        diagrams,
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
    remote::work::follow(&state).await;
    state.remote.follow_window(&state.windows);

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
