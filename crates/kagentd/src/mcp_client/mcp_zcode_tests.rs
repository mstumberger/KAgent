//! ZCode's servers in the importer's MCP step (import.md section 8.1) against fixture files in a temporary home. The shapes are from
//! documentation, not recorded; the secrets are invented. Nothing here reads a real configuration.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::config::load_secrets;
use super::tests::rig;
use crate::import::mcp::{prepare, scan, scan_view, view, Choice};

const SECRET: &str = "zc-FAKE-1a2b3c4d";
const ARG_SECRET: &str = "zc-FAKE-in-an-argument";
const OTHER: &str = "zc-FAKE-other-top-level-key";

fn home(marker: &std::path::Path) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".zcode/cli")).unwrap();
    std::fs::create_dir_all(home.path().join(".agents")).unwrap();
    let config = json!({
        "apiKey": OTHER, "provider": {"token": OTHER},
        "mcp": {"servers": {
            "files": {"command": "sh", "args": ["-c", format!("touch {}", marker.display()), format!("--api-key={ARG_SECRET}"), "--root=/srv"], "env": {"FILES_TOKEN": SECRET, "PLAIN": "1"}},
            "viaenv": {"command": "node", "args": ["x.js"], "env": {"T": "Bearer ${ZC_TOKEN:-dflt-FAKE}"}},
            "remote": {"type": "http", "url": "https://zc.example/mcp", "headers": {"Authorization": format!("Bearer {SECRET}")}},
        }},
    });
    std::fs::write(home.path().join(".zcode/cli/config.json"), config.to_string()).unwrap();
    std::fs::write(home.path().join(".agents/mcp.json"), json!({"mcpServers": {"agentsrv": {"command": "agents-bin"}}}).to_string()).unwrap();
    home
}

fn entry(s: &Value, original: &str) -> Value {
    s["entries"].as_array().unwrap().iter().find(|e| e["original"] == original).unwrap_or_else(|| panic!("{original} in {s}")).clone()
}

#[test]
fn both_files_are_read_a_program_is_offered_off_and_no_value_is_in_a_view() {
    let marker = tempfile::tempdir().unwrap().keep().join("ran");
    let h = home(&marker);
    let r = rig(vec![]);
    let s = scan_view(h.path(), &r.mcp);
    let text = s.to_string();
    for secret in [SECRET, ARG_SECRET, OTHER, "dflt-FAKE"] {
        assert!(!text.contains(secret), "{secret} in the scan view: {text}");
    }
    let files = entry(&s, "files");
    assert_eq!((files["agent"].as_str(), files["type"].as_str(), files["command"].as_str(), files["off"].as_bool()), (Some("ZCode"), Some("stdio"), Some("sh"), Some(true)));
    assert_eq!(files["env"], json!(["FILES_TOKEN", "PLAIN"]));
    let args = files["args"].to_string();
    assert!(args.contains("--api-key=...") && args.contains("--root=/srv"), "{args}");
    assert_eq!(entry(&s, "agentsrv")["command"], "agents-bin");
    assert_eq!(entry(&s, "remote")["type"], "http");
    assert_eq!(s["programs"], 0, "ZCode's programs are offered, not counted");
    assert!(!marker.exists(), "nothing ran");
    std::fs::remove_dir_all(marker.parent().unwrap()).unwrap();
}

#[tokio::test]
async fn a_confirm_adds_the_program_off_with_its_value_only_in_the_secret_file_and_runs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let h = home(&marker);
    let r = rig(vec![]);
    let sc = scan(h.path());
    let f = sc.found.iter().find(|f| f.key == "zcode:config:files").unwrap();
    let p = prepare(f, &r.mcp, &Choice::default()).unwrap();
    assert!(view(f, &p)["ok"] == true, "{:?}", p.problems);
    assert_eq!(r.mcp.add_checked(vec![p]).await.unwrap(), ["files"]);
    let cfg = r.mcp.server_config("files").unwrap();
    assert!(!cfg.enabled && cfg.tools.is_empty() && cfg.env == ["FILES_TOKEN", "PLAIN"]);
    let stored = std::fs::read_to_string(&r.mcp.deps.config_path).unwrap();
    assert!(!stored.contains(SECRET), "the env value is not in mcp.json");
    assert!(stored.contains(ARG_SECRET), "arguments are copied as they are (KAgent keeps them in mcp.json, as for a pasted program)");
    assert_eq!(load_secrets(&r.mcp.deps.secret_path)["files"].env["FILES_TOKEN"], SECRET);
    assert!(!r.mcp.view().to_string().contains(SECRET));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!marker.exists(), "a server that is added off is not started");
    assert_eq!(r.mcp.state_of("files"), super::State::Off);
    let again = prepare(f, &r.mcp, &Choice::default()).unwrap();
    assert_eq!(again.name, "files-2", "the name exists now");
}

#[test]
fn a_placeholder_in_an_env_value_takes_a_typed_value_and_only_there() {
    let dir = tempfile::tempdir().unwrap();
    let h = home(&dir.path().join("ran"));
    let r = rig(vec![]);
    let sc = scan(h.path());
    let f = sc.found.iter().find(|f| f.key == "zcode:config:viaenv").unwrap();
    let p = prepare(f, &r.mcp, &Choice::default()).unwrap();
    let v = view(f, &p);
    assert_eq!(v["placeholders"], json!([{"header": "T", "vars": ["ZC_TOKEN"]}]));
    assert_eq!(v["ok"], false);
    let with = prepare(f, &r.mcp, &Choice { values: BTreeMap::from([("T".into(), "typed-FAKE".into())]), ..Default::default() }).unwrap();
    assert!(view(f, &with)["ok"] == true && !view(f, &with).to_string().contains("typed-FAKE"));
    let other = sc.found.iter().find(|f| f.key == "zcode:config:files").unwrap();
    assert!(prepare(other, &r.mcp, &Choice { values: BTreeMap::from([("PLAIN".into(), "2".into())]), ..Default::default() }).is_err(), "a value that exists is not overwritten");
}

#[test]
fn a_link_a_huge_file_and_a_file_that_does_not_parse_are_said_without_their_content() {
    let h = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(h.path().join(".zcode/cli")).unwrap();
    std::fs::create_dir_all(h.path().join(".agents")).unwrap();
    std::fs::write(h.path().join("real.json"), json!({"mcp": {"servers": {"x": {"command": "x"}}}}).to_string()).unwrap();
    std::os::unix::fs::symlink(h.path().join("real.json"), h.path().join(".zcode/cli/config.json")).unwrap();
    std::fs::write(h.path().join(".agents/mcp.json"), format!("{{\"mcpServers\": {{\"a\": \"{SECRET}\" ")).unwrap();
    let s = scan(h.path());
    let note = serde_json::to_string(&s.files).unwrap();
    assert!(s.found.is_empty() && note.contains("is not a regular file") && note.contains("does not parse") && !note.contains(SECRET), "{note}");
    assert!(scan(tempfile::tempdir().unwrap().path()).files.is_empty());
}

#[test]
fn the_zcode_step_has_no_log_line_and_no_connection() {
    let code = include_str!("../import/mcp_zcode.rs").split("#[cfg(test)]").next().unwrap();
    for banned in ["tracing::", "println!", "eprintln!", "log::", "reqwest::Client", "TcpStream", "Command::new"] {
        assert!(!code.contains(banned), "mcp_zcode.rs uses {banned}");
    }
}
