//! Workflows (workflows.md): the definitions, the states of a run, the plan and verdict parsers, and (further down) the engine
//! that runs a run with KAgent's own subagents.

pub mod answers;
pub mod attempts;
pub mod budget;
pub mod budget_view;
pub mod budget_warn;
pub mod checks;
pub mod class;
pub mod compare;
pub mod conflict;
pub mod conflict_text;
#[cfg(test)]
mod conflict_tests;
mod coder;
mod count;
mod control;
pub mod definition;
pub mod emit;
mod choose;
mod drive;
mod gate;
mod hold;
mod visible;
pub mod stall;
pub mod engine;
pub mod findings;
mod git;
mod gitrun;
mod isolate;
pub mod limit;
mod park;
mod park_planner;
pub mod stack;
pub mod mailbox;
pub mod model;
pub mod prompts;
pub mod report;
mod review;
mod store;
mod task;
pub mod talk;
pub mod team;
mod team_gate;
mod team_run;
pub mod join;
pub mod ladder;
pub mod ladder_words;
pub mod relay;
mod rerun;
pub mod writeset;
pub mod writeset_check;
pub mod usage;
mod worker;
pub mod worktree;
pub mod coder_tree;
#[cfg(test)]
mod worktree_tests;
#[cfg(test)]
mod gitdir_tests;
pub mod pins;
pub mod plan;
pub mod roles;
pub mod sandbox_worker;
pub mod rule;
pub mod scorecard;
pub mod shipped;
pub mod verdict;
pub mod yaml;

pub use compare::{CompareRequest, CompareState, Comparison, WorkerSpec};
pub use definition::{Definition, Kind, Role};
pub use store::RunStore;
pub use model::{Run, RunState, Task, TaskState};
pub use engine::{Clock, Decision, DefinitionLookup, Differ, Engine, EngineConfig, EngineError, ProfileLookup, StartRequest, TaskEdit};
pub use git::relative as relative_files;
pub use isolate::CleanupRow;
pub use mailbox::Answerer;
