//! Daemon start (coders.md section 2): a run record still in `<data>/coders/` belongs to a daemon that is gone. Its group is
//! killed when a member still lives and is still that tool; the child session gets a last line, the parent a stored message
//! (no turn) that says the run was interrupted. A run never goes on unseen.

use std::time::Duration;

use kagent_core::protocol::{Message, Via};

use super::runner::Record;
use super::Coders;

const INTERRUPTED: &str = "(interrupted: KAgent was stopped while this run went on)";
/// A run that had ended when KAgent stopped during its end commit or review: it was not interrupted.
const ENDED: &str = "(ended while KAgent was stopping)";

impl Coders {
    /// Read the records and settle each. How many runs were found.
    pub async fn recover(&self) -> usize {
        // Research runs of a daemon that is gone: their token files and folders (their tokens died with it).
        let left = super::research::recover(self);
        if left > 0 {
            tracing::info!("removed {left} leftovers of research runs");
        }
        let Some(agent) = self.agent() else { return 0 };
        let Ok(entries) = std::fs::read_dir(self.data.join("coders")) else { return 0 };
        let timeout = u64::from(self.settings().timeout_min) * 60;
        let mut n = 0;
        for path in entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")) {
            let Some(record) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Record>(&t).ok()) else {
                let _ = std::fs::remove_file(&path);
                continue;
            };
            n += 1;
            if let Some(pid) = record.pid.filter(|pid| is_that_tool(*pid, &record.command)) {
                if kagent_core::tools::exec::group_alive(pid) {
                    super::runner::kill(pid).await;
                }
            }
            let seconds = (chrono::Utc::now() - record.started_at).num_seconds().max(0).min(timeout as i64);
            let said = if record.ended { ENDED } else { INTERRUPTED };
            let _ = agent.append_external(&record.id, vec![Message::assistant(said, vec![])]).await;
            let head = if record.ended { format!("[Agent \"{}\" ended while KAgent was stopping]", record.title) } else { format!("[Agent \"{}\" failed in {seconds} s]", record.title) };
            let mut text = format!("{head}\nagent {}, profile {}\n[{}]", record.id, record.profile, said.trim_matches(['(', ')']));
            // A run in its own worktree: KAgent's commit and the review, so the parent knows where the work is (coders.md section 8.5).
            if let Some(lines) = super::review::after_restart(&agent, &record.id).await {
                text = format!("{text}\n{lines}");
            }
            let _ = agent.append_external(&record.parent, vec![Message::user(text).with_via(Via::Agent)]).await;
            let _ = std::fs::remove_file(&path);
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        n
    }
}

/// Whether process `pid` still runs the tool the record names (a pid is reused).
fn is_that_tool(pid: u32, command: &str) -> bool {
    !command.is_empty() && std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|raw| String::from_utf8_lossy(&raw).contains(command))
}
