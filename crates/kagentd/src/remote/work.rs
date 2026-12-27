//! The work a Paired device started, found and stopped when the device is out (remote.md section 10.2).

use std::sync::{Arc, Weak};

use futures::future::BoxFuture;

use super::revoke::{Stopped, Whose, Work};
use crate::AppState;

/// The daemon, asked by `Remote`, which it holds itself.
pub struct Daemon(Weak<AppState>);

/// From now on a revoke stops the work of this daemon.
pub fn follow(st: &Arc<AppState>) {
    st.remote.works_through(Arc::new(Daemon(Arc::downgrade(st))));
}

impl Work for Daemon {
    fn stop<'a>(&'a self, whose: &'a Whose) -> BoxFuture<'a, Stopped> {
        Box::pin(async move {
            let Some(st) = self.0.upgrade() else { return Stopped::default() };
            st.socket_tickets.forget(whose);
            Stopped::default()
        })
    }
}
