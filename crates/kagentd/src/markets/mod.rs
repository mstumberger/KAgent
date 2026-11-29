//! Market watch (markets.md): a watcher over the owner's own watchlist. Off until the owner switches it on, on the screen. It places no orders,
//! holds no key that can trade and predicts nothing; every text it makes passes `guard::seal`.

#![allow(dead_code)]

pub mod alphavantage;
pub mod classify;
pub mod cluster;
pub mod enrich;
pub mod feed_parse;
pub mod feeds;
pub mod fetch;
pub mod kraken;
pub mod matching;
pub mod model;
pub mod pipeline;
pub mod poll;
pub mod prices;
pub mod run;
pub mod settings;
pub mod store;
pub mod store_prices;
pub mod tape;
pub mod thresholds;
pub mod types;
pub mod urgency;
pub mod view;
pub mod watchlist;
pub mod xml;

pub use settings::MarketsSection;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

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
    pub(crate) sources: Vec<Arc<dyn prices::PriceSource>>,
    pub(crate) ledgers: Mutex<HashMap<String, prices::Ledger>>,
    /// Per source: failures in a row, when to try again, what it said.
    pub(crate) source_state: Mutex<HashMap<String, poll::SourceState>>,
    /// The model that labels headlines (markets.md section 6); set once by the daemon.
    pub(crate) model: OnceLock<Arc<dyn classify::ModelPort>>,
}

impl Markets {
    pub fn new(settings: Arc<RwLock<Settings>>, store: Arc<Store>, config_dir: PathBuf, reader: fetch::Reader, clock: Arc<dyn Clock>, sources: Vec<Arc<dyn prices::PriceSource>>) -> Arc<Self> {
        Arc::new(Self { settings, store, config_dir, reader, clock, sources, ledgers: Mutex::new(HashMap::new()), source_state: Mutex::new(HashMap::new()), model: OnceLock::new() })
    }

    pub fn set_model(&self, model: Arc<dyn classify::ModelPort>) {
        let _ = self.model.set(model);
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

/// Where the stock source's data key lives (markets.md section 2).
pub const KEY_SLOT: crate::secrets::Slot = crate::secrets::MARKET_DATA;
