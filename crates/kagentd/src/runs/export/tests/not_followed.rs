//! What the engine alone holds stays out of `plan.json`, and nothing that is no regular file in a folder of its own is read
//! (workflows.md sections 33.2 and 33.5).

use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use serde_json::json;

use super::super::collect::{collect, Body};
use super::rig;

#[tokio::test]
async fn the_baseline_and_the_device_name_leave_plan_json() {
    let rig = rig("").await;
    rig.put("plan.json", &json!({"tasks": [{"id": "T1", "baseline": {"a.rs": "PLANTED-BASELINE"}}], "startedBy": {"name": "PLANTED-DEVICE"}}).to_string());
    let (files, _) = rig.files().await;
    let plan = files.iter().find(|(name, _)| name.ends_with("plan.json")).unwrap().1;
    assert!(plan.contains("T1") && !plan.contains("PLANTED"), "{plan}");
}

#[tokio::test]
async fn a_link_in_place_of_the_prompts_folder_is_not_followed() {
    let rig = rig("").await;
    let elsewhere = rig.dir.path().join("elsewhere");
    std::fs::rename(rig.run_dir().join("prompts"), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, rig.run_dir().join("prompts")).unwrap();
    let (files, manifest) = rig.files().await;
    assert!(!files.keys().any(|name| name.ends_with("sent.json")), "{:?}", files.keys());
    assert!(manifest["notRecorded"].as_array().unwrap().iter().any(|r| r["what"].as_str().unwrap().starts_with("prompts: not a folder")), "{manifest}");
}

/// Without `O_NONBLOCK` the open of a FIFO waits for a writer: the read runs on a thread of its own with a deadline, so that fails and
/// does not hang.
#[tokio::test]
async fn a_fifo_in_the_run_folder_does_not_hold_the_export() {
    let rig = rig("").await;
    let fifo = rig.run_dir().join("plan.md");
    std::fs::remove_file(&fifo).unwrap();
    assert!(Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    let (run, dir, sessions) = (rig.run.clone(), rig.run_dir(), rig.sessions.clone());
    let (done, got) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let collected = runtime.block_on(collect(&run, &dir, &sessions, u64::MAX));
        let _ = done.send(collected.not_recorded.into_iter().map(|n| n.what).collect::<Vec<_>>());
    });
    let rows = got.recv_timeout(Duration::from_secs(20)).expect("the export waits on the FIFO");
    assert!(rows.iter().any(|w| w == "plan.md: not a regular file"), "{rows:?}");
}

/// The account of the repository in the record as `collect` gives it.
#[tokio::test]
async fn the_account_of_a_push_leaves_the_run_record() {
    let mut rig = rig("").await;
    let url = "https://github.com/planted-account/app.git";
    rig.run.push_address = Some(serde_json::from_value(json!({"remote": "origin", "url": url, "urlHash": "h"})).unwrap());
    let facts = json!({"remote": "origin", "host": "github.com", "path": "planted-account/app.git", "branch": "b", "sha": "s", "commits": [], "commitCount": 0, "files": 0, "urlHash": "h"});
    let request = json!({"base": "main", "head": "b", "title": "t", "body": "b"});
    let pull = json!({"state": "opened", "request": request, "url": "https://github.com/planted-account/app/pull/3"});
    rig.run.pushes = vec![serde_json::from_value(json!({"task": "T1", "n": 1, "state": "pushed", "facts": facts, "pullRequest": pull})).unwrap()];
    let got = collect(&rig.run, &rig.run_dir(), &rig.sessions, u64::MAX).await;
    let record = got.items.into_iter().find(|i| i.role == "run_record").map(|i| match i.body {
        Body::Json(v) => v.to_string(),
        Body::Text(t) => t,
    });
    let record = record.expect("the run record");
    assert!(record.contains("/app.git") && record.contains("/pull/3") && !record.contains("planted-account"), "{record}");
}
