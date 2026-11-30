//! Not built yet (time-tracker.md section 11.2): the commit after next.

use super::{Ctx, Outcome};
use crate::tracker::Tracker;

#[derive(Debug, Default)]
pub struct MicState;

pub async fn collect(_ctx: &Ctx<'_>) -> Outcome {
    Outcome::Unavailable("not built yet".into())
}

impl Tracker {
    pub async fn poll_microphone(&self, _now: i64, _recording: bool) {
        let _ = (&self.mic, super::local_ts as fn(chrono::NaiveDateTime) -> Option<i64>);
    }
}
