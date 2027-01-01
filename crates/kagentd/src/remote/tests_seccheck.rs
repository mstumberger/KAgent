//! The security checks from a paired phone (security-checks.md section 22), through the production door with the real handlers: which route
//! passes, which needs a Step-up, and that nobody else gained anything.

use axum::http::StatusCode;
use axum::routing::put;
use axum::{Extension, Json, Router};
use kagent_core::remote::step_up::sha256;
use tokio::task::JoinHandle;

use super::class::{decided, rows, Class};
use super::tests::{rig, Rig, PHONE};
use super::tests_door::{auth, Answer, OWNER};
use super::tests_step_up::Key;
use super::*;
use crate::seccheck::test_rig;
use crate::server::route_walk::owner_routes;
use crate::server::HttpError;

const SESSION: &str = "rs_00000001";

/// The routes of the security checks behind the door of the daemon, and a phone that is paired and can sign.
pub struct Phone {
    pub r: Rig,
    pub sec: test_rig::Rig,
    key: Key,
    gateway: String,
    base: String,
    server: JoinHandle<()>,
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.server.abort();
    }
}

/// `PUT /settings` as `api::put_settings` does it, without the parts of a whole daemon.
fn settings(sec: &test_rig::Rig) -> impl Fn(Json<Value>) -> futures::future::BoxFuture<'static, Result<StatusCode, HttpError>> + Clone + Send + Sync + 'static {
    let (checks, settings, path) = (sec.sec.clone(), sec.settings.clone(), sec.dir.path().join("settings.json"));
    let catalog = kagent_providers::ProviderStore::builtin_catalog().unwrap();
    let providers = Arc::new(kagent_providers::ProviderStore::load(sec.dir.path().join("providers.json"), catalog, &[]).unwrap());
    move |Json(patch)| {
        let (checks, settings, path, providers) = (checks.clone(), settings.clone(), path.clone(), providers.clone());
        Box::pin(async move {
            let change = patch.clone();
            let apply = async move { crate::settings_apply::patch_and_save(&settings, &providers, &path, change, |_| {}).map(|_| ()) };
            checks.with_settings(&patch, apply).await.map(|()| StatusCode::NO_CONTENT)
        })
    }
}

impl Phone {
    pub async fn new() -> Self {
        Self::of(test_rig::rig()).await
    }

    /// The routes of the checks of `sec`.
    pub async fn of(sec: test_rig::Rig) -> Self {
        let of = sec.sec.clone();
        let r = rig();
        let key = Key::new();
        r.list(|f| f.devices[0].step_up_key = key.public());
        let gateway = auth(&r.issue());
        let tickets = crate::tickets::Tickets::new(sec.dir.path().join("tickets"), broadcast::channel(8).0);
        let api = Router::new().merge(crate::seccheck::http::routes(of).layer(Extension(tickets))).merge(http::routes(r.remote.clone())).route("/settings", put(settings(&sec)));
        let app = Router::new().nest("/api", crate::server::guard_api(api, (Arc::new(OWNER.to_string()), r.remote.clone())));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { r, sec, key, gateway, base, server }
    }

    pub async fn send(&self, headers: &[(&str, &str)], method: &str, target: &str, body: &str) -> reqwest::Response {
        let mut req = reqwest::Client::new().request(method.parse().unwrap(), format!("{}{target}", self.base)).header("content-type", "application/json").body(body.to_string());
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        req.send().await.unwrap()
    }

    async fn asks(&self, step_up: Option<&str>, method: &str, target: &str, body: &str) -> reqwest::Response {
        let mut headers = vec![("authorization", self.gateway.as_str()), ("x-kagent-device", PHONE), ("x-kagent-remote-session", SESSION)];
        headers.extend(step_up.map(|s| (step_up::HEADER, s)));
        self.send(&headers, method, target, body).await
    }

    /// The phone without a Step-up.
    pub async fn plain(&self, method: &str, target: &str, body: &str) -> Answer {
        answer(self.asks(None, method, target, body).await).await
    }

    /// The phone with the owner's finger on it: the challenge of this very request, signed.
    pub async fn signed(&self, method: &str, target: &str, body: &str) -> reqwest::Response {
        let ask = json!({"kind": "request", "method": method, "target": target, "bodySha256": sha256(body.as_bytes())});
        let Answer(status, challenge) = self.plain("POST", "/api/remote/step-up/challenge", &ask.to_string()).await;
        assert_eq!(status, 200, "{method} {target}: {challenge}");
        self.asks(Some(&self.key.header(&challenge)), method, target, body).await
    }

    pub async fn window(&self, method: &str, target: &str, body: &str) -> Answer {
        answer(self.send(&[("authorization", &auth(OWNER))], method, target, body).await).await
    }
}

pub async fn answer(res: reqwest::Response) -> Answer {
    let status = res.status().as_u16();
    let text = res.text().await.unwrap();
    Answer(status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

/// Every route of `seccheck/http.rs` with its methods, read from the source: `(method, path under /api)`.
fn routes() -> Vec<(&'static str, String)> {
    let mut all = Vec::new();
    for (path, handlers) in owner_routes() {
        let Some(path) = path.strip_prefix("/api").filter(|p| p.starts_with("/seccheck")) else { continue };
        let before = all.len();
        all.extend([("GET", "get("), ("POST", "post("), ("DELETE", "delete("), ("PUT", "put("), ("PATCH", "patch(")].iter().filter(|(_, call)| handlers.contains(call)).map(|(m, _)| (*m, path.to_string())));
        assert!(all.len() > before, "{path}: no method was read from {handlers}");
    }
    all
}

/// An address of the route with ids that nothing has.
fn address(path: &str) -> String {
    format!("/api{}", path.replace("{id}", "x_00000000").replace("{sha}", &"0".repeat(64)))
}

#[test]
fn every_route_has_a_class_and_only_these_pass() {
    let all = routes();
    let source = include_str!("../seccheck/http.rs");
    let paths: std::collections::HashSet<&String> = all.iter().map(|(_, p)| p).collect();
    assert_eq!(paths.len(), source.matches(".route(").count(), "the walk reads every route of the file");
    let mut passing = Vec::new();
    for (method, path) in &all {
        match decided(method, &format!("/api{path}")) {
            Some(Class::StepUp) => {}
            Some(Class::Pass) => passing.push(format!("{method} {path}")),
            other => panic!("{method} {path}: {other:?}: give it a row in remote/routes.txt"),
        }
    }
    passing.sort();
    assert_eq!(passing, ["GET /seccheck", "GET /seccheck/findings", "GET /seccheck/guide", "GET /seccheck/runs/{id}", "POST /seccheck/runs/{id}/stop"]);
}

#[tokio::test]
async fn a_step_up_route_is_refused_without_one_and_reaches_its_handler_with_one() {
    let p = Phone::new().await;
    let before = p.sec.sec.config();
    let steps: Vec<(&str, &str)> = rows().filter(|(path, ..)| path.starts_with("/seccheck")).flat_map(|(path, _, step_up)| step_up.split_whitespace().map(move |m| (m, path))).collect();
    assert!(steps.len() >= 15, "{steps:?}");
    for (method, path) in &steps {
        assert_eq!(p.plain(method, &address(path), "{}").await.code(), (403, "step_up_required"), "{method} {path}");
    }
    assert_eq!(p.plain("HEAD", &address("/seccheck/targets/{id}/export"), "").await.0, 403);
    assert_eq!(p.sec.sec.config(), before);
    assert!(p.sec.records.kept.lock().unwrap().is_empty(), "nothing was begun");
    for (method, path) in &steps {
        let Answer(status, body) = answer(p.signed(method, &address(path), "{}").await).await;
        assert!(status != 401 && status != 403, "{method} {path}: {status} {body}");
    }
    // The door names the device for each proof, a read too.
    let proofs: Vec<Value> = p.r.notes().into_iter().filter(|n| n["event"] == "stepUp").collect();
    assert_eq!(proofs.len(), steps.len());
    assert!(proofs.iter().all(|n| n["given"] == true && n["device"]["id"] == PHONE), "{proofs:?}");
}

#[tokio::test]
async fn an_agent_token_no_token_and_a_revoked_phone_reach_no_route() {
    let p = Phone::new().await;
    let agent = auth(&format!("{}{}", "at_", "1".repeat(40)));
    let wrong = auth("not-the-owner");
    for (method, path) in routes() {
        let to = address(&path);
        assert_eq!(p.send(&[("authorization", &agent)], method, &to, "{}").await.status(), 403, "{method} {path}");
        assert_eq!(p.send(&[("authorization", &wrong)], method, &to, "{}").await.status(), 401, "{method} {path}");
        assert_eq!(p.send(&[], method, &to, "{}").await.status(), 401, "{method} {path}");
        let old = [("authorization", p.gateway.as_str()), ("x-kagent-device", super::tests::OLD_PHONE)];
        assert_eq!(p.send(&old, method, &to, "{}").await.status(), 403, "{method} {path}");
    }
    assert_eq!(p.window("GET", "/api/seccheck", "").await.0, 200, "the owner's page as before");
}
