//! The exit codes of `kagent` (agent-integration.md section 7): an agent branches on them.

use serde_json::Value;

pub const OK: i32 = 0;
/// The call itself failed (the tool answered with an error).
pub const FAILED: i32 = 1;
pub const USAGE: i32 = 2;
/// No daemon, or the daemon does not accept the token (unknown, revoked, expired).
pub const UNREACHABLE: i32 = 3;
/// The owner said no.
pub const DENIED: i32 = 4;
/// Not permitted for agents, not allowed for this token, or a limit.
pub const REFUSED: i32 = 5;
/// Waited for the owner and nobody answered: the proposal is still pending, its id is in the output.
pub const TIMED_OUT: i32 = 6;
/// The call needs a proposal and the owner's approval.
pub const NEEDS_APPROVAL: i32 = 7;

/// What the answer of the daemon means: `status` is the HTTP status (0: no answer), `body` the envelope.
pub fn of_reply(status: u16, body: &Value, waited: bool) -> i32 {
    if status == 0 || status == 401 {
        return UNREACHABLE;
    }
    if status >= 400 {
        return match body["error"]["code"].as_str().unwrap_or("") {
            "needs_proposal" => NEEDS_APPROVAL,
            "invalid_input" => USAGE,
            "refused" | "rate_limited" | "not_allowed" => REFUSED,
            _ if status == 403 || status == 429 => REFUSED,
            _ => FAILED,
        };
    }
    let kind = body["data"]["kind"].as_str().unwrap_or("");
    match body["data"]["status"].as_str().unwrap_or("ok") {
        "ok" | "applied" => OK,
        // A proposal that waits: `propose` made it (fine); `apply` waited for the owner, or did not wait at all.
        "pending_approval" | "approved" if kind == "proposal" => OK,
        "pending_approval" | "approved" => {
            if waited {
                TIMED_OUT
            } else {
                NEEDS_APPROVAL
            }
        }
        "denied" => DENIED,
        "expired" => TIMED_OUT,
        "cancelled" => REFUSED,
        _ => FAILED,
    }
}
