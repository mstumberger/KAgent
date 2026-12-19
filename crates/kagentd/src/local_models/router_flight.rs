//! The requests in flight to KAgent's router (local-models.md sections 13.4 and 13.5): a conversation's (through the provider layer's
//! `Hook`) and the daemon's own (a Load, a measurement). A restart for changed presets waits until the last one ends.

use std::sync::{Arc, Weak};

use kagent_providers::router::{Access, InFlight};

use super::LocalModels;

/// A request to the router is in flight while this lives.
pub(crate) struct Flight(Weak<LocalModels>);

impl Drop for Flight {
    fn drop(&mut self) {
        let Some(lm) = self.0.upgrade() else { return };
        let restart = {
            let mut st = lm.router.st.lock().unwrap();
            st.in_flight = st.in_flight.saturating_sub(1);
            let due = st.in_flight == 0 && st.pending_restart;
            if due {
                st.pending_restart = false;
            }
            due
        };
        if let (true, Ok(rt)) = (restart, tokio::runtime::Handle::try_current()) {
            rt.spawn(async move { lm.restart_router().await });
        }
    }
}

/// The provider layer's way to KAgent's router (`kagent_providers::router::LocalRouter`), set on the store at startup.
pub struct Hook(pub Weak<LocalModels>);

#[async_trait::async_trait]
impl kagent_providers::router::LocalRouter for Hook {
    async fn ensure(&self) -> anyhow::Result<Access> {
        let lm = self.0.upgrade().ok_or_else(|| anyhow::anyhow!("the daemon is stopping"))?;
        lm.ensure_router().await.map_err(anyhow::Error::msg)
    }

    fn begin(&self) -> InFlight {
        InFlight(Box::new(LocalModels::flight_of(&self.0)))
    }
}

impl LocalModels {
    fn flight_of(me: &Weak<LocalModels>) -> Flight {
        if let Some(lm) = me.upgrade() {
            lm.router.st.lock().unwrap().in_flight += 1;
        }
        Flight(me.clone())
    }

    /// A request of the daemon's own to the router (a Load, a measurement): in flight like a conversation's, so no restart cuts it.
    pub(crate) fn router_flight(self: &Arc<Self>) -> Flight {
        Self::flight_of(&Arc::downgrade(self))
    }
}
