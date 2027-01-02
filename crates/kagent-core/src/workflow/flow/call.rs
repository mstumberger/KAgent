//! A `tool` node (flows.md section 3.5, security work): one call of a built-in tool with the words of the definition, by the entry every call of
//! a model goes through, in the session of the run. The permission engine decides; with nobody there what it would ask holds the node.

use std::sync::Arc;

use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;

use super::output::Output;
use super::state::{FlowRun, MAX_TOOL_CALLS};
use super::walk::Ran;
use crate::protocol::{ToolCall, ToolCallStatus};
use crate::tool::PrivilegeMethod;
use crate::workflow::engine::Engine;
use crate::workflow::model::Run;

/// How a call ended, in the engine's words.
fn word(status: ToolCallStatus) -> &'static str {
    match status {
        ToolCallStatus::Ok => "ok",
        ToolCallStatus::Shown => "shown",
        ToolCallStatus::Error => "error",
        ToolCallStatus::Denied => "refused",
        ToolCallStatus::Cancelled => "cancelled",
        ToolCallStatus::Skipped => "skipped",
        ToolCallStatus::NotDone => "not_done",
        ToolCallStatus::Partial => "partial",
        ToolCallStatus::UnknownOutcome => "unknown_outcome",
        ToolCallStatus::Incomplete => "incomplete",
    }
}

/// What one call came to.
pub(super) enum Called {
    Done(Output),
    Failed { output: Output, why: String },
    /// It would have asked, and nobody is there: it did not run.
    WouldAsk,
    Gone,
}

impl Engine {
    /// What is wrong with a call of `tool` by a flow (`flow/tools.rs`), as the end of a sentence. `project`: none while it is saved.
    pub fn flow_tool_problem(&self, tool: &str, args: &Map<String, Value>, project: Option<&str>) -> Option<String> {
        super::tools::problem(self.agent.tools(), tool, args, project)
    }

    /// One call of the node `id`. `turn` is not used for another call: the guards against repeats belong to one turn of a model.
    pub(super) async fn flow_call(&self, run: &Run, may_ask: bool, turn: &str, (tool, args): (&str, &Map<String, Value>), cancel: &CancellationToken) -> Called {
        // Said at the save too; the definition may have been written by hand, and a link may lead somewhere else by now.
        if let Some(why) = self.flow_tool_problem(tool, args, Some(&run.project)) {
            return Called::Failed { output: Output::new(false, &why).with("status", "refused"), why };
        }
        // The devices whose words are in the run are behind its calls too.
        self.words_to(&run.id, &run.run_session);
        let call = ToolCall { id: format!("call_{}", uuid::Uuid::new_v4().simple()), name: tool.to_string(), input: Value::Object(args.clone()) };
        let (said, status, would_ask) = if may_ask {
            let (said, status) = self.agent.execute_call(&run.run_session, turn, &call, cancel, PrivilegeMethod::None).await;
            (said, status, false)
        } else {
            self.agent.execute_unasked(&run.run_session, turn, &call, cancel).await
        };
        if cancel.is_cancelled() {
            return Called::Gone;
        }
        if would_ask {
            return Called::WouldAsk;
        }
        let output = Output::new(matches!(status, ToolCallStatus::Ok | ToolCallStatus::Shown), &said.content).with("status", word(status));
        if output.ok {
            return Called::Done(output);
        }
        // The result can hold words of a file or a page: the reason says only how it ended.
        let why = if status == ToolCallStatus::Denied { format!("the call of `{tool}` was refused") } else { format!("the call of `{tool}` ended as {}", word(status)) };
        Called::Failed { output, why }
    }

    pub(super) async fn tool_node(self: &Arc<Self>, run: &Run, flow: &FlowRun, id: &str, call: (&str, &Map<String, Value>), cancel: &CancellationToken) -> Ran {
        match self.modify_if(&run.id, Some(cancel), |r| r.flow.as_mut().map(FlowRun::count_call)) {
            Ok(Some(Some(true))) => {}
            Ok(Some(Some(false))) => return Ran::broken(format!("the flow called tools {MAX_TOOL_CALLS} times, the most one run may")),
            _ => return Ran::Gone,
        }
        let turn = format!("{}:{id}:{}", run.id, flow.now().map_or(1, |n| n.rounds));
        match self.flow_call(run, flow.may_ask(), &turn, call, cancel).await {
            Called::Done(output) => Ran::ok(output),
            Called::Failed { output, why } => Ran::Ended { on: "failed".into(), output, why, used: None },
            Called::WouldAsk => self.would_ask(&run.id, call.0),
            Called::Gone => Ran::Gone,
        }
    }

    /// The tool of the node of now needs a yes and nobody is there.
    pub(super) fn would_ask(&self, run: &str, tool: &str) -> Ran {
        if self.hold_node(run, None, &format!("`{tool}` needs your approval")) { Ran::Again } else { Ran::Gone }
    }
}
