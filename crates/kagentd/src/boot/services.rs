//! Start-up phase 5: the modules that run beside the agent (watchers, intrusion detection, the network, notices, the Telegram bot, the
//! calendar, local models, OCR, training, the screen watch, the time tracker, markets, pull request readiness). Moved from main.rs `run()`.

use std::sync::Arc;

use kagent_core::session::SessionStore;

use super::agent::Agents;
use super::stores::Stores;
use super::tools::Tools;
use crate::{bots, calendar, disk_cleanup_api, local_models, markets, notify, ocr, paths, readiness, screen, screen_watch, secrets};
use crate::{sentinel, tracker, training, triggers, watch};

/// What the services phase made; held by `run()` to its end.
pub(super) struct Started {
    pub(super) watch_cancel: tokio_util::sync::CancellationToken,
    pub(super) sentinel: Arc<sentinel::Sentinel>,
    pub(super) notifier: Arc<notify::Notifier>,
    pub(super) bots: Arc<bots::Bots>,
    pub(super) calendar: Arc<calendar::Calendar>,
    pub(super) local_models: Arc<local_models::LocalModels>,
    pub(super) ocr: Arc<ocr::Ocr>,
    pub(super) training: Arc<training::Training>,
    pub(super) hub_datasets: Arc<training::hub::HubDatasets>,
    pub(super) screen_watch: Arc<screen_watch::ScreenWatch>,
    pub(super) tracker: Arc<tracker::Tracker>,
    pub(super) markets: Arc<markets::Markets>,
    pub(super) readiness: Arc<readiness::Readiness>,
    pub(super) triggers: Arc<triggers::fire::Triggers>,
    pub(super) mail_watches: Arc<crate::mailwatch::service::MailWatches>,
}

pub(super) async fn start(paths: &paths::Paths, stores: &Stores, tools: &Tools, agents: &Agents) -> anyhow::Result<Started> {
    let Stores { providers, events, audit, alerts, .. } = stores;
    let Tools { net, task_store, workflow_access, read_text_cell, web, calendar_cell, local_models_cell, time_cell, market_cell, screen_watch_cell, priv_client, services, settings_arc, usage, speech, tickets, mcp, seccheck, route_book, memory, .. } = tools;
    let Agents { keeper, agent, coders, runs, .. } = agents;
    // Watchers: journal stream + periodic checks (S13).
    let watch_cancel = tokio_util::sync::CancellationToken::new();
    if settings_arc.read().unwrap().extra.get("watchers").and_then(|w| w.get("enabled")).and_then(serde_json::Value::as_bool) != Some(false) {
        // Attack signs on this PC (security-checks.md section 19.7): nothing is read until the owner switches it on.
        let this_pc = crate::seccheck::host_pass::ThisPc::new(seccheck.clone(), alerts.clone(), crate::seccheck::host_read::Root::system());
        watch::sources::start(alerts.clone(), watch_cancel.clone(), priv_client.status() == "installed", paths.data.clone(), this_pc);
    }

    // Attack signs of the owner's servers (security-checks.md section 19): nothing is read until the owner switches a server on.
    crate::seccheck::signs_run::start(crate::seccheck::signs_run::Signs::new(seccheck.clone(), alerts.clone()), watch_cancel.clone());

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
    let bots = bots::Bots::daemon(agent.clone(), alerts.clone(), providers.clone(), settings_arc.clone(), paths, events.clone(), bots::Deps { audit: Some(audit.clone()), redact: Some(bots_redact), tickets: tickets.clone(), runs: runs.clone(), speech: speech.clone() }).await;
    let calendar = calendar::Calendar::daemon(settings_arc.clone(), paths, events.clone(), web.clone(), notifier.clone(), bots.clone(), task_store.clone()).await;
    let _ = calendar_cell.set(calendar.clone());
    calendar::change::register_undo(&calendar, services);
    let local_models = local_models::LocalModels::new(providers.clone(), settings_arc.clone(), events.clone());
    local_models.restore();
    // A sleeping model still holds swap: it is unloaded (resources.md section 3a).
    crate::resources::sleeper::Sleeper::new(local_models.clone()).start();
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
        paths,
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
    // Event triggers (triggers.md): off until the owner makes one and switches it on; nothing is started here.
    let starter = Arc::new(triggers::start::EngineStarter(runs.clone()));
    let key = crate::runs::key::load_or_create(&paths.config.join("runs.secret")).inspect_err(|e| tracing::warn!("the key of the runs cannot be used, so no trigger fires: {e}")).ok();
    let triggers = Arc::new(triggers::fire::Triggers::new(&paths.config.join("triggers.json"), &paths.data.join("triggers"), starter, Arc::new(chrono::Local::now), Some(audit.clone()), triggers::seal::Seal::new(key.clone())));
    triggers.follow_runs(runs.engine.clone(), events.subscribe());
    triggers.follow_github(readiness.runner());
    let cards = crate::tasks::runner::AgentRunner { agent: agent.clone(), runs: Some(runs.engine.clone()), keeper: None, events: events.clone() };
    let cards = Arc::new(cards);
    triggers.follow_cards(cards.clone(), runs.engine.clone());
    // A graph flow with nobody there: a card below it is denied and its node held (flows.md section 2.7).
    crate::runs::flow_run::follow_cards(cards, runs.engine.clone());
    // The mailbox watches (mail-watch.md): off until the owner makes one, checks it and switches it on; with none on nothing connects.
    let mail_watches = {
        use crate::mailwatch::{claim::Receipts, log::Log, look::Shelf, reader, reader_live, reading::Reading, run::KeptPasswords, service::MailWatches, state::States, store::WatchStore, wire::Dial};
        let seal = triggers::seal::Seal::new(key);
        let data = paths.data.join("mail-watch");
        let now: Arc<dyn Fn() -> chrono::DateTime<chrono::Local> + Send + Sync> = Arc::new(chrono::Local::now);
        let redact: Arc<dyn Fn(&str) -> String + Send + Sync> = {
            let services = services.clone();
            Arc::new(move |text: &str| match services.redact.read().ok().and_then(|r| r.clone()) {
                Some(f) => f(text),
                None => text.to_string(),
            })
        };
        let brain = reader_live::LiveBrain {
            model: Arc::new(kagent_providers::ProvidersClient::new(providers.clone()).with_usage(usage.clone()).with_keep_alive(keeper.handle())),
            spend: Arc::new(crate::spend::Guard { settings: settings_arc.clone(), providers: providers.clone(), usage: usage.clone() }),
            routes: route_book.clone(),
            limit: reader_live::LIMIT,
        };
        let desk = reader_live::LiveDesk { agent: agent.clone(), deliver: notifier.clone(), redact, events: events.clone(), dir: data.join("sessions"), now: now.clone() };
        let hands = crate::mailwatch::reader_tools::Tools { tickets: tickets.clone(), tasks: task_store.clone(), memory: memory.clone(), calendar: calendar_cell.clone(), audit: Some(audit.clone()), now: now.clone() };
        let limit = std::time::Duration::from_secs(u64::from(settings_arc.read().unwrap().tasks_config().timeout_min) * 60);
        let reader = reader::ModelReader { brain: Arc::new(brain), desk: Arc::new(desk), mark: Arc::new(reader::random_mark), hands: Some(Arc::new(hands)), limit };
        let shelf = Shelf { receipts: Receipts::new(data.join("receipts"), seal.clone()), log: Log::new(data.join("decisions")), states: States::new(data.join("state")), now, reader: Arc::new(reader), reading: Reading::new(events.clone()) };
        Arc::new(MailWatches {
            store: WatchStore::load(paths.config.join("mail-watch.json"), seal),
            shelf: Arc::new(shelf),
            passwords: Arc::new(KeptPasswords { config: paths.config.clone(), files_only: false }),
            dial: Dial::default(),
            dir: data,
            events: events.clone(),
            audit: Some(audit.clone()),
            running: Default::default(),
        })
    };
    let watched = mail_watches.start();
    if watched > 0 {
        tracing::info!("{watched} mailboxes are watched");
    }
    Ok(Started { watch_cancel, sentinel, notifier, bots, calendar, local_models, ocr, training, hub_datasets, screen_watch, tracker, markets, readiness, triggers, mail_watches })
}
