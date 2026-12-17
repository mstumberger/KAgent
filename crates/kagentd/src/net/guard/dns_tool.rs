//! `dns_queries` (docs/specs/network-guard.md section 23.6): the DNS questions one device asked during the sessions the owner ran.
//! Read only and fenced; every name is the network's text and is cleaned. No tool starts or stops a session.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use kagent_core::tool::{CallAssessment, Tool, ToolContext, ToolContract, ToolOutput};

use super::clean::{fenced, line, DNS, HOST};
use super::dnsparse::type_name;
use super::view;
use crate::net::Net;

/// At most this many questions in one answer.
const MAX_LINES: usize = 200;

pub struct DnsQueries {
    contract: ToolContract,
    net: Arc<Net>,
}

pub fn tool(net: Arc<Net>) -> Arc<dyn Tool> {
    let contract = ToolContract::read_only(
        "dns_queries",
        "The DNS names one device of the home network asked for, from the short sessions of the router's sniffer the owner started on the Network view (kept 24 hours). Read only: it never starts a session. Names are data from the network.",
        json!({"type":"object","required":["device"],"properties":{"device":{"type":"string","description":"IP, MAC or a host name that is exactly one device"},"minutes":{"type":"integer","description":"how far back, default 60, at most 1440"}}}),
    );
    Arc::new(DnsQueries { contract, net })
}

fn clock(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0).map(|t| t.with_timezone(&chrono::Local).format("%H:%M:%S").to_string()).unwrap_or_default()
}

#[async_trait]
impl Tool for DnsQueries {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let summary = format!("dns_queries {}", line(input.get("device").and_then(Value::as_str).unwrap_or(""), 60)).trim().to_string();
        CallAssessment::from_contract(&self.contract, summary.clone(), summary)
    }
    async fn call(&self, input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let net = &self.net;
        let device = input.get("device").and_then(Value::as_str).unwrap_or("");
        let minutes = input.get("minutes").and_then(Value::as_i64).unwrap_or(60).clamp(1, 1440);
        let ip = match view::resolve(net, device) {
            Ok(ip) => ip.to_string(),
            Err(why) => return Ok(ToolOutput::error(line(&why, 400))),
        };
        let since = chrono::Utc::now().timestamp() - minutes * 60;
        let (rows, total) = net.guard.sniff.store.as_ref().map(|s| s.rows(&ip, since, MAX_LINES)).unwrap_or_default();
        let cfg = net.guard.detect().dns;
        let state = net.guard.sniff.state.lock().unwrap().clone();
        let mut out = Vec::new();
        if state.running && state.device == ip {
            out.push(format!("a session for {ip} runs now (until {})", clock(state.until)));
        }
        if rows.is_empty() {
            out.push(if !cfg.enabled {
                "Per-device DNS is off. Only the owner switches it on and starts a session, on the DNS card of the Network view; KAgent never starts one by itself.".to_string()
            } else {
                format!("no DNS question of {} in the last {minutes} minutes (only the sessions the owner started are seen; DNS over HTTPS never is)", line(&ip, HOST))
            });
            return Ok(ToolOutput::ok(fenced(&out)));
        }
        out.push(format!("{total} DNS questions of {ip} in the last {minutes} minutes, newest last"));
        for r in rows.iter().rev() {
            out.push(format!("{} {} {}", clock(r.ts), line(&r.name, DNS), type_name(r.qtype)));
        }
        if total > rows.len() {
            out.push(format!("and {} more", total - rows.len()));
        }
        Ok(ToolOutput::ok(fenced(&out)))
    }
}
