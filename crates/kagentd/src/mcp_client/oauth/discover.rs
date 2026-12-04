//! Discovery (mcp-client.md section 9.4), only on the owner's press: the probe without a token, the `WWW-Authenticate` of its `401`,
//! the protected resource metadata on the server's own origin (2025-06-18) or the base URL (2025-03-26), and the authorization server's
//! metadata. Before the first request to an origin other than the server's own, and before the browser is ever opened, the owner says
//! yes (`Step::Confirm`).

use reqwest::{Method, Url};
use serde_json::{json, Map, Value};

use super::canon::{self, canonical_resource, endpoint, origin_of, parse_challenge, Challenge};
use super::fetch::{json_object, text, texts, Body, Net, NetError};
use super::{Meta, Record};
use crate::mcp_client::config::{Kind, ServerConfig};
use crate::mcp_client::remote::{self, is_local_host};
use crate::mcp_client::{untrusted, Mcp};

/// What the start of a sign-in answers before the browser.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// The owner must say yes to these origins first.
    Confirm(Confirm),
    /// Everything is known and approved.
    Ready(Meta),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Confirm {
    pub sentence: String,
    pub mcp_origin: String,
    /// Every origin the yes is for.
    pub origins: Vec<String>,
    /// Where the browser opens.
    pub auth_origin: String,
    /// Where tokens are fetched, when that is another origin than the browser's.
    pub token_origin: Option<String>,
    pub scopes: Vec<String>,
    /// Hosts among `origins` that are local names or addresses: they need the owner's tick.
    pub local_hosts: Vec<String>,
}

/// The owner's yes: the origins he was shown, and his "on my network".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Approve {
    pub origins: Vec<String>,
    pub local: bool,
}

/// The MCP-Protocol-Version sent while discovering the 2025-03-26 way (facts: SHOULD).
const OLD: &str = "2025-03-26";
const NEW: &str = "2025-06-18";

fn refused(e: NetError) -> String {
    e.text
}

/// The `401` of a request without a token, with what its `WWW-Authenticate` names.
pub async fn probe(net: &Net, cfg: &ServerConfig, url: &Url) -> Result<Challenge, String> {
    let init = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": NEW, "capabilities": {}, "clientInfo": {"name": "kagent", "version": env!("CARGO_PKG_VERSION")}}});
    let a = net.send(Method::POST, url, cfg.local, &[("accept", "application/json, text/event-stream")], Body::Json(init)).await.map_err(refused)?;
    match a.status {
        401 => {
            let values: Vec<String> = a.headers.get_all("www-authenticate").iter().filter_map(|v| v.to_str().ok()).map(str::to_string).collect();
            Ok(parse_challenge(&values))
        }
        200..=299 => Err("the server does not ask for a sign-in (it answered without one)".into()),
        s => Err(format!("the server answered HTTP {s} to a request without a token, not 401: it does not ask for a sign-in this way")),
    }
}

/// The scopes a sign-in asks for (9.9): the challenge's, else the resource metadata's, else none.
fn scopes_of(challenge: &Challenge, prm: Option<&Map<String, Value>>) -> Vec<String> {
    if let Some(s) = &challenge.scope {
        return s.split_whitespace().filter(|w| w.len() <= 200).take(50).map(str::to_string).collect();
    }
    prm.and_then(|m| texts(m, "scopes_supported")).unwrap_or_default()
}

/// Where the issuer is: `(issuer as written, its URL, scopes, version)`.
async fn find_issuer(net: &Net, cfg: &ServerConfig, url: &Url, resource: &str, challenge: &Challenge, http_loopback: bool) -> Result<(String, Url, Vec<String>, &'static str), String> {
    let Some(prm_raw) = &challenge.resource_metadata else {
        // 2025-03-26: the server URL without its path.
        let base = origin_of(url);
        let issuer = Url::parse(&base).map_err(|_| "the server's address has no base".to_string())?;
        canon::endpoint_ok(&issuer, http_loopback, "address")?;
        return Ok((base, issuer, scopes_of(challenge, None), OLD));
    };
    let prm_url = Url::parse(prm_raw).map_err(|_| "the server named its metadata with something that is not an address".to_string())?;
    if origin_of(&prm_url) != origin_of(url) {
        return Err(format!("the server named its metadata at another address ({}); KAgent fetches nothing there unseen", untrusted::line(&origin_of(&prm_url), 120)));
    }
    let a = net.get_json(&prm_url, cfg.local, &[]).await.map_err(refused)?;
    if a.status != 200 {
        return Err(format!("the server's resource metadata answered HTTP {}", a.status));
    }
    let prm = json_object(&a, "resource metadata of the server")?;
    if let Some(said) = prm.get("resource") {
        let said = said.as_str().ok_or("the resource metadata's resource is not text")?;
        if canonical_resource(said).ok().as_deref() != Some(resource) {
            return Err(format!("the resource metadata is for {}, not for this server ({resource})", untrusted::line(said, 120)));
        }
    }
    let servers = prm.get("authorization_servers").and_then(Value::as_array).ok_or("the resource metadata names no authorization server (authorization_servers)")?;
    let first = servers.first().and_then(Value::as_str).ok_or("the resource metadata names no authorization server (authorization_servers)")?;
    let issuer = endpoint(first, http_loopback, "address")?;
    Ok((first.to_string(), issuer, scopes_of(challenge, Some(&prm)), NEW))
}

/// The metadata's endpoints, checked (9.4 step 6). `None` for the 2025-03-26 fallbacks.
fn check_metadata(m: &Map<String, Value>, issuer: &str, version: &str, http_loopback: bool) -> Result<Meta, String> {
    let said = text(m, "issuer", 2048).ok_or("the sign-in server's metadata has no issuer")?;
    let same = if version == OLD { said.trim_end_matches('/') == issuer.trim_end_matches('/') } else { said == issuer };
    if !same {
        return Err(format!("the sign-in server's metadata says it is {}, but it was fetched for {}: refused", untrusted::line(&said, 120), untrusted::line(issuer, 120)));
    }
    if let Some(methods) = m.get("code_challenge_methods_supported") {
        let ok = methods.as_array().is_some_and(|a| a.iter().any(|v| v.as_str() == Some("S256")));
        if !ok {
            return Err("the sign-in server does not offer PKCE with S256, which KAgent requires".into());
        }
    }
    let need = |key: &str, what: &str| -> Result<String, String> {
        let raw = text(m, key, 2048).ok_or_else(|| format!("the sign-in server's metadata has no {key}"))?;
        endpoint(&raw, http_loopback, what).map(|u| u.to_string())
    };
    let maybe = |key: &str, what: &str| -> Result<Option<String>, String> {
        match text(m, key, 2048) {
            Some(raw) => endpoint(&raw, http_loopback, what).map(|u| Some(u.to_string())),
            None => Ok(None),
        }
    };
    Ok(Meta {
        issuer: said,
        authorization_endpoint: need("authorization_endpoint", "authorization endpoint")?,
        token_endpoint: need("token_endpoint", "token endpoint")?,
        registration_endpoint: maybe("registration_endpoint", "registration endpoint")?,
        revocation_endpoint: maybe("revocation_endpoint", "revocation endpoint")?,
        ..Default::default()
    })
}

/// The origins a sign-in with this metadata reaches, the issuer's first.
pub fn origins_of(meta: &Meta) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in [Some(&meta.issuer), Some(&meta.authorization_endpoint), Some(&meta.token_endpoint), meta.registration_endpoint.as_ref(), meta.revocation_endpoint.as_ref()].into_iter().flatten() {
        if let Ok(u) = Url::parse(raw) {
            let o = origin_of(&u);
            if !out.contains(&o) {
                out.push(o);
            }
        }
    }
    out
}

fn confirm(name: &str, mcp_origin: &str, origins: Vec<String>, auth_origin: String, token_origin: Option<String>, scopes: Vec<String>) -> Step {
    let local_hosts = origins.iter().filter(|o| o.as_str() != mcp_origin).filter_map(|o| Url::parse(o).ok()).filter_map(|u| crate::web::guard::host_of(&u)).filter(|h| is_local_host(h)).collect();
    let mut sentence = format!("Server {name} at {mcp_origin} asks you to sign in at {auth_origin}. KAgent will open your browser there.");
    if let Some(t) = &token_origin {
        sentence.push_str(&format!(" Tokens are fetched from {t}."));
    }
    Step::Confirm(Confirm { sentence, mcp_origin: mcp_origin.to_string(), origins, auth_origin, token_origin, scopes, local_hosts })
}

impl Mcp {
    pub(crate) fn oauth_net(&self) -> Net {
        Net { admit: self.deps.admit.clone() }
    }

    /// The entry of a server that can be signed in to: an address.
    pub(crate) fn oauth_entry(&self, name: &str) -> Result<(ServerConfig, Url), String> {
        let cfg = self.server_config(name).ok_or_else(|| format!("no MCP server '{name}'"))?;
        if cfg.kind != Kind::Http {
            return Err("only a server at an address is signed in to; a program on this machine takes its secrets from its environment".into());
        }
        let url = remote::check_url(&cfg.url, cfg.local)?;
        Ok((cfg, url))
    }

    /// Discovery up to the point where the browser could open: `Confirm` when the owner must say yes first, else the metadata.
    pub async fn oauth_prepare(&self, name: &str, approve: Option<Approve>) -> Result<Step, String> {
        let (cfg, url) = self.oauth_entry(name)?;
        let mcp_origin = origin_of(&url);
        let resource = canonical_resource(&cfg.url)?;
        let lb = self.oauth.http_loopback();
        let mut record = self
            .oauth
            .update(name, |r| {
                if r.mcp_origin != mcp_origin {
                    r.approved.clear();
                    r.auth_local = false;
                    r.mcp_origin = mcp_origin.clone();
                }
                if let Some(a) = &approve {
                    for o in &a.origins {
                        if Url::parse(o).is_ok_and(|u| origin_of(&u) == *o) && !r.approved.contains(o) {
                            r.approved.push(o.clone());
                        }
                    }
                    r.auth_local = a.local;
                }
                r.clone()
            })
            .await?;
        let net = self.oauth_net();
        let challenge = probe(&net, &cfg, &url).await?;
        let (issuer_raw, issuer, scopes, version) = find_issuer(&net, &cfg, &url, &resource, &challenge, lb).await?;
        let issuer_origin = origin_of(&issuer);
        if issuer_origin != mcp_origin && !record.approved.contains(&issuer_origin) {
            return Ok(confirm(name, &mcp_origin, vec![issuer_origin.clone()], issuer_origin, None, scopes));
        }
        let local = |o: &str, r: &Record| if o == mcp_origin { cfg.local } else { r.auth_local };
        let at = canon::well_known(&issuer);
        let extra: Vec<(&str, &str)> = if version == OLD { vec![("mcp-protocol-version", OLD)] } else { Vec::new() };
        let mut meta = match net.get_json(&at, local(&issuer_origin, &record), &extra).await {
            Err(e) if e.local => return self.ask_local_again(name, &mcp_origin, &issuer_origin, scopes, &mut record).await,
            Err(e) => return Err(e.text),
            Ok(a) if a.status == 404 && version == OLD => {
                let base = issuer_raw.trim_end_matches('/');
                Meta { issuer: issuer_raw.clone(), authorization_endpoint: format!("{base}/authorize"), token_endpoint: format!("{base}/token"), registration_endpoint: Some(format!("{base}/register")), fallback: true, ..Default::default() }
            }
            Ok(a) if a.status != 200 => return Err(format!("the sign-in server's metadata answered HTTP {}", a.status)),
            Ok(a) => check_metadata(&json_object(&a, "sign-in server's metadata")?, &issuer_raw, version, lb)?,
        };
        meta.resource = resource;
        meta.scopes = scopes;
        meta.version = version.to_string();
        let origins = origins_of(&meta);
        if origins.iter().any(|o| !record.approved.contains(o)) {
            let auth = Url::parse(&meta.authorization_endpoint).map(|u| origin_of(&u)).unwrap_or_default();
            let token = Url::parse(&meta.token_endpoint).map(|u| origin_of(&u)).ok().filter(|t| *t != auth);
            return Ok(confirm(name, &mcp_origin, origins, auth, token, meta.scopes.clone()));
        }
        Ok(Step::Ready(meta))
    }

    /// The guard refused a local address of an approved origin the owner did not tick: the yes is taken back, so the confirmation is
    /// shown again with the tick.
    async fn ask_local_again(&self, name: &str, mcp_origin: &str, origin: &str, scopes: Vec<String>, record: &mut Record) -> Result<Step, String> {
        let o = origin.to_string();
        self.oauth.update(name, |r| r.approved.retain(|a| *a != o)).await?;
        record.approved.retain(|a| a != origin);
        let Step::Confirm(mut c) = confirm(name, mcp_origin, vec![origin.to_string()], origin.to_string(), None, scopes) else { unreachable!() };
        if c.local_hosts.is_empty() {
            c.local_hosts = Url::parse(origin).ok().and_then(|u| crate::web::guard::host_of(&u)).into_iter().collect();
        }
        Ok(Step::Confirm(c))
    }
}
