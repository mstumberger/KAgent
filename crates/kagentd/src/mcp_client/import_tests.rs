//! The importer's MCP step (import.md section 8) against fixture files in a temporary home: invented servers and a fake token that
//! must be in no answer. Nothing here reads a real agent's configuration.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::config::load_secrets;
use super::http_fake::{start, Style};
use super::tests::rig;
use super::Mcp;
use crate::import::mcp::{prepare, scan, scan_view, view, Choice};

const TOKEN: &str = "tok-FAKE-9f3a7c1d";
const QUERY_SECRET: &str = "qs-FAKE-55aa66bb";
const USERINFO: &str = "ui-FAKE-77cc88dd";

fn home_with(doc: Value, project_files: &[(&str, Value)]) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join(".claude.json"), doc.to_string()).unwrap();
    for (folder, file) in project_files {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(format!("{folder}/.mcp.json"), file.to_string()).unwrap();
    }
    home
}

fn doc(folder: &str) -> Value {
    json!({
        "numStartups": 3,
        "mcpServers": {
            "gozd": {"type": "http", "url": "https://gozd.example/mcp", "headers": {"Authorization": format!("Bearer {TOKEN}")}},
            "Old Style": {"type": "sse", "url": "https://old.example/sse", "headers": {"X-Api-Key": TOKEN}},
            "streamy": {"type": "streamable-http", "url": "https://s.example/mcp"},
            "files": {"command": "npx", "args": ["-y", "x"], "env": {"K": TOKEN}},
            "leaky": {"type": "http", "url": format!("https://u:{USERINFO}@leak.example/mcp?api_key={QUERY_SECRET}&page=2")},
            "viaenv": {"type": "http", "url": "https://env.example/mcp", "headers": {"Authorization": "Bearer ${GOZD_TOKEN:-dflt-FAKE}"}},
            "lan": {"type": "http", "url": "https://10.0.0.5/mcp"},
        },
        "projects": {folder: {"mcpServers": {"proj": {"url": "https://proj.example/mcp"}}}},
    })
}

fn entry(s: &Value, original: &str) -> Value {
    s["entries"].as_array().unwrap().iter().find(|e| e["original"] == original).unwrap_or_else(|| panic!("{original} in {s}")).clone()
}

#[test]
fn address_entries_are_found_programs_are_only_counted_and_no_value_is_in_a_view() {
    let proj = tempfile::tempdir().unwrap();
    let folder = proj.path().to_str().unwrap();
    let home = home_with(doc(folder), &[(folder, json!({"mcpServers": {"fromfile": {"type": "http", "url": "https://ff.example/mcp", "headers": {"Authorization": TOKEN}}}}))]);
    let r = rig(vec![]);
    let s = scan_view(home.path(), &r.mcp);
    let names: Vec<_> = s["entries"].as_array().unwrap().iter().map(|e| e["original"].as_str().unwrap().to_string()).collect();
    for want in ["gozd", "Old Style", "streamy", "leaky", "viaenv", "lan", "proj", "fromfile"] {
        assert!(names.contains(&want.to_string()), "{want} in {names:?}");
    }
    assert!(!names.contains(&"files".to_string()) && s["programs"] == 1, "a program is counted, not offered");
    assert_eq!(entry(&s, "gozd")["headers"], json!(["Authorization"]));
    assert_eq!((entry(&s, "gozd")["name"].clone(), entry(&s, "gozd")["ok"].clone()), (json!("gozd"), json!(true)));
    // The values: in no view, preview, confirm error or file note.
    let mut all = s.to_string();
    for (key, choice) in [("claude:user:gozd", Choice::default()), ("claude:user:leaky", Choice::default()), ("claude:user:viaenv", Choice::default())] {
        let sc = scan(home.path());
        let f = sc.found.iter().find(|f| f.key == key).unwrap();
        let p = prepare(f, &r.mcp, &choice).unwrap();
        all.push_str(&view(f, &p).to_string());
        all.push_str(&format!("{:?}", p.problems));
    }
    for secret in [TOKEN, QUERY_SECRET, USERINFO, "dflt-FAKE", "FAKE"] {
        assert!(!all.contains(secret), "{secret} leaked: {all}");
    }
    let leaky = entry(&s, "leaky");
    assert_eq!(leaky["url"], "https://leak.example/mcp?api_key=...&page=...");
    assert!(!leaky["problems"].as_array().unwrap().is_empty() && leaky["ok"] == false, "{leaky}");
    assert!(leaky["problems"].to_string().contains("put it in a header") || leaky["problems"].to_string().contains("user:password"), "{leaky}");
}

#[test]
fn a_name_that_breaks_the_rule_or_exists_is_offered_corrected_and_a_local_address_needs_the_tick() {
    let home = home_with(doc("/nonexistent-folder-for-test"), &[]);
    let r = rig(vec![super::http_tests::remote("gozd", "http://127.0.0.1:9", &[])]);
    let s = scan_view(home.path(), &r.mcp);
    let old = entry(&s, "Old Style");
    assert_eq!((old["name"].clone(), old["renamed"].clone(), old["ok"].clone()), (json!("old-style"), json!(true), json!(true)), "{old}");
    let gozd = entry(&s, "gozd");
    assert_eq!((gozd["name"].clone(), gozd["ok"].clone()), (json!("gozd-2"), json!(true)), "an existing name is offered as gozd-2: {gozd}");
    let lan = entry(&s, "lan");
    assert_eq!((lan["needsLocal"].clone(), lan["ok"].clone()), (json!(true), json!(false)), "{lan}");
    assert!(lan["problems"].to_string().contains("on my network"), "{lan}");
    let sc = scan(home.path());
    let f = sc.found.iter().find(|f| f.key == "claude:user:lan").unwrap();
    let ticked = prepare(f, &r.mcp, &Choice { local: Some(true), ..Default::default() }).unwrap();
    assert!(ticked.problems.is_empty(), "{:?}", ticked.problems);
}

#[test]
fn a_placeholder_is_named_and_blocks_the_confirm_until_a_value_is_given() {
    let home = home_with(doc("/nonexistent-folder-for-test"), &[]);
    let r = rig(vec![]);
    let sc = scan(home.path());
    let f = sc.found.iter().find(|f| f.key == "claude:user:viaenv").unwrap();
    let p = prepare(f, &r.mcp, &Choice::default()).unwrap();
    let v = view(f, &p);
    assert_eq!(v["placeholders"], json!([{"header": "Authorization", "vars": ["GOZD_TOKEN"]}]));
    assert_eq!(v["ok"], false);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let err = rt.block_on(r.mcp.add_checked(vec![p])).unwrap_err();
    assert!(err.contains("placeholder") && !err.contains("dflt-FAKE"), "{err}");
    assert!(prepare(f, &r.mcp, &Choice { values: BTreeMap::from([("Nope".into(), "x".into())]), ..Default::default() }).is_err());
    let with = prepare(f, &r.mcp, &Choice { values: BTreeMap::from([("Authorization".into(), "Bearer typed-FAKE-value".into())]), ..Default::default() }).unwrap();
    assert!(view(f, &with)["ok"] == true && !view(f, &with).to_string().contains("typed-FAKE-value"));
    // A value is only for a placeholder: a header that has one already is not overwritten.
    let g = sc.found.iter().find(|f| f.key == "claude:user:gozd").unwrap();
    assert!(prepare(g, &r.mcp, &Choice { values: BTreeMap::from([("Authorization".into(), "Bearer other".into())]), ..Default::default() }).is_err());
}

#[tokio::test]
async fn a_confirm_adds_one_server_with_every_tool_off_and_the_value_only_in_the_secret_file() {
    let home = home_with(doc("/nonexistent-folder-for-test"), &[]);
    let r = rig(vec![]);
    let sc = scan(home.path());
    let f = sc.found.iter().find(|f| f.key == "claude:user:gozd").unwrap();
    let p = prepare(f, &r.mcp, &Choice::default()).unwrap();
    assert!(r.mcp.server_config("gozd").is_none(), "a preview adds nothing");
    let added = r.mcp.add_checked(vec![p]).await.unwrap();
    assert_eq!(added, ["gozd"]);
    let cfg = r.mcp.server_config("gozd").unwrap();
    assert!(cfg.enabled && cfg.tools.is_empty() && cfg.headers == ["Authorization"]);
    assert!(!std::fs::read_to_string(&r.mcp.deps.config_path).unwrap().contains(TOKEN), "not in mcp.json");
    assert_eq!(load_secrets(&r.mcp.deps.secret_path)["gozd"].headers["Authorization"], format!("Bearer {TOKEN}"));
    assert!(!r.mcp.view().to_string().contains(TOKEN));
    // The same key again: the name exists now, so it is offered as gozd-2, and a forced second add of the old name is refused.
    let again = prepare(f, &r.mcp, &Choice::default()).unwrap();
    assert_eq!(again.name, "gozd-2");
    let forced = prepare(f, &r.mcp, &Choice { name: Some("gozd".into()), ..Default::default() }).unwrap();
    assert!(r.mcp.add_checked(vec![forced]).await.unwrap_err().contains("exists"));
    r.mcp.stop("gozd", super::State::Off).await;
}

#[tokio::test]
async fn the_scan_and_the_preview_connect_to_nothing() {
    let (fake, base) = start(Style::Json).await;
    let home = home_with(json!({"mcpServers": {"lo": {"type": "http", "url": format!("{base}/mcp"), "headers": {"Authorization": TOKEN}}}}), &[]);
    let r = rig(vec![]);
    let s = scan_view(home.path(), &r.mcp);
    let sc = scan(home.path());
    let f = &sc.found[0];
    let p = prepare(f, &r.mcp, &Choice { local: Some(true), ..Default::default() }).unwrap();
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    let _ = (s, view(f, &p));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(fake.requests().is_empty(), "no request before the owner confirms: {:?}", fake.requests());
    r.mcp.add_checked(vec![p]).await.unwrap();
    for _ in 0..100 {
        if !fake.requests().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(!fake.requests().is_empty(), "after the confirm the server connects as any added server does");
    r.mcp.stop("lo", super::State::Off).await;
}

#[test]
fn bad_files_are_reported_by_name_without_content_and_links_are_not_followed() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join(".claude.json"), format!("{{\"mcpServers\": {{\"a\": \"{TOKEN}\" ")).unwrap();
    let s = scan(home.path());
    let note = serde_json::to_string(&s.files).unwrap();
    assert!(note.contains("does not parse") && !note.contains(TOKEN), "{note}");
    let proj = tempfile::tempdir().unwrap();
    let folder = proj.path().to_str().unwrap().to_string();
    std::fs::write(home.path().join(".claude.json"), json!({"projects": {folder.clone(): {}}}).to_string()).unwrap();
    std::fs::write(proj.path().join("real.json"), json!({"mcpServers": {"x": {"url": "https://x.example/m"}}}).to_string()).unwrap();
    std::os::unix::fs::symlink(proj.path().join("real.json"), proj.path().join(".mcp.json")).unwrap();
    let s = scan(home.path());
    assert!(s.found.is_empty() && s.files.iter().any(|f| f.error.as_deref() == Some("is not a regular file")), "{:?}", s.files);
    assert!(scan(tempfile::tempdir().unwrap().path()).files.is_empty(), "no file, nothing said");
}

#[test]
fn the_step_writes_no_log_line_and_never_calls_a_connection() {
    for (name, src) in [("mcp.rs", include_str!("../import/mcp.rs")), ("mcp_http.rs", include_str!("../import/mcp_http.rs"))] {
        let code = src.split("#[cfg(test)]").next().unwrap();
        for banned in ["tracing::", "println!", "eprintln!", "log::", "reqwest::Client", ".initialize(", "TcpStream"] {
            assert!(!code.contains(banned), "{name} uses {banned}");
        }
    }
    let _: Option<&Mcp> = None;
}
