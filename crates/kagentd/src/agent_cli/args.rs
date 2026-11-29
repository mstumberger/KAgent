//! The arguments of `kagent` (agent-integration.md section 7). By hand: a handful of commands, no new dependency.

use serde_json::{json, Value};

#[derive(Debug, PartialEq)]
pub enum Cmd {
    Help,
    Status,
    Diagnose { area: String },
    Tools,
    Call { tool: String, input: Value },
    Changes { limit: usize },
    Propose { calls: Vec<Value>, reason: String },
    Apply { id: String, wait: u64 },
    Undo { change: String, reason: String, wait: u64 },
}

#[derive(Debug, PartialEq)]
pub struct Parsed {
    pub cmd: Cmd,
    /// `--json`, or the output is not a terminal (decided by the caller).
    pub json: bool,
}

pub const DEFAULT_WAIT: u64 = 120;
pub const USAGE: &str = "usage: kagent [--json] <command>
  status                          what KAgent can do, and the permission mode
  diagnose [--area A]             cpu, memory, disk, services, network or all (read-only)
  tools                           the tools this token may use, and how
  call <tool> [--input '<json>']  run a READ-ONLY tool
  changes [--limit N]             the changes made through this token
  propose <tool> --input '<json>' --reason '<why>'     ask for a change (the owner decides in KAgent)
  propose --calls '[{\"tool\":..,\"input\":..}]' --reason '<why>'
  apply <proposal> [--wait 120]   the result, once the owner approved
  undo <change> [--reason '<why>'] [--wait 120]
exit codes: 0 ok, 1 the call failed, 2 usage, 3 unreachable or token refused, 4 denied by the owner, 5 refused, 6 timed out waiting for the owner, 7 needs approval
the token: KAGENT_AGENT_TOKEN, or the file KAGENT_AGENT_TOKEN_FILE (default ~/.config/kagent-agent/token, mode 600). Never an argument.";

fn json_value(text: &str, what: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("{what} is not JSON: {e}"))
}

/// The arguments after the program name.
pub fn parse(args: &[String]) -> Result<Parsed, String> {
    let (mut json_out, mut words, mut opts): (bool, Vec<String>, Vec<(String, String)>) = (false, vec![], vec![]);
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "-h" | "--help" | "help" => return Ok(Parsed { cmd: Cmd::Help, json: false }),
            // `--json` is the output switch; `--json '<input>'` (a JSON object after it) is the input of a call.
            "--json" => match args.get(i + 1).filter(|n| n.trim_start().starts_with('{') || n.trim_start().starts_with('[')) {
                Some(value) => {
                    opts.push(("input".into(), value.clone()));
                    i += 1;
                }
                None => json_out = true,
            },
            _ if a.starts_with("--") => {
                let name = a.trim_start_matches("--").to_string();
                let Some(value) = args.get(i + 1) else { return Err(format!("{a} needs a value")) };
                opts.push((name, value.clone()));
                i += 1;
            }
            _ => words.push(a.to_string()),
        }
        i += 1;
    }
    let opt = |name: &str| opts.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
    let known = ["input", "area", "limit", "reason", "wait", "calls"];
    if let Some((n, _)) = opts.iter().find(|(n, _)| !known.contains(&n.as_str())) {
        return Err(format!("unknown option --{n}"));
    }
    let wait = |default: u64| -> Result<u64, String> { opt("wait").map_or(Ok(default), |w| w.parse::<u64>().map_err(|_| "--wait is a number of seconds".to_string())).map(|w| w.min(900)) };
    let mut it = words.into_iter();
    let cmd = match it.next().as_deref() {
        Some("status") => Cmd::Status,
        Some("diagnose") => Cmd::Diagnose { area: opt("area").unwrap_or("all").to_string() },
        Some("tools") => Cmd::Tools,
        Some("call") => {
            let tool = it.next().ok_or("call needs a tool name")?;
            Cmd::Call { tool, input: opt("input").map_or(Ok(json!({})), |t| json_value(t, "--input"))? }
        }
        Some("changes") => Cmd::Changes { limit: opt("limit").map_or(Ok(20), |l| l.parse().map_err(|_| "--limit is a number".to_string()))? },
        Some("propose") => {
            let reason = opt("reason").ok_or("propose needs --reason '<why>' (your own words: the owner reads it, marked as yours)")?.to_string();
            let calls = match (it.next(), opt("calls")) {
                (Some(tool), None) => vec![json!({"tool": tool, "input": opt("input").map_or(Ok(json!({})), |t| json_value(t, "--input"))?})],
                (None, Some(list)) => match json_value(list, "--calls")? {
                    Value::Array(a) => a,
                    _ => return Err("--calls is a JSON array of {tool, input}".into()),
                },
                _ => return Err("propose needs a tool name (with --input) or --calls".into()),
            };
            Cmd::Propose { calls, reason }
        }
        Some("apply") => Cmd::Apply { id: it.next().ok_or("apply needs a proposal id")?, wait: wait(DEFAULT_WAIT)? },
        Some("undo") => Cmd::Undo { change: it.next().ok_or("undo needs a change id")?, reason: opt("reason").unwrap_or("undo my change").to_string(), wait: wait(DEFAULT_WAIT)? },
        Some(other) => return Err(format!("no command '{other}'")),
        None => return Ok(Parsed { cmd: Cmd::Help, json: false }),
    };
    if let Some(extra) = it.next() {
        return Err(format!("unexpected argument '{extra}'"));
    }
    Ok(Parsed { cmd, json: json_out })
}
