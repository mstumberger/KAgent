//! The capture API of the browser extension (extension.md): pairing, the capture keys, the door that lets a key do three things
//! only, and (`act.rs` and its neighbours) what a capture becomes. `server.rs` mounts `routes()`; the owner's side is `http.rs`.

pub mod act;
pub mod auth;
pub mod compose;
pub mod http;
pub mod input;
pub mod items;
pub mod keys;
pub mod rate;
pub mod routes;
pub mod settings;
pub mod world;

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_actions;
#[cfg(test)]
mod tests_firefox;
#[cfg(test)]
mod tests_held;
#[cfg(test)]
mod tests_turn;
#[cfg(test)]
mod tests_walk;

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use kagent_core::agent::Agent;
use kagent_core::protocol::AgentEvent;
use tokio::sync::broadcast;

pub use keys::Keys;
pub use world::World;

use crate::settings::Settings;

/// The extension this daemon expects by default: the id of the key in `extension/manifest.json` (extension.md section 8.1).
pub const EXTENSION_ID: &str = "fgpnachakbdlgiicefchelmchkodhplg";

/// What `Capture` needs of the daemon besides its own files.
pub struct Deps {
    pub settings: Arc<RwLock<Settings>>,
    pub events: broadcast::Sender<AgentEvent>,
    pub world: Arc<dyn World>,
    pub tickets: Arc<crate::tickets::Tickets>,
    pub memory: Arc<crate::memory::MemoryHub>,
    pub agent: Arc<Agent>,
}

pub struct Capture {
    pub keys: Keys,
    pub items: items::Items,
    pub rate: rate::Rate,
    pub world: Arc<dyn World>,
    pub tickets: Arc<crate::tickets::Tickets>,
    pub memory: Arc<crate::memory::MemoryHub>,
    pub agent: Arc<Agent>,
    settings: Arc<RwLock<Settings>>,
    events: broadcast::Sender<AgentEvent>,
}

impl Capture {
    /// `keys_path` is `<config>/capture-keys.json`, `items_path` `<data>/capture-items.json`.
    pub fn new(keys_path: impl Into<PathBuf>, items_path: impl Into<PathBuf>, d: Deps) -> Arc<Self> {
        Arc::new(Self {
            keys: Keys::load(keys_path),
            items: items::Items::load(items_path),
            rate: Default::default(),
            world: d.world,
            tickets: d.tickets,
            memory: d.memory,
            agent: d.agent,
            settings: d.settings,
            events: d.events,
        })
    }

    /// `settings.extension.enabled`.
    pub fn enabled(&self) -> bool {
        self.settings.read().unwrap().extension_config().enabled
    }

    pub fn changed(&self) {
        let _ = self.events.send(AgentEvent::ExtensionChanged);
    }
}
