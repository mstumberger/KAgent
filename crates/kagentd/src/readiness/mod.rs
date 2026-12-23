//! Pull request readiness (pr-readiness.md, OH-6): KAgent watches a pull request one of its runs pushed, with the owner's own `gh`
//! login and read only, and says when it is ready or what is in the way. Off by default.

pub mod settings;
