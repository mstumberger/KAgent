//! `kagent`: what an outside agent runs to ask KAgent (agent-integration.md section 7). A small client of `/api/agent/*` with an agent
//! token; it shares `agent_cli/` with `kagentd mcp`. It needs no new crate: a second binary of the `kagentd` package.

#[allow(dead_code)]
#[path = "../agent_cli/mod.rs"]
mod agent_cli;

use std::io::IsTerminal;

use agent_cli::{args, client::Client, exit, run, token};

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let parsed = match args::parse(&argv) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("kagent: {e}\n\n{}", args::USAGE);
            std::process::exit(exit::USAGE);
        }
    };
    let help = parsed.cmd == args::Cmd::Help;
    let as_json = parsed.json || !std::io::stdout().is_terminal();
    let token = match token::load() {
        Ok(t) => t,
        Err(_) if help => String::new(),
        Err(e) => {
            // No daemon is asked: the answer is made here, in the shape of the daemon's.
            let body = serde_json::json!({"apiVersion": 1, "ok": false, "error": {"code": "no_token", "message": e.to_string()}});
            if as_json {
                println!("{body}");
            } else {
                eprintln!("kagent: {e}");
            }
            std::process::exit(exit::UNREACHABLE);
        }
    };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let (code, out) = rt.block_on(run::run(parsed, &Client::new(token), as_json, |line| eprintln!("kagent: {line}")));
    println!("{out}");
    std::process::exit(code);
}
