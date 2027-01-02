//! kagentd: the daemon. `kagentd serve` (default) starts the API; the other
//! subcommands arrive with their stages (S6 audit, S8 sudoers, S12 mcp).

mod app_state;
mod agent_api;
mod audio;
mod backup;
mod boot;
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
mod triggers;
mod markets;
mod home;
mod kube;
mod seccheck;
mod tracker;
mod usage;
mod whats_new;
mod media;
mod speech;
mod decider;
mod diff;
mod gitref;
mod tickets;
mod review;
mod self_queue;
#[cfg(test)]
mod tool_catalog;
mod background_api;
mod compact_api;
mod side_api;
mod context_api;
mod context_off_api;
mod credentials_api;
mod rounded;
mod research;
mod root_api;
mod routes;
mod tasks;
mod task_api;
mod recording_api;
mod remote;
mod replay_cli;
#[cfg(test)]
mod replay_tests;
mod todo_api;
mod goal;
mod secret_request;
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
mod resources;
mod project_rules;
mod prompt;
mod seams;
mod secrets;
#[cfg(test)]
mod self_test;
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
mod workflow_api;
mod panels;
mod diagrams;
mod mailwatch;
mod ws;


pub use app_state::AppState;
use boot::run;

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
