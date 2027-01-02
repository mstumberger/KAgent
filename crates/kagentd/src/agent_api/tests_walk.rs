//! The walks over the route tables (agent-integration.md sections 2 and 11): an agent token is refused by EVERY route of the owner's
//! API (the table is read from `server.rs` itself, with the production guard), the owner's token is refused by every agent route, and no
//! answer of an agent route holds the owner's token.

use axum::routing::any;
use axum::Router;
use reqwest::{Method, StatusCode};

use super::tests::{rig, OWNER_TOKEN};

const SERVER: &str = include_str!("../server.rs");
const AGENT_ROUTES: &str = include_str!("routes.rs");

/// The paths of `api_routes` (without `/api`), and how many `.route(` calls the production part of `server.rs` has in all.
fn table() -> (Vec<String>, usize) {
    let code = SERVER.split("#[cfg(test)]").next().unwrap();
    let start = code.find("let api_routes = Router::new()").expect("the table starts here");
    let end = code.find(".fallback(api_not_found);").expect("and ends here");
    let paths = code[start..end].split(".route(\"").skip(1).map(|rest| rest.split('"').next().unwrap().to_string()).collect();
    (paths, code.matches(".route(\"").count())
}

/// The full paths of the agent routes, from the production part of `routes.rs`.
fn agent_paths() -> Vec<String> {
    let code = AGENT_ROUTES.split("#[cfg(test)]").next().unwrap();
    code.split(".route(\"").skip(1).map(|rest| rest.split('"').next().unwrap().to_string()).collect()
}

#[test]
fn the_tables_are_read_whole() {
    let (paths, all) = table();
    assert!(paths.len() > 120, "{} paths", paths.len());
    for sentinel in ["/state", "/settings", "/approvals/{id}", "/ui/tools/{name}/call", "/stop-all", "/agent-tokens", "/agent-tokens/{id}", "/workflows", "/workflows/{name}", "/workflows/{name}/duplicate", "/workflows/{name}/schedule", "/flows", "/flows/{name}", "/flows/node-kinds", "/flows/{name}/check", "/flows/{name}/layout", "/flows/{name}/run", "/flows/{name}/schedule", "/runs/{id}/nodes/{node}/answer", "/markets/holdings", "/markets/holdings/lots/{id}", "/markets/holdings/{ticker}", "/markets/holdings/{ticker}/stop", "/markets/rules", "/markets/rules/backtest", "/markets/rules/{id}", "/markets/rules/{id}/enabled", "/import/mcp", "/import/instructions", "/mcp/paste", "/root", "/package/stop", "/projects", "/projects/{name}", "/tickets/signals", "/tickets/signals/set-aside", "/tickets/proposals", "/tickets/{key}/desk/start", "/tickets/{key}/move", "/desk/queue", "/desk/pause", "/desk/resume", "/tickets/{key}", "/media/jobs", "/media/jobs/{id}/cancel", "/media/jobs/{id}/retry"] {
        assert!(paths.iter().any(|p| p == sentinel), "{sentinel}");
    }
    assert!(!paths.iter().any(|p| p == "/tools/{name}/call"), "the owner's full tool route for MCP is gone");
    assert!(!paths.iter().any(|p| p.starts_with("/agent/")), "the agent routes are mounted outside the owner's table");
    // Outside the table: the calendar callback, `/ws` and `/live` (their own token checks). A new route outside it must be listed here.
    assert_eq!(all, paths.len() + 3, "a route was added to server.rs outside the table: decide what an agent token may do there");
    let agent = agent_paths();
    assert!(!agent.is_empty() && agent.iter().all(|p| p.starts_with("/api/agent/")), "{agent:?}");
}

#[tokio::test]
async fn an_agent_token_is_refused_by_every_route_of_the_owners_api() {
    let r = rig().await;
    let token = r.token("hostile");
    let (paths, _) = table();
    let mut app: Router<()> = Router::new();
    for p in &paths {
        app = app.route(&format!("/api{p}"), any(|| async { "reached" }));
    }
    let app = crate::server::guard_api(app.fallback(|| async { StatusCode::NOT_FOUND }), std::sync::Arc::new(OWNER_TOKEN.to_string()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut extra = paths.iter().map(|p| format!("/api{p}")).collect::<Vec<_>>();
    extra.extend(["/api/nothing/at/all".to_string(), "/api/agent/status".to_string(), "/api/tools/system_info/call".to_string()]);
    let mut checked = 0;
    for path in extra {
        let path = path.replace(['{', '}'], "");
        for method in [Method::GET, Method::POST, Method::PUT, Method::DELETE, Method::PATCH] {
            let res = r.client.request(method.clone(), format!("{base}{path}")).header("authorization", format!("Bearer {token}")).send().await.unwrap();
            assert_eq!(res.status().as_u16(), 403, "{method} {path}: an agent token is refused as one (403)");
            let text = res.text().await.unwrap();
            assert!(!text.contains(OWNER_TOKEN) && !text.contains("reached"), "{path}: {text}");
            checked += 1;
        }
    }
    assert!(checked > 600, "{checked}");
    // And the guard still lets the owner's token in: the walk is not refusing everything for a wrong reason.
    let ok = r.client.get(format!("{base}/api/state")).header("authorization", format!("Bearer {OWNER_TOKEN}")).send().await.unwrap();
    assert_eq!(ok.text().await.unwrap(), "reached");
}

/// An id or a name for each parameter of a path.
fn fill(path: &str) -> String {
    path.replace(":id", "p_00000000").replace("{id}", "p_00000000")
}

#[tokio::test]
async fn the_owners_token_is_refused_by_every_agent_route_and_is_in_no_answer_of_them() {
    let r = rig().await;
    // The walk presents the owner's token (a wrong value at this door) 45 times: the flood lock (tests_flood.rs) would answer 429 to
    // the later ones, and this walk asserts the door's own 401.
    r.api.flood.set_rules(super::flood::Rules { slow_after: 10_000, lock_after: 10_000, ..Default::default() });
    let token = r.token("hostile");
    let paths: Vec<String> = agent_paths().iter().map(|p| fill(p)).collect();
    for path in &paths {
        for method in [Method::GET, Method::POST, Method::PUT, Method::DELETE, Method::PATCH] {
            let res = r.req(method.clone(), path, OWNER_TOKEN).send().await.unwrap();
            assert_eq!(res.status(), 401, "{method} {path}: the owner's token is not an agent token");
            assert!(!res.text().await.unwrap().contains(OWNER_TOKEN));
        }
        // With a real agent token every method and every path answers without the owner's token, whatever the status.
        for method in [Method::GET, Method::POST, Method::PUT, Method::DELETE] {
            let res = r.req(method.clone(), path, &token).json(&serde_json::json!({})).send().await.unwrap();
            let text = res.text().await.unwrap();
            assert!(!text.contains(OWNER_TOKEN), "{method} {path}: {text}");
        }
    }
    assert!(r.audit_text().find(OWNER_TOKEN).is_none(), "the audit log never holds it");
}
