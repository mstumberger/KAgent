//! `agent_run` (tools.md section 21): start a subagent with a brief (agent-loop.md section F): the goal, what is out of scope, what to
//! read first, what is known, what done means, the checks, the constraints, the budget; the answer comes back in five parts. A job may
//! be marked for the strong model with why (agents.md section 2a).

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{text_or_lines, unasking, wait_for, AgentAccess};
use crate::agent::children::brief::{Brief, Returns};
use crate::agent::children::{self, ChildRequest, GENERAL, MAX_DESCRIPTION_CHARS, MAX_OUTPUT_CHARS};
use crate::tool::{CallAssessment, Tool, ToolContext, ToolContract, ToolOutput};

/// The wording was found with the real local model (qwen2.5:7b-instruct, raw replays of the
/// first request of "Research in parallel ..."): with the first one 0 of 8 answers called
/// the tool (two read-only calls of its own instead), with this one 12 of 12 did, two calls
/// in 6 of them. The last sentences (the brief) were added with agent-loop.md section F.
const RUN_DESCRIPTION: &str = "Delegate jobs to subagents (a second agent with its own session each) and go on yourself: for work that would fill this conversation, or for several jobs at once. For N jobs make N agent_run calls in one answer, one per job (a short `description` each), then call agent_wait and summarize their answers. A subagent sees only a short digest of this conversation, so the call is its whole brief: `prompt` is the goal, `done_when` (needed) the checkable lines that say when it is finished, `out_of_scope` what neighbouring jobs own, `read_first` the exact files, `known` the facts it starts from (each may end with (source: where)), `checks` the exact commands and the counts that must pass (needed for a job that may change files: general, or any profile with files or shell), `constraints` what it must not touch or must ask the owner about, `budget_calls` and `budget_minutes` its limits. Subagents run on the cheaper worker model; `strong: true` with `why` only for security, a migration or a protocol. The subagent ends its answer with Result, Verified, Not verified, Decisions taken and Open questions. Its one final answer arrives later as a message that starts with [Agent ...]. Its approvals still ask the user.";

pub struct AgentRun {
    contract: ToolContract,
    access: AgentAccess,
}

impl AgentRun {
    pub fn new(access: AgentAccess) -> Self {
        let mut contract = unasking(
            "agent_run",
            RUN_DESCRIPTION,
            json!({"type":"object","required":["description","prompt"],"properties":{
                "description":{"type":"string","description":"ONE job in a few words (at most 80 characters), shown to the user; one call per job"},
                "prompt":{"description":"the goal of the job, in a paragraph. One text, or one line per item","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]},
                "done_when":{"description":"what done means: one or more lines the subagent can check (needed; a call without it is refused)","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]},
                "out_of_scope":{"description":"what the neighbouring jobs own, one per line","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]},
                "read_first":{"description":"the exact files to read first, one per line","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]},
                "known":{"description":"what is already known, one fact per line, each may end with (source: where it comes from)","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]},
                "checks":{"description":"the exact commands the subagent runs and the counts that must pass, one per line (needed when the profile may change files: general, or one with files or shell; a call without it is refused)","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]},
                "constraints":{"description":"what must not be touched, and what needs the owner, one per line","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]},
                "budget_calls":{"type":"integer","description":"at most this many tool calls"},
                "budget_minutes":{"type":"integer","description":"about this many minutes"},
                "profile":{"type":"string","description":"general (every tool) or explore (read-only research), or a profile of Settings -> Subagents; default general"},
                "model":{"type":"string","description":"Optional. A model ref in the form <providerId>::<modelId>, exactly as Settings -> Models lists it; never a profile name. Leave it out unless a specific model is needed: the profile's model is used, else the chat model."},
                "background":{"type":"boolean","description":"true (default): the answer comes at once; false: wait up to 120 s for the subagent's answer"},
                "strong":{"type":"boolean","description":"true only for a job about security, a migration or a protocol: it runs on this conversation's model instead of the worker model; needs `why`"},
                "why":{"type":"string","description":"with strong: why this job needs the strong model (1 to 200 characters)"}
            }}),
        );
        // `background: false` waits up to 120 s (tools.md section 21).
        contract.default_timeout_ms = contract.default_timeout_ms.max(children::RUN_WAIT.as_millis() as u64 + 5_000);
        contract.max_timeout_ms = contract.default_timeout_ms;
        Self { contract, access }
    }
}

/// One text (split at its lines), or its lines; absent: none.
pub(in crate::tools) fn lines_of<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    use serde::de::Error;
    match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(text)) => Ok(text.lines().map(str::to_string).collect()),
        Some(Value::Array(items)) => items.into_iter().map(|i| i.as_str().map(str::to_string).ok_or_else(|| D::Error::custom("every line must be text"))).collect(),
        Some(other) => Err(D::Error::custom(format!("expected text or an array of lines, got {other}"))),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) struct RunArgs {
    pub(super) description: String,
    #[serde(deserialize_with = "text_or_lines")]
    pub(super) prompt: String,
    #[serde(default, deserialize_with = "lines_of")]
    pub(super) done_when: Vec<String>,
    #[serde(default, deserialize_with = "lines_of")]
    pub(super) out_of_scope: Vec<String>,
    #[serde(default, deserialize_with = "lines_of")]
    pub(super) read_first: Vec<String>,
    #[serde(default, deserialize_with = "lines_of")]
    pub(super) known: Vec<String>,
    #[serde(default, deserialize_with = "lines_of")]
    pub(super) checks: Vec<String>,
    #[serde(default, deserialize_with = "lines_of")]
    pub(super) constraints: Vec<String>,
    #[serde(default)]
    budget_calls: Option<u32>,
    #[serde(default)]
    budget_minutes: Option<u32>,
    #[serde(default)]
    pub(super) profile: Option<String>,
    #[serde(default)]
    pub(super) model: Option<String>,
    #[serde(default)]
    pub(super) background: Option<bool>,
    #[serde(default)]
    pub(super) strong: bool,
    #[serde(default)]
    pub(super) why: Option<String>,
}

/// The longest `why` of a job marked strong.
pub const MAX_WHY_CHARS: usize = 200;

/// The reason of a job marked strong, checked: `Ok(None)` for a job that is not, `Err` with what is missing (plan T8).
pub(super) fn strong_why(strong: bool, why: Option<&str>) -> Result<Option<String>, ToolOutput> {
    if !strong {
        return Ok(None);
    }
    let why = why.map(str::trim).unwrap_or_default();
    if why.is_empty() || why.chars().count() > MAX_WHY_CHARS {
        let what = if why.is_empty() { "the reason (`why`)" } else { "a reason of at most 200 characters (`why`)" };
        return Err(ToolOutput::not_done(&format!("a job marked strong lacks {what}"), "say in `why` (1 to 200 characters) why this job needs the strong model (security, a migration or a protocol), or leave `strong` out so it runs on the worker model, then call again"));
    }
    Ok(Some(why.to_string()))
}

#[async_trait]
impl Tool for AgentRun {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let description = input.get("description").and_then(Value::as_str).unwrap_or_default();
        // The card and the row say a job runs on the strong model, and why (agents.md section 2a).
        let strong = match input.get("strong").and_then(Value::as_bool).unwrap_or(false) {
            true => input.get("why").and_then(Value::as_str).map(str::trim).filter(|w| !w.is_empty()).map(|w| format!(" (strong model: {})", children::cut(w, MAX_WHY_CHARS))).unwrap_or_default(),
            false => String::new(),
        };
        CallAssessment::from_contract(&self.contract, format!("subagent: {}{strong}", children::cut(description, MAX_DESCRIPTION_CHARS)), "agent_run".into())
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        // `validate_schema` does not look into `anyOf`: the form is checked here.
        let args = match serde_json::from_value::<RunArgs>(input) {
            Ok(args) => args,
            Err(e) => return Ok(ToolOutput::error(format!("agent_run needs `description` (the job in a few words) and `prompt` (the goal: one text, or one line per item), and `done_when`, `known` and `constraints` as text or lines ({e})"))),
        };
        let strong = match strong_why(args.strong, args.why.as_deref()) {
            Ok(strong) => strong,
            Err(refusal) => return Ok(refusal),
        };
        let agent = match self.access.agent() {
            Ok(agent) => agent,
            Err(e) => return Ok(ToolOutput::error(e.to_string())),
        };
        let mut profile = match self.access.profile(args.profile.as_deref().unwrap_or(GENERAL)) {
            Ok(profile) => profile,
            Err(reason) => return Ok(ToolOutput::error(reason)),
        };
        let brief = Brief::new(args.prompt.trim())
            .out_of_scope(&args.out_of_scope)
            .read_first(&args.read_first)
            .known(&args.known)
            .done_when(&args.done_when)
            .checks(&args.checks)
            .needs_checks(profile.builds())
            .constraints(&args.constraints)
            .returns(Returns::Subagent)
            .budget(args.budget_calls, args.budget_minutes);
        // A brief that lacks what done means, or a building job's checks, is refused before the worker starts (agent-loop.md F.1).
        if let Some(refusal) = brief.refusal() {
            return Ok(refusal);
        }
        // The budget the brief states is the job's limit, and one request more writes the answer (context.md section 5).
        if let Some(calls) = args.budget_calls {
            profile.max_iterations = (calls as usize).saturating_add(1).clamp(1, children::MAX_JOB_ITERATIONS);
        }
        let request = ChildRequest { parent: ctx.session_id.clone(), description: args.description, prompt: brief.render(), profile, model: args.model, worker: false, no_digest: false, strong };
        let started = match agent.start_child(request).await {
            Ok(view) => view,
            Err(e) => return Ok(ToolOutput::error(format!("the subagent was not started: {e:#}"))),
        };
        if args.background == Some(false) && !started.status.ended() {
            let waited = wait_for(&agent, &ctx.session_id, &started.id, self.access.run_wait(), &ctx.cancel).await;
            if let Some((view, end)) = waited.or_else(|| agent.child_of(&ctx.session_id, &started.id).and_then(|(view, end, _)| end.map(|end| (view, end)))) {
                return Ok(ToolOutput::ok(children::render(&view, Some(&end), MAX_OUTPUT_CHARS)));
            }
            // The time is up, or the turn was cancelled: the subagent goes on.
            let note = if ctx.cancel.is_cancelled() { String::new() } else {
                " It is still running in the background: its answer comes as a message that starts with [Agent], or call agent_wait with its id.".to_string()
            };
            return Ok(ToolOutput::json(&json!({"agentId": started.id, "status": started.status.label(), "title": started.title, "profile": started.profile, "note": note.trim()})));
        }
        Ok(ToolOutput::json(&json!({"agentId": started.id, "status": started.status.label(), "title": started.title, "profile": started.profile})))
    }
}
