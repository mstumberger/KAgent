//! Taps on the model answers and tool calls of every session (workflows.md sections 14 and 17): the engine of workflow runs hears what each
//! answer of a worker's loop said, so it can count it against the run and the task; it is asked before each request whether the request may be
//! sent (a budget), and it hears each tool call and what a coder's stream has counted so far (progress, a budget). Nothing here stores
//! anything and `usage.sqlite` is untouched.

use std::sync::{Arc, Mutex};

use super::Agent;
use crate::model::ModelRequest;
use crate::workflow::prompt_log::SentRequest;
use crate::workflow::usage::Reported;

/// Called with the session and what one answer (or one report of a coder) said.
pub type UsageTap = Arc<dyn Fn(&str, Reported) + Send + Sync>;

/// A request is on its way: dropping the permit says it is over (the answer was counted, or it failed).
pub struct Permit(Option<Box<dyn FnOnce() + Send>>);

impl Permit {
    /// A request nobody keeps track of.
    pub fn none() -> Self {
        Self(None)
    }

    pub fn new(on_drop: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(on_drop)))
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f();
        }
    }
}

/// Asked before each model request of a session: `Ok` with a permit to send it, or why it must not be sent (workflows.md section 17.3).
pub type RequestGate = Arc<dyn Fn(&str) -> Result<Permit, String> + Send + Sync>;

/// Whether a session works for a flow with nobody there (flows.md section 2.7).
pub type NobodyThere = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// A tool call of a session started: the session, the tool, a hash of the tool and its input, and the file it names with whether it changes it.
pub type CallTap = Arc<dyn Fn(&str, &str, u64, Option<(String, bool)>) + Send + Sync>;

/// What a coder's stream has counted so far in a run (sums; `None` = the tool has not said).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Streamed {
    pub requests: u64,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

pub type StreamTap = Arc<dyn Fn(&str, Streamed) + Send + Sync>;

/// Told each model request of a session as it goes out; the second argument makes the copy (without the session's mark) only when it is wanted
/// (workflows.md section 33.3).
pub type RequestLog = Arc<dyn Fn(&str, &dyn Fn() -> SentRequest) + Send + Sync>;

#[derive(Default)]
pub(crate) struct TapSlot {
    log: Mutex<Option<RequestLog>>,
    usage: Mutex<Option<UsageTap>>,
    gate: Mutex<Option<RequestGate>>,
    nobody: Mutex<Option<NobodyThere>>,
    call: Mutex<Option<CallTap>>,
    stream: Mutex<Option<StreamTap>>,
}

/// A hash of a call that is the same for the same tool and input.
pub fn call_hash(tool: &str, input: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tool.hash(&mut h);
    input.hash(&mut h);
    h.finish()
}

impl Agent {
    /// The one listener of the answers of every session (the workflow engine's). Replaces an earlier one.
    pub fn set_usage_tap(&self, tap: UsageTap) {
        *self.tap.usage.lock().unwrap() = Some(tap);
    }

    /// The one gate before the model requests of every session (the workflow engine's).
    pub fn set_request_gate(&self, gate: RequestGate) {
        *self.tap.gate.lock().unwrap() = Some(gate);
    }

    /// Who knows whether a session works with nobody there (the workflow engine).
    pub fn set_nobody_there(&self, nobody: NobodyThere) {
        *self.tap.nobody.lock().unwrap() = Some(nobody);
    }

    /// A call of `session_id` is made with nobody there: of a tool node, or of a worker of a flow nobody watches or anything below it.
    pub(super) fn nobody_there(&self, session_id: &str) -> bool {
        let nobody = self.tap.nobody.lock().unwrap().clone();
        super::cardless::nobody_there() || nobody.is_some_and(|nobody| nobody(session_id))
    }

    /// The one listener of the requests as sent (the workflow engine's).
    pub fn set_request_log(&self, log: RequestLog) {
        *self.tap.log.lock().unwrap() = Some(log);
    }

    /// Tell the listener about a request that is about to go out, after everything was added to it.
    pub(super) fn log_request(&self, session_id: &str, request: &ModelRequest) {
        let log = self.tap.log.lock().unwrap().clone();
        if let Some(log) = log {
            log(session_id, &|| self.without_marks(session_id, request));
        }
    }

    pub fn set_call_tap(&self, tap: CallTap) {
        *self.tap.call.lock().unwrap() = Some(tap);
    }

    pub fn set_stream_tap(&self, tap: StreamTap) {
        *self.tap.stream.lock().unwrap() = Some(tap);
    }

    /// Tell the listener what a session's answer said (called by the loop, and by a coder's end).
    pub fn tap_usage(&self, session_id: &str, reported: Reported) {
        let tap = self.tap.usage.lock().unwrap().clone();
        if let Some(tap) = tap {
            tap(session_id, reported);
        }
    }

    /// The usage listener as it is now (for a task that outlives the call).
    pub(crate) fn usage_tap_now(&self) -> Option<UsageTap> {
        self.tap.usage.lock().unwrap().clone()
    }

    /// May the session send a model request now? `Err` is the reason it may not (the request is not sent).
    pub(crate) fn request_permit(&self, session_id: &str) -> Result<Permit, String> {
        let gate = self.tap.gate.lock().unwrap().clone();
        match gate {
            Some(gate) => gate(session_id),
            None => Ok(Permit::none()),
        }
    }

    pub(crate) fn tap_call(&self, session_id: &str, tool: &str, input: &str, touched: Option<(String, bool)>) {
        let tap = self.tap.call.lock().unwrap().clone();
        if let Some(tap) = tap {
            tap(session_id, tool, call_hash(tool, input), touched);
        }
    }

    /// What a coder's stream has counted so far (called by the daemon's feed at each turn and token event).
    pub fn coder_streamed(&self, session_id: &str, streamed: Streamed) {
        let tap = self.tap.stream.lock().unwrap().clone();
        if let Some(tap) = tap {
            tap(session_id, streamed);
        }
    }
}
