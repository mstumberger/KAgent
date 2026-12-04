//! A fake authorization server for the tests of the sign-in (mcp-client.md section 9.13), on its own loopback port: another origin than
//! the fake MCP server. Metadata, registration, authorize (it answers the "browser" with a redirect to the listener), token (codes bound
//! to their challenge, redirect, client and `resource`; refresh tokens single use and rotated) and revocation. It records every request.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use reqwest::Url;
use serde_json::{json, Map, Value};

#[derive(Debug, Clone)]
pub struct Rec {
    pub method: String,
    pub path: String,
    /// The query, or the form of a POST.
    pub params: BTreeMap<String, String>,
    pub json: Value,
}

pub struct AsCfg {
    /// Merged into the metadata; a `null` removes the key.
    pub meta: Map<String, Value>,
    pub meta_status: u16,
    pub register_status: u16,
    pub issue_secret: bool,
    pub expires_in: Option<i64>,
    /// A refresh waits this long before it answers (two at once).
    pub refresh_delay: Duration,
    /// The owner refuses at the sign-in page.
    pub deny: bool,
    /// Every refresh is refused (`invalid_grant`).
    pub refuse_refresh: bool,
    /// A refresh answers without a new refresh token.
    pub keep_refresh: bool,
}

struct Grant {
    challenge: String,
    redirect: String,
    client: String,
    resource: String,
}

pub struct FakeAs {
    pub base: String,
    pub cfg: Mutex<AsCfg>,
    pub rec: Mutex<Vec<Rec>>,
    codes: Mutex<HashMap<String, Grant>>,
    refresh: Mutex<HashMap<String, (String, String)>>,
    n: AtomicUsize,
    /// The access tokens the fake MCP server takes (shared with it).
    pub accept: Arc<Mutex<Vec<String>>>,
}

impl FakeAs {
    pub fn requests(&self) -> Vec<Rec> {
        self.rec.lock().unwrap().clone()
    }
    pub fn count(&self, path: &str) -> usize {
        self.requests().iter().filter(|r| r.path.starts_with(path)).count()
    }
    pub fn with(&self, f: impl FnOnce(&mut AsCfg)) {
        f(&mut self.cfg.lock().unwrap());
    }
    /// The metadata as served now.
    pub fn metadata(&self) -> Value {
        let b = &self.base;
        let mut m = json!({"issuer": b, "authorization_endpoint": format!("{b}/authorize"), "token_endpoint": format!("{b}/token"), "registration_endpoint": format!("{b}/register"),
            "revocation_endpoint": format!("{b}/revoke"), "code_challenge_methods_supported": ["S256"], "response_types_supported": ["code"]});
        for (k, v) in &self.cfg.lock().unwrap().meta {
            if v.is_null() {
                m.as_object_mut().unwrap().remove(k);
            } else {
                m[k] = v.clone();
            }
        }
        m
    }
}

pub async fn start(accept: Arc<Mutex<Vec<String>>>) -> Arc<FakeAs> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let cfg = AsCfg { meta: Map::new(), meta_status: 200, register_status: 201, issue_secret: false, expires_in: Some(3600), refresh_delay: Duration::ZERO, deny: false, refuse_refresh: false, keep_refresh: false };
    let fake = Arc::new(FakeAs { base, cfg: Mutex::new(cfg), rec: Mutex::new(Vec::new()), codes: Mutex::new(HashMap::new()), refresh: Mutex::new(HashMap::new()), n: AtomicUsize::new(0), accept });
    let app = Router::new().fallback(handle).with_state(fake.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    fake
}

fn pairs(text: &str) -> BTreeMap<String, String> {
    Url::parse(&format!("http://x/?{text}")).map(|u| u.query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect()).unwrap_or_default()
}

fn json_resp(status: u16, v: Value) -> Response {
    (StatusCode::from_u16(status).unwrap(), [("content-type", "application/json")], v.to_string()).into_response()
}

fn s256(verifier: &str) -> String {
    use base64::Engine;
    use sha2::Digest;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()))
}

async fn handle(State(f): State<Arc<FakeAs>>, method: Method, uri: Uri, body: Bytes) -> Response {
    let path = uri.path().to_string();
    let text = String::from_utf8_lossy(&body).to_string();
    let params = if method == Method::GET { pairs(uri.query().unwrap_or("")) } else { pairs(&text) };
    let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    f.rec.lock().unwrap().push(Rec { method: method.to_string(), path: path.clone(), params: params.clone(), json: json.clone() });
    let n = f.n.fetch_add(1, Ordering::SeqCst);
    if path.starts_with("/.well-known/oauth-authorization-server") {
        let status = f.cfg.lock().unwrap().meta_status;
        return json_resp(status, f.metadata());
    }
    match path.as_str() {
        "/register" => {
            let (status, secret) = {
                let c = f.cfg.lock().unwrap();
                (c.register_status, c.issue_secret)
            };
            if status >= 300 {
                return json_resp(status, json!({"error": "invalid_client_metadata"}));
            }
            let mut out = json!({"client_id": format!("client-{n}"), "client_name": json["client_name"], "redirect_uris": json["redirect_uris"]});
            if secret {
                out["client_secret"] = json!(format!("client-secret-{n}-zz"));
            }
            json_resp(status, out)
        }
        "/authorize" => {
            let redirect = params.get("redirect_uri").cloned().unwrap_or_default();
            let state = params.get("state").cloned().unwrap_or_default();
            let mut to = Url::parse(&redirect).unwrap();
            if f.cfg.lock().unwrap().deny {
                to.query_pairs_mut().append_pair("error", "access_denied").append_pair("state", &state);
            } else {
                let code = format!("code-{n}");
                let grant = Grant { challenge: params.get("code_challenge").cloned().unwrap_or_default(), redirect, client: params.get("client_id").cloned().unwrap_or_default(), resource: params.get("resource").cloned().unwrap_or_default() };
                f.codes.lock().unwrap().insert(code.clone(), grant);
                to.query_pairs_mut().append_pair("code", &code).append_pair("state", &state);
            }
            (StatusCode::FOUND, [("location", to.to_string())]).into_response()
        }
        "/token" => token(&f, &params, n).await,
        "/revoke" => StatusCode::OK.into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

fn issue(f: &FakeAs, n: usize, client: &str, resource: &str) -> Response {
    let access = format!("access-{n}-tok");
    let refresh = format!("refresh-{n}-tok");
    f.accept.lock().unwrap().push(access.clone());
    f.refresh.lock().unwrap().insert(refresh.clone(), (client.to_string(), resource.to_string()));
    let mut out = json!({"access_token": access, "token_type": "bearer", "refresh_token": refresh});
    if let Some(e) = f.cfg.lock().unwrap().expires_in {
        out["expires_in"] = json!(e);
    }
    json_resp(200, out)
}

async fn token(f: &FakeAs, p: &BTreeMap<String, String>, n: usize) -> Response {
    let bad = || json_resp(400, json!({"error": "invalid_grant", "error_description": "no"}));
    let get = |k: &str| p.get(k).cloned().unwrap_or_default();
    match get("grant_type").as_str() {
        "authorization_code" => {
            let Some(g) = f.codes.lock().unwrap().remove(&get("code")) else { return bad() };
            if s256(&get("code_verifier")) != g.challenge || get("redirect_uri") != g.redirect || get("client_id") != g.client || get("resource") != g.resource {
                return bad();
            }
            issue(f, n, &g.client, &g.resource)
        }
        "refresh_token" => {
            let (delay, refuse, keep) = {
                let c = f.cfg.lock().unwrap();
                (c.refresh_delay, c.refuse_refresh, c.keep_refresh)
            };
            tokio::time::sleep(delay).await;
            if refuse {
                return bad();
            }
            if keep {
                if !f.refresh.lock().unwrap().contains_key(&get("refresh_token")) {
                    return bad();
                }
                let access = format!("access-{n}-tok");
                f.accept.lock().unwrap().push(access.clone());
                return json_resp(200, json!({"access_token": access, "token_type": "Bearer", "expires_in": 3600}));
            }
            let Some((client, resource)) = f.refresh.lock().unwrap().remove(&get("refresh_token")) else { return bad() };
            if get("client_id") != client || get("resource") != resource {
                return bad();
            }
            issue(f, n, &client, &resource)
        }
        _ => bad(),
    }
}

/// The owner's browser: open the address at the fake (no redirect followed by itself), then follow its ONE redirect to the listener.
pub async fn browse(url: &str) -> (u16, String) {
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let first = http.get(url).send().await.unwrap();
    let to = first.headers().get("location").unwrap().to_str().unwrap().to_string();
    let back = http.get(&to).send().await.unwrap();
    (back.status().as_u16(), back.text().await.unwrap_or_default())
}
