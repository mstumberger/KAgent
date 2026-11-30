//! A connection to a server at an address, and the Test of the page (mcp-client.md section 8.4): connect, list, say what it is, change
//! nothing.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;

use async_trait::async_trait;
use reqwest::Url;
use serde_json::Value;

use super::config::{Kind, ServerConfig};
use super::http_wire::{Admit, HttpWire};
use super::remote;
use super::session::Client;
use super::untrusted;
use super::Mcp;

/// No rule and no lookup: the request goes where the URL says. Only for the tests of the transport itself.
pub struct Open;

#[async_trait]
impl Admit for Open {
    async fn admit(&self, _url: &Url, _local: bool) -> Result<Vec<SocketAddr>, String> {
        Ok(Vec::new())
    }
}

/// The client of an `http` entry; `values` are its header values.
pub fn http_client(cfg: &ServerConfig, values: &BTreeMap<String, String>, admit: Arc<dyn Admit>, max_line: usize) -> Result<Arc<Client>, String> {
    let url = remote::check_url(&cfg.url, cfg.local)?;
    let wire = HttpWire::new(url, cfg.local, values, admit, max_line)?;
    Ok(Client::with_wire(Box::new(wire)))
}

/// What a Test found out.
#[derive(Debug, Clone, PartialEq)]
pub struct TestReport {
    pub transport: &'static str,
    pub server_name: String,
    pub server_version: String,
    pub tools: usize,
}

impl Mcp {
    /// Connect to an entry, list its tools and end the connection. Nothing is saved, started or switched on, and the state of a
    /// saved server of the same name does not move.
    pub async fn test(&self, cfg: &ServerConfig, values: &BTreeMap<String, String>) -> Result<TestReport, String> {
        if cfg.kind != Kind::Http {
            return Err("only a server at an address can be tested without starting it".into());
        }
        cfg.check()?;
        let limits = &self.deps.limits;
        let client = http_client(cfg, values, self.deps.admit.clone(), limits.max_line)?;
        let run = async {
            let init = client.initialize(limits.init).await.map_err(|e| e.text().to_string())?;
            let tools = client.list_tools(limits.list).await.map_err(|e| e.text().to_string())?;
            let info = |key: &str| init.pointer(&format!("/serverInfo/{key}")).and_then(Value::as_str).map(|t| untrusted::line(t, 80)).unwrap_or_default();
            Ok(TestReport { transport: client.transport(), server_name: info("name"), server_version: info("version"), tools: tools.len() })
        };
        let report: Result<TestReport, String> = run.await;
        client.close().await;
        client.fail("the test ended");
        report.map_err(|e| self.redact(&e))
    }
}
