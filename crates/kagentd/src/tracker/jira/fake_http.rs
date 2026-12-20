//! The REST front of the fake Jira: both API shapes on a loopback port, with the auth of each checked and the faults of the model applied.

use axum::body::Body;
use axum::extract::State;
use axum::http::{Request, Response};
use axum::Router;
use serde_json::{json, Value};

use super::fake::{Fault, Shared, ME_CLOUD, ME_SERVER};
use super::shape::{self, Kind};

#[derive(Clone)]
struct St {
    m: Shared,
    /// The `Authorization` header each shape accepts.
    cloud_auth: String,
    server_auth: String,
}

pub struct Server {
    pub base: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn reply(status: u16, body: &str) -> Response<Body> {
    Response::builder().status(status).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap()
}

fn query(q: &str, name: &str) -> Option<String> {
    reqwest::Url::parse(&format!("http://x/?{q}")).ok()?.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned())
}

async fn handle(State(st): State<St>, req: Request<Body>) -> Response<Body> {
    let path = req.uri().path().to_string();
    let q = req.uri().query().unwrap_or("").to_string();
    let method = req.method().to_string();
    let auth = req.headers().get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let body: Value = serde_json::from_slice(&axum::body::to_bytes(req.into_body(), 1 << 20).await.unwrap_or_default()).unwrap_or(Value::Null);
    let (kind, rest) = match path.strip_prefix("/rest/api/3/") {
        Some(r) => (Kind::Cloud, r.to_string()),
        None => match path.strip_prefix("/rest/api/2/") {
            Some(r) => (Kind::Server, r.to_string()),
            None => return reply(404, "{}"),
        },
    };
    let mut m = st.m.lock().unwrap();
    m.requests.push(format!("{method} {path}{}", if q.is_empty() { String::new() } else { format!("?{q}") }));
    let expected = if kind == Kind::Cloud { &st.cloud_auth } else { &st.server_auth };
    if auth != *expected {
        return reply(401, "{}");
    }
    match m.fault.clone() {
        Some(Fault::Unauthorized) => return reply(401, "{}"),
        Some(Fault::Forbidden) => return reply(403, "{}"),
        Some(Fault::Server) => return reply(503, "{}"),
        Some(Fault::Malformed) => return reply(200, "not json {"),
        Some(Fault::Redirect(to)) => return Response::builder().status(302).header("location", to).body(Body::empty()).unwrap(),
        Some(Fault::RateLimit { after, times }) if times > 0 => {
            m.fault = Some(Fault::RateLimit { after, times: times - 1 });
            return Response::builder().status(429).header("retry-after", after.to_string()).body(Body::empty()).unwrap();
        }
        _ => {}
    }
    let parts: Vec<&str> = rest.split('/').collect();
    let out = match (method.as_str(), parts.as_slice()) {
        ("GET", ["myself"]) => Some(match kind {
            Kind::Cloud => json!({"accountId": ME_CLOUD, "displayName": "Me Tester", "emailAddress": "me@example.test"}),
            Kind::Server => json!({"name": ME_SERVER, "key": "JIRAUSER1", "displayName": "Me Tester", "emailAddress": "me@example.test"}),
        }),
        ("GET", ["issue", key]) => m.issue_json_of(key, kind),
        ("POST", ["issue"]) => {
            let Some(key) = m.create_issue(&body["fields"]) else { return reply(400, "{\"errorMessages\":[\"bad issue\"]}") };
            if m.lost() {
                return reply(504, "{}");
            }
            return reply(201, &json!({"id": "10050", "key": key, "self": format!("http://elsewhere.example/rest/api/3/issue/{key}")}).to_string());
        }
        ("PUT", ["issue", key]) => {
            return if m.update_issue(key, &body["fields"]) { Response::builder().status(204).body(Body::empty()).unwrap() } else { reply(404, "{}") };
        }
        ("GET", ["search"]) | ("GET", ["search", "jql"]) => Some(m.search_page(&query(&q, "jql").unwrap_or_default(), query(&q, "nextPageToken").as_deref(), kind, query(&q, "startAt").and_then(|s| s.parse().ok()).unwrap_or(0))),
        ("GET", ["issue", key, "worklog"]) if m.has_issue(key) => Some(m.worklog_page(key, query(&q, "startAt").and_then(|s| s.parse().ok()).unwrap_or(0), kind)),
        ("POST", ["issue", key, "worklog"]) if m.has_issue(key) => {
            let text = shape::comment_text(&body["comment"]);
            let w = m.write(key, None, body["started"].as_str().unwrap_or(""), body["timeSpentSeconds"].as_i64().unwrap_or(0), &text);
            if w.is_some() && m.lost() {
                return reply(504, "{}");
            }
            return w.map_or_else(|| reply(400, "{}"), |w| reply(201, &m.worklog_json(&w, kind).to_string()));
        }
        ("PUT", ["issue", key, "worklog", id]) => {
            let text = shape::comment_text(&body["comment"]);
            m.write(key, id.parse().ok(), body["started"].as_str().unwrap_or(""), body["timeSpentSeconds"].as_i64().unwrap_or(0), &text).map(|w| m.worklog_json(&w, kind))
        }
        ("DELETE", ["issue", key, "worklog", id]) => {
            return if id.parse().is_ok_and(|id| m.remove(key, id)) { Response::builder().status(204).body(Body::empty()).unwrap() } else { reply(404, "{}") };
        }
        _ => None,
    };
    match out {
        Some(v) => reply(200, &v.to_string()),
        None => reply(404, "{\"errorMessages\":[\"Issue does not exist\"]}"),
    }
}

/// Starts the fake. The token is what a client must send (`email` for the Cloud Basic login).
pub async fn start(m: Shared, email: &str, token: &str) -> Server {
    use base64::Engine as _;
    let st = St { m, cloud_auth: format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{email}:{token}"))), server_auth: format!("Bearer {token}") };
    let app = Router::new().fallback(handle).with_state(st);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Server { base, task }
}
