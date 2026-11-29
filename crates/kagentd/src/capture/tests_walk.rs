//! The walk over the route table (extension.md section 10): a capture key, with the right origin and without, is refused by EVERY
//! route of the API. The table is read from `server.rs` itself; a router with one handler per path and the production guard
//! (`server::guard_api`) answers for them, because the real handlers need the daemon's whole state, and a refused request never reaches
//! a handler.

use axum::routing::any;
use axum::Router;
use reqwest::{Method, StatusCode};

use super::tests::{origin, rig, API_TOKEN};
use super::EXTENSION_ID;

const SERVER: &str = include_str!("../server.rs");

/// The paths of `api_routes` (without `/api`), and how many `.route(` calls the production part of `server.rs` has in all.
fn table() -> (Vec<String>, usize) {
    let code = SERVER.split("#[cfg(test)]").next().unwrap();
    let start = code.find("let api_routes = Router::new()").expect("the table starts here");
    let end = code.find(".fallback(api_not_found);").expect("and ends here");
    let paths = code[start..end].split(".route(\"").skip(1).map(|rest| rest.split('"').next().unwrap().to_string()).collect();
    (paths, code.matches(".route(\"").count())
}

#[test]
fn the_table_is_read_whole() {
    let (paths, all) = table();
    assert!(paths.len() > 120, "{} paths", paths.len());
    for sentinel in ["/state", "/settings", "/tickets/{key}", "/memory/{name}/forget", "/approvals/{id}", "/extension/keys/{id}", "/ui/tools/{name}/call", "/stop-all"] {
        assert!(paths.iter().any(|p| p == sentinel), "{sentinel}");
    }
    // Outside the table: the calendar callback, `/ws` and `/live` (their own token checks). A new route outside it must be listed here.
    assert_eq!(all, paths.len() + 3, "a route was added to server.rs outside the table: decide what a capture key may do there");
}

#[tokio::test]
async fn a_capture_key_is_refused_by_every_route_of_the_api() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let (paths, _) = table();
    let mut app: Router<()> = Router::new();
    for p in &paths {
        app = app.route(&format!("/api{p}"), any(|| async { "reached" }));
    }
    let app = crate::server::guard_api(app.fallback(|| async { StatusCode::NOT_FOUND }), std::sync::Arc::new(API_TOKEN.to_string()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut checked = 0;
    let mut extra = paths.iter().map(|p| format!("/api{p}")).collect::<Vec<_>>();
    extra.push("/api/nothing/at/all".into());
    for path in extra {
        let path = path.replace(['{', '}'], "");
        for method in [Method::GET, Method::POST, Method::PUT, Method::DELETE, Method::PATCH] {
            for o in [Some(origin(EXTENSION_ID)), Some("https://example.com".to_string()), None] {
                let mut b = r.client.request(method.clone(), format!("{base}{path}")).header("authorization", format!("Bearer {key}"));
                match &o {
                    Some(o) => b = b.header("origin", o),
                    // No Origin, but the extension's own header (what its GET carries): still no way into any other route.
                    None => b = b.header("x-kagent-extension", EXTENSION_ID),
                }
                let res = b.send().await.unwrap();
                assert!(matches!(res.status().as_u16(), 401 | 403), "{method} {path} {o:?} answered {}", res.status());
                super::tests::no_wildcard(&res);
                let text = res.text().await.unwrap();
                assert!(!text.contains(API_TOKEN) && !text.contains("reached"), "{path}: {text}");
                checked += 1;
            }
        }
    }
    assert!(checked > 1800, "{checked}");
    // And the guard still lets the real token in: the walk is not refusing everything for a wrong reason.
    let ok = r.client.get(format!("{base}/api/state")).header("authorization", format!("Bearer {API_TOKEN}")).send().await.unwrap();
    assert_eq!(ok.text().await.unwrap(), "reached");
}

#[tokio::test]
async fn the_capture_routes_themselves_refuse_the_other_methods_and_the_token() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let o = origin(EXTENSION_ID);
    for (method, path) in [(Method::PUT, "/api/capture"), (Method::DELETE, "/api/capture"), (Method::POST, "/api/capture/projects"), (Method::DELETE, "/api/capture/c1"), (Method::GET, "/api/capture/pair")] {
        let res = r.with_key(method.clone(), path, &key, Some(&o)).send().await.unwrap();
        assert!(matches!(res.status().as_u16(), 401 | 403 | 405), "{method} {path} {}", res.status());
    }
    // The daemon's token is not a capture key, with the right origin or without.
    for path in ["/api/capture/projects", "/api/capture/c1"] {
        let res = r.with_key(Method::GET, path, API_TOKEN, Some(&o)).send().await.unwrap();
        assert_eq!(res.status(), 401, "{path}");
    }
}
