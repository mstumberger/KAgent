//! The messages the bot pinned (bots.md section 12): kept in `<config>/telegram-pins.json` (0600) beside the bot's other state, so a
//! restart of KAgent still knows which pin is its own and takes it away when the run is over or gone. Only a message in this list is
//! ever unpinned, by its id; a failed unpin is tried again, `MAX_TRIES` times in all, and then given up (and logged).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::bots::settings::write_private;

/// An unpin that fails is tried this many times in all.
pub const MAX_TRIES: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pin {
    pub run: String,
    pub chat: i64,
    pub message: i64,
    /// Unpins that failed so far.
    #[serde(default)]
    pub tries: u32,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Saved {
    pins: Vec<Pin>,
}

#[derive(Default)]
pub struct Pins {
    /// Empty: nothing is written (a bot made without a folder).
    path: PathBuf,
    saved: Saved,
}

impl Pins {
    pub fn load(config_dir: &Path) -> Self {
        let path = config_dir.join("telegram-pins.json");
        let saved = match std::fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw).unwrap_or_else(|e| {
                tracing::warn!("{}: not read, so no pin is known: {e}", path.display());
                Saved::default()
            }),
            Err(_) => Saved::default(),
        };
        Self { path, saved }
    }

    fn save(&self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        let bytes = serde_json::to_vec_pretty(&self.saved).unwrap_or_default();
        if let Err(e) = write_private(&self.path, bytes) {
            tracing::warn!("telegram: the pins could not be saved: {e:#}");
        }
    }

    /// The bot pinned `message` for `run`.
    pub fn add(&mut self, run: &str, chat: i64, message: i64) {
        if !self.saved.pins.iter().any(|p| p.chat == chat && p.message == message) {
            self.saved.pins.push(Pin { run: run.to_string(), chat, message, tries: 0 });
            self.save();
        }
    }

    pub fn of(&self, run: &str) -> Vec<Pin> {
        self.saved.pins.iter().filter(|p| p.run == run).cloned().collect()
    }

    pub fn all(&self) -> Vec<Pin> {
        self.saved.pins.clone()
    }

    /// The pin is gone from the chat (or is not ours to keep): forgotten.
    pub fn done(&mut self, pin: &Pin) {
        self.saved.pins.retain(|p| !(p.chat == pin.chat && p.message == pin.message));
        self.save();
    }

    /// The unpin failed: counted, and forgotten at the last try. `true` when it was given up.
    pub fn failed(&mut self, pin: &Pin) -> bool {
        let mut gave_up = false;
        for p in self.saved.pins.iter_mut().filter(|p| p.chat == pin.chat && p.message == pin.message) {
            p.tries += 1;
            gave_up = p.tries >= MAX_TRIES;
        }
        if gave_up {
            self.done(pin);
        } else {
            self.save();
        }
        gave_up
    }
}
