//! The page and the API's 404 on a loopback listener; moved from server.rs (`mod web_tests`).

use super::*;

/// A listener with a stand-in API of the same shape as `router` (a nested router with the fallback) and the page.
async fn serve(dist: &std::path::Path) -> String {
    let api = Router::new().route("/state", get(|| async { "state" })).fallback(api_not_found);
    let app = with_web(Router::new().nest("/api", api), dist);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

#[tokio::test]
async fn an_address_of_the_window_gets_the_page_and_an_unknown_api_route_a_404_json() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<!doctype html><title>KAgent</title>").unwrap();
    let url = serve(dir.path()).await;
    for path in ["/", "/settings/models", "/tickets/KA-1", "/chat/0a1b2c", "/runs/run_1/T2"] {
        let res = reqwest::get(format!("{url}{path}")).await.unwrap();
        assert_eq!(res.status(), 200, "{path}");
        assert_eq!(res.headers()["cache-control"], "no-cache", "{path}");
        assert_eq!(res.headers()["content-security-policy"], "frame-ancestors 'none'", "{path}: no other page frames KAgent's");
        assert!(res.text().await.unwrap().contains("<title>KAgent</title>"), "{path}");
    }
    let ok = reqwest::get(format!("{url}/api/state")).await.unwrap();
    assert_eq!(ok.text().await.unwrap(), "state");
    for path in ["/api/nothing", "/api/sessions/s1/nothing"] {
        let res = reqwest::get(format!("{url}{path}")).await.unwrap();
        assert_eq!(res.status(), 404, "{path}");
        assert_eq!(res.headers()["content-type"], "application/json", "{path}");
        let body: serde_json::Value = res.json().await.unwrap();
        assert_eq!(body["error"]["code"], "not_found", "{path}");
    }
}
