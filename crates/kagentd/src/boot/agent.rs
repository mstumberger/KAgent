//! Start-up phase 4: the agent and what is attached to it (turn config, keeper, chat client, capture, agent routes, subagents,
//! coders, workflow runs, the desk, outcomes, review, the self queue, compaction, voice levels). Moved from main.rs `run()`.

use std::sync::Arc;

use kagent_core::agent::{Agent, AgentDeps, TurnContext};

use super::stores::Stores;
use super::tools::{ToAgent, Tools};
use crate::{agent_api, capture, coders, home, image_readers, kube, local_models, machine, media, memory, paths, project_rules, projects};
use crate::{research, review, runs, self_queue, settings, spend, subagents, tickets, turn_config, voice_levels, VERSION};

/// What the agent phase made; held by `run()` to its end.
pub(super) struct Agents {
    pub(super) keeper: Arc<local_models::keeper::Keeper>,
    pub(super) agent: Arc<Agent>,
    pub(super) project_registry: Arc<projects::Registry>,
    pub(super) capture: Arc<capture::Capture>,
    pub(super) agent_api: Arc<agent_api::AgentApi>,
    pub(super) subagents: Arc<subagents::Subagents>,
    pub(super) coders: Arc<coders::Coders>,
    pub(super) runs: Arc<runs::Runs>,
    pub(super) desk: Arc<tickets::desk::Desk>,
    pub(super) outcomes: Arc<tickets::outcome::Outcomes>,
    pub(super) review: Arc<review::Review>,
    pub(super) self_queue: Arc<self_queue::SelfQueue>,
    pub(super) levels: Arc<voice_levels::LevelHub>,
    pub(super) research: Arc<research::Research>,
    pub(super) goals: Arc<crate::goal::Goals>,
}

pub(super) async fn start(paths: &paths::Paths, stores: &Stores, tools: &Tools, to_agent: ToAgent, snapshot: Arc<machine::MachineSnapshot>) -> Agents {
    let Stores { providers, events, audit, content_rules, skills, .. } = stores;
    let Tools { sessions_access, todo_access, plan_access, ask_access, workflow_access, search_access, home, kube, seccheck, memory, services, settings_arc, usage, route_book, web, research_cell, media_svc, tickets, hooks, mcp, code_graph, .. } = tools;
    let ToAgent { registry, agent_access, tool_index, engine, broker, store } = to_agent;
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
    let audit_client = chat_client.clone();
    let agent = Agent::new(AgentDeps {
        services: Some(services.clone()),
        hooks: Some(hooks.clone()),
        audit: Some(audit.clone()),
        model: chat_client.clone(),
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
    // Again now that the tools have names: an override under a misspelt name restricts the tool it was meant for (config.md section 2.1).
    agent.permissions().set_overrides(settings::parse_overrides(&settings_arc.read().unwrap().tool_overrides, &crate::app_state::tool_names(&agent)));
    // Off, the tool of Home Assistant is neither offered nor run (home-assistant.md section 1): read at every check.
    home::gate(&agent, home.clone());
    // The same for the clusters: off, or none listed (kubernetes.md section 1).
    kube::gate(&agent, kube.clone());
    // security-checks.md section 2: off, the tool is not offered and a call is refused.
    let gated = seccheck.clone();
    agent.set_group_gate(crate::seccheck::tool::GROUP, Arc::new(move || gated.config().enabled));
    // The model a deep audit may ask (section 21), with the spend guard it is held against.
    let guard = Arc::new(spend::Guard { settings: settings_arc.clone(), providers: providers.clone(), usage: usage.clone() });
    seccheck.set_brain(crate::seccheck::deep_model::Brain { client: audit_client, providers: providers.clone(), spend: guard.clone(), limits: Default::default() });
    agent.set_routes(route_book.clone());
    agent.set_project_rules(Arc::new(project_rules::Policy { settings: settings_arc.clone(), providers: providers.clone() }));
    // The spend guard (spend.md): prices, caps and what was spent, all the daemon's own.
    agent.set_spend(guard.clone());
    // Deep research (research.md): the jobs in <data>/deep-research, on the same chat client, web and spend guard.
    let research = {
        let services = services.clone();
        research::Research::new(research::Deps {
            agent: agent.clone(),
            web: web.clone(),
            providers: providers.clone(),
            settings: settings_arc.clone(),
            model: chat_client,
            spend: guard,
            redact: Arc::new(move |text: &str| match services.redact.read().ok().and_then(|r| r.clone()) {
                Some(f) => f(text),
                None => text.to_string(),
            }),
            events: events.clone(),
            root: paths.data.join(research::FOLDER),
        })
    };
    let _ = research_cell.set(research.clone());
    research.recover();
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
    projects::adopt_existing(&project_registry, &agent, tickets).await;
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
    // The skills a flow's nodes may name (flows.md section 3.6).
    runs.set_skills(skills.clone());
    // Pushing is the owner's switch, off by default (workflows.md section 30.3).
    runs.set_push(settings_arc.read().unwrap().workflows_config().push);
    runs.set_backtest_min_free_gb(settings_arc.read().unwrap().workflows_config().backtest.min_free_gb);
    // A run's tasks are tickets (workflows.md section 7).
    tickets.attach_workers(Arc::new(tickets::signals::worker_scope::OfRuns { engine: runs.engine.clone(), agent: Arc::downgrade(&agent) }));
    runs::tickets::TicketSync::new(tickets.clone(), runs.engine.clone()).spawn(events.subscribe());
    // The desk (factory.md section 5): after the coders' recovery, so a plan run a daemon before this one left is seen as gone.
    let desk = tickets::desk::Desk::new(tickets.clone(), agent.clone(), settings_arc.clone(), paths.data.join("desk"));
    desk.attach_engine(runs.engine.clone());
    // A build that ended frees its ticket (factory.md section 5.4): once now, then as the runs change.
    desk.follow_builds(events.subscribe());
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
    // The queue of tickets the owner moved to todo (factory.md section 12): sealed with the key of the runs; without the key nothing starts.
    match runs::key::load_or_create(&paths.config.join("runs.secret")) {
        Ok(key) => desk.open_queue(key),
        Err(e) => tracing::warn!("the queue of plans is not running, so a move to todo starts nothing: {e}"),
    }
    // The goals of conversations (session-goal.md): the driver, paused by the same kill switch.
    let goals = crate::goal::Goals::new(agent.clone(), events.clone(), Some(audit.clone()));
    let (halted, researching, driven) = (Arc::downgrade(&desk), Arc::downgrade(&research), Arc::downgrade(&goals));
    agent.set_on_stop_all(Arc::new(move || {
        if let Some(goals) = driven.upgrade() {
            goals.stop_all();
        }
        if let Some(research) = researching.upgrade() {
            research.stop_all();
        }
        if let Some(desk) = halted.upgrade() {
            desk.pause_queue(tickets::desk::doors::STOPPED);
        }
    }));
    desk.run_queue();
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
    // What code read from a subagent's answer (agents.md section 12).
    agent.set_answers_dir(paths.data.join("answers"));
    // "Record for tests" (agent-loop.md G.2): where the recordings of the conversations that switched it on are written.
    agent.set_recorder(Arc::new(kagent_core::recording::Recorder::new(paths.data.join("recordings"))));
    // Which tools a chat model is shown (agent-loop.md section D).
    {
        // The declare mode and the words after silent rounds (agent-loop.md I.1), read from the settings before each request.
        settings::read_by(&agent, settings_arc);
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
    Agents { keeper, agent, project_registry, capture, agent_api, subagents, coders, runs, desk, outcomes, review, self_queue, levels, research, goals }
}
