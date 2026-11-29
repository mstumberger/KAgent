//! The capture API of the browser extension (extension.md): pairing, the capture keys, the door that lets a key do three things
//! only, and (`act.rs` and its neighbours) what a capture becomes. `server.rs` mounts `routes()`; the owner's side is `http.rs`.

pub mod auth;
pub mod http;
pub mod keys;
pub mod rate;
pub mod routes;
pub mod settings;
pub mod world;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_walk;

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use kagent_core::protocol::AgentEvent;
use tokio::sync::broadcast;

pub use keys::Keys;
pub use world::World;

use crate::settings::Settings;

/// The extension this daemon expects by default: the id of the key in `extension/manifest.json` (extension.md section 8.1).
pub const EXTENSION_ID: &str = "fgpnachakbdlgiicefchelmchkodhplg";

pub struct Capture {
    pub keys: Keys,
    pub rate: rate::Rate,
    pub world: Arc<dyn World>,
    settings: Arc<RwLock<Settings>>,
    events: broadcast::Sender<AgentEvent>,
}

impl Capture {
    pub fn new(keys_path: impl Into<PathBuf>, settings: Arc<RwLock<Settings>>, events: broadcast::Sender<AgentEvent>, world: Arc<dyn World>) -> Arc<Self> {
        Arc::new(Self { keys: Keys::load(keys_path), rate: Default::default(), world, settings, events })
    }

    /// `settings.extension.enabled`.
    pub fn enabled(&self) -> bool {
        self.settings.read().unwrap().extension_config().enabled
    }

    pub fn changed(&self) {
        let _ = self.events.send(AgentEvent::ExtensionChanged);
    }
}
