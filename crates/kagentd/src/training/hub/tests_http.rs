//! The routes of the datasets of the Hub (datasets.md sections 10 and 11): each status of the table once, through the same functions the
//! handlers call, with a fake Hub and viewer; a body with an unknown field is 400; and a source walk: nothing but the download's handler makes
//! the owner's click, and no tool, agent route, MCP server or settings tool names this module.

use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{json, Value};

use super::http::{answer, cancel_with, download_with, list_with, prepare_with, preview_with, remove_with, rows_with};
use super::items::ItemState;
use super::tests_download::{fx, REPO};
use super::Error;
use crate::local_models::tests_reach::src::{mask, production_files, strip_test, uses};

async fn body(r: Response) -> (StatusCode, Value) {
    let status = r.status();
    let bytes = axum::body::to_bytes(r.into_body(), 4 * 1024 * 1024).await.unwrap();
    (status, if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() })
}

fn download_body(preview_id: &str, files: &[&str]) -> Vec<u8> {
    json!({"previewId": preview_id, "source": "repo", "files": files, "mapping": {"instruction": "instruction", "solution": "solution"}, "licenceRead": true}).to_string().into_bytes()
}

#[tokio::test]
async fn the_routes_answer_as_the_table_says() {
    let f = fx().await;
    // Preview: 200, 400 (not an id), 404 (missing), 409 (gated), 429 (limited), 502 (not reached).
    let (s, p) = body(preview_with(&f.ds, json!({"repo": REPO}).to_string().as_bytes()).await).await;
    assert_eq!((s, p["repo"].as_str()), (StatusCode::OK, Some(REPO)));
    let id = p["previewId"].as_str().unwrap().to_string();
    let (s, e) = body(preview_with(&f.ds, br#"{"repo": "../x"}"#).await).await;
    assert_eq!((s, e["error"]["message"].as_str()), (StatusCode::BAD_REQUEST, Some("\"../x\" is not a dataset id (author/name)")));
    f.hub.status("/api/datasets/acme/gone", 404);
    assert_eq!(body(preview_with(&f.ds, br#"{"repo": "acme/gone"}"#).await).await.0, StatusCode::NOT_FOUND);
    f.hub.status("/api/datasets/acme/gated", 401);
    assert_eq!(body(preview_with(&f.ds, br#"{"repo": "acme/gated"}"#).await).await.0, StatusCode::CONFLICT);
    f.hub.json("/api/datasets/acme/busy", 429, json!({}));
    f.hub.header("/api/datasets/acme/busy", "ratelimit", "\"api\";r=0;t=9");
    let (s, e) = body(preview_with(&f.ds, br#"{"repo": "acme/busy"}"#).await).await;
    assert_eq!((s, e["waitS"].as_u64(), e["bucket"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some(9), Some("api")));
    assert!(e["error"]["message"].as_str().unwrap().contains("try again in 9 s"));
    assert_eq!(answer(Error::Upstream("the Hub could not be reached: refused".into())).status(), StatusCode::BAD_GATEWAY);
    // Rows: 200, and 404 for an unknown preview.
    let (s, r) = body(rows_with(&f.ds, json!({"previewId": id, "config": "default", "split": "train"}).to_string().as_bytes()).await).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert!(r.get("viewer").is_some(), "the fake viewer gives no rows: the viewer's state comes back");
    assert_eq!(body(rows_with(&f.ds, br#"{"previewId": "0000000000000000", "config": "default", "split": "train"}"#).await).await.0, StatusCode::NOT_FOUND);
    // The list: the limits.
    let (s, l) = body(list_with(&f.ds)).await;
    assert_eq!((s, l["limits"].clone()), (StatusCode::OK, json!({"maxFiles": 64, "maxTotalGb": 20, "warnGb": 2, "maxFileGb": 5})));
    // Download: 400 (not offered), 404 (expired), 202, 409 (already there).
    assert_eq!(body(download_with(&f.ds, &download_body(&id, &["run.py"])).await).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(body(download_with(&f.ds, &download_body("0000000000000000", &["data/train.jsonl"])).await).await.0, StatusCode::NOT_FOUND);
    let (s, d) = body(download_with(&f.ds, &download_body(&id, &["data/train.jsonl"])).await).await;
    assert_eq!((s, d["item"]["state"].as_str()), (StatusCode::ACCEPTED, Some("downloading")));
    let key = d["item"]["key"].as_str().unwrap().to_string();
    assert_eq!(body(download_with(&f.ds, &download_body(&id, &["data/train.jsonl"])).await).await.0, StatusCode::CONFLICT);
    f.wait_state(&key, ItemState::Ready).await;
    let (_, l) = body(list_with(&f.ds)).await;
    assert_eq!((l["items"][0]["key"].as_str(), l["items"][0]["state"].as_str()), (Some(key.as_str()), Some("ready")));
    // Prepare: 409 on a ready item, 404 on none. Cancel: 204, 404.
    assert_eq!(body(prepare_with(&f.ds, &key).await).await.0, StatusCode::CONFLICT);
    assert_eq!(body(prepare_with(&f.ds, "hd-nope").await).await.0, StatusCode::NOT_FOUND);
    assert_eq!(body(cancel_with(&f.ds, "hd-nope")).await.0, StatusCode::NOT_FOUND);
    // Remove: 200 with what was left; then 404.
    let (s, r) = body(remove_with(&f.ds, &key)).await;
    assert_eq!((s, r), (StatusCode::OK, json!({"leftInPlace": []})));
    assert_eq!(body(remove_with(&f.ds, &key)).await.0, StatusCode::NOT_FOUND);
    // Cancel of an item that is there: 204.
    let id = f.preview().await;
    let (_, d) = body(download_with(&f.ds, &download_body(&id, &["data/train.jsonl"])).await).await;
    let key = d["item"]["key"].as_str().unwrap().to_string();
    let (s, _) = body(cancel_with(&f.ds, &key)).await;
    assert!(s == StatusCode::NO_CONTENT || s == StatusCode::CONFLICT, "{s}: a cancel after the rows were made is refused while preparing");
}

#[tokio::test]
async fn a_body_with_an_unknown_field_is_400() {
    let f = fx().await;
    let (s, e) = body(preview_with(&f.ds, br#"{"repo": "acme/tiny", "token": "x"}"#).await).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(e["error"]["message"].as_str().unwrap().starts_with("not a request of this route: unknown field `token`"), "{e}");
    let id = f.preview().await;
    let mut b: Value = serde_json::from_slice(&download_body(&id, &["data/train.jsonl"])).unwrap();
    b["url"] = json!("https://elsewhere.example/x");
    assert_eq!(body(download_with(&f.ds, b.to_string().as_bytes()).await).await.0, StatusCode::BAD_REQUEST);
    let mut b: Value = serde_json::from_slice(&download_body(&id, &["data/train.jsonl"])).unwrap();
    b["mapping"]["code"] = json!("x");
    assert_eq!(body(download_with(&f.ds, b.to_string().as_bytes()).await).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(body(rows_with(&f.ds, br#"{"previewId": "x", "config": "a", "split": "b", "more": 1}"#).await).await.0, StatusCode::BAD_REQUEST);
    assert!(f.ds.items().is_empty() && f.r.lm.download_rows().is_empty());
}

#[test]
fn no_tool_agent_route_or_mcp_reaches_the_download() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = production_files(&root.join("main.rs"));
    assert!(files.iter().any(|f| f.ends_with("training/hub/http.rs")), "the walk sees the routes of this module");
    let mut makers = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap().display().to_string();
        let code = strip_test(&mask(&std::fs::read_to_string(f).unwrap()));
        if uses(&code, "DatasetClick(") {
            makers.push(rel.clone());
        }
        let far = ["tools/", "agent_api/", "mcp", "settings_tool/"].iter().any(|p| rel.contains(p));
        assert!(!(far && (code.contains("training::hub") || code.contains("hub_datasets") || uses(&code, "HubDatasets"))), "{rel} reaches the datasets of the Hub");
    }
    // The type's own file names it (`pub struct DatasetClick(pub(crate) ())`); the download's handler is the only one that makes one.
    assert_eq!(makers, vec!["local_models/download_url.rs".to_string(), "training/hub/http.rs".into()]);
    let url = strip_test(&mask(&std::fs::read_to_string(root.join("local_models/download_url.rs")).unwrap()));
    assert_eq!(url.matches("DatasetClick(").count(), 1, "download_url.rs only defines it");
}
