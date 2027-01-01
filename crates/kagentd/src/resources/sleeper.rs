//! A sleeping model still holds gigabytes of swap, so the daemon unloads it (resources.md section 3a): on KAgent's own router, and on
//! the owner's loopback router when KAgent used that model since the daemon started. The status is read with `GET /models` only, once
//! `idleMinutes` have passed since KAgent's last request to that router and then every five minutes while a used model is still in
//! memory. With nothing tracked there is no timer. It follows `footprint.unloadIdle`.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kagent_providers::config::Machine as OwnMachine;
use kagent_providers::in_flight::Key;

use super::{read, router};
use crate::local_models::LocalModels;

/// The use KAgent's own router records for a Load or a measurement, which name no provider (`router_flight.rs`).
pub const OWN_USE: (&str, &str) = ("", "");
const AGAIN: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Server {
    Own,
    Owner { root: String, key: String },
}

#[derive(Default)]
struct Group {
    uses: Vec<(Key, Instant)>,
    /// A request of KAgent to this server is in flight.
    busy: bool,
}

pub struct Sleeper {
    lm: Arc<LocalModels>,
    /// The next look at a server after one that left a model in memory.
    again: Mutex<HashMap<Server, Instant>>,
}

impl Sleeper {
    pub fn new(lm: Arc<LocalModels>) -> Arc<Self> {
        Arc::new(Self { lm, again: Mutex::default() })
    }

    /// The servers KAgent used. A use that is of neither kind (a cloud provider, one switched off or removed) is forgotten.
    fn servers(&self) -> BTreeMap<Server, Group> {
        let counts = &self.lm.providers.in_flight;
        let file = self.lm.providers.providers();
        let mut out: BTreeMap<Server, Group> = BTreeMap::new();
        for (key, at) in counts.used() {
            let (provider, model) = (&key.0, &key.1);
            let entry = file.providers.get(provider.split('#').next().unwrap_or(provider));
            let server = if (provider.as_str(), model.as_str()) == OWN_USE || entry.is_some_and(|p| p.machine == Some(OwnMachine::Kagent)) {
                Some(Server::Own)
            } else {
                entry.and_then(read::owner_address).map(|(root, key)| Server::Owner { root, key })
            };
            let Some(server) = server else {
                counts.forget(&key, at);
                continue;
            };
            let group = out.entry(server).or_default();
            group.busy |= counts.of(provider, model) > 0;
            group.uses.push((key, at));
        }
        out
    }

    fn idle(&self) -> Duration {
        Duration::from_secs(u64::from(self.lm.settings.read().unwrap().models_config().idle_minutes) * 60)
    }

    fn due(&self, server: &Server, group: &Group) -> Instant {
        let last = group.uses.iter().map(|(_, at)| *at).max().unwrap_or_else(Instant::now);
        let idle = last + self.idle();
        self.again.lock().unwrap().get(server).map_or(idle, |a| idle.max(*a))
    }

    /// When the next look is; `None` when nothing is tracked.
    pub fn next(&self) -> Option<Instant> {
        self.servers().iter().map(|(s, g)| self.due(s, g)).min()
    }

    /// Look at every server that is due at `now` and unload what sleeps there. Returns what was unloaded.
    pub async fn run_due(&self, now: Instant) -> Vec<String> {
        let unload_on = self.lm.settings.read().unwrap().footprint_config().unload_idle;
        let mut gone = Vec::new();
        for (server, group) in self.servers() {
            if self.due(&server, &group) > now {
                continue;
            }
            let remains = unload_on && self.look(&server, &group, &mut gone).await;
            if remains {
                self.again.lock().unwrap().insert(server, now + AGAIN);
            } else {
                self.again.lock().unwrap().remove(&server);
                for (key, at) in &group.uses {
                    self.lm.providers.in_flight.forget(key, *at);
                }
            }
        }
        gone
    }

    /// `(id, status)` of what the server holds in memory.
    async fn held(&self, server: &Server) -> Vec<(String, String)> {
        match server {
            Server::Own => self.lm.router_held().await.into_iter().map(|m| (m.id, m.status)).collect(),
            Server::Owner { root, key } => router::held_models(root, key).await,
        }
    }

    fn in_flight(&self, server: &Server, group: &Group) -> bool {
        let counts = &self.lm.providers.in_flight;
        (*server == Server::Own && self.lm.router_in_flight()) || group.busy || group.uses.iter().any(|((p, m), _)| counts.of(p, m) > 0)
    }

    /// Whether a model KAgent used is still in memory afterwards.
    async fn look(&self, server: &Server, group: &Group, gone: &mut Vec<String>) -> bool {
        if self.in_flight(server, group) {
            return true;
        }
        let ours = |id: &str| *server == Server::Own || group.uses.iter().any(|((_, m), _)| m == id);
        let mut remains = false;
        for (id, status) in self.held(server).await.into_iter().filter(|(id, _)| ours(id)) {
            if status != "sleeping" {
                remains = true;
                continue;
            }
            // One thing frees at a time, and the status is read again right before the unload.
            let Ok(_one) = self.lm.freeing.try_lock() else { return true };
            if !self.held(server).await.iter().any(|(i, s)| *i == id && s == "sleeping") || self.in_flight(server, group) {
                remains = true;
                continue;
            }
            let outcome = match server {
                Server::Own => self.lm.router_unload(&id).await.map_err(|e| format!("{e:?}")),
                Server::Owner { root, key } => router::unload(root, key, &id).await,
            };
            match outcome {
                Ok(()) => {
                    tracing::info!("unloaded the sleeping model {id}: its process still held memory and swap");
                    gone.push(id);
                }
                Err(e) => {
                    tracing::warn!("could not unload the sleeping model {id}: {e}");
                    remains = true;
                }
            }
        }
        remains
    }

    /// The loop: sleeps until the next look; with nothing tracked it waits for a request.
    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            let counts = me.lm.providers.in_flight.clone();
            loop {
                let now = Instant::now();
                match me.next() {
                    Some(at) if at <= now => {
                        me.run_due(now).await;
                    }
                    Some(at) => {
                        tokio::select! { _ = tokio::time::sleep_until(at.into()) => {}, _ = counts.changed() => {} }
                    }
                    None => counts.changed().await,
                }
            }
        });
    }
}
