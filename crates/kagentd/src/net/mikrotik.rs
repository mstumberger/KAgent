//! MikroTik RouterOS v7 REST client (`https://<router>/rest/...`). Self-signed router
//! certificates are accepted only when their SHA-256 matches the pinned fingerprint
//! (trust on first use: the owner's "connect" call pins it). Writes go through ONE function with an allowlist
//! (docs/specs/network-guard.md section 6): a `write` user can change anything on the router, so KAgent limits itself.

use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RouterConfig {
    pub host: String,
    pub user: String,
    pub fingerprint: String,
    pub flow_port: u16,
    pub honeypot_ip: String,
    pub trap_user: String,
    pub https: bool,
}

pub struct Router {
    pub cfg: Mutex<RouterConfig>,
    pass: Mutex<String>,
    http: reqwest::Client,
    /// Tests talk to a fake router over plain HTTP on loopback; the daemon never writes over HTTP (S-19).
    #[cfg(test)]
    pub plain_http_writes: std::sync::atomic::AtomicBool,
}

/// The address lists KAgent may write (S-16, O13).
pub const KAGENT_LISTS: [&str; 3] = ["kagent-block", "kagent-quarantine", "kagent-lockdown"];

/// A router `.id` as the router gives it: `*` and hex digits.
pub fn valid_id(id: &str) -> bool {
    id.len() >= 2 && id.len() <= 17 && id.starts_with('*') && id[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// The write allowlist (S-16): PUT an entry into a KAgent list, DELETE an entry by the router's id. Nothing else, ever (the sniffer's
/// three POSTs come with N9).
pub fn allowed_write(method: &str, path: &str, body: &Value) -> Result<(), String> {
    match method {
        "PUT" if path == "/ip/firewall/address-list" => {
            let Some(obj) = body.as_object() else { return Err("an address-list entry is a JSON object".into()) };
            if let Some(k) = obj.keys().find(|k| !["list", "address", "timeout", "comment"].contains(&k.as_str())) {
                return Err(format!("the field '{k}' is not written to the router"));
            }
            let list = obj.get("list").and_then(Value::as_str).unwrap_or("");
            if !KAGENT_LISTS.contains(&list) {
                return Err(format!("only KAgent's lists are written, not '{list}'"));
            }
            if obj.get("timeout").and_then(Value::as_str).is_none_or(str::is_empty) {
                return Err("an entry without a timeout would be permanent".into());
            }
            Ok(())
        }
        "DELETE" => match path.strip_prefix("/ip/firewall/address-list/") {
            Some(id) if valid_id(id) => Ok(()),
            _ => Err(format!("DELETE {path} is not allowed")),
        },
        _ => Err(format!("{method} {path} is not allowed: KAgent writes only its own address-list entries")),
    }
}

pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der).iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":")
}

impl Router {
    pub fn new(cfg: RouterConfig, pass: String) -> Self {
        let http = reqwest::Client::builder()
            .danger_accept_invalid_certs(true) // pinned below instead
            .tls_info(true)
            .timeout(Duration::from_secs(10))
            .build()
            .expect("http client");
        Self {
            cfg: Mutex::new(cfg),
            pass: Mutex::new(pass),
            http,
            #[cfg(test)]
            plain_http_writes: Default::default(),
        }
    }

    pub fn configured(&self) -> bool {
        let c = self.cfg.lock().unwrap();
        !c.host.is_empty() && !c.user.is_empty()
    }

    pub fn set(&self, cfg: RouterConfig, pass: Option<String>) {
        *self.cfg.lock().unwrap() = cfg;
        if let Some(p) = pass {
            *self.pass.lock().unwrap() = p;
        }
    }

    fn url(&self, path: &str) -> String {
        let c = self.cfg.lock().unwrap();
        format!("{}://{}/rest{}", if c.https { "https" } else { "http" }, c.host, path)
    }

    /// Verify (or, when unset, learn) the certificate fingerprint of this response.
    fn check_pin(&self, resp: &reqwest::Response) -> anyhow::Result<()> {
        let mut c = self.cfg.lock().unwrap();
        if !c.https {
            return Ok(());
        }
        let der = resp.extensions().get::<reqwest::tls::TlsInfo>().and_then(|i| i.peer_certificate()).map(|d| d.to_vec());
        let Some(der) = der else { anyhow::bail!("router sent no TLS certificate") };
        let fp = fingerprint(&der);
        if c.fingerprint.is_empty() {
            c.fingerprint = fp;
            return Ok(());
        }
        if c.fingerprint != fp {
            anyhow::bail!("router certificate changed (pinned {}, got {fp}): possible interception; re-pin in Settings if you replaced the certificate", c.fingerprint);
        }
        Ok(())
    }

    /// The router's text with the password and the Basic credential taken out (S-18), cleaned and cut at 300 characters.
    pub fn scrub(&self, text: &str) -> String {
        use base64::Engine;
        let pass = self.pass.lock().unwrap().clone();
        let user = self.cfg.lock().unwrap().user.clone();
        let mut out = text.to_string();
        if !pass.is_empty() {
            if pass.chars().count() < 3 {
                return "router error (details hidden)".into();
            }
            let basic = format!("{user}:{pass}");
            for secret in [base64::engine::general_purpose::STANDARD.encode(&basic), basic, pass] {
                out = out.replace(&secret, "<redacted>");
            }
        }
        let out = kagent_core::secrets::scrub(&out);
        super::guard::clean::line(&out, 300)
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> anyhow::Result<Value> {
        self.send_raw(req).await.map_err(|e| anyhow::anyhow!(self.scrub(&format!("{e:#}"))))
    }

    async fn send_raw(&self, req: reqwest::RequestBuilder) -> anyhow::Result<Value> {
        if !self.configured() {
            anyhow::bail!("MikroTik router not configured (Settings -> Network)");
        }
        let (user, pass) = (self.cfg.lock().unwrap().user.clone(), self.pass.lock().unwrap().clone());
        let resp = req.basic_auth(user, Some(pass)).send().await?;
        self.check_pin(&resp)?;
        let status = resp.status();
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            anyhow::bail!("router {status}: {}", body.get("detail").or(body.get("message")).and_then(Value::as_str).unwrap_or(""));
        }
        Ok(body)
    }

    /// A read of a fixed path. Values go through `get_where`, never into the path (S-17).
    pub async fn get(&self, path: &str) -> anyhow::Result<Value> {
        if !path.chars().all(|c| c.is_ascii_alphanumeric() || "/-".contains(c)) {
            anyhow::bail!("a router path is fixed text; values go through get_where");
        }
        self.send(self.http.get(self.url(path))).await
    }

    /// A read with query values, percent-encoded by the HTTP client (S-17).
    pub async fn get_where(&self, path: &str, query: &[(&str, &str)]) -> anyhow::Result<Value> {
        if !path.chars().all(|c| c.is_ascii_alphanumeric() || "/-".contains(c)) {
            anyhow::bail!("a router path is fixed text");
        }
        self.send(self.http.get(self.url(path)).query(query)).await
    }

    /// Writes need HTTPS (S-19): over plain HTTP the password and the change could be read or altered on the way.
    pub fn writes_allowed(&self) -> Result<(), String> {
        #[cfg(test)]
        if self.plain_http_writes.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(());
        }
        if self.cfg.lock().unwrap().https {
            Ok(())
        } else {
            Err("writes to the router need HTTPS (www-ssl with a certificate, Settings -> Network); reading over HTTP still works. Nothing was sent".into())
        }
    }

    /// The ONE way to change the router: the allowlist and HTTPS are checked before any request.
    pub async fn write(&self, method: &str, path: &str, body: Value) -> anyhow::Result<Value> {
        allowed_write(method, path, &body).map_err(anyhow::Error::msg)?;
        self.writes_allowed().map_err(anyhow::Error::msg)?;
        let url = self.url(path);
        let req = match method {
            "PUT" => self.http.put(url).json(&body),
            _ => self.http.delete(url),
        };
        self.send(req).await
    }
}

/// Merge DHCP leases and ARP into (mac, ip, hostname).
pub fn lan_devices(leases: &Value, arp: &Value) -> Vec<(String, String, String)> {
    let mut out: std::collections::BTreeMap<String, (String, String)> = Default::default();
    for l in leases.as_array().into_iter().flatten() {
        let mac = l.get("mac-address").and_then(Value::as_str).unwrap_or("").to_lowercase();
        if mac.is_empty() {
            continue;
        }
        let ip = l.get("active-address").or(l.get("address")).and_then(Value::as_str).unwrap_or("").to_string();
        let host = l.get("host-name").and_then(Value::as_str).unwrap_or("").to_string();
        out.insert(mac, (ip, host));
    }
    for a in arp.as_array().into_iter().flatten() {
        let mac = a.get("mac-address").and_then(Value::as_str).unwrap_or("").to_lowercase();
        if mac.is_empty() || a.get("complete").and_then(Value::as_str) == Some("false") {
            continue;
        }
        let ip = a.get("address").and_then(Value::as_str).unwrap_or("").to_string();
        out.entry(mac).or_insert((ip, String::new()));
    }
    out.into_iter().map(|(m, (i, h))| (m, i, h)).collect()
}

/// `login failure for user X from Y via Z` -> (user, ip).
pub fn login_failure(msg: &str) -> Option<(String, String)> {
    let rest = msg.split("login failure for user ").nth(1)?;
    let (user, rest) = rest.split_once(" from ")?;
    let ip = rest.split_whitespace().next()?;
    Some((user.to_string(), ip.to_string()))
}

/// `user X logged in from Y via Z` -> (user, ip).
pub fn login_success(msg: &str) -> Option<(String, String)> {
    let rest = msg.strip_prefix("user ")?;
    let (user, rest) = rest.split_once(" logged in from ")?;
    Some((user.to_string(), rest.split_whitespace().next()?.to_string()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn device_merge_and_log_parsing() {
        let leases = json!([{"mac-address": "AA:BB:CC:00:00:01", "address": "192.168.88.10", "host-name": "phone"}, {"mac-address": ""}]);
        let arp = json!([{"mac-address": "aa:bb:cc:00:00:01", "address": "192.168.88.10"}, {"mac-address": "aa:bb:cc:00:00:02", "address": "192.168.88.11", "complete": "true"}, {"mac-address": "aa:bb:cc:00:00:03", "address": "192.168.88.12", "complete": "false"}]);
        let d = lan_devices(&leases, &arp);
        assert_eq!(d, vec![("aa:bb:cc:00:00:01".into(), "192.168.88.10".into(), "phone".into()), ("aa:bb:cc:00:00:02".into(), "192.168.88.11".into(), String::new())]);
        assert_eq!(login_failure("login failure for user admin from 192.168.88.66 via ssh"), Some(("admin".into(), "192.168.88.66".into())));
        assert_eq!(login_success("user admin2 logged in from 10.0.0.9 via winbox"), Some(("admin2".into(), "10.0.0.9".into())));
        assert!(login_failure("dhcp lease").is_none());
        assert_eq!(fingerprint(b"x").len(), 32 * 3 - 1);
    }
}
