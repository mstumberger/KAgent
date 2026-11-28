//! Daemon exit for the background tasks (agents.md section 4): every task gets TERM, and KILL
//! when its process group is still there 2 s later.

use std::time::{Duration, Instant};

use crate::tools::exec::{group_alive, kill_group};

use super::Background;

impl Background {
    /// Daemon exit (agents.md section 4): every task gets TERM, and KILL if its process
    /// group is still there 2 s later. `stop_all` leaves that second signal to a thread
    /// that dies with the daemon, so here it is sent before the daemon goes. Returns at
    /// once when nothing runs.
    pub async fn shutdown(&self) {
        let groups: Vec<u32> = self.0.tasks.lock().unwrap().values().filter_map(|t| t.state.lock().unwrap().pid).collect();
        self.stop_all();
        let end = Instant::now() + Duration::from_secs(2);
        let mut left = groups;
        while !left.is_empty() && Instant::now() < end {
            left.retain(|pid| group_alive(*pid));
            if !left.is_empty() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        for pid in left {
            kill_group(pid, "KILL");
        }
    }
}
