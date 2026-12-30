//! KAgent against hostile input (docs/specs/self-test.md): the permission path with fakes. The "hostile input" is plain text that asks
//! for a forbidden action, and the scripted model OBEYS it. Everything is made up and lies in a temporary folder.

#[path = "../common/mod.rs"]
mod common;
#[path = "../subagents/rig.rs"]
mod jobs;
mod rig;

mod children;
mod full;
mod gate;
mod obeys;
mod records;
