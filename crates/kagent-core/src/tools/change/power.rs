//! The `power_profile` tool (moved from change.rs).

use async_trait::async_trait;
use serde_json::{json, Value};

use super::super::exec::exec;
use super::super::privop::record_user;
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

pub struct PowerProfile {
    contract: ToolContract,
}

impl PowerProfile {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "power_profile",
                "Get or set the power profile (power-profiles-daemon): power-saver, balanced, performance. No root needed; undoable.",
                json!({"type":"object","required":["action"],"properties":{
                    "action":{"type":"string","enum":["get","set"]},
                    "profile":{"type":"string","enum":["power-saver","balanced","performance"]}
                }}),
            )
            .mutating(SideEffect::System, Risk::Low),
        }
    }
}

impl Default for PowerProfile {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for PowerProfile {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let action = input.get("action").and_then(Value::as_str).unwrap_or("get");
        let profile = input.get("profile").and_then(Value::as_str).unwrap_or("");
        let summary = format!("power profile {action} {profile}");
        let a = CallAssessment::from_contract(&self.contract, summary.trim().to_string(), format!("power_profile {action}"));
        if action == "get" { a.as_read_only() } else { a }
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let current = exec(&ctx, &["powerprofilesctl", "get"]).run().await?.stdout.trim().to_string();
        match input.get("action").and_then(Value::as_str) {
            Some("set") => {
                let Some(p) = input.get("profile").and_then(Value::as_str).filter(|p| ["power-saver", "balanced", "performance"].contains(p)) else {
                    return Ok(ToolOutput::error("profile must be power-saver, balanced or performance"));
                };
                let r = exec(&ctx, &["powerprofilesctl", "set", p]).run().await?;
                let after = exec(&ctx, &["powerprofilesctl", "get"]).run().await?.stdout.trim().to_string();
                let undo = (!current.is_empty() && current != p).then(|| json!({"kind": "user", "action": "command", "argv": ["powerprofilesctl", "set", current]}));
                record_user(&ctx, "power_profile", &format!("power profile -> {p}"), json!({"kind": "user", "action": "command", "argv": ["powerprofilesctl", "set", p]}), r.success(), undo, Some(current), Some(after), &r.render())
            }
            _ => Ok(ToolOutput::ok(format!("current power profile: {current}"))),
        }
    }
}
