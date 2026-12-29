//! The viewer and the preview (datasets.md sections 3 and 7, security work). Two fakes on loopback: one Hub, one viewer. The answers are
//! written from documentation, not recorded (F46 to F52, U7, U10); no network; the token is made up at run time.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::preview::{guess, KEEP};
use super::viewer::{MAX_CALLS, SHOWN_CHARS};
use super::{Error, HubDatasets};
use crate::local_models::hub::fake::FakeHub;
use crate::local_models::hub::Hub;
use crate::local_models::tests::{gpu, rig, Rig};

const SHA: &str = "4a1b2c3d4e5f60718293a4b5c6d7e8f901234567";
const REPO: &str = "acme/rust-tasks";

fn fixture(name: &str) -> Value {
    let text = match name {
        "info" => include_str!("fixtures/info.json"),
        "tree-main" => include_str!("fixtures/tree-main.json"),
        "tree-parquet" => include_str!("fixtures/tree-parquet.json"),
        "is-valid" => include_str!("fixtures/viewer-is-valid.json"),
        "splits" => include_str!("fixtures/viewer-splits.json"),
        "size" => include_str!("fixtures/viewer-size.json"),
        "viewer-info" => include_str!("fixtures/viewer-info.json"),
        "parquet" => include_str!("fixtures/viewer-parquet.json"),
        _ => include_str!("fixtures/viewer-first-rows.json"),
    };
    let mut v: Value = serde_json::from_str(text).unwrap();
    assert!(v["_source"].as_str().unwrap().starts_with("from documentation, not recorded"), "{name}");
    v.as_object_mut().unwrap().remove("_source");
    match v.get("page").cloned() {
        Some(page) => page,
        None => v,
    }
}

fn made_up_token() -> String {
    format!("{}_{}", "hf", "madeup".repeat(4))
}

struct Fx {
    r: Rig,
    _t: crate::training::tests::Rig,
    hub: FakeHub,
    viewer: FakeHub,
    ds: Arc<HubDatasets>,
}

/// A Hub and a viewer that answer every call of a public dataset, and the datasets part on them.
async fn fx() -> Fx {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let (hub, viewer) = (FakeHub::start().await, FakeHub::start().await);
    hub.json(&format!("/api/datasets/{REPO}"), 200, fixture("info"));
    hub.json(&format!("/api/datasets/{REPO}/tree/{SHA}"), 200, fixture("tree-main"));
    hub.json(&format!("/api/datasets/{REPO}/tree/refs%2Fconvert%2Fparquet"), 200, fixture("tree-parquet"));
    hub.text(&format!("/datasets/{REPO}/resolve/{SHA}/README.md"), "text/plain", "---\nlicense: mit\n---\n# Rust tasks\n");
    for (path, name) in [("/is-valid", "is-valid"), ("/splits", "splits"), ("/size", "size"), ("/info", "viewer-info"), ("/parquet", "parquet"), ("/first-rows", "first-rows")] {
        viewer.json(path, 200, fixture(name));
    }
    let token = r.lm.dirs.config.join("hf.secret");
    Arc::get_mut(&mut r.lm).unwrap().hub = Hub::for_test(hub.base(), token);
    let t = crate::training::tests::rig();
    let ds = HubDatasets::new(r.lm.clone(), Hub::viewer_for_test(viewer.base()), t.t.clone());
    Fx { r, _t: t, hub, viewer, ds }
}

async fn set_token(f: &Fx) {
    f.r.lm.hub.set_token(&made_up_token()).await.unwrap();
}

#[tokio::test]
async fn a_public_dataset_preview_shows_card_splits_files_and_rows() {
    let f = fx().await;
    let p = f.ds.preview(&format!("https://huggingface.co/datasets/{REPO}")).await.unwrap();
    assert_eq!((p.repo.as_str(), p.revision.as_str(), p.url.as_str()), (REPO, SHA, "https://huggingface.co/datasets/acme/rust-tasks"));
    assert_eq!(p.preview_id.len(), 16);
    assert!(p.preview_id.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!((p.card.licence.clone(), p.gated_text.clone()), (vec!["mit".to_string()], None));
    assert!(p.readme.as_ref().unwrap().text.contains("# Rust tasks"));
    assert_eq!(p.viewer.state, "ok");
    assert_eq!(p.viewer.splits.iter().map(|s| (s.config.as_str(), s.split.as_str(), s.rows)).collect::<Vec<_>>(), vec![("default", "train", Some(1200)), ("default", "test", Some(100))]);
    let mut names: Vec<&str> = p.viewer.features.iter().map(|x| x.name.as_str()).collect();
    names.sort();
    assert_eq!(names, vec!["code", "prompt", "tests"]);
    let rows = p.first_rows.as_ref().unwrap();
    assert_eq!((rows.split.as_str(), rows.columns.clone(), rows.rows[0][0].text.as_str()), ("train", vec!["prompt".to_string(), "code".into(), "tests".into()], "Add two numbers"));
    let offered: Vec<&str> = p.repo_files.files.iter().map(|x| x.path.as_str()).collect();
    assert!(offered.contains(&"data/train-00000-of-00001.parquet") && offered.contains(&"data/test.jsonl"), "{offered:?}");
    assert!(!offered.iter().any(|x| ["README.md", "LICENSE", "loader.py"].contains(x)), "the card and the licence come with the data, a program never: {offered:?}");
    let parquet = p.parquet_files.as_ref().unwrap();
    assert_eq!(parquet.files.iter().map(|x| (x.path.as_str(), x.config.as_deref(), x.split.as_deref())).collect::<Vec<_>>(), vec![("default/train/0000.parquet", Some("default"), Some("train"))]);
    assert!(p.not_offered.iter().any(|n| n.path == "loader.py"), "a program is listed as not offered");
    assert!(!p.not_offered.iter().any(|n| n.path == "README.md" || n.path == "LICENSE"), "the card and the licence are not listed as refused either");
    assert!(p.not_offered.iter().any(|n| n.path == "default/test/0000.parquet" && n.reason == "no published checksum"), "{:?}", p.not_offered);
    assert_eq!(p.mapping_guess.instruction, "prompt");
    assert_eq!((p.mapping_guess.solution.as_str(), p.mapping_guess.tests.as_deref()), ("code", Some("tests")));
    assert_eq!(p.free_bytes, Some(500_000 * 1024 * 1024));
    assert!(f.hub.seen().iter().all(|s| !s.path.contains("/resolve/") || s.path.ends_with("README.md")), "no data file is fetched by a preview");
    assert!(f.viewer.seen().iter().all(|s| s.query.starts_with("dataset=acme%2Frust-tasks")), "{:?}", f.viewer.seen());
}

#[tokio::test]
async fn the_viewer_saying_none_still_gives_the_file_list() {
    for code in [501u16, 500] {
        let f = fx().await;
        f.viewer.status("/is-valid", code);
        let p = f.ds.preview(REPO).await.unwrap();
        assert_eq!(p.viewer.state, "none", "{code}");
        assert!(p.viewer.reason.as_deref().unwrap().contains("the files are listed below"), "{code}: {:?}", p.viewer.reason);
        assert!(!p.repo_files.files.is_empty(), "{code}");
        assert!(p.first_rows.is_none());
        assert_eq!(p.mapping_guess.instruction, "instruction", "no columns: the registry's names");
    }
}

#[tokio::test]
async fn a_pending_viewer_says_when_to_try_again() {
    let f = fx().await;
    f.viewer.json("/is-valid", 503, json!({"error": "The dataset viewer is not available for this dataset yet"}));
    f.viewer.header("/is-valid", "retry-after", "30");
    let p = f.ds.preview(REPO).await.unwrap();
    assert_eq!((p.viewer.state.as_str(), p.viewer.retry_after_s), ("pending", Some(30)));
    assert!(!p.viewer.reason.clone().unwrap().contains("The dataset viewer is not available"), "the viewer's own words are not shown raw");
}

#[tokio::test]
async fn a_gated_dataset_without_a_token_says_accept_the_terms() {
    let f = fx().await;
    let mut info = fixture("info");
    info["gated"] = json!("manual");
    f.hub.json(&format!("/api/datasets/{REPO}"), 200, info);
    f.hub.status(&format!("/api/datasets/{REPO}/tree/{SHA}"), 401);
    let Err(Error::Conflict(text)) = f.ds.preview(REPO).await else { panic!("a 409") };
    assert!(text.contains("https://huggingface.co/datasets/acme/rust-tasks") && text.contains("Settings -> Models -> Download models"), "{text}");
    assert!(text.starts_with("acme/rust-tasks is gated or private: accept its terms"), "{text}");
    // With every call answered, the gated sentence is still said, before anything else.
    let f2 = fx().await;
    let mut info = fixture("info");
    info["gated"] = json!("auto");
    f2.hub.json(&format!("/api/datasets/{REPO}"), 200, info);
    let p = f2.ds.preview(REPO).await.unwrap();
    assert!(p.gated_text.as_deref().unwrap().contains("Settings -> Models -> Download models"));
}

#[tokio::test]
async fn a_gated_dataset_with_a_refused_token_says_so() {
    let f = fx().await;
    set_token(&f).await;
    f.hub.status(&format!("/api/datasets/{REPO}/tree/{SHA}"), 403);
    let Err(Error::Conflict(text)) = f.ds.preview(REPO).await else { panic!("a 409") };
    assert_eq!(text, "the Hub refused the token for acme/rust-tasks: accept the dataset's terms on the site with that account");
    assert!(f.viewer.seen().iter().all(|s| s.authorization.is_none()), "the viewer never gets the token");
    assert!(!text.contains(&made_up_token()));
}

#[tokio::test]
async fn a_missing_or_private_dataset_is_404_with_both_words() {
    let f = fx().await;
    f.hub.status(&format!("/api/datasets/{REPO}"), 404);
    let Err(Error::Missing(text)) = f.ds.preview(REPO).await else { panic!("a 404") };
    assert_eq!(text, "the Hub has no dataset acme/rust-tasks, or it is private (the Hub answers the same for both)");
}

#[tokio::test]
async fn a_rate_limited_hub_says_when_to_try_again() {
    let f = fx().await;
    f.hub.json(&format!("/api/datasets/{REPO}"), 429, json!({"error": "rate limited"}));
    f.hub.header(&format!("/api/datasets/{REPO}"), "ratelimit", "\"api\";r=0;t=42");
    let Err(Error::Limited { text, wait_s, bucket }) = f.ds.preview(REPO).await else { panic!("a 429") };
    assert_eq!((wait_s, bucket.as_deref()), (Some(42), Some("api")));
    assert!(text.contains("try again in 42 s"), "{text}");
}

#[tokio::test]
async fn a_cell_with_control_characters_is_shown_escaped() {
    let f = fx().await;
    let mut rows = fixture("first-rows");
    rows["rows"][0]["row"]["prompt"] = json!("a\u{0}b\u{1b}[31mc\u{202e}d");
    f.viewer.json("/first-rows", 200, rows);
    let p = f.ds.preview(REPO).await.unwrap();
    assert_eq!(p.first_rows.as_ref().unwrap().rows[0][0].text, "a\\u{0000}b\\u{001B}[31mc\\u{202E}d");
}

#[tokio::test]
async fn a_ten_megabyte_cell_is_cut_or_the_answer_refused() {
    let f = fx().await;
    let mut rows = fixture("first-rows");
    rows["rows"][0]["row"]["prompt"] = json!("x".repeat(10 * 1024 * 1024));
    f.viewer.json("/first-rows", 200, rows);
    let p = f.ds.preview(REPO).await.unwrap();
    assert!(p.first_rows.is_none());
    assert!(p.rows_reason.as_deref().unwrap().contains("larger than 2 MB"), "{:?}", p.rows_reason);
    let mut rows = fixture("first-rows");
    rows["rows"][0]["row"]["prompt"] = json!("y".repeat(1024 * 1024));
    f.viewer.json("/first-rows", 200, rows);
    let p = f.ds.preview(REPO).await.unwrap();
    let cell = &p.first_rows.as_ref().unwrap().rows[0][0];
    assert_eq!((cell.text.chars().count(), cell.cut), (SHOWN_CHARS, true));
}

#[tokio::test]
async fn at_most_five_rows_and_twenty_columns_are_shown() {
    let f = fx().await;
    let names: Vec<String> = (0..30).map(|i| format!("c{i}")).collect();
    let row: serde_json::Map<String, Value> = names.iter().map(|n| (n.clone(), json!(n))).collect();
    let many = json!({
        "features": names.iter().enumerate().map(|(i, n)| json!({"feature_idx": i, "name": n, "type": {"dtype": "string", "_type": "Value"}})).collect::<Vec<_>>(),
        "rows": (0..9).map(|i| json!({"row_idx": i, "row": row, "truncated_cells": []})).collect::<Vec<_>>(),
        "truncated": false
    });
    f.viewer.json("/first-rows", 200, many);
    let p = f.ds.preview(REPO).await.unwrap();
    let r = p.first_rows.as_ref().unwrap();
    assert_eq!((r.rows.len(), r.columns.len(), r.rows[0].len(), r.truncated), (5, 20, 20, true));
}

#[tokio::test]
async fn hostile_names_and_card_text_stay_text() {
    let f = fx().await;
    let hostile = "<img src=x onerror=alert(1)>";
    let mut info = fixture("info");
    info["cardData"]["pretty_name"] = json!(hostile);
    f.hub.json(&format!("/api/datasets/{REPO}"), 200, info);
    let mut rows = fixture("first-rows");
    rows["features"][0]["name"] = json!(hostile);
    rows["rows"][0]["row"][hostile] = json!(hostile);
    f.viewer.json("/first-rows", 200, rows);
    let p = f.ds.preview(REPO).await.unwrap();
    assert_eq!(p.card.pretty_name.as_deref(), Some(hostile));
    let r = p.first_rows.as_ref().unwrap();
    assert_eq!((r.columns[0].as_str(), r.rows[0][0].text.as_str()), (hostile, hostile), "passed through as text: the page renders text");
}

#[test]
fn the_mapping_guess_uses_the_registry_field_names() {
    let cols = |c: &[&str]| c.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let g = guess(&cols(&["id", "question", "answer", "rationale", "test"]));
    assert_eq!((g.instruction.as_str(), g.solution.as_str(), g.tests.as_deref(), g.explanation.as_deref()), ("question", "answer", Some("test"), Some("rationale")));
    let g = guess(&cols(&["problem", "response", "solution"]));
    assert_eq!((g.instruction.as_str(), g.solution.as_str()), ("problem", "solution"), "the registry's order: solution before response");
    let g = guess(&cols(&["text"]));
    assert_eq!((g.instruction.as_str(), g.solution.as_str(), g.tests, g.explanation), ("instruction", "solution", None, None));
}

#[tokio::test]
async fn a_preview_expires_and_the_ninth_drops_the_oldest() {
    let f = fx().await;
    let first = f.ds.preview(REPO).await.unwrap();
    assert!(f.ds.previews.get(&first.preview_id).is_some());
    f.ds.previews.age(&first.preview_id, KEEP + Duration::from_secs(1));
    assert!(f.ds.previews.get(&first.preview_id).is_none(), "after 30 minutes it is gone");
    let mut ids = Vec::new();
    for _ in 0..9 {
        ids.push(f.ds.preview(REPO).await.unwrap().preview_id.clone());
    }
    assert!(f.ds.previews.get(&ids[0]).is_none(), "the ninth drops the oldest");
    assert!(ids[1..].iter().all(|id| f.ds.previews.get(id).is_some()));
    let Err(Error::Missing(text)) = f.ds.preview_rows(&ids[0], "default", "train").await else { panic!("a 404") };
    assert_eq!(text, "this preview has expired: look at it again");
}

#[tokio::test]
async fn the_viewer_is_called_at_most_seven_times_for_a_preview() {
    let f = fx().await;
    let p = f.ds.preview(REPO).await.unwrap();
    assert!(f.viewer.seen().len() <= MAX_CALLS && p.viewer_calls as usize == f.viewer.seen().len(), "{}", f.viewer.seen().len());
    // A split's rows are one more call each, on the owner's press.
    let r = f.ds.preview_rows(&p.preview_id, "default", "test").await.unwrap().unwrap();
    assert_eq!(r.split, "test");
    let Err(Error::Bad(_)) = f.ds.preview_rows(&p.preview_id, "default", "nope").await else { panic!("a split the preview did not list") };
    // A 429 of the viewer on the rows is the route's 429.
    f.viewer.json("/first-rows", 429, json!({}));
    f.viewer.header("/first-rows", "ratelimit", "\"api\";r=0;t=7");
    let Err(Error::Limited { wait_s, .. }) = f.ds.preview_rows(&p.preview_id, "default", "test").await else { panic!("a 429") };
    assert_eq!(wait_s, Some(7));
}
