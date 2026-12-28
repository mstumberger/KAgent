//! Nothing of the run folder is skipped silently, a stored request is trusted only for its own session, and an export does not go
//! without its protections or out of the home (workflows.md sections 33.1 and 33.2).

use std::sync::Arc;

use serde_json::Value;

use super::{rig, stored};
use crate::runs::http::Redactor;

fn whats(manifest: &Value) -> Vec<String> {
    manifest["notRecorded"].as_array().unwrap().iter().map(|r| r["what"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn every_file_that_is_not_exported_has_a_row() {
    let rig = rig("plain").await;
    rig.put("plan.json", "not json");
    std::fs::remove_file(rig.run_dir().join("plan.md")).unwrap();
    std::os::unix::fs::symlink("/etc/hostname", rig.run_dir().join("plan.md")).unwrap();
    std::fs::create_dir_all(rig.run_dir().join("messages/dir.txt")).unwrap();
    std::fs::remove_file(rig.run_dir().join("messages/m_abc123.txt")).unwrap();
    rig.put("prompts/damaged.json", "not json");
    let implementer = rig.run.tasks[0].workers[0].session.clone();
    std::fs::remove_file(rig.run_dir().join(format!("prompts/{implementer}.json"))).unwrap();
    std::fs::write(rig.run_dir().join(format!("prompts/{implementer}.over")), "").unwrap();
    let (_, manifest) = rig.files().await;
    let whats = whats(&manifest);
    for start in ["plan.json: damaged", "plan.md: a link", "messages/dir.txt: not a regular file", "messages/m_abc123.txt: the file is gone", "prompts/damaged.json: not a stored request", "sent: the run's stored requests reached 16 MiB"] {
        assert!(whats.iter().any(|w| w.starts_with(start)), "{start}: {whats:?}");
    }
    assert!(!whats.iter().any(|w| w.contains(".over")), "{whats:?}");
}

#[tokio::test]
async fn a_stored_request_counts_only_for_its_own_session_of_this_run() {
    let rig = rig("plain").await;
    // A request under another file's name; one for a session of no run; one of this run that the record does not name.
    let other = rig.session("another conversation's brief").await;
    rig.put("prompts/elsewhere.json", &stored(&other, "planner", "", "MISNAMED-REQUEST"));
    let stranger = rig.sessions.create_with("chat", kagent_core::session::SessionOrigin::Subagent, None).await.unwrap().id;
    rig.sessions.append(&stranger, &[kagent_core::protocol::Message::user("STRANGERS-BRIEF")]).await.unwrap();
    rig.put(&format!("prompts/{stranger}.json"), &stored(&stranger, "planner", "", "STRANGERS-REQUEST"));
    let child = rig.sessions.create_with("job", kagent_core::session::SessionOrigin::Subagent, Some(rig.run.run_session.clone())).await.unwrap().id;
    rig.put(&format!("prompts/{child}.json"), &stored(&child, "planner", "", "AN-EARLIER-PLANNER"));
    let (files, manifest) = rig.files().await;
    let all: String = files.values().cloned().collect();
    assert!(!all.contains("MISNAMED-REQUEST") && !all.contains("another conversation's brief"));
    assert!(!all.contains("STRANGERS-REQUEST") && !all.contains("STRANGERS-BRIEF"), "a session this run did not start");
    assert!(all.contains("AN-EARLIER-PLANNER"), "{:?}", whats(&manifest));
    assert!(whats(&manifest).iter().any(|w| w == "prompts/elsewhere.json: the file names another session"));
}

#[test]
fn an_export_does_not_go_without_its_protections() {
    use crate::runs::export::http::guards;
    let dir = tempfile::tempdir().unwrap();
    let redact: Redactor = Arc::new(|t: &str| t.to_string());
    assert!(guards(dir.path(), false, None).is_err(), "no redactor");
    assert!(guards(dir.path(), false, Some(redact.clone())).unwrap().0.is_empty(), "no key and no pins");
    assert!(guards(dir.path(), true, Some(redact.clone())).is_err(), "pins and no key");
    std::fs::create_dir_all(dir.path().join("runs.secret")).unwrap();
    assert!(guards(dir.path(), false, Some(redact.clone())).is_err(), "a key that cannot be read");
    std::fs::remove_dir(dir.path().join("runs.secret")).unwrap();
    std::fs::write(dir.path().join("runs.secret"), "0123456789\n").unwrap();
    assert_eq!(guards(dir.path(), true, Some(redact)).unwrap().0, ["0123456789"]);
}

#[test]
fn nothing_is_created_through_a_link_that_leads_out_of_the_home() {
    let dir = tempfile::tempdir().unwrap();
    let (home, outside) = (dir.path().join("home"), dir.path().join("outside"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, home.join("Documents")).unwrap();
    assert!(crate::runs::export::http::write(&home, "run_x", "2026-01-01", b"x").is_err());
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "not even a folder");
}
