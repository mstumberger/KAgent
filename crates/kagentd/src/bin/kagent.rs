//! `kagent`: what an outside agent runs to ask KAgent (agent-integration.md section 7). A small client of `/api/agent/*` with an agent
//! token; it shares `agent_cli/` with `kagentd mcp`. It needs no new crate: a second binary of the `kagentd` package.

#[allow(dead_code)]
#[path = "../agent_cli/mod.rs"]
mod agent_cli;

use std::io::IsTerminal;

use agent_cli::{args, client::Client, exit, run, token};

/// `kagent mcp ...`: the owner's commands. They take the owner's token and refuse an agent's (agent-integration.md section 7.1).
fn mcp_main(argv: &[String]) -> ! {
    use agent_cli::{mcp_args, mcp_run, owner_token};
    let cmd = match mcp_args::parse(argv) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("kagent mcp: {e}\n\n{}", mcp_args::USAGE);
            std::process::exit(exit::USAGE);
        }
    };
    if cmd == mcp_args::McpCmd::Help {
        println!("{}", mcp_args::USAGE);
        std::process::exit(exit::OK);
    }
    let token = match owner_token::load() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("kagent mcp: {e}");
            std::process::exit(exit::FAILED);
        }
    };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let (code, out) = rt.block_on(mcp_run::run(cmd, &Client::new(token), &mcp_run::Ctx::process(), |line| eprintln!("kagent mcp: {line}")));
    if !out.is_empty() {
        println!("{out}");
    }
    std::process::exit(code);
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.len() == 1 && (argv[0] == "--version" || argv[0] == "-V") {
        println!("kagent {} commit {} {}", env!("CARGO_PKG_VERSION"), env!("KAGENT_COMMIT"), env!("KAGENT_TREE"));
        return;
    }
    if argv.first().is_some_and(|a| a == "mcp") {
        mcp_main(&argv[1..]);
    }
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
