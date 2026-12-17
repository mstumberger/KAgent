//! The calls of an outside agent (agent-integration.md section 4): who asks, the dry run of a call and a call made under the name of a
//! token. The origin is `Origin::Agent` (permission.rs); the name and the reason are what the card and the audit record say.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::Agent;
use crate::permission::Origin;
use crate::protocol::{Message, ToolCall, ToolCallStatus};
use crate::tool::{CallAssessment, PrivilegeMethod, ToolContext};
use crate::util::{normalize_input, validate_schema};

/// An outside agent that makes a call: the name of its token, the reason it gave (its own words: untrusted), and whether the owner
/// approved exactly this call already (a proposal he approved; set by the daemon only, never from a request).
#[derive(Debug, Clone, Default)]
pub struct AgentCaller {
    pub name: String,
    pub reason: String,
    pub preapproved: bool,
    /// A research run of Claude Code (coders.md section 14.4): a call of it that would ask the owner is refused instead, so no card can
    /// ever come from it. Set by the daemon only, never from a request.
    pub no_card: bool,
}

/// The callers of the calls that run, by call id.
#[derive(Default)]
pub struct Callers(Mutex<HashMap<String, AgentCaller>>);

impl Callers {
    pub(super) fn get(&self, call_id: &str) -> Option<AgentCaller> {
        self.0.lock().unwrap().get(call_id).cloned()
    }
}

/// A call as the daemon sees it before it runs it.
pub struct AgentAssessment {
    /// The input as the tool will get it (defaults filled in).
    pub input: Value,
    pub assessment: CallAssessment,
    /// What the schema does not accept; empty when the call is well formed.
    pub issues: Vec<String>,
}

impl Agent {
    /// The assessment of `call` without running anything; `None` when there is no such tool.
    pub fn assess_for_agent(&self, call: &ToolCall) -> Option<AgentAssessment> {
        let tool = self.tools.get(&call.name)?;
        let contract = tool.contract();
        let input = normalize_input(&contract.input_schema, call.input.clone());
        let issues = validate_schema(&contract.input_schema, &input);
        let assessment = tool.assess(&input);
        Some(AgentAssessment { input, assessment, issues })
    }

    /// The dry run of a call (what the card shows): `Tool::preview`, bounded to 20 seconds.
    pub async fn preview_for_agent(&self, call: &ToolCall, privilege: PrivilegeMethod) -> Option<String> {
        let tool = self.tools.get(&call.name)?;
        let input = normalize_input(&tool.contract().input_schema, call.input.clone());
        let ctx = ToolContext {
            cancel: CancellationToken::new(),
            timeout: Duration::from_secs(20),
            privilege,
            max_output_bytes: tool.contract().max_output_bytes,
            session_id: String::new(),
            call_id: call.id.clone(),
            services: self.services.clone(),
        };
        tokio::time::timeout(Duration::from_secs(20), tool.preview(&input, &ctx)).await.ok().flatten()
    }

    /// One call of an outside agent under the name of its token. The audit record of the call says `origin: "agent"` and the name.
    pub async fn execute_agent_call_as(&self, session_id: &str, call: &ToolCall, cancel: &CancellationToken, privilege: PrivilegeMethod, caller: AgentCaller) -> (Message, ToolCallStatus) {
        self.callers.0.lock().unwrap().insert(call.id.clone(), caller);
        let done = self.execute_call_from(session_id, session_id, call, cancel, privilege, Origin::Agent).await;
        self.callers.0.lock().unwrap().remove(&call.id);
        done
    }
}
