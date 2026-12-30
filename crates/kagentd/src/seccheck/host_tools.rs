//! The defaults of known attack tools and what of them is on this PC (security-checks.md section 19.7 H5; security work). The values
//! are facts read in the tool's public source, never its code; every one is a default its user can change.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::host_judge::{attack_line, Find, COMM_SHOWN};
use super::host_read::{Process, Seen};
use super::signs_rules::{rule_of, HOST_ATTACK_TOOL, TOOL_LEAD};
use crate::net::guard::clean;

pub struct Tool {
    /// The table's name of it: in keys and evidence.
    pub name: &'static str,
    /// Its process name.
    pub process: &'static str,
    /// Both listen on loopback.
    pub ports: [u16; 2],
    /// Its variables' names begin so.
    pub prefix: &'static str,
    /// The folder beside the program, and what it holds: one file and two folders.
    pub data: &'static str,
    pub file: &'static str,
    pub folders: [&'static str; 2],
}

pub const TOOLS: [Tool; 1] = [Tool { name: "artex", process: "artex", ports: [8787, 8788], prefix: "ARTEX_", data: "data", file: "jwt.key", folders: ["traffic", "transcripts"] }];

/// Processes named in one find.
const CARRIERS_SHOWN: usize = 3;

/// Only whether they are there is looked at: none is opened.
fn holds_data(folder: &Path, tool: &Tool) -> bool {
    let data = folder.join(tool.data);
    let is = |name: &str| std::fs::symlink_metadata(data.join(name)).ok();
    is(tool.file).is_some_and(|m| m.is_file()) && tool.folders.iter().all(|f| is(f).is_some_and(|m| m.is_dir()))
}

/// The variable names with the tool's prefix.
fn variables(process: &Process, at: usize) -> usize {
    process.env.as_ref().and_then(|e| e.prefixed.get(at)).copied().unwrap_or(0)
}

/// The kinds of marker of one tool in this pass. The folder of a program is looked at only for a process that already carries its
/// name or its variables.
fn of(at: usize, tool: &Tool, seen: &Seen, ports: &BTreeSet<u16>, folder: &dyn Fn(u32) -> Option<PathBuf>) -> Option<Find> {
    let carriers: Vec<&Process> = seen.processes.iter().filter(|p| p.comm == tool.process || variables(p, at) > 0).collect();
    let listening = tool.ports.iter().all(|p| ports.contains(p));
    let count: usize = carriers.iter().map(|p| variables(p, at)).sum();
    let kinds: Vec<&str> = [
        (carriers.iter().any(|p| p.comm == tool.process), "process name"),
        (listening, "local listeners"),
        (count > 0, "variables"),
        (carriers.iter().any(|p| folder(p.pid).is_some_and(|f| holds_data(&f, tool))), "program folder"),
    ]
    .into_iter()
    .filter_map(|(there, kind)| there.then_some(kind))
    .collect();
    if kinds.is_empty() {
        return None;
    }
    let rule = rule_of(if kinds.len() >= rule_of(HOST_ATTACK_TOOL).threshold { HOST_ATTACK_TOOL } else { TOOL_LEAD });
    let mut evidence = vec![format!("tool: {}", tool.name), format!("kinds of sign: {}", kinds.join(", "))];
    evidence.extend(carriers.iter().take(CARRIERS_SHOWN).map(|p| format!("process: '{}', process id {}", clean::line(&p.comm, COMM_SHOWN), p.pid)));
    if carriers.len() > CARRIERS_SHOWN {
        evidence.push(format!("further processes: {}", carriers.len() - CARRIERS_SHOWN));
    }
    if listening {
        evidence.push(format!("ports on loopback: {}, {}", tool.ports[0], tool.ports[1]));
    }
    if count > 0 {
        evidence.push(format!("variables beginning {}: {count}", tool.prefix));
    }
    evidence.push(attack_line(rule.id));
    Some(Find { rule: rule.id, severity: rule.severity, what: tool.name.to_string(), state: kinds.join(","), evidence })
}

/// `host-attack-tool` or `tool-artex-marker`, one find per tool of the table.
pub fn tool_signs(seen: &Seen, ports: &BTreeSet<u16>, folder: &dyn Fn(u32) -> Option<PathBuf>) -> Vec<Find> {
    TOOLS.iter().enumerate().filter_map(|(at, tool)| of(at, tool, seen, ports, folder)).collect()
}
