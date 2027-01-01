//! The door of the capture routes (extension.md sections 3 and 4): pairing, the key, the origin, CORS, the rate limit. The routes are
//! served on a loopback port, as `server.rs`'s own tests serve theirs, with a fake `World`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, Message};
use kagent_core::session::SessionStore;
use kagent_core::tool::{Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};
use reqwest::{Method, RequestBuilder, StatusCode};
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::world::{Brain, ProjectRef, World};
use super::{http, Capture, Deps, EXTENSION_ID};
use crate::memory::{MemoryHub, MemoryStore};
use crate::settings::Settings;
use crate::tickets::Tickets;

pub const OTHER_ID: &str = "abcdefghijklmnopabcdefghijklmnop";
pub const API_TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

pub struct FakeWorld {
    pub local: bool,
    pub projects: Vec<ProjectRef>,
}

#[async_trait]
impl World for FakeWorld {
    async fn projects(&self) -> Vec<ProjectRef> {
        self.projects.clone()
    }
    fn brain(&self) -> Option<Brain> {
        Some(Brain { provider_id: "opencode".into(), provider: "OpenCode".into(), model: "big".into(), local: self.local })
    }
}

/// The model of the tests: answers from a script (the last answer repeats as "ok" once it runs out) and keeps every request.
pub struct Scripted {
    pub queue: Mutex<Vec<ModelResponse>>,
    pub requests: Mutex<Vec<Vec<Message>>>,
}

#[async_trait]
impl ModelClient for Scripted {
    async fn complete(&self, request: ModelRequest, _deltas: mpsc::UnboundedSender<ModelDelta>, _cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        self.requests.lock().unwrap().push(request.messages.clone());
        let mut q = self.queue.lock().unwrap();
        Ok(if q.is_empty() { ModelResponse { text: "ok".into(), ..Default::default() } } else { q.remove(0) })
    }
}

/// A tool that changes something, so it asks in `ask` mode; it counts its runs.
pub struct Danger {
    contract: ToolContract,
    pub runs: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for Danger {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        Ok(ToolOutput::ok("done"))
    }
}

pub struct Rig {
    pub cap: Arc<Capture>,
    pub settings: Arc<RwLock<Settings>>,
    pub base: String,
    pub client: reqwest::Client,
    pub model: Arc<Scripted>,
    pub danger: Arc<AtomicUsize>,
    pub events: broadcast::Receiver<AgentEvent>,
    pub dir: tempfile::TempDir,
}

pub async fn rig() -> Rig {
    rig_with(true, vec![]).await
}

pub async fn rig_with(local: bool, script: Vec<ModelResponse>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let settings = Arc::new(RwLock::new(Settings::defaults()));
    let (events, rx) = broadcast::channel(256);
    let projects: Vec<ProjectRef> = ["kagent", "web-ui"].iter().map(|n| ProjectRef { name: n.to_string(), path: dir.path().join("projects").join(n).to_string_lossy().to_string() }).collect();
    for p in &projects {
        std::fs::create_dir_all(&p.path).unwrap();
    }
    let model = Arc::new(Scripted { queue: Mutex::new(script), requests: Mutex::new(vec![]) });
    let danger = Arc::new(AtomicUsize::new(0));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(Danger { contract: ToolContract::read_only("danger", "changes something", json!({"type": "object", "properties": {}})).mutating(SideEffect::System, Risk::Medium), runs: danger.clone() }));
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: model.clone(),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(30)),
        store: SessionStore::new(dir.path().join("sessions")).unwrap(),
        events: events.clone(),
        config: Arc::new(|_| AgentConfig {
            model_ref: "p::m".into(),
            system_prompt: Default::default(),
            session_prompt: Default::default(),
            max_iterations: 6,
            options: Default::default(),
            privilege: Default::default(),
            context_tokens: 0,
            fallback_model_ref: String::new(),
            fallback_context_tokens: 0,
            fallback_max_output: None,
        }),
        on_rules_changed: None,
    });
    let memory = Arc::new(MemoryHub::new(MemoryStore::new(dir.path().join("memory")), dir.path().join("sessions"), Arc::new(OnceLock::new()), events.clone()));
    let cap = Capture::new(
        dir.path().join("capture-keys.json"),
        dir.path().join("capture-items.json"),
        Deps {
            settings: settings.clone(),
            events: events.clone(),
            world: Arc::new(FakeWorld { local, projects }),
            tickets: Tickets::new(dir.path().join("tickets"), events.clone()),
            memory,
            agent,
        },
    );
    let app = super::routes::routes::<()>(cap.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Rig { cap, settings, base, client: reqwest::Client::new(), model, danger: danger_count(&danger), events: rx, dir }
}

fn danger_count(d: &Arc<AtomicUsize>) -> Arc<AtomicUsize> {
    d.clone()
}

/// The origin of an extension id: `chrome-extension://` for a Chrome id, `moz-extension://` for a Firefox UUID.
pub fn origin(id: &str) -> String {
    super::auth::origin_for(id)
}

impl Rig {
    pub fn req(&self, method: Method, path: &str) -> RequestBuilder {
        self.client.request(method, format!("{}{path}", self.base))
    }

    /// Pair as `id`: a code from the owner's side, then the extension's call. The key.
    pub async fn pair_as(&self, id: &str) -> String {
        let code = http::new_code(&self.cap).unwrap()["code"].as_str().unwrap().to_string();
        let res = self.req(Method::POST, "/api/capture/pair").header("origin", origin(id)).json(&json!({"code": code, "extensionId": id, "name": "Brave"})).send().await.unwrap();
        assert_eq!(res.status(), 200);
        res.json::<Value>().await.unwrap()["key"].as_str().unwrap().to_string()
    }

    pub fn with_key(&self, method: Method, path: &str, key: &str, origin_header: Option<&str>) -> RequestBuilder {
        let r = self.req(method, path).header("authorization", format!("Bearer {key}"));
        match origin_header {
            Some(o) => r.header("origin", o),
            None => r,
        }
    }
}

/// No header of an answer says `*` (extension.md section 4.2).
pub fn no_wildcard(res: &reqwest::Response) {
    for (name, value) in res.headers() {
        assert!(!value.to_str().unwrap_or("").contains('*'), "{name}: {value:?}");
    }
}

#[tokio::test]
async fn pairing_gives_a_key_that_reads_the_project_names_and_nothing_more() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    assert!(key.starts_with("kc_"));
    let res = r.with_key(Method::GET, "/api/capture/projects", &key, Some(&origin(EXTENSION_ID))).send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.headers()["access-control-allow-origin"], origin(EXTENSION_ID).as_str());
    no_wildcard(&res);
    let body: Value = res.json().await.unwrap();
    assert_eq!(body["projects"], json!(["kagent", "web-ui"]), "names only");
    let tmp = r.dir.path().to_string_lossy().to_string();
    assert_eq!(body["inbox"], "Inbox");
    assert_eq!(body["brain"], json!({"providerId": "opencode", "provider": "OpenCode", "model": "big", "local": true}));
    assert!(!body.to_string().contains(&tmp), "no path leaves");
    let list = http::view(&r.cap);
    assert_eq!(list["keys"].as_array().unwrap().len(), 1);
    assert!(list["keys"][0]["lastUsedAt"].is_string() && list["keys"][0].get("hash").is_none());
    assert!(!list.to_string().contains(&key), "the owner's list never holds the key");
}

#[tokio::test]
async fn the_pairing_code_is_single_use_expires_and_locks_after_five_wrong() {
    let r = rig().await;
    let code = http::new_code(&r.cap).unwrap()["code"].as_str().unwrap().to_string();
    let pair = |code: String, id: &'static str| {
        let b = r.req(Method::POST, "/api/capture/pair").header("origin", origin(id)).json(&json!({"code": code, "extensionId": id}));
        async move { b.send().await.unwrap() }
    };
    assert_eq!(pair(code.clone(), EXTENSION_ID).await.status(), 200);
    assert_eq!(pair(code.clone(), EXTENSION_ID).await.status(), 403, "used once");
    let wrong = if code == "000000" { "000001" } else { "000000" };
    http::new_code(&r.cap).unwrap();
    // The reuse above was the first wrong code; the fifth locks.
    for _ in 0..4 {
        assert_eq!(pair(wrong.into(), EXTENSION_ID).await.status(), 403);
    }
    let locked = pair(wrong.into(), EXTENSION_ID).await;
    assert_eq!(locked.status(), 429);
    assert!(locked.headers().contains_key("retry-after"));
    assert_eq!(http::new_code(&r.cap).unwrap_err().0, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn pairing_needs_an_extension_origin_that_is_the_id_in_the_body() {
    let r = rig().await;
    let code = http::new_code(&r.cap).unwrap()["code"].as_str().unwrap().to_string();
    let body = json!({"code": code, "extensionId": EXTENSION_ID});
    for o in [None, Some("https://example.com"), Some("null"), Some("http://127.0.0.1:7878"), Some("chrome-extension://short")] {
        let mut b = r.req(Method::POST, "/api/capture/pair").json(&body);
        if let Some(o) = o {
            b = b.header("origin", o);
        }
        let res = b.send().await.unwrap();
        assert_eq!(res.status(), 403, "{o:?}");
        assert!(!res.headers().contains_key("access-control-allow-origin"), "{o:?}");
    }
    let other = r.req(Method::POST, "/api/capture/pair").header("origin", origin(OTHER_ID)).json(&body).send().await.unwrap();
    assert_eq!(other.status(), 403, "the body's id is not the origin's");
    assert!(http::view(&r.cap)["pairing"].is_object(), "none of that used the code up");
}

#[tokio::test]
async fn a_key_is_accepted_only_from_the_extension_it_was_paired_with() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    for path in ["/api/capture/projects", "/api/capture/c1"] {
        for o in [None, Some("https://example.com".to_string()), Some("null".into()), Some("http://127.0.0.1:7878".into()), Some("http://localhost:7878".into()), Some(origin(OTHER_ID)), Some(format!("{}/", origin(EXTENSION_ID)))] {
            let res = r.with_key(Method::GET, path, &key, o.as_deref()).send().await.unwrap();
            assert_eq!(res.status(), 403, "{path} {o:?}");
            assert!(!res.headers().contains_key("access-control-allow-origin"), "{path} {o:?}: a refused origin gets no CORS header");
        }
    }
    let res = r.with_key(Method::POST, "/api/capture", &key, Some("https://evil.example")).body("{}").send().await.unwrap();
    assert_eq!(res.status(), 403);
}

#[tokio::test]
async fn a_get_without_origin_needs_the_extensions_own_header_and_a_post_never_passes_without_origin() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let get = |header: Option<&str>, o: Option<String>| {
        let mut b = r.with_key(Method::GET, "/api/capture/projects", &key, None);
        if let Some(h) = header {
            b = b.header("x-kagent-extension", h);
        }
        if let Some(o) = o {
            b = b.header("origin", o);
        }
        b.send()
    };
    assert_eq!(get(Some(EXTENSION_ID), None).await.unwrap().status(), 200, "Chrome sends no Origin on an extension's GET: the id header stands for it");
    assert_eq!(get(None, None).await.unwrap().status(), 403, "no origin and no header");
    assert_eq!(get(Some(OTHER_ID), None).await.unwrap().status(), 403, "another extension's id");
    assert_eq!(get(Some(EXTENSION_ID), Some("https://example.com".into())).await.unwrap().status(), 403, "a wrong Origin is refused even with the header");
    let post = r.with_key(Method::POST, "/api/capture", &key, None).header("x-kagent-extension", EXTENSION_ID).body("{}").send().await.unwrap();
    assert_eq!(post.status(), 403, "a POST needs the Origin");
    let pre = r.req(Method::OPTIONS, "/api/capture/projects").header("origin", origin(EXTENSION_ID)).send().await.unwrap();
    assert!(pre.headers()["access-control-allow-headers"].to_str().unwrap().contains("x-kagent-extension"));
    let page = r.req(Method::OPTIONS, "/api/capture/projects").header("origin", "https://example.com").header("access-control-request-headers", "x-kagent-extension").send().await.unwrap();
    assert_eq!(page.status(), 403, "a page cannot get a preflight for the header");
}

#[tokio::test]
async fn a_wrong_key_the_api_token_and_a_revoked_key_are_unauthorized() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let o = origin(EXTENSION_ID);
    for bad in ["kc_nope", "", API_TOKEN] {
        let res = r.with_key(Method::GET, "/api/capture/projects", bad, Some(&o)).send().await.unwrap();
        assert_eq!(res.status(), 401, "{bad}");
        assert!(!res.text().await.unwrap().contains(API_TOKEN));
    }
    assert_eq!(r.req(Method::GET, "/api/capture/projects").header("origin", &o).send().await.unwrap().status(), 401, "no key");
    let id = http::view(&r.cap)["keys"][0]["id"].as_str().unwrap().to_string();
    http::revoke(&r.cap, &id).unwrap();
    assert_eq!(r.with_key(Method::GET, "/api/capture/projects", &key, Some(&o)).send().await.unwrap().status(), 401);
    assert_eq!(http::revoke(&r.cap, &id).unwrap_err().0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_switch_closes_pairing_and_every_capture_route() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    r.settings.write().unwrap().patch(json!({"extension": {"enabled": false}})).unwrap();
    let o = origin(EXTENSION_ID);
    let res = r.with_key(Method::GET, "/api/capture/projects", &key, Some(&o)).send().await.unwrap();
    assert_eq!(res.status(), 403);
    assert_eq!(res.json::<Value>().await.unwrap()["error"]["code"], "disabled");
    let pair = r.req(Method::POST, "/api/capture/pair").header("origin", &o).json(&json!({"code": "123456", "extensionId": EXTENSION_ID})).send().await.unwrap();
    assert_eq!(pair.status(), 403);
    assert_eq!(r.req(Method::OPTIONS, "/api/capture/projects").header("origin", &o).send().await.unwrap().status(), 403);
    r.settings.write().unwrap().patch(json!({"extension": {"enabled": true}})).unwrap();
    assert_eq!(r.with_key(Method::GET, "/api/capture/projects", &key, Some(&o)).send().await.unwrap().status(), 200);
}

#[tokio::test]
async fn cors_allows_the_paired_origin_only_and_never_a_wildcard() {
    let r = rig().await;
    let _key = r.pair_as(EXTENSION_ID).await;
    let pre = |o: String, path: &'static str| r.req(Method::OPTIONS, path).header("origin", o).header("access-control-request-method", "POST").send();
    let ok = pre(origin(EXTENSION_ID), "/api/capture").await.unwrap();
    assert_eq!(ok.status(), 204);
    assert_eq!(ok.headers()["access-control-allow-origin"], origin(EXTENSION_ID).as_str());
    assert_eq!(ok.headers()["vary"], "Origin");
    no_wildcard(&ok);
    for bad in [origin(OTHER_ID), "https://example.com".to_string(), "null".to_string()] {
        let res = pre(bad.clone(), "/api/capture").await.unwrap();
        assert_eq!(res.status(), 403, "{bad}");
        assert!(!res.headers().contains_key("access-control-allow-origin"), "{bad}");
    }
    let pair_pre = pre(origin(OTHER_ID), "/api/capture/pair").await.unwrap();
    assert_eq!(pair_pre.status(), 204, "pairing is open to any extension (the code is the credential)");
    assert_eq!(pair_pre.headers()["access-control-allow-origin"], origin(OTHER_ID).as_str());
}

#[tokio::test]
async fn the_31st_capture_of_a_minute_waits() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let o = origin(EXTENSION_ID);
    for i in 0..30 {
        let res = r.with_key(Method::POST, "/api/capture", &key, Some(&o)).body("{}").send().await.unwrap();
        assert_ne!(res.status(), 429, "{i}");
    }
    let res = r.with_key(Method::POST, "/api/capture", &key, Some(&o)).body("{}").send().await.unwrap();
    assert_eq!(res.status(), 429);
    assert!(res.headers().contains_key("retry-after"));
    assert!(res.json::<Value>().await.unwrap()["error"]["retryAfterSec"].as_u64().unwrap() > 0);
}

#[tokio::test]
async fn the_code_view_holds_no_code_and_the_clock_is_the_systems() {
    let r = rig().await;
    let made = http::new_code(&r.cap).unwrap();
    let shown = http::view(&r.cap);
    assert!(!shown.to_string().contains(made["code"].as_str().unwrap()), "{shown}");
    assert!(shown["pairing"]["expiresAt"].is_string() && r.cap.keys.pending(SystemTime::now()).is_some());
    assert_eq!(shown["extensionId"], EXTENSION_ID);
}
