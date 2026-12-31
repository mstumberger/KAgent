//! The work a Paired device started, found and stopped when the device is out (remote.md section 10.2). SECURITY: every kind of work is
//! started in the scope of its device, asks for the stay of the device under the lock (or after the entry) the search here goes by, and is
//! refused when that is over. The stay ended before this runs, so nothing of the device begins behind it.

use std::sync::{Arc, Weak};

use futures::future::BoxFuture;

use super::revoke::{Stopped, Whose, Work};
use crate::AppState;

/// The daemon, asked by `Remote`, which it holds itself.
pub struct Daemon(Weak<AppState>);

/// From now on a revoke stops the work of this daemon. A workflow run read back from the disk goes on only for a device that is still Paired:
/// one that was revoked while the daemon was down, or just before it ended, has its runs stopped here.
pub async fn follow(st: &Arc<AppState>) {
    st.remote.answers_cards_of(st.agent.broker().clone());
    st.remote.works_through(Arc::new(Daemon(Arc::downgrade(st))));
    let stopped = st.runs.engine.adopt(|device| st.remote.stay_of(device)).await;
    st.desk.adopt(|device| st.remote.stay_of(device));
    if stopped > 0 {
        tracing::info!("{stopped} workflow run(s) of phones that are not paired any more stopped");
    }
}

impl Work for Daemon {
    fn stop<'a>(&'a self, whose: &'a Whose) -> BoxFuture<'a, Stopped> {
        Box::pin(async move {
            let Some(st) = self.0.upgrade() else { return Stopped::default() };
            st.socket_tickets.forget(whose);
            let pick = |by: Option<&_>| whose.is(by);
            st.agent.permissions().forget_session_rules_of(pick);
            // Before the runs: a plan of the desk's queue that is stopped below is not tried again.
            st.desk.withdraw_started_by(&pick);
            // Runs before turns: a run stops its workers itself, so their turns are not counted again.
            let mut runs = st.runs.engine.stop_started_by(&pick).await + st.training.stop_started_by(&pick) + st.screen_watch.stop_started_by(&pick) + st.seccheck.stop_started_by(&pick);
            // Named before the turns stop: a task's run ends by itself when its turn does.
            let tasks = st.tasks.runs_started_by(&pick);
            let work = st.agent.stop_started_by(&pick).await;
            tasks.iter().for_each(tokio_util::sync::CancellationToken::cancel);
            runs += tasks.len() + work.runs;
            Stopped { turns: work.turns, runs }
        })
    }
}
