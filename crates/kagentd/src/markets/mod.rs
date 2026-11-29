//! Market watch (markets.md): a watcher over the owner's own watchlist. Off until the owner switches it on, on the screen. It places no orders,
//! holds no key that can trade and predicts nothing; every text it makes passes `guard::seal`.

#![allow(dead_code)]

pub mod cluster;
pub mod feed_parse;
pub mod feeds;
pub mod fetch;
pub mod matching;
pub mod pipeline;
pub mod run;
pub mod settings;
pub mod store;
pub mod types;
pub mod urgency;
pub mod watchlist;
pub mod xml;

pub use settings::MarketsSection;

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use crate::settings::Settings;
use store::Store;

/// The clock of the module (unix seconds): the tests drive it.
pub trait Clock: Send + Sync {
    fn now(&self) -> i64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        chrono::Utc::now().timestamp()
    }
}

/// Market watch of this daemon: one per process.
pub struct Markets {
    pub(crate) settings: Arc<RwLock<Settings>>,
    pub(crate) store: Arc<Store>,
    pub(crate) config_dir: PathBuf,
    pub(crate) reader: fetch::Reader,
    pub(crate) clock: Arc<dyn Clock>,
}

impl Markets {
    pub fn new(settings: Arc<RwLock<Settings>>, store: Arc<Store>, config_dir: PathBuf, reader: fetch::Reader, clock: Arc<dyn Clock>) -> Arc<Self> {
        Arc::new(Self { settings, store, config_dir, reader, clock })
    }

    pub fn config(&self) -> MarketsSection {
        self.settings.read().unwrap().markets_config()
    }

    pub fn watchlist(&self) -> watchlist::Watchlist {
        watchlist::load(&self.config_dir)
    }
}

#[cfg(test)]
mod tests;
