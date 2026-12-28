//! Market watch (markets.md): a watcher over the owner's own watchlist. Off until the owner switches it on, on the screen. It places no orders,
//! holds no key that can trade and predicts nothing; every text it makes passes `guard::seal`.

pub mod alert;
pub mod alphavantage;
pub mod backtest;
pub mod amount;
pub mod announce;
pub mod classify;
pub mod cluster;
pub mod context;
pub mod decision;
pub mod enrich;
pub mod evaluate;
pub mod env;
pub mod feed_parse;
pub mod feeds;
pub mod fetch;
pub mod fx;
pub mod guard;
pub mod holdings;
pub mod holdings_http;
pub mod holdings_text;
pub mod http;
pub mod kraken;
pub mod matching;
pub mod measure;
pub mod measure_pos;
pub mod model;
pub mod pipeline;
pub mod poll;
pub mod port;
pub mod prices;
pub mod rules;
pub mod rules_http;
pub mod run;
pub mod settings;
pub mod store;
pub mod store_holdings;
pub mod store_prices;
pub mod tape;
pub mod tool;
pub mod texts;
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
    /// The owner's wall clock at `ts`: the quiet hours and the summaries follow it.
    fn local(&self, ts: i64) -> chrono::NaiveDateTime {
        chrono::DateTime::from_timestamp(ts, 0).unwrap_or_default().with_timezone(&chrono::Local).naive_local()
    }
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        chrono::Utc::now().timestamp()
    }
}

/// What the daemon hands `Markets::daemon`.
pub struct Daemon<'a> {
    pub settings: Arc<RwLock<Settings>>,
    pub paths: &'a crate::paths::Paths,
    pub transport: crate::web::Transport,
    pub providers: Arc<kagent_providers::ProviderStore>,
    pub local_models: Arc<crate::local_models::LocalModels>,
    pub bots: Arc<crate::bots::Bots>,
    pub notifier: Arc<crate::notify::Notifier>,
    pub speech: Arc<crate::speech::Speech>,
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
    /// The decision model that labels headlines first (decision.md section 6); set once by the daemon.
    pub(crate) decision: OnceLock<Arc<dyn decision::DecisionPort>>,
    pub(crate) decision_log: decision::LogGate,
    /// How the owner is told (markets.md section 8); set once by the daemon.
    pub(crate) env: OnceLock<Arc<dyn env::Env>>,
    /// A file for the stock key instead of the keyring (tests).
    pub(crate) key_file: OnceLock<PathBuf>,
    /// Where the ECB rates are read from (tests name their own; the daemon's is `fx::ECB_URL`).
    pub(crate) fx_url: OnceLock<String>,
}

impl Markets {
    pub fn new(settings: Arc<RwLock<Settings>>, store: Arc<Store>, config_dir: PathBuf, reader: fetch::Reader, clock: Arc<dyn Clock>, sources: Vec<Arc<dyn prices::PriceSource>>) -> Arc<Self> {
        Arc::new(Self { settings, store, config_dir, reader, clock, sources, ledgers: Mutex::new(HashMap::new()), source_state: Mutex::new(HashMap::new()), model: OnceLock::new(), decision: OnceLock::new(), decision_log: Default::default(), env: OnceLock::new(), key_file: OnceLock::new(), fx_url: OnceLock::new() })
    }

    /// The daemon's market watch: the web transport and its egress guard for feeds and prices, the keys, the model port and the ways to tell the owner.
    pub fn daemon(d: Daemon<'_>) -> Arc<Self> {
        let store = Store::open(&d.paths.data.join("markets.sqlite")).or_else(|e| {
            tracing::warn!("markets: the database could not be opened ({e:#}); it is kept in memory");
            Store::memory()
        });
        let store = Arc::new(store.expect("an in-memory database"));
        let sources: Vec<Arc<dyn prices::PriceSource>> = vec![
            Arc::new(kraken::Kraken::new(d.transport.clone(), kraken::BASE)),
            Arc::new(alphavantage::AlphaVantage::new(d.transport.clone(), alphavantage::BASE, crate::secrets::TokenStore::slot(&d.paths.config, KEY_SLOT))),
        ];
        let m = Self::new(d.settings.clone(), store, d.paths.config.clone(), fetch::Reader { transport: d.transport }, Arc::new(SystemClock), sources);
        m.set_model(Arc::new(model::RealModel { providers: d.providers.clone(), settings: d.settings.clone(), local: d.local_models }));
        m.set_env(Arc::new(env::RealEnv { bots: d.bots, notifier: d.notifier, speech: d.speech, providers: d.providers, settings: d.settings }));
        m
    }

    pub fn set_model(&self, model: Arc<dyn classify::ModelPort>) {
        let _ = self.model.set(model);
    }

    pub fn set_decision(&self, decision: Arc<dyn decision::DecisionPort>) {
        let _ = self.decision.set(decision);
    }

    pub fn set_env(&self, env: Arc<dyn env::Env>) {
        let _ = self.env.set(env);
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
