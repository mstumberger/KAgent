//! The scorecard (workflows.md section 18): facts per role, worker, model and class, counted from the runs that ended. Local, the owner's record.

mod groups;
mod row;
mod store;

pub use groups::{groups, table, workflows, Filter, Group, Mix, MIN_SAMPLES};
pub(crate) use row::name;
pub use row::{backfill_rows_of, rows_of, worker_word, ParkCount, Row};
pub use store::{Scorecard, MAX_ROWS};

#[cfg(test)]
mod tests;
