//! `secret_request` (secret-request.md section 3): the model asks for a secret and gets a reference, or fixed words.

use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::model::{current_source, CallSource};
use kagent_core::session::{SessionOrigin, SessionStore};
use kagent_core::tool::{CallAssessment, CallSite, Tool, ToolContext, ToolContract, ToolOutput};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{name_ok, Asked, SecretRequests};

pub const AT_THE_WINDOW: &str = "refused: a secret is asked for only in a conversation the owner started at KAgent's window. Do not ask for it in the chat.";
pub const BAD_INPUT: &str = "refused: give name (1 to 40 characters of a-z, 0-9, - and _) and reason (one line, at most 200 characters), nothing else";
pub const NOT_GIVEN: &str = "not given: the owner dismissed the card or did not answer it. Do not ask for the secret in the chat.";
pub const NO_KEYRING: &str = "refused: this machine has no keyring that answers, and a secret is kept nowhere else";
pub const FAILED: &str = "not stored: the keyring refused it or did not confirm it";
pub const BUSY: &str = "not asked: another secret request waits for the owner, of this conversation or for this name. One at a time: ask again when that one has ended";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    name: String,
    reason: String,
}

/// Without what hides or reorders text and without line breaks, at most `max` characters; `None` when nothing is left.
pub fn one_line(text: &str, max: usize) -> Option<String> {
    let line: String = text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !kagent_core::workflow::worktree::hides(*c) && !c.is_control()).collect();
    let line: String = line.trim().chars().take(max).collect();
    (!line.is_empty()).then_some(line)
}

pub struct SecretRequestTool {
    contract: ToolContract,
    requests: Arc<SecretRequests>,
    sessions: SessionStore,
}

impl SecretRequestTool {
    pub fn new(requests: Arc<SecretRequests>, sessions: SessionStore) -> Self {
        // No approval card: the tool's own card is the owner's decision, and the call changes nothing without his typing.
        let contract = ToolContract::read_only(
            "secret_request",
            "Ask the owner for a secret you need (a password, an API token). The owner types it into a masked card in KAgent's window; you never see it. \
             You get a reference, secret:<name>. Never ask for a secret in the chat, and never ask the owner to paste one.",
            json!({"type":"object","required":["name","reason"],"additionalProperties":false,"properties":{
                "name":{"type":"string","maxLength":40,"description":"a short name for it: a-z, 0-9, - and _"},
                "reason":{"type":"string","maxLength":200,"description":"one line the owner reads on the card: what it is for"}
            }}),
        );
        Self { contract, requests, sessions }
    }

}

/// The limit of a call: the wait for the owner, the time the keyring has to store, and half a minute. So the call is not cut,
/// and the conversation's slot not given to another card, while a store still runs.
pub fn limit_ms(wait: std::time::Duration) -> u64 {
    u64::try_from((wait + super::STORE_WAIT).as_millis()).unwrap_or(u64::MAX).saturating_add(30_000)
}

/// Only a turn the owner started at the window, in a top conversation that began as a chat (enforced in the tools, whatever was declared).
/// The conversation's origin is not enough: Telegram can go on in a conversation that began as a chat, and a captured page, a search
/// from the desktop and a review comment start turns in such a conversation with text the owner did not write.
pub async fn at_the_window(requests: &SecretRequests, sessions: &SessionStore, ctx: &ToolContext) -> bool {
    let attended = !matches!(current_source(), CallSource::Task | CallSource::Subagent);
    let local = kagent_core::audit::remote::words().is_none();
    let chat = matches!(sessions.meta(&ctx.session_id).await, Ok(m) if m.origin == SessionOrigin::Chat && m.parent.is_none());
    attended && local && chat && requests.owners_own(&ctx.session_id, &ctx.call_id) && !kagent_core::content_rule::unscoped()
}

#[async_trait]
impl Tool for SecretRequestTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, _input: &Value) -> CallAssessment {
        let mut a = CallAssessment::from_contract(&self.contract, "ask the owner for a secret".into(), "secret_request".into());
        // The call outlives the wait for the owner, whatever limit the model names: the card ends it, not the agent's clock.
        a.timeout_ms = Some(limit_ms(self.requests.wait));
        a
    }

    fn assess_for(&self, input: &Value, site: &CallSite<'_>) -> CallAssessment {
        self.requests.saw(site);
        self.assess(input)
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let Ok(args) = serde_json::from_value::<Args>(input) else { return Ok(ToolOutput::error(BAD_INPUT)) };
        let Some(reason) = one_line(&args.reason, 200).filter(|_| name_ok(&args.name)) else { return Ok(ToolOutput::error(BAD_INPUT)) };
        if !at_the_window(&self.requests, &self.sessions, &ctx).await {
            return Ok(ToolOutput::error(AT_THE_WINDOW));
        }
        Ok(match self.requests.ask(&ctx.session_id, &args.name, &reason, &ctx.cancel).await {
            Asked::Stored => ToolOutput::ok(format!("stored: secret:{}", args.name)),
            Asked::NotGiven => ToolOutput::error(NOT_GIVEN),
            Asked::NoKeyring => ToolOutput::error(NO_KEYRING),
            Asked::Failed => ToolOutput::error(FAILED),
            Asked::Busy => ToolOutput::error(BUSY),
        })
    }
}
