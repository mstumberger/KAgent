//! The backtest (workflows.md section 32): the runs of one revision of an evaluation set are replayed from their recorded base commit with
//! their recorded plan and one variant. A replay is an ordinary run with a `backtest` tag; `start.rs` makes it.

mod advance;
mod disk;
mod launch;
mod record;
mod start;
mod variant;

use serde::{Deserialize, Serialize};

pub use disk::{checkout_bytes, Df, DiskFree, GIB};
pub use launch::BacktestRequest;
pub use record::{Backtest, BacktestState, BacktestStore, DiskWait, Item, ItemState};
pub(in crate::workflow) use start::{gone_base, Replay};
pub use variant::{RoleNames, Variant};

/// What a replay's run carries: the backtest and the run it replays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BacktestTag {
    pub id: String,
    pub source: String,
}
