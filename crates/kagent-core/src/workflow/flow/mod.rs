//! Graph flows (flows.md section 2, security work): a second kind of definition beside the pipeline of `definition.rs`, a graph of nodes
//! whose output is data for the nodes after it. The file (`definition.rs`, `emit.rs`), its rules (`check.rs`, `graph.rs`) and the references
//! between nodes (`template.rs`, `output.rs`); then a run of one: where it stands (`state.rs`), the walker (`walk.rs`, `nodes.rs`), a tool's call
//! (`call.rs`) with the tools it may be (`tools.rs`), a skill's text (`skill.rs`),
//! the runs of a for_each (`inner.rs`, `each.rs`), the post of a conversation node (`say.rs`), its start, its answers and what it does with nobody there
//! (`control.rs`), what a trigger approves (`approved.rs`), its words (`report.rs`).
//! What an editor offers is `kinds.rs`.

mod approved;
mod call;
mod check;
mod control;
mod definition;
mod each;
mod emit;
mod graph;
mod inner;
mod kinds;
mod nodes;
mod output;
mod report;
mod say;
mod skill;
mod state;
mod template;
mod tools;
mod walk;

#[cfg(test)]
mod check_tests;
#[cfg(test)]
mod inner_tests;

pub use control::{FlowBy, FlowLookup, FlowStart, MAX_STARTS_BY_HAND, MAX_STARTS_UNATTENDED};
pub(super) use check::no_budget;
pub(super) use control::not_for_a_flow;
pub use definition::{Edge, EndResult, FlowDefinition, Known, Node, Op, Place, StartBy};
pub use check::name_problem;
pub use emit::to_yaml;
pub use inner::MAX_PARALLEL;
pub use output::{fields_of, Output, Scalar, MAX_ITEMS, MAX_ITEM_CHARS};
pub use state::{Ask, AskKind, EdgeRun, FlowRun, ItemRun, NodeRun, NodeState, CONTINUE};
pub(super) use state::settle;
pub use skill::{FlowSkill, SkillLookup};
pub use template::{Ref, Values};
pub use tools::{denied as tool_denied, MAX_ARGS_BYTES};

pub const MAX_NODES: usize = 40;
pub const MAX_EDGES: usize = 60;
pub const MAX_EDGE_ROUNDS: u32 = 10;
pub const MAX_BUTTONS: usize = 4;
pub const MAX_BUTTON_CHARS: usize = 40;
/// The prompt of a worker and the goal of a workflow node.
pub const MAX_PROMPT_CHARS: usize = 8_000;
/// The text of a notice and of a question, and the value of a decision.
pub const MAX_TEXT_CHARS: usize = 500;
/// The title of a conversation a node opens.
pub const MAX_TITLE_CHARS: usize = 120;
/// References in one text.
pub const MAX_REFS: usize = 10;
/// Names that are no flow: routes and folders of KAgent beside the flows.
pub const KEPT_NAMES: [&str; 3] = ["map", "layouts", "node-kinds"];
