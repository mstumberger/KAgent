//! The commands of `kagent`: one request each, and for `apply` and `undo` the wait for the owner.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::args::{Cmd, Parsed};
use super::client::{Client, Reply};
use super::{exit, render};

/// The longest one request of the command waits at the daemon for the owner's answer.
pub const SLICE: u64 = 25;

/// `apply` until the owner answered or `wait` seconds passed. `progress` is told how long it has waited, about every `slice` seconds.
/// The bool: whether it waited at all.
pub async fn apply_waiting(c: &Client, id: &str, wait: u64, slice: u64, mut progress: impl FnMut(u64)) -> (Reply, bool) {
    let start = Instant::now();
    loop {
        let left = wait.saturating_sub(start.elapsed().as_secs());
        let reply = c.post("/api/agent/apply", &json!({"proposalId": id, "waitSec": left.min(slice)})).await;
        let pending = reply.status == 200 && reply.body["data"]["status"] == "pending_approval";
        if !pending || start.elapsed() >= Duration::from_secs(wait) {
            return (reply, wait > 0);
        }
        progress(start.elapsed().as_secs());
    }
}

/// Run one command; the exit code and what goes to stdout. `progress` gets the lines for stderr.
pub async fn run(parsed: Parsed, c: &Client, as_json: bool, mut progress: impl FnMut(String)) -> (i32, String) {
    let mut waited = false;
    let reply = match parsed.cmd {
        Cmd::Help => return (exit::OK, super::args::USAGE.to_string()),
        Cmd::Status => c.get("/api/agent/status").await,
        Cmd::Diagnose { area } => c.get(&format!("/api/agent/diagnose?area={area}")).await,
        Cmd::Tools => c.get("/api/agent/tools").await,
        Cmd::Call { tool, input } => c.post("/api/agent/call", &json!({"tool": tool, "input": input})).await,
        Cmd::Changes { limit } => c.get(&format!("/api/agent/changes?limit={limit}")).await,
        Cmd::Propose { calls, reason } => c.post("/api/agent/propose", &json!({"reason": reason, "calls": calls})).await,
        Cmd::Apply { id, wait } => {
            let (r, w) = apply_waiting(c, &id, wait, SLICE, |s| progress(format!("waiting for the owner to approve in KAgent ({s}s)"))).await;
            waited = w;
            r
        }
        Cmd::Undo { change, reason, wait } => {
            let made = c.post("/api/agent/undo", &json!({"changeId": change, "reason": reason})).await;
            match made.body["data"]["proposalId"].as_str().map(str::to_string) {
                Some(id) if made.status == 200 => {
                    progress(format!("proposal {id}: the owner is asked in KAgent"));
                    let (r, w) = apply_waiting(c, &id, wait, SLICE, |s| progress(format!("waiting for the owner to approve in KAgent ({s}s)"))).await;
                    waited = w;
                    r
                }
                _ => made,
            }
        }
    };
    let code = exit::of_reply(reply.status, &reply.body, waited);
    let out = if as_json { reply.body.to_string() } else { render::text(&reply.body) };
    (code, out)
}

/// Whether the first answer of a command was a failure of the daemon's own shape (used by the MCP server).
pub fn is_error(reply: &Reply) -> bool {
    reply.status != 200 || reply.body["ok"] != Value::Bool(true)
}
