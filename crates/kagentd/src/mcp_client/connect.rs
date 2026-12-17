//! A connection to a server at an address, and the Test of the page (mcp-client.md section 8.4): connect, list, say what it is, change
//! nothing.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;

use super::config::{Kind, ServerConfig};
use super::config::Auth;
use super::http_wire::{Admit, Bearer, HttpWire};
use super::remote;
use super::session::Client;
use super::untrusted;
use super::Mcp;

/// No rule and no lookup: the request goes where the URL says. Only for the tests of the transport itself.
#[cfg(test)]
pub struct Open;

#[cfg(test)]
#[async_trait::async_trait]
impl Admit for Open {
    async fn admit(&self, _url: &reqwest::Url, _local: bool) -> Result<Vec<std::net::SocketAddr>, String> {
        Ok(Vec::new())
    }
}

/// The client of an `http` entry; `values` are its header values, `bearer` the token of a signed-in server.
pub fn http_client(cfg: &ServerConfig, values: &BTreeMap<String, String>, admit: Arc<dyn Admit>, bearer: Option<Arc<dyn Bearer>>, max_line: usize) -> Result<Arc<Client>, String> {
    let url = remote::check_url(&cfg.url, cfg.local)?;
    let wire = HttpWire::new(url, cfg.local, values, admit, bearer, max_line)?;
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
    pub async fn test(self: &Arc<Self>, cfg: &ServerConfig, values: &BTreeMap<String, String>) -> Result<TestReport, String> {
        if cfg.kind != Kind::Http {
            return Err("only a server at an address can be tested without starting it".into());
        }
        cfg.check()?;
        let limits = &self.deps.limits;
        // A saved server that is signed in to is tested with its token; an unsaved entry has none.
        let saved = self.server_config(&cfg.name).is_some_and(|s| s.auth == Auth::Oauth && s.url == cfg.url);
        let bearer = saved.then(|| self.bearer_of(&cfg.name));
        let client = http_client(cfg, values, self.deps.admit.clone(), bearer, limits.max_line)?;
        let run = async {
            let init = client.initialize(limits.init).await.map_err(|e| e.text().to_string())?;
            let tools = client.list_tools(limits.list).await.map_err(|e| e.text().to_string())?;
            let info = |key: &str| init.pointer(&format!("/serverInfo/{key}")).and_then(Value::as_str).map(|t| untrusted::line(t, 80)).unwrap_or_default();
            Ok(TestReport { transport: client.transport(), server_name: info("name"), server_version: info("version"), tools: tools.len() })
        };
        let report: Result<TestReport, String> = run.await;
        client.close().await;
        client.fail("the test ended");
        report.map_err(|e| match super::oauth::sign_in_reason(&e) {
            Some(why) => format!("{why}: sign in on the server's card (or: kagent mcp login {})", cfg.name),
            None => self.redact(&e),
        })
    }
}
