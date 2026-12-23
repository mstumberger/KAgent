//! Pull request readiness (pr-readiness.md, OH-6): KAgent watches a pull request one of its runs pushed, with the owner's own `gh`
//! login and read only, and says when it is ready or what is in the way. Off by default.
//!
//! The guard, the readings and the verdict are built and tested before the watches that use them: until the daemon starts the
//! watches (the next part), they are compiled into the tests only, so the daemon carries no `gh` code it does not run.

pub mod settings;

#[cfg(test)]
pub mod gh;
#[cfg(test)]
pub mod reading;
#[cfg(test)]
pub mod values;
#[cfg(test)]
pub mod verdict;

#[cfg(test)]
mod verdict_tests;
#[cfg(test)]
mod walk_tests;
