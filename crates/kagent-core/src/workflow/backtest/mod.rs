//! The backtest (workflows.md section 32): the runs of one revision of an evaluation set are replayed from their recorded base commit with
//! their recorded plan and one variant. A replay is an ordinary run with a `backtest` tag; `start.rs` makes it.

mod start;
mod variant;

use serde::{Deserialize, Serialize};

pub(in crate::workflow) use start::Replay;
pub use variant::{RoleNames, Variant};

/// What a replay's run carries: the backtest and the run it replays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BacktestTag {
    pub id: String,
    pub source: String,
}
