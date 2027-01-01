//! The requests in flight to KAgent's router and the restart that waits for them (local-models.md sections 13.4 and 13.5). A request
//! is in flight from before it is given the router's address until it ends: a conversation's (through the provider layer's `Hook`) and
//! the daemon's own (a Load, a measurement). A restart for changed presets waits until the last one ends, but not for ever: after
//! `Cfg::restart_bound` new requests wait at the gate (at most `Cfg::gate_wait`, then an error) while the ones in flight finish. A crash
//! restart or a stop ends a waiting restart.

use std::sync::{Arc, Weak};
use std::time::Instant;

use kagent_providers::router::{Access, InFlight};

use super::router::RState;
use super::{llama_args, presets, LocalModels};

/// A request to the router is in flight while this lives.
pub(crate) struct Flight(Weak<LocalModels>);

impl Drop for Flight {
    fn drop(&mut self) {
        let Some(lm) = self.0.upgrade() else { return };
        lm.touch_own_router();
        let due = {
            let mut st = lm.router.st.lock().unwrap();
            st.in_flight = st.in_flight.saturating_sub(1);
            st.in_flight == 0 && st.pending_restart
        };
        // The flag stays set until the restart has stopped the router: without a runtime the next request's gate picks it up.
        if let (true, Ok(rt)) = (due, tokio::runtime::Handle::try_current()) {
            rt.spawn(async move { lm.restart_if_due().await });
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

    async fn begin(&self) -> anyhow::Result<InFlight> {
        let lm = self.0.upgrade().ok_or_else(|| anyhow::anyhow!("the daemon is stopping"))?;
        Ok(InFlight(Box::new(lm.router_flight().await.map_err(anyhow::Error::msg)?)))
    }

    fn admits(&self, model: &str) -> anyhow::Result<()> {
        let lm = self.0.upgrade().ok_or_else(|| anyhow::anyhow!("the daemon is stopping"))?;
        lm.router_admits(model).map_err(anyhow::Error::msg)
    }
}

impl LocalModels {
    /// `model` is one of the presets the running router was started with, all of them files the models folder admitted
    /// (models-folder.md section 3); any other id (one the router found in a cache, a row typed by hand) is refused before it is sent.
    pub(crate) fn router_admits(&self, model: &str) -> Result<(), String> {
        if self.router.st.lock().unwrap().rows.iter().any(|r| r.id == model) {
            return Ok(());
        }
        Err(format!("{model} is not a model of KAgent's router: only files of the models folder are served (Settings -> Models -> Local models)"))
    }

    /// The pid of KAgent's router while it runs.
    pub(crate) fn router_pid(&self) -> Option<u32> {
        self.router.st.lock().unwrap().proc.as_ref().map(|p| p.pid)
    }

    /// Whether a request, a Load or a measurement of the router is under way.
    pub(crate) fn router_in_flight(&self) -> bool {
        self.router.st.lock().unwrap().in_flight > 0
    }

    pub(crate) fn measuring_now(&self) -> bool {
        !self.measuring.lock().unwrap().is_empty()
    }

    /// The models KAgent's router says it has in memory now (none when it does not run; asking it loads and wakes nothing).
    pub(crate) async fn router_held(&self) -> Vec<super::router_view::ModelState> {
        if self.router_access().is_none() {
            return Vec::new();
        }
        self.router_models().await.into_iter().filter(|m| matches!(m.status.as_str(), "loaded" | "loading" | "sleeping")).collect()
    }

    /// The models folder is not ready: KAgent's own router (its child, by its pid; never another llama-server, never the owner's
    /// service) stops and says why (models-folder.md section 2).
    pub(crate) async fn stop_for_folder(&self, why: &str) {
        if self.router.st.lock().unwrap().proc.is_some() {
            tracing::warn!("the llama.cpp router stops: {why}");
            self.stop_router().await;
        }
        let mut st = self.router.st.lock().unwrap();
        st.state = RState::Failed;
        st.error = Some(why.to_string());
    }

    /// A Load or a request used KAgent's router now (the sleeper counts its idle time from it, resources.md section 3a).
    fn touch_own_router(&self) {
        let (provider, model) = crate::resources::sleeper::OWN_USE;
        self.providers.in_flight.touch(provider, model);
    }

    /// A request begins: counted in flight at once, unless a waiting restart is past its bound; then it waits at the gate until the
    /// restart is done, at most `Cfg::gate_wait`.
    pub(crate) async fn router_flight(self: &Arc<Self>) -> Result<Flight, String> {
        let until = Instant::now() + self.router_cfg.gate_wait;
        loop {
            let woken = self.router.gate.notified();
            tokio::pin!(woken);
            woken.as_mut().enable();
            let idle = {
                let mut st = self.router.st.lock().unwrap();
                let overdue = st.pending_since.is_some_and(|t| t.elapsed() >= self.router_cfg.restart_bound);
                if !overdue {
                    st.in_flight += 1;
                    self.touch_own_router();
                    return Ok(Flight(Arc::downgrade(self)));
                }
                st.in_flight == 0
            };
            if idle {
                // Nothing in flight is left to end it: the restart is started from here.
                let me = self.clone();
                tokio::spawn(async move { me.restart_if_due().await });
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || tokio::time::timeout(left, woken).await.is_err() {
                return Err(format!("the local router is restarting for changed models and did not finish within {} s; try again", self.router_cfg.gate_wait.as_secs()));
            }
        }
    }

    /// Ask for a restart (the presets changed): now when nothing is in flight, else when the last request ends.
    pub(crate) async fn restart_router(self: &Arc<Self>) {
        self.router.st.lock().unwrap().mark_pending();
        self.restart_if_due().await;
    }

    /// The waiting restart, when it is still asked for, the router runs and nothing is in flight. A router that is not running is
    /// not started by it (a stop or a crash already ended it).
    pub(crate) async fn restart_if_due(self: &Arc<Self>) {
        let _one = self.router.starting.lock().await;
        {
            let mut st = self.router.st.lock().unwrap();
            if st.shut || !st.pending_restart || st.in_flight > 0 {
                return;
            }
            if st.state != RState::Running {
                st.clear_pending();
                drop(st);
                self.router.gate.notify_waiters();
                return;
            }
        }
        self.stop_router().await;
        if let Err(e) = self.start_router().await {
            tracing::warn!("the llama.cpp router did not start again: {e}");
        }
    }

    /// A file came or went, or the cards changed: when the router runs and its presets differ, it is restarted (`restart_router`).
    pub fn presets_changed(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            if me.router.st.lock().unwrap().state != RState::Running {
                return;
            }
            let Some(bin) = me.llama_binary() else { return };
            let have = llama_args::probe(&me.llama_help(&bin).await);
            let text = presets::write(&me.build_presets(&bin, &have).await.presets, &have).text;
            {
                let st = me.router.st.lock().unwrap();
                if text == st.presets_text || st.state != RState::Running {
                    return;
                }
            }
            me.restart_router().await;
        });
    }
}
