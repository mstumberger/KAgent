//! The record of a change before it runs (config.md section 6, `toolStart`). A daemon that dies while a tool works, or a log that cannot
//! be written, leaves no change without a trace: no record, no run.

use super::super::Agent;
use crate::permission::Origin;
use crate::protocol::ToolCall;

/// What the model reads instead of a result.
const NO_RECORD: &str = "not executed: KAgent could not write this change to its audit log, so nothing was run. Tell the owner: the audit log cannot be written (a full disk, or a problem with the data folder), and KAgent changes nothing until it can.";

/// How much of the redacted input the record holds.
const INPUT_CUT: usize = 300;

impl Agent {
    /// Says in the audit log that `call` is about to run. `Err`: it was not written, and the call must not run. One append, as every
    /// record: the `fsync` is on the log's own thread. The input is redacted and cut (the record at the end has it whole), without the summary
    /// of the card, which some tools make from the raw input.
    pub(super) fn record_before(&self, session_id: &str, turn_id: &str, call: &ToolCall, origin: Origin) -> Result<(), String> {
        let Some(audit) = &self.audit else { return Ok(()) };
        let input = crate::redact::value(&crate::audit::redact_input(&call.input), &|t| self.without_credentials(t)).to_string();
        let mut data = serde_json::json!({
            "callId": call.id,
            "turnId": turn_id,
            "origin": origin.label(),
            "tool": call.name,
            "input": crate::util::truncate_str(&input, INPUT_CUT),
            "inputSha256": super::sha256(input.as_bytes()),
        });
        if let Some(caller) = self.callers.get(&call.id) {
            data["originDetail"] = serde_json::json!(caller.name);
        }
        audit.append(crate::audit::AuditKind::ToolStart, session_id, data).map(drop).map_err(|e| {
            tracing::error!("{} was refused: its record could not be written to the audit log: {e:#}", call.name);
            NO_RECORD.to_string()
        })
    }
}
