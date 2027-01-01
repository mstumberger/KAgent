//! The goal of a conversation (session-goal.md): what is stored with it, and `goal_end`, the one tool a model has for it. Only the
//! owner's routes in the daemon make a goal active; nothing here can.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::todo::TodoAccess;
use crate::tool::{CallAssessment, Tool, ToolContext, ToolContract, ToolOutput};

pub const MAX_TEXT: usize = 2000;
pub const MAX_REASON: usize = 300;
pub const DEFAULT_TURNS: u32 = 10;
pub const MAX_TURNS: u32 = 50;
pub const NO_GOAL: &str = "refused: this conversation has no active goal";
pub const BAD_INPUT: &str = "refused: give outcome \"done\" or \"blocked\" and a reason of one line, nothing else";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoalState {
    Active,
    Paused,
    Done,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    pub text: String,
    pub state: GoalState,
    /// Goal turns started so far; raised and saved before each one starts.
    pub turns: u32,
    pub max_turns: u32,
    /// A goal turn was started and its end is not stored yet: after a restart this says the turn was cut off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_turn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub set_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<DateTime<Utc>>,
}

impl Goal {
    pub fn active(&self) -> bool {
        self.state == GoalState::Active
    }

    /// Out of `active`, with why.
    pub fn end(&mut self, state: GoalState, reason: &str, now: DateTime<Utc>) {
        self.state = state;
        self.reason = Some(reason.to_string());
        self.ended_at = Some(now);
    }
}

/// Without what hides or reorders text and without line breaks, at most `max` characters; `None` when nothing is left.
pub fn one_line(text: &str, max: usize) -> Option<String> {
    let line: String = text.chars().map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c }).filter(|c| !crate::workflow::worktree::hides(*c) && !c.is_control()).collect();
    let line: String = line.trim().chars().take(max).collect();
    (!line.is_empty()).then_some(line)
}

/// The goal's text as the owner wrote it, without what hides or reorders text; `None` when empty or too long.
pub fn clean_text(text: &str) -> Option<String> {
    let clean: String = text.chars().filter(|c| *c == '\n' || (!crate::workflow::worktree::hides(*c) && !c.is_control())).collect();
    let clean = clean.trim().to_string();
    (!clean.is_empty() && clean.chars().count() <= MAX_TEXT).then_some(clean)
}

/// The message of a goal turn: the daemon's fixed words around the owner's goal.
pub fn turn_text(goal: &Goal) -> String {
    format!(
        "Continue working on the goal the owner set for this conversation.\n\nThe goal:\n{}\n\nThis is goal turn {} of {}. Nobody is at the window: anything that needs the owner's approval is refused. \
         When the goal is reached, call goal_end with outcome \"done\". When you cannot go on without the owner, call goal_end with outcome \"blocked\" and say what you need.",
        goal.text, goal.turns, goal.max_turns
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EndArgs {
    outcome: String,
    reason: String,
}

/// `goal_end`: the model says the goal of its conversation is done or blocked.
pub struct GoalEnd {
    contract: ToolContract,
    access: TodoAccess,
}

impl GoalEnd {
    pub fn new(access: TodoAccess) -> Self {
        // Read-only: it changes the state of the conversation's goal and nothing else, and it can only stop work.
        let contract = ToolContract::read_only(
            "goal_end",
            "End the goal the owner set for this conversation: outcome \"done\" when it is reached, \"blocked\" when you cannot go on without the owner. \
             After it no further turn starts by itself. It works only while the conversation has an active goal.",
            json!({"type":"object","required":["outcome","reason"],"additionalProperties":false,"properties":{
                "outcome":{"type":"string","enum":["done","blocked"]},
                "reason":{"type":"string","maxLength":MAX_REASON,"description":"one line: what was reached, or what you need from the owner"}
            }}),
        );
        Self { contract, access }
    }
}

#[async_trait]
impl Tool for GoalEnd {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, _input: &Value) -> CallAssessment {
        CallAssessment::from_contract(&self.contract, "end the goal".into(), "goal_end".into())
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let Ok(args) = serde_json::from_value::<EndArgs>(input) else { return Ok(ToolOutput::error(BAD_INPUT)) };
        let state = match args.outcome.as_str() {
            "done" => GoalState::Done,
            "blocked" => GoalState::Blocked,
            _ => return Ok(ToolOutput::error(BAD_INPUT)),
        };
        let Some(reason) = one_line(&args.reason, MAX_REASON) else { return Ok(ToolOutput::error(BAD_INPUT)) };
        let agent = self.access.agent()?;
        let ended = agent
            .change_goal(&ctx.session_id, |goal| match goal {
                Some(goal) if goal.active() => {
                    goal.end(state, &reason, Utc::now());
                    true
                }
                _ => false,
            })
            .await?;
        Ok(if ended { ToolOutput::ok(format!("The goal is {}. No further turn starts by itself.", args.outcome)) } else { ToolOutput::error(NO_GOAL) })
    }
}
