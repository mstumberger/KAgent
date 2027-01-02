//! `secret_run` (secret-request.md section 6): one command gets stored secrets as environment variables. Its card is the tool's own,
//! raised in every permission mode, allowed by a click at the machine only and remembered by nothing. The value goes into the child's
//! environment and nowhere else.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use kagent_core::agent::hooks::protect;
use kagent_core::permission::{ApprovalDecision, ApprovalKind, ApprovalRequest, PermissionBroker};
use kagent_core::session::SessionStore;
use kagent_core::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};
use kagent_core::tools::exec::exec;
use serde::Deserialize;
use serde_json::{json, Value};

use super::tool::{at_the_window, AT_THE_WINDOW};
use super::{name_ok, SecretRequests};

pub const NAME: &str = "secret_run";
pub const BAD_INPUT: &str = "refused: give command, optionally cwd, and secret_env with 1 to 4 entries {\"VAR\": \"secret:<name>\"}; VAR is A-Z, 0-9 and _";
pub const BAD_VAR: &str = "refused: this variable name steers the shell or KAgent itself; choose another";
pub const NO_SUCH: &str = "refused: no secret has this name; ask for it with secret_request";
pub const NOT_IN_TEXT: &str = "refused: a reference is given in secret_env only, never in the command's text; the command reads the variable";
pub const AS_ROOT: &str = "refused: a command with a secret does not run as root";
pub const DENIED: &str = "not executed: the owner did not allow this command to get the secret";
pub const WARNING: &str = "the command gets the value and can send it anywhere: allow it only if you know what it does";
/// A command with a secret runs at most this long.
const LIMIT_MS: u64 = 120_000;

pub type BrokerCell = Arc<OnceLock<Arc<PermissionBroker>>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    command: String,
    cwd: Option<String>,
    secret_env: BTreeMap<String, String>,
}

pub struct SecretRun {
    contract: ToolContract,
    requests: Arc<SecretRequests>,
    sessions: SessionStore,
    broker: BrokerCell,
}

/// A variable a secret may be put in: not one that steers bash, the loader or KAgent.
fn var_ok(var: &str) -> Result<(), &'static str> {
    let shape = !var.is_empty() && var.len() <= 64 && var.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') && !var.as_bytes()[0].is_ascii_digit();
    if !shape {
        return Err(BAD_INPUT);
    }
    let steers = ["KAGENT", "LD_", "BASH", "DBUS_", "XDG_"].iter().any(|p| var.starts_with(p)) || ["PATH", "IFS", "ENV", "HOME", "SHELL", "PS4", "SHELLOPTS", "PROMPT_COMMAND", "USER", "PWD"].contains(&var);
    if steers { Err(BAD_VAR) } else { Ok(()) }
}

/// The shortest piece of a value at a cut that is masked; a shorter one tells next to nothing and would mask ordinary text.
const PIECE: usize = 4;

/// `text` with `[secret:<name>]` in place of the value, and in place of a piece of it at the start or the end of the text: an output is
/// cut to its size before it gets here, and the cut can go through the value.
pub fn masked(text: &str, name: &str, value: &str) -> String {
    let mark = format!("[secret:{name}]");
    let mut out = text.replace(value, &mark);
    let ends: Vec<usize> = value.char_indices().map(|(i, _)| i).chain([value.len()]).collect();
    // A cut inside a character of more than one byte leaves the sign of a broken character at that end: it is part of the piece.
    const BROKEN: char = '\u{FFFD}';
    // The longest end of the value the text starts with, and the longest start of it the text ends with.
    let lead = out.len() - out.trim_start_matches(BROKEN).len();
    if let Some(cut) = ends.iter().copied().find(|&i| value.len() - i >= PIECE && i > 0 && out[lead..].starts_with(&value[i..])) {
        out.replace_range(..lead + value.len() - cut, &mark);
    }
    let trail = out.len() - out.trim_end_matches(BROKEN).len();
    if let Some(cut) = ends.iter().rev().copied().find(|&i| i >= PIECE && i < value.len() && out[..out.len() - trail].ends_with(&value[..i])) {
        out.replace_range(out.len() - trail - cut.., &mark);
    }
    out
}

/// `(variable, secret name)` of one call.
type Pairs = Vec<(String, String)>;

impl SecretRun {
    pub fn new(requests: Arc<SecretRequests>, sessions: SessionStore, broker: BrokerCell) -> Self {
        // A changing tool: the command it runs can change anything, so it is refused in read-only mode and while a plan is made, it is
        // recorded before it runs, and it never runs beside another call. The engine raises no card of its own (see `assess`).
        let contract = ToolContract::read_only(
            NAME,
            "Run one bash command that needs a secret the owner stored with secret_request. Give the reference in secret_env, {\"VAR\": \"secret:<name>\"}; \
             the command reads $VAR. The owner is asked at every call. You never see the value: it is masked in the output. Not in the background and not as root.",
            json!({"type":"object","required":["command","secret_env"],"additionalProperties":false,"properties":{
                "command":{"type":"string","description":"the bash command line; it reads the secret from the variable, never from its own text"},
                "cwd":{"type":"string"},
                "secret_env":{"type":"object","description":"1 to 4 entries: variable name (A-Z, 0-9, _) to reference secret:<name>","additionalProperties":{"type":"string"}}
            }}),
        )
        .mutating(SideEffect::System, Risk::High)
        // The call waits for the owner's card first; the command itself has `LIMIT_MS`.
        .timeout(900_000, 900_000);
        Self { contract, requests, sessions, broker }
    }

    /// The input as the command and `(variable, secret name)`, refused with fixed words.
    fn parse(input: Value) -> Result<(Args, Pairs), &'static str> {
        let args: Args = serde_json::from_value(input).map_err(|_| BAD_INPUT)?;
        if args.command.trim().is_empty() || !(1..=4).contains(&args.secret_env.len()) {
            return Err(BAD_INPUT);
        }
        let mut pairs = Vec::new();
        for (var, reference) in &args.secret_env {
            var_ok(var)?;
            let name = reference.strip_prefix("secret:").filter(|n| name_ok(n)).ok_or(BAD_INPUT)?;
            pairs.push((var.clone(), name.to_string()));
        }
        if args.command.contains("secret:") {
            return Err(NOT_IN_TEXT);
        }
        Ok((args, pairs))
    }
}

#[async_trait]
impl Tool for SecretRun {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let command = input.get("command").and_then(Value::as_str).unwrap_or("");
        let mut a = CallAssessment::from_contract(&self.contract, format!("with a secret: {}", command.chars().take(100).collect::<String>()), NAME.into());
        // One card, not two: the tool raises its own at every call, in every mode, `full` too, and only a click at the machine allows it.
        a.needs_approval = false;
        // Refused in every mode, as `shell` refuses it (token-guard.md section 2).
        a.refuse = protect::refusal(command, input.get("cwd").and_then(Value::as_str));
        a
    }

    fn assess_for(&self, input: &Value, site: &kagent_core::tool::CallSite<'_>) -> CallAssessment {
        self.requests.saw(site);
        self.assess(input)
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let (args, pairs) = match Self::parse(input) {
            Ok(parsed) => parsed,
            Err(why) => return Ok(ToolOutput::error(why)),
        };
        let command = args.command.as_str();
        if !at_the_window(&self.requests, &self.sessions, &ctx).await {
            return Ok(ToolOutput::error(AT_THE_WINDOW));
        }
        // What `shell` refuses is refused here too, whatever let the call through.
        if let Some(why) = protect::refusal(command, args.cwd.as_deref()) {
            return Ok(ToolOutput::error(why));
        }
        if let Some(why) = kagent_core::safety::hidden_reason(command) {
            return Ok(ToolOutput::error(format!("not executed: {why}")));
        }
        if kagent_core::safety::runs_as_root(command) {
            return Ok(ToolOutput::error(AS_ROOT));
        }
        if let Some(why) = kagent_core::safety::worklog::shell_writes_worklog(command).or_else(|| kagent_core::safety::desk_input::shell_sends_input(command)) {
            return Ok(ToolOutput::error(why));
        }
        let folder = protect::command_folder(args.cwd.as_deref());
        if !folder.is_dir() {
            return Ok(ToolOutput::error(format!("not executed: the folder {} does not exist; name another one in cwd", folder.display())));
        }
        let mut vars = Vec::new();
        for (var, name) in &pairs {
            let Some(value) = self.requests.value(name).await else { return Ok(ToolOutput::error(NO_SUCH)) };
            vars.push((var.clone(), value));
        }
        let Some(broker) = self.broker.get() else { return Ok(ToolOutput::error(DENIED)) };
        let gets: Vec<String> = pairs.iter().map(|(var, name)| format!("the secret {name} as ${var}")).collect();
        let request = ApprovalRequest {
            request_id: uuid::Uuid::new_v4().to_string(),
            session_id: ctx.session_id.clone(),
            call_id: ctx.call_id.clone(),
            tool: NAME.into(),
            // The names only: a card is sent to every window and kept in the state.
            input: json!({"command": command, "cwd": folder.display().to_string(), "secretEnv": args.secret_env}),
            summary: format!("run with a secret: {}", command.chars().take(300).collect::<String>()),
            reason: format!("gets {}; {WARNING}", gets.join(", ")),
            risk: Risk::High,
            privileged: false,
            destructive: false,
            can_remember: false,
            rule_key: NAME.into(),
            kind: ApprovalKind::Tool,
            preview: None,
            agent: None,
            root_action: false,
            voice_ok: false,
            click_only: true,
            widens: false,
        };
        let (decision, ..) = broker.request_answered(request, &ctx.cancel).await;
        if !matches!(decision, ApprovalDecision::AllowOnce | ApprovalDecision::AllowSession | ApprovalDecision::AllowAlways) {
            return Ok(ToolOutput::error(DENIED));
        }
        for (_, name) in &pairs {
            self.requests.used(&ctx.session_id, name);
        }
        let values: Vec<(String, String)> = pairs.iter().zip(&vars).map(|((_, name), (_, value))| (name.clone(), value.clone())).collect();
        let run_ctx = ToolContext { timeout: std::time::Duration::from_millis(LIMIT_MS), ..ctx.clone() };
        let mut r = exec(&run_ctx, &["bash".to_string(), "-c".into(), command.to_string()]).cwd(Some(folder.display().to_string())).env_add(vars).ends_its_group().run().await?;
        // Masked here as well as by the agent's redactor: the value itself never leaves this call. Each stream by itself and before it is
        // put together: a long output is kept from its end, so a value at the cut is there only in part.
        for (name, value) in &values {
            (r.stdout, r.stderr) = (masked(&r.stdout, name, value), masked(&r.stderr, name, value));
        }
        let out = r.render();
        Ok(if r.success() { ToolOutput::ok(out) } else { ToolOutput::error(out) })
    }
}
