//! The routes of servers at an address take the owner's token only: an agent token is 403 on each (mcp-client.md section 8.3).

use std::sync::Arc;

use axum::routing::{get, post, put};
use axum::Router;

const PATHS: [(&str, &str); 7] = [("GET", "/mcp"), ("POST", "/mcp/servers"), ("PUT", "/mcp/servers/gozd"), ("POST", "/mcp/servers/gozd/tools"), ("PUT", "/mcp/servers/gozd/tools/echo"), ("POST", "/mcp/test"), ("POST", "/mcp/paste")];

#[tokio::test]
async fn an_agent_token_is_403_on_every_route_the_owners_is_accepted_and_a_wrong_one_is_401() {
    let ok = || async { "ok" };
    let routes = Router::new()
        .route("/mcp", get(ok))
        .route("/mcp/servers", post(ok))
        .route("/mcp/servers/{name}", put(ok))
        .route("/mcp/servers/{name}/tools", post(ok))
        .route("/mcp/servers/{name}/tools/{tool}", put(ok))
        .route("/mcp/test", post(ok))
        .route("/mcp/paste", post(ok));
    let app = Router::new().nest("/api", crate::server::guard_api(routes, Arc::new("owner-token-0123456789".to_string())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let http = reqwest::Client::new();
    for (method, path) in PATHS {
        let status = |token: Option<&str>| {
            let mut req = http.request(method.parse().unwrap(), format!("{base}/api{path}"));
            if let Some(t) = token {
                req = req.bearer_auth(t);
            }
            async move { req.send().await.unwrap().status().as_u16() }
        };
        assert_eq!(status(Some("owner-token-0123456789")).await, 200, "{method} {path}");
        assert_eq!(status(Some("at_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")).await, 403, "{method} {path}: an agent token");
        assert_eq!(status(Some("something-else")).await, 401, "{method} {path}");
        assert_eq!(status(None).await, 401, "{method} {path}: none");
    }
}

#[test]
fn the_real_router_has_those_routes_inside_the_guarded_api() {
    let source = include_str!("../server.rs");
    let guarded = source.find("guard_api(api_routes").expect("the api routes are guarded");
    for route in ["/mcp\"", "/mcp/servers\"", "/mcp/servers/{name}\"", "/mcp/servers/{name}/tools\"", "/mcp/servers/{name}/tools/{tool}\"", "/mcp/test\"", "/mcp/paste\""] {
        let at = source.find(&format!(".route(\"{route}")).unwrap_or_else(|| panic!("{route} is not a route"));
        assert!(at < guarded, "{route} is registered after the guard");
    }
}
