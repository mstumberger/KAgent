use std::sync::Arc;

use serde_json::{json, Value};

use super::*;

fn feature() -> Value {
    json!({"id": "a-page", "area": "Window and look", "title": "A page", "text": "KAgent has a page.", "steps": ["Open it."], "pictures": ["a-page-1"], "notTried": false})
}

fn list_with(f: Value) -> String {
    json!({"installed": "v0.0.3", "versions": [{"version": "v0.0.3", "summaries": [{"area": "Voice", "text": "Talk."}], "features": [f], "lines": [{"area": "Voice", "text": "KAgent can talk.", "notTried": true}]}]}).to_string()
}

#[test]
fn the_shipped_list_parses_newest_first_and_installed_is_the_first() {
    let list = parse(LIST).expect("docs/whats-new/list.json is valid");
    assert_eq!(list.installed, list.versions[0].version);
    assert!(!list.versions[0].lines.is_empty(), "the first list's lines are in it");
    assert_eq!(installed(), Some(list.installed.as_str()));
}

#[test]
fn every_picture_of_the_shipped_list_exists_in_the_web_folder() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/public/whats-new");
    for v in &parse(LIST).unwrap().versions {
        for f in &v.features {
            for p in &f.pictures {
                assert!(dir.join(format!("{p}.png")).is_file(), "{p}.png is missing");
            }
        }
    }
}

#[test]
fn a_list_that_is_not_valid_is_served_empty_and_never_as_an_error() {
    let http = list_with({ let mut f = feature(); f["text"] = json!("see http://x.example"); f });
    let missing = list_with(json!({"id": "x"}));
    for bad in ["{not json", "{}", missing.as_str(), http.as_str()] {
        let l = read(bad);
        assert!(l.versions.is_empty() && l.installed.is_empty(), "{bad}");
    }
    assert_eq!(read(&list_with(feature())).installed, "v0.0.3");
    assert!(serde_json::to_value(read("x")).unwrap()["versions"].as_array().unwrap().is_empty());
}

#[test]
fn the_text_the_generator_and_the_page_refuse_is_refused_here_too() {
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fixtures/whats-new-hostile.json")).unwrap()).unwrap();
    for row in fixture["refused"].as_array().unwrap() {
        assert!(refusal(row["text"].as_str().unwrap(), 400).is_some(), "refused: {}", row["why"]);
    }
    for row in fixture["accepted"].as_array().unwrap() {
        assert_eq!(refusal(row["text"].as_str().unwrap(), 400), None, "accepted: {}", row["why"]);
    }
}

#[test]
fn a_good_feature_is_accepted() {
    let list = parse(&list_with(feature())).expect("valid");
    assert_eq!(list.versions[0].features[0].pictures, vec!["a-page-1"]);
}

#[test]
fn an_unknown_field_is_refused_at_every_level() {
    let mut f = feature();
    f["extra"] = json!(1);
    assert!(parse(&list_with(f)).unwrap_err().contains("unknown field"));
    let mut doc: Value = serde_json::from_str(&list_with(feature())).unwrap();
    doc["versions"][0]["lines"][0]["more"] = json!(true);
    assert!(parse(&doc.to_string()).unwrap_err().contains("unknown field"));
    doc = serde_json::from_str(&list_with(feature())).unwrap();
    doc["other"] = json!(1);
    assert!(parse(&doc.to_string()).unwrap_err().contains("unknown field"));
}

#[test]
fn hostile_text_is_refused_wherever_it_stands() {
    for (field, bad) in [
        ("text", "::widget{src=x}"),
        ("text", "See https://evil.example now."),
        ("text", "A <b>tag</b>."),
        ("text", "An ![image](x)."),
        ("text", "A [link](/x)."),
        ("text", "A `code` word."),
        ("text", "A dash \u{2014} here."),
        ("text", "Two\nlines."),
        ("title", "A very long title that goes on and on past the limit of sixty characters"),
        ("text", ""),
    ] {
        let mut f = feature();
        f[field] = json!(bad);
        assert!(parse(&list_with(f)).is_err(), "{field}: {bad}");
    }
    let mut f = feature();
    f["steps"] = json!(["Open <iframe src=x>."]);
    assert!(parse(&list_with(f)).unwrap_err().contains("step 1"));
    let mut doc: Value = serde_json::from_str(&list_with(feature())).unwrap();
    doc["versions"][0]["lines"][0]["text"] = json!("Go to http://x.example");
    assert!(parse(&doc.to_string()).unwrap_err().contains("line 1"));
    doc = serde_json::from_str(&list_with(feature())).unwrap();
    doc["versions"][0]["summaries"][0]["text"] = json!("::widget{}");
    assert!(parse(&doc.to_string()).unwrap_err().contains("summary"));
}

#[test]
fn bad_picture_names_ids_steps_and_areas_are_refused() {
    for (field, bad) in [
        ("pictures", json!(["../x"])),
        ("pictures", json!(["a-page/1"])),
        ("pictures", json!(["A-page-1"])),
        ("pictures", json!(["other-1"])),
        ("pictures", json!(["a-page-1", "a-page-2", "a-page-3", "a-page-4"])),
        ("steps", json!([])),
        ("steps", json!(["a", "b", "c", "d", "e", "f", "g"])),
        ("area", json!("Nowhere")),
        ("id", json!("Bad_Id")),
        ("id", json!("version")),
    ] {
        let mut f = feature();
        f[field] = bad.clone();
        assert!(parse(&list_with(f)).is_err(), "{field}: {bad}");
    }
}

#[test]
fn the_order_and_installed_are_checked() {
    let v = |n: &str| json!({"version": n, "summaries": [], "features": [], "lines": []});
    let ok = json!({"installed": "v0.0.4", "versions": [v("v0.0.4"), v("v0.0.3"), v("v0.0.10").clone()]});
    assert!(parse(&ok.to_string()).is_err(), "v0.0.10 is newer than v0.0.3 and stands after it");
    let good = json!({"installed": "v0.0.10", "versions": [v("v0.0.10"), v("v0.0.4"), v("v0.0.3")]});
    assert!(parse(&good.to_string()).is_ok(), "numbers, not text, decide");
    let wrong = json!({"installed": "v0.0.3", "versions": [v("v0.0.10"), v("v0.0.3")]});
    assert!(parse(&wrong.to_string()).unwrap_err().contains("not the newest"));
    assert!(parse(&json!({"installed": "v0.0.3", "versions": []}).to_string()).is_err());
    assert!(parse(&json!({"installed": "0.0.3", "versions": [v("0.0.3")]}).to_string()).is_err());
}

#[tokio::test]
async fn the_route_takes_the_owners_token_and_answers_the_list_and_state_names_the_version() {
    let owner = "owner-token-0123456789".to_string();
    let app = axum::Router::new().nest("/api", crate::server::guard_api(axum::Router::new().route("/whats-new", axum::routing::get(http::get)), Arc::new(owner.clone())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::new();
    let url = format!("{base}/api/whats-new");
    assert_eq!(client.get(&url).send().await.unwrap().status().as_u16(), 401);
    assert_eq!(client.get(&url).header("authorization", "Bearer wrong").send().await.unwrap().status().as_u16(), 401);
    assert_eq!(client.get(&url).header("authorization", "Bearer at_agenttoken").send().await.unwrap().status().as_u16(), 403);
    let res = client.get(&url).header("authorization", format!("Bearer {owner}")).send().await.unwrap();
    assert_eq!(res.status().as_u16(), 200);
    let body: Value = res.json().await.unwrap();
    assert_eq!(body["installed"], body["versions"][0]["version"]);
    assert!(body["versions"][0]["features"].is_array() && body["versions"][0]["lines"][0]["notTried"].is_boolean(), "camelCase fields");
    assert_eq!(serde_json::from_value::<WhatsNew>(body).unwrap(), *shipped(), "the answer is the list");
    server.abort();
    // `/api/state` carries the installed version.
    let state = include_str!("../api.rs");
    assert!(state.contains("\"whatsNew\": crate::whats_new::installed()"));
}
