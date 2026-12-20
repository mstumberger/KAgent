//! KAgent core: protocol, tools, agent loop, permissions, sessions.

pub mod agent;
pub mod allowlist;
pub mod ask;
pub mod atomic;
pub mod audit;
pub mod compact;
pub mod content_rule;
pub mod doors;
pub mod context;
pub mod footprint;
pub mod gitsafe;
pub mod health;
pub mod idle;
pub mod power;
pub mod journal;
pub mod model;
pub mod permission;
pub mod plan;
pub mod platform;
pub mod protocol;
pub mod recording;
pub mod replay;
pub mod safety;
pub mod sandbox;
pub mod scheduler;
pub mod secrets;
pub mod session;
pub mod skills;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
pub mod todo;
pub mod unasked;
pub mod tool;
pub mod tools;
pub mod util;
pub mod workflow;
