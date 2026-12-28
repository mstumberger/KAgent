//! `network_quarantine` and `network_release` (docs/specs/network-guard.md sections 11 and 21.6): the same functions as the owner's
//! routes, asked by a model. Both always ask with a card (never rememberable), are refused when the switch is off before any request,
//! and are read back by voice (section 13.4). The device is untrusted text: it appears in answers only cleaned. `guard_pause` (N7,
//! S-08) pauses the detection rules: it never touches the router and asks with a plain question.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use kagent_core::tool::{CallAssessment, OutcomeLookup, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

use super::actions::{self, Who};
use super::clean::{line, HOST};
use super::{quarantine, BlockRequest};
use crate::net::Net;

pub struct QuarantineTool {
    contract: ToolContract,
    net: Arc<Net>,
}

pub fn all(net: Arc<Net>) -> Vec<Arc<dyn Tool>> {
    let q = ToolContract::read_only("network_quarantine", "Quarantine one device of the home network at the router for a limited time: the router drops its traffic to everything but itself. Always asks; undoable. Refused for this PC, the router, its gateway and DNS, public addresses, and while the owner has blocking switched off.", json!({"type":"object","required":["device"],"properties":{"device":{"type":"string","description":"IP, MAC or a host name that is exactly one device"},"minutes":{"type":"integer","description":"how long, default 60; at most the owner's maxDays"},"reason":{"type":"string","description":"short reason, stored on the router entry"}}})).mutating(SideEffect::Network, Risk::High);
    let r = ToolContract::read_only("network_release", "Release a quarantined device: remove KAgent's quarantine entry for it (entries KAgent did not make are left). Always asks.", json!({"type":"object","required":["device"],"properties":{"device":{"type":"string","description":"IP, MAC or a host name that is exactly one device"}}})).mutating(SideEffect::Network, Risk::Medium);
    let p = ToolContract::read_only("guard_pause", "Pause the network guard's detection rules (no new network alerts) for 1 to 480 minutes. It never touches the router and blocks nothing. Always asks.", json!({"type":"object","required":["minutes"],"properties":{"minutes":{"type":"integer","description":"1 to 480"}}})).mutating(SideEffect::System, Risk::Low);
    vec![Arc::new(QuarantineTool { contract: q, net: net.clone() }) as Arc<dyn Tool>, Arc::new(QuarantineTool { contract: r, net: net.clone() }), Arc::new(QuarantineTool { contract: p, net })]
}

fn refused(why: &str) -> ToolOutput {
    ToolOutput::not_done(&format!("refused: {}", line(why, 600)), "tell the owner why it was refused; do not try another device or duration to get around it")
}

#[async_trait]
impl Tool for QuarantineTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        if self.contract.name == "guard_pause" {
            let minutes = input.get("minutes").and_then(Value::as_i64).unwrap_or(0);
            let summary = format!("pause the network guard's alerts for {}", super::readback::spoken(minutes.max(0) as u64 * 60));
            let mut a = CallAssessment::from_contract(&self.contract, summary, "guard_pause".into());
            a.always_ask = true; // a plain question, never remembered (S-08)
            a.widens = true; // the guard's eyes are off: `/api/netguard/pause` (remote.md section 9.2)
            return a;
        }
        let who = line(input.get("device").and_then(Value::as_str).unwrap_or(""), HOST);
        let summary = format!("{} {who}", self.contract.name).trim().to_string();
        let mut a = CallAssessment::from_contract(&self.contract, summary.clone(), summary);
        a.always_ask = true; // containment is never remembered (network-guard.md S-01)
        super::readback::mark(&mut a, &self.net, &self.contract.name, input);
        a
    }
    /// A quarantine whose answer was lost is looked up in the router's list before it is asked again (agent-loop.md B.4). A release is
    /// not: a repeat removes nothing more.
    fn outcome(&self, input: &Value) -> Option<OutcomeLookup> {
        if self.contract.name != "network_quarantine" {
            return None;
        }
        let device = input.get("device").and_then(Value::as_str).unwrap_or_default().trim().to_lowercase();
        Some(OutcomeLookup { what: format!("the quarantine of {}", line(&device, HOST)), lookup: "router_lists with list kagent-quarantine".into(), tools: vec!["router_lists".into(), "network_blocks".into()], identity: device })
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let net = &self.net;
        let text = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let who = Who { by: "agent", session_id: ctx.session_id.clone(), call_id: ctx.call_id.clone() };
        let device = text("device");
        if self.contract.name == "guard_pause" {
            let Some(minutes) = input.get("minutes").and_then(Value::as_i64).filter(|m| (1..=super::owner::MAX_PAUSE_MINUTES).contains(m)) else {
                return Ok(refused("minutes is a whole number from 1 to 480"));
            };
            return Ok(match super::owner::pause_by(net, minutes, "agent") {
                Ok(_) => ToolOutput::ok(format!("the network guard's alerts are paused for {}; the router is not changed", super::readback::spoken(minutes as u64 * 60))),
                Err(why) => refused(&why),
            });
        }
        let out = if self.contract.name == "network_quarantine" {
            let minutes = match input.get("minutes") {
                None | Some(Value::Null) => None,
                Some(m) => match m.as_i64() {
                    Some(m) => Some(m),
                    None => return Ok(refused("minutes must be a whole number")),
                },
            };
            let req = BlockRequest { address: device.clone(), minutes, timeout: None, reason: text("reason"), alert_id: None };
            quarantine::quarantine(net, &device, &req, &who).await
        } else {
            match quarantine::resolve(net, &device) {
                Ok(ip) => actions::release(net, &ip.to_string(), false, &who).await,
                Err(e) => Err(e),
            }
        };
        Ok(match out {
            Ok(d) if d.ok => ToolOutput::ok(d.text),
            Ok(d) => ToolOutput::error(d.text),
            Err(why) => refused(&why),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_quarantine_names_its_lookup_and_a_release_has_none() {
        let r = crate::net::guard::tests::rig(true).await;
        let tools = all(r.net.clone());
        let l = tools[0].outcome(&json!({"device": " Laptop\u{202e} "})).unwrap();
        assert!(l.tools.contains(&"router_lists".to_string()) && l.lookup.contains("kagent-quarantine") && !l.what.contains('\u{202e}'), "{l:?}");
        assert!(tools[1].outcome(&json!({"device": "laptop"})).is_none(), "a second release removes nothing more");
    }
}
