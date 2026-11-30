//! Not built yet (time-tracker.md section 11.2): the next commit.

use super::{Ctx, Outcome};

pub async fn collect(_ctx: &Ctx<'_>) -> Outcome {
    Outcome::Unavailable("not built yet".into())
}
