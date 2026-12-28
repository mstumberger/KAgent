//! Market watch, the running part: a rig with a fake web, a fake clock and a temporary home.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use super::feeds::FeedDef;
use super::*;
use crate::web::fake::{Fake, Reply};
use crate::web::Transport;

mod alerts;
mod classify;
mod decision;
mod feed_run;
mod fx;
mod holdings;
mod holdings_privacy;
mod api;
mod owner_rules;
mod position_rules;
mod tool_tests;

pub struct FakeClock(pub AtomicI64);

impl Clock for FakeClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }

    /// The tests live in UTC.
    fn local(&self, ts: i64) -> chrono::NaiveDateTime {
        chrono::DateTime::from_timestamp(ts, 0).unwrap_or_default().naive_utc()
    }
}

pub struct Rig {
    pub markets: Arc<Markets>,
    pub clock: Arc<FakeClock>,
    pub fake: Fake,
    pub dir: tempfile::TempDir,
    pub settings: Arc<RwLock<Settings>>,
}

/// 2026-11-26 12:00 UTC.
pub const T0: i64 = 1_795_780_800;

pub async fn rig(routes: &[(&str, Reply)]) -> Rig {
    let fake = Fake::start(routes).await;
    let dir = tempfile::tempdir().unwrap();
    let settings = Arc::new(RwLock::new(Settings::defaults()));
    let clock = Arc::new(FakeClock(AtomicI64::new(T0)));
    let transport = Transport { egress: fake.egress(), user_agent: "KAgent/test".into(), accept: "application/rss+xml".into(), timeout: Duration::from_secs(5) };
    let markets = Markets::new(settings.clone(), Arc::new(Store::memory().unwrap()), dir.path().to_path_buf(), fetch::Reader { transport }, clock.clone(), Vec::new());
    Rig { markets, clock, fake, dir, settings }
}

impl Rig {
    pub fn set(&self, patch: serde_json::Value) {
        self.settings.write().unwrap().patch(patch).unwrap();
    }

    pub fn def(&self, id: &str, path: &str) -> FeedDef {
        FeedDef { id: id.into(), name: format!("Feed {id}"), url: self.fake.url(path), kind: "news".into(), note: String::new() }
    }

    pub fn advance(&self, secs: i64) {
        self.clock.0.fetch_add(secs, Ordering::SeqCst);
    }
}

use store::Store;
