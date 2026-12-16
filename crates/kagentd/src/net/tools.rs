//! Router tools for the agent (docs/specs/tools.md section 11) and /api/net handlers.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use kagent_core::tool::{CallAssessment, OutcomeLookup, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

use super::guard::actions::{self, Who};
use super::guard::clean::{self, fenced, line, FENCE, HOST, LOG, OTHER};
use super::guard::BlockRequest;
use super::Net;

fn who(ctx: &ToolContext) -> Who {
    Who { by: "agent", session_id: ctx.session_id.clone(), call_id: ctx.call_id.clone() }
}

/// A list name for `router_lists`: letters, digits, `-`, `_`, `.`, at most 64 (S-17); it is also percent-encoded.
fn valid_list(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// A block the guard refused: nothing was sent to the router (network-guard.md section 5.1).
fn refused(why: &str) -> ToolOutput {
    ToolOutput::not_done(&format!("refused: {why}"), "tell the owner why it was refused; do not try another target or duration to get around it")
}

pub struct RouterTool {
    contract: ToolContract,
    net: Arc<Net>,
}

fn ro(name: &str, desc: &str, schema: Value) -> ToolContract {
    ToolContract::read_only(name, desc, schema)
}

pub fn all(net: Arc<Net>) -> Vec<Arc<dyn Tool>> {
    let mk = |contract: ToolContract| Arc::new(RouterTool { contract, net: net.clone() }) as Arc<dyn Tool>;
    let mut tools = vec![
        mk(ro("router_status", "MikroTik router: model, version, uptime, CPU, memory, interfaces with traffic counters, connection count.", json!({"type":"object","properties":{}}))),
        mk(ro("lan_devices", "Devices on the LAN (router DHCP leases + ARP) with first/last seen from KAgent's history.", json!({"type":"object","properties":{}}))),
        mk(ro("router_log", "Recent router log lines (logins, DHCP, firewall), optional text filter.", json!({"type":"object","properties":{"grep":{"type":"string"},"limit":{"type":"integer"}}}))),
        mk(ro("router_lists", "Router firewall address lists (scanners, kagent-block, ...).", json!({"type":"object","properties":{"list":{"type":"string"}}}))),
        mk(ro("traffic_top", "Top traffic from Traffic Flow: per device or whole LAN, last N minutes: remote address, port, bytes.", json!({"type":"object","properties":{"device":{"type":"string","description":"LAN IP; omit for all"},"minutes":{"type":"integer","description":"default 60"}}}))),
        mk(ro("router_block_ip", "Block a public IP (or a prefix up to /24) at the router, in the address list kagent-block, for a limited time. Always asks; undoable. Refused for the router, its gateway and DNS, this PC, LAN and private addresses, and while the owner has blocking switched off.", json!({"type":"object","required":["address"],"properties":{"address":{"type":"string"},"minutes":{"type":"integer","description":"how long, default 60; at most the owner's maxDays"},"timeout":{"type":"string","description":"older form of minutes, like 90m or 1d"},"reason":{"type":"string","description":"short reason, stored on the router entry"}}}))
            .mutating(SideEffect::Network, Risk::High)),
        mk(ro("router_unblock_ip", "Remove KAgent's block of an IP from the router block list (entries KAgent did not make are left). Always asks.", json!({"type":"object","required":["address"],"properties":{"address":{"type":"string"}}}))
            .mutating(SideEffect::Network, Risk::Medium)),
    ];
    // The read-only tools of the group `network` (network-guard.md section 11).
    tools.extend(super::guard::tools::all(net.clone()));
    // The owner's containment tools of the same group (section 21.6): they ask with a card and are refused while blocking is off.
    tools.extend(super::guard::qtools::all(net.clone()));
    // Which device asked for which name (section 23.6): read only.
    tools.push(super::guard::dns_tool::tool(net.clone()));
    // This PC's own traffic for a few seconds, through the root helper (section 24): the daemon never opens a packet socket.
    tools.push(Arc::new(kagent_core::tools::net_capture::NetCapture::new()));
    tools
}

#[async_trait]
impl Tool for RouterTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let addr = input.get("address").and_then(Value::as_str).unwrap_or("");
        let summary = format!("{} {addr}", self.contract.name).trim().to_string();
        let mut a = CallAssessment::from_contract(&self.contract, summary.clone(), summary);
        if matches!(self.contract.name.as_str(), "router_block_ip" | "router_unblock_ip") {
            a.always_ask = true; // containment is never remembered (network-guard.md S-01)
            super::guard::readback::mark(&mut a, &self.net, &self.contract.name, input);
        }
        a
    }
    /// A block whose answer was lost is looked up in the router's list before it is asked again (agent-loop.md B.4). An unblock is not:
    /// a repeat removes nothing more.
    fn outcome(&self, input: &Value) -> Option<OutcomeLookup> {
        if self.contract.name != "router_block_ip" {
            return None;
        }
        let addr = input.get("address").and_then(Value::as_str).unwrap_or_default().trim().to_string();
        let shown = line(&addr, 64);
        Some(OutcomeLookup { what: format!("the block of {shown}"), lookup: "router_lists with list kagent-block".into(), tools: vec!["router_lists".into()], identity: addr })
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let net = &self.net;
        let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        match self.contract.name.as_str() {
            "router_status" => {
                let v = clean::value(&net.status().await);
                Ok(ToolOutput::ok(format!("{FENCE}\n{}", serde_json::to_string_pretty(&v).unwrap_or_default())))
            }
            "lan_devices" => {
                let devs = net.store.as_ref().map(|s| s.devices()).unwrap_or_default();
                if devs.is_empty() {
                    let live = super::mikrotik::lan_devices(&net.router.get("/ip/dhcp-server/lease").await.unwrap_or(Value::Null), &net.router.get("/ip/arp").await?);
                    let rows: Vec<String> = live.iter().map(|(m, i, h)| format!("{} {} {}", line(i, OTHER), line(m, OTHER), line(h, HOST))).collect();
                    return Ok(ToolOutput::ok(fenced(&rows)));
                }
                let rows: Vec<String> = devs
                    .iter()
                    .map(|d| format!("{} {} {} first {} last {}", line(d["ip"].as_str().unwrap_or(""), OTHER), line(d["mac"].as_str().unwrap_or(""), OTHER), line(d["hostname"].as_str().unwrap_or(""), HOST), fmt_ts(d["firstSeen"].as_i64()), fmt_ts(d["lastSeen"].as_i64())))
                    .collect();
                Ok(ToolOutput::ok(fenced(&rows)))
            }
            "router_log" => {
                let log = net.router.get("/log").await?;
                let grep = s("grep").to_lowercase();
                let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(60) as usize;
                let lines: Vec<String> = log.as_array().into_iter().flatten().filter_map(|e| {
                    let row = format!("{} [{}] {}", line(e["time"].as_str().unwrap_or(""), OTHER), line(e["topics"].as_str().unwrap_or(""), OTHER), line(e["message"].as_str().unwrap_or(""), LOG));
                    (grep.is_empty() || row.to_lowercase().contains(&grep)).then_some(row)
                }).collect();
                Ok(ToolOutput::ok(fenced(&lines[lines.len().saturating_sub(limit)..])))
            }
            "router_lists" => {
                let list = s("list");
                let v = if list.is_empty() {
                    net.router.get("/ip/firewall/address-list").await?
                } else if valid_list(&list) {
                    net.router.get_where("/ip/firewall/address-list", &[("list", list.as_str())]).await?
                } else {
                    return Ok(ToolOutput::error("list is a name of letters, digits, '-', '_' and '.' (at most 64)"));
                };
                let rows: Vec<String> = v.as_array().into_iter().flatten().map(|e| format!("{} {} timeout={} {}", line(e["list"].as_str().unwrap_or(""), OTHER), line(e["address"].as_str().unwrap_or(""), OTHER), line(e["timeout"].as_str().unwrap_or("-"), OTHER), line(e["comment"].as_str().unwrap_or(""), OTHER))).collect();
                Ok(ToolOutput::ok(fenced(&if rows.is_empty() { vec!["empty".to_string()] } else { rows })))
            }
            "traffic_top" => {
                let Some(store) = &net.store else { return Ok(ToolOutput::error("traffic store unavailable")) };
                let minutes = input.get("minutes").and_then(Value::as_i64).unwrap_or(60);
                let dev = s("device");
                let since = (chrono::Utc::now().timestamp() - minutes * 60) / super::BUCKET * super::BUCKET;
                let rows = store.top((!dev.is_empty()).then_some(dev.as_str()), since);
                if rows.is_empty() {
                    return Ok(ToolOutput::ok("no flow data yet (is Traffic Flow exporting to this PC?)"));
                }
                let rows: Vec<String> = rows.iter().map(|r| format!("{} -> {}:{} proto {} {:.1} MiB", line(r["device"].as_str().unwrap_or(""), OTHER), line(r["remote"].as_str().unwrap_or(""), OTHER), r["port"], r["proto"], r["bytes"].as_i64().unwrap_or(0) as f64 / 1048576.0)).collect();
                Ok(ToolOutput::ok(fenced(&rows)))
            }
            "router_block_ip" => {
                let minutes = match input.get("minutes") {
                    None | Some(Value::Null) => None,
                    Some(m) => match m.as_i64() {
                        Some(m) => Some(m),
                        None => return Ok(refused("minutes must be a whole number")),
                    },
                };
                let reason = if s("reason").is_empty() { s("comment") } else { s("reason") };
                let timeout = match input.get("timeout") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(t)) => Some(t.clone()),
                    Some(_) => return Ok(refused("timeout must be text like 90m or 1d; use minutes for a number")),
                };
                let req = BlockRequest { address: s("address"), minutes, timeout, reason, alert_id: None };
                match actions::block(net, &req, &who(&ctx)).await {
                    Ok(d) if d.ok => Ok(ToolOutput::ok(d.text)),
                    Ok(d) => Ok(ToolOutput::error(d.text)),
                    Err(why) => Ok(refused(&why)),
                }
            }
            "router_unblock_ip" => match actions::unblock(net, &s("address"), false, &who(&ctx)).await {
                Ok(d) if d.ok => Ok(ToolOutput::ok(d.text)),
                Ok(d) => Ok(ToolOutput::error(d.text)),
                Err(why) => Ok(ToolOutput::not_done(&format!("refused: {why}"), "tell the owner why it was refused")),
            },
            other => Ok(ToolOutput::error(format!("unknown router tool {other}"))),
        }
    }
}

fn fmt_ts(t: Option<i64>) -> String {
    t.and_then(|t| chrono::DateTime::from_timestamp(t, 0)).map(|d| d.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string()).unwrap_or_default()
}

pub mod http {
    use std::collections::HashMap;
    use std::sync::Arc;

    use axum::extract::{Query, State};
    use axum::response::{IntoResponse, Response};
    use axum::Json;
    use serde_json::{json, Value};

    use crate::net::mikrotik::RouterConfig;
    use crate::AppState;

    pub async fn status(State(st): State<Arc<AppState>>) -> Response {
        let cfg = st.net.router.cfg.lock().unwrap().clone();
        let configured = st.net.router.configured();
        let live = if configured { st.net.status().await } else { json!({"ok": false, "error": "not configured"}) };
        Json(json!({"configured": configured, "config": cfg, "router": live})).into_response()
    }

    /// Owner configures the router. Saving with a host pins the certificate on the first
    /// successful call (trust on first use).
    pub async fn configure(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
        let mut cfg: RouterConfig = serde_json::from_value(body.clone()).unwrap_or_default();
        if cfg.flow_port == 0 {
            cfg.flow_port = 2055;
        }
        let pass = body.get("password").and_then(Value::as_str).map(String::from);
        if let Some(p) = &pass {
            if let Err(e) = st.net.save_secret(p) {
                return (axum::http::StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": {"code": "internal", "message": e.to_string()}}))).into_response();
            }
        }
        st.net.router.set(cfg, pass);
        let live = st.net.status().await;
        // Persist (including the pinned fingerprint learned by the status call).
        let saved = st.net.router.cfg.lock().unwrap().clone();
        {
            let mut s = st.settings.write().unwrap();
            s.extra.insert("mikrotik".into(), serde_json::to_value(&saved).unwrap_or_default());
            let _ = s.save(&crate::paths::Paths::resolve().settings());
        }
        st.net.start();
        Json(json!({"config": saved, "router": live})).into_response()
    }

    pub async fn devices(State(st): State<Arc<AppState>>) -> Response {
        Json(st.net.store.as_ref().map(|s| s.devices()).unwrap_or_default()).into_response()
    }

    pub async fn top(State(st): State<Arc<AppState>>, Query(q): Query<HashMap<String, String>>) -> Response {
        let minutes: i64 = q.get("minutes").and_then(|m| m.parse().ok()).unwrap_or(60);
        let since = (chrono::Utc::now().timestamp() - minutes * 60) / crate::net::BUCKET * crate::net::BUCKET;
        let dev = q.get("device").map(String::as_str).filter(|d| !d.is_empty());
        Json(st.net.store.as_ref().map(|s| s.top(dev, since)).unwrap_or_default()).into_response()
    }

    /// The owner's unblock (the old undo command `kagentd router-unblock` too): through the guard, journaled and audited.
    pub async fn unblock(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
        let addr = body.get("address").and_then(Value::as_str).unwrap_or("");
        let also_unknown = body.get("alsoUnknown").and_then(Value::as_bool).unwrap_or(false);
        match crate::net::guard::actions::unblock(&st.net, addr, also_unknown, &crate::net::guard::actions::Who::owner()).await {
            Ok(d) if d.ok => Json(json!({"removed": d.removed, "leftUnknown": d.left_unknown})).into_response(),
            Ok(d) => (axum::http::StatusCode::BAD_GATEWAY, Json(json!({"error": {"code": "router", "message": d.text}}))).into_response(),
            Err(why) => (axum::http::StatusCode::BAD_REQUEST, Json(json!({"error": {"code": "refused", "message": why}}))).into_response(),
        }
    }
}
