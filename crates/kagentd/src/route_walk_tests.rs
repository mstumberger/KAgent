//! Every route of the daemon and the credential it takes (agent-integration.md section 11): the walk reads EVERY `.route(` of every
//! router file of the daemon (outside tests and stand-ins) and finds each one in the table below. A route in no row fails, so a new
//! route without a check cannot land unnoticed. Then each door is probed with every credential: none, the owner's token, an agent
//! token, a run token, and it must answer as its row says. `cargo test route_walk -- --nocapture` prints the table.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use axum::routing::any;
use axum::Router;
use reqwest::Method;

/// What a route takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Credential {
    /// The owner's bearer token (`server::guard_api`): the API table and the routers merged into it.
    Owner,
    /// An agent token or a run token (`agent_api::door`).
    Agent,
    /// An agent token, never a run token (`agent_api::research::refuse_run_tokens`).
    AgentNotRun,
    /// A capture key of the paired extension and its origin (`capture::auth`).
    CaptureKey,
    /// The pairing code the owner shows (`POST /api/capture/pair`).
    PairingCode,
    /// The window's one-time ticket (`appwin/ticket.rs`).
    WindowTicket,
    /// The sockets' one-time ticket and the daemon's own Origin (`socket_ticket.rs`).
    SocketTicket,
    /// No credential: the calendar's OAuth callback, which takes a known one-time `state` from a loopback peer.
    None,
    /// The Gateway key without a device (`remote/gateway.rs`).
    GatewayKey,
}

use Credential::*;

/// The router files and what their routes take. `server.rs` is split by place (see `credential_of`).
const FILES: [(&str, Credential); 10] = [
    ("server.rs", Owner),
    ("allow_list/http.rs", Owner),
    ("remote/http.rs", Owner),
    ("remote/gateway.rs", GatewayKey),
    ("net/guard/http.rs", Owner),
    ("net/guard/http_owner.rs", Owner),
    ("seccheck/http.rs", Owner),
    ("agent_api/routes.rs", Agent),
    ("capture/routes.rs", CaptureKey),
    ("appwin/ticket.rs", WindowTicket),
];

/// The routes of `server.rs` outside its API table, each with its credential.
const OUTSIDE_TABLE: [(&str, Credential); 3] = [("/api/calendar/oauth/callback", None), ("/ws", SocketTicket), ("/live", SocketTicket)];

fn src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            walk(&p, out);
        } else if name.ends_with(".rs") && !name.contains("test") && !name.starts_with("fake") {
            out.push(p);
        }
    }
}

/// The production part of a file: before its test module (a `#[cfg(test)]` on one function, as `Tickets::len`, does not end it).
fn production(text: &str) -> &str {
    let mut from = 0;
    while let Some(i) = text[from..].find("#[cfg(test)]") {
        let at = from + i;
        let next = text[at + "#[cfg(test)]".len()..].trim_start();
        if next.starts_with("mod ") || next.starts_with("pub(crate) mod ") || next.starts_with("#[path") {
            return &text[..at];
        }
        from = at + 1;
    }
    text
}

fn paths_in(code: &str) -> Vec<String> {
    code.split(".route(\"").skip(1).map(|rest| rest.split('"').next().unwrap().to_string()).collect()
}

/// `(file, path)` of every production route of the daemon.
fn every_route() -> Vec<(String, String)> {
    let mut files = Vec::new();
    walk(&src(), &mut files);
    let mut out = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        let code = production(&text);
        let rel = f.strip_prefix(src()).unwrap().display().to_string();
        assert!(!code.contains(".route_service(") && !code.contains(".nest_service("), "{rel}: a service route is not walked here: add it to the walk");
        assert!(!code.contains(".nest(\"") || rel == "server.rs", "{rel}: a nested router is not walked here: add it to the walk");
        for p in paths_in(code) {
            out.push((rel.clone(), p));
        }
    }
    out
}

/// The paths of the API table of `server.rs` (without `/api`).
fn api_table() -> Vec<String> {
    let text = include_str!("server.rs");
    let code = production(text);
    let start = code.find("let api_routes = Router::new()").expect("the table starts here");
    let end = code.find(".fallback(api_not_found);").expect("and ends here");
    paths_in(&code[start..end])
}

/// The full path and the credential of one route, or why it is in no row.
fn credential_of(file: &str, path: &str) -> Result<(String, Credential), String> {
    let Some((_, cred)) = FILES.iter().find(|(f, _)| *f == file) else {
        return Err(format!("{file} has a route ({path}) but is in no row of FILES: decide what credential it takes"));
    };
    match (file, cred) {
        ("server.rs", _) => {
            if api_table().iter().any(|p| p == path) {
                Ok((format!("/api{path}"), Owner))
            } else {
                OUTSIDE_TABLE.iter().find(|(p, _)| *p == path).map(|(p, c)| (p.to_string(), *c)).ok_or_else(|| format!("server.rs: {path} is outside the API table and in no row of OUTSIDE_TABLE"))
            }
        }
        (_, Owner) => Ok((format!("/api{path}"), Owner)),
        ("agent_api/routes.rs", _) => {
            let code = production(include_str!("agent_api/routes.rs"));
            let writes = &code[code.find("let writes").unwrap()..code.find("refuse_run_tokens").unwrap()];
            Ok((path.to_string(), if paths_in(writes).iter().any(|p| p == path) { AgentNotRun } else { Agent }))
        }
        ("capture/routes.rs", _) => Ok((path.to_string(), if path == "/api/capture/pair" { PairingCode } else { CaptureKey })),
        (_, c) => Ok((path.to_string(), *c)),
    }
}

/// `(full path, the text of its handlers)` of every route the owner's token opens: what a phone may do with each is decided in `remote/`.
pub fn owner_routes() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (file, _) in FILES.iter().filter(|(_, c)| *c == Owner) {
        let text = std::fs::read_to_string(src().join(file)).unwrap();
        for route in production(&text).split(".route(\"").skip(1) {
            let (path, rest) = route.split_once('"').unwrap();
            let mut open = 1;
            let end = rest.find(|c: char| {
                open += i32::from(c == '(') - i32::from(c == ')');
                open == 0
            });
            if let Ok((path, Owner)) = credential_of(file, path) {
                out.push((path, rest[..end.unwrap()].to_string()));
            }
        }
    }
    out
}

fn table() -> Vec<(String, Credential)> {
    let mut rows = Vec::new();
    let mut missing = Vec::new();
    for (file, path) in every_route() {
        match credential_of(&file, &path) {
            Ok(row) => rows.push(row),
            Err(e) => missing.push(e),
        }
    }
    assert!(missing.is_empty(), "routes without a decided credential: {missing:#?}");
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows
}

#[test]
fn every_route_is_in_the_table_with_its_credential() {
    let rows = table();
    for (path, cred) in &rows {
        println!("{cred:?}\t{path}");
    }
    assert!(rows.len() > 150, "{} routes", rows.len());
    let count = |c: Credential| rows.iter().filter(|(_, x)| *x == c).count();
    assert_eq!(count(None), 1, "the calendar callback is the one route without a credential");
    assert_eq!(count(SocketTicket), 2);
    assert_eq!(count(WindowTicket), 1);
    assert_eq!(count(PairingCode), 1);
    assert_eq!(count(CaptureKey), 3);
    assert_eq!(count(Agent), 4);
    assert_eq!(count(AgentNotRun), 5);
    assert_eq!(count(GatewayKey), 3, "the control connection, a pairing, and the answer to every other path");
    for sentinel in ["/api/state", "/api/socket-ticket", "/api/agent-tokens/{id}/unlock", "/api/allow-list", "/api/netguard/pause", "/api/ui/ticket", "/api/local-models/migrate", "/api/local-models/migrate/{id}", "/api/local-models/migrate/{id}/cancel", "/api/local-models/migrate/runs", "/api/local-models/migrate/{id}/continue", "/api/local-models/migrate/{id}/undo", "/api/local-models/migrate/{id}/backup", "/api/local-models/runtime", "/api/local-models/runtime/setup", "/api/local-models/runtime/rollback", "/api/training/hub/preview", "/api/training/hub/preview/rows", "/api/training/hub/datasets", "/api/training/hub/datasets/{key}", "/api/training/hub/datasets/{key}/cancel", "/api/training/hub/datasets/{key}/prepare"] {
        assert!(rows.iter().any(|(p, c)| p == sentinel && *c == Owner), "{sentinel}");
    }
    // The routers merged into the API table really are merged there, before its guard (so their routes are the owner's).
    let code = production(include_str!("server.rs"));
    let table_text = &code[code.find("let api_routes = Router::new()").unwrap()..code.find("let api_routes = guard_api(").unwrap()];
    for m in ["crate::allow_list::http::routes", "crate::remote::http::routes", "crate::net::guard::http::routes", "crate::net::guard::http_owner::routes"] {
        assert!(table_text.contains(m), "{m} is merged into the API table");
    }
}

#[test]
fn the_walk_finds_a_route_of_a_new_file_and_a_new_route_outside_the_table() {
    assert!(credential_of("new_module/http.rs", "/api/new").unwrap_err().contains("in no row"));
    assert!(credential_of("server.rs", "/brand-new").unwrap_err().contains("outside the API table"));
    assert_eq!(credential_of("server.rs", "/ws").unwrap().1, SocketTicket);
}

#[tokio::test]
async fn each_door_answers_as_its_row_says() {
    let rows = table();
    let r = crate::agent_api::tests::rig().await;
    // The probes present wrong values on purpose: the flood lock is not what this walk looks at.
    r.api.flood.set_rules(crate::agent_api::flood::Rules { slow_after: 10_000, lock_after: 10_000, ..Default::default() });
    let agent = r.token("walker");
    let run = r.api.tokens.runs.mint("walk-run");
    let owner = crate::agent_api::tests::OWNER_TOKEN;
    let client = reqwest::Client::new();

    // The owner's routes: one stand-in handler per path behind the production guard (a refused request never reaches a handler).
    let mut app: Router<()> = Router::new();
    let mut owner_paths: Vec<&String> = rows.iter().filter(|(_, c)| *c == Owner).map(|(p, _)| p).collect();
    // A path with methods in two files (`/netguard/blocks`: GET in `http.rs`, POST in `http_owner.rs`) is mounted once here.
    owner_paths.dedup();
    for p in &owner_paths {
        app = app.route(p.as_str(), any(|| async { "reached" }));
    }
    let app = crate::server::guard_api(app, Arc::new(owner.to_string()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    for p in &owner_paths {
        let url = format!("{base}{}", p.replace(['{', '}'], ""));
        let none = client.post(&url).send().await.unwrap().status().as_u16();
        let as_agent = client.post(&url).bearer_auth(&agent).send().await.unwrap().status().as_u16();
        let as_run = client.post(&url).bearer_auth(&run).send().await.unwrap().status().as_u16();
        let as_owner = client.post(&url).bearer_auth(owner).send().await.unwrap().text().await.unwrap();
        assert_eq!((none, as_agent, as_run, as_owner.as_str()), (401, 403, 403, "reached"), "{p}");
    }

    // The agent routes: the real door. The owner's token is no agent token; a run token is refused by the writes.
    for (p, cred) in rows.iter().filter(|(_, c)| matches!(c, Agent | AgentNotRun)) {
        let path = p.replace("{id}", "p_00000000");
        let send = |t: Option<&str>| {
            let b = client.request(if path.ends_with("call") || path.ends_with("propose") || path.ends_with("apply") || path.ends_with("undo") { Method::POST } else { Method::GET }, format!("{}{path}", r.base)).json(&serde_json::json!({}));
            match t {
                Some(t) => b.bearer_auth(t),
                Option::None => b,
            }
        };
        assert_eq!(send(Option::None).send().await.unwrap().status(), 401, "{p} without a token");
        assert_eq!(send(Some(owner)).send().await.unwrap().status(), 401, "{p} with the owner's token");
        assert_ne!(send(Some(&agent)).send().await.unwrap().status(), 401, "{p} with an agent token");
        let as_run = send(Some(&run)).send().await.unwrap().status().as_u16();
        if *cred == AgentNotRun {
            assert_eq!(as_run, 403, "{p}: a run token is refused by the writes");
        } else {
            assert_ne!(as_run, 401, "{p}: a run token is an agent token");
        }
    }

    // The capture routes: neither the owner's token nor an agent token is a capture key, and the pairing code is not a bearer value.
    let cap = crate::capture::tests::rig().await;
    for (p, _) in rows.iter().filter(|(_, c)| matches!(c, CaptureKey | PairingCode)) {
        let path = p.replace("{id}", "c_00000000");
        for t in [Option::None, Some(owner), Some(agent.as_str())] {
            let mut b = cap.req(Method::POST, &path).header("origin", crate::capture::tests::origin(crate::capture::EXTENSION_ID)).json(&serde_json::json!({}));
            if let Some(t) = t {
                b = b.bearer_auth(t);
            }
            let s = b.send().await.unwrap().status().as_u16();
            assert!(s == 401 || s == 403 || s == 400 || s == 405, "{p} with {:?}: {s}", t.map(|_| "a token"));
            assert!(!(200..300).contains(&s));
        }
    }

    // The window ticket: the owner's bearer header is not a ticket.
    let door = crate::appwin::ticket::Door { tickets: Default::default(), token: Arc::new(owner.to_string()), port: 1 };
    let app: Router<()> = crate::appwin::ticket::routes(door);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>()).await.unwrap() });
    let res = client.post(format!("{base}/api/ticket/redeem")).bearer_auth(owner).json(&serde_json::json!({"ticket": "x"})).send().await.unwrap();
    assert_eq!(res.status(), 401);
    assert!(!res.text().await.unwrap().contains(owner));

    // The sockets: the owner's token in a header or the address is not a ticket.
    let tickets = crate::socket_ticket::SocketTickets::default();
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(axum::http::header::AUTHORIZATION, format!("Bearer {owner}").parse().unwrap());
    let none = std::collections::HashMap::new();
    assert_eq!(crate::socket_ticket::gate(&tickets, &headers, &none, &crate::socket_ticket::Purpose::Events, 1, Instant::now()), crate::socket_ticket::Gate::Refused);
}
