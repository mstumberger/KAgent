//! How the background tasks are stopped together: the kill switch, a Paired device that is out, and daemon exit (agents.md section 4): every task gets TERM, and KILL
//! when its process group is still there 2 s later.

use std::time::{Duration, Instant};

use crate::tools::exec::{group_alive, kill_group};

use super::{Background, Task, TaskStatus};
use crate::audit::remote;

impl Background {
    /// The kill switch: every running task. How many.
    pub fn stop_all(&self) -> usize {
        self.stop_those(|_| true)
    }

    /// The running tasks a Paired device started that `pick` names (remote.md section 10.2). How many.
    pub fn stop_started_by(&self, pick: remote::Pick<'_>) -> usize {
        self.stop_those(|t| pick(t.remote.as_ref()))
    }

    fn stop_those(&self, pick: impl Fn(&Task) -> bool) -> usize {
        let running: Vec<String> = self
            .0
            .tasks
            .lock()
            .unwrap()
            .values()
            .filter(|t| pick(t) && t.state.lock().unwrap().status == TaskStatus::Running)
            .map(|t| t.id.clone())
            .collect();
        running.iter().filter(|id| self.stop(id)).count()
    }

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
