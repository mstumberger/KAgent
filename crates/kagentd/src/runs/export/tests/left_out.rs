//! The owner's memory and the session digest are in no byte of an export (workflows.md section 33.4). The texts are built by the
//! functions the agent builds them with, so a change of their words fails here.

use kagent_core::agent::children::{coder_job_text, job_text, SUBAGENT_HEAD};
use kagent_core::agent::recalled::{entry, note, RecalledMemory};
use serde_json::{json, Value};

use super::{rig, Rig};
use crate::memory::recall::prompt_block;
use crate::memory::CODER_HEADING;

/// Made up, and nothing the scrub would take for a secret.
const MEMORY: &str = "the owner waters the ferns on fridays";
const RECALLED: &str = "the printer stands by the stairs";
const DIGEST: &str = "User: we talked about the garden shed";
const PLANTED: [&str; 3] = ["waters the ferns", "by the stairs", "garden shed"];

/// The implementer's brief in its session and its request as sent, with these texts.
async fn planted(brief: &str, system: &str, extra: &[String]) -> (Rig, String) {
    let mut rig = rig("plain").await;
    let session = rig.session(brief).await;
    let old = std::mem::replace(&mut rig.run.tasks[0].workers[0].session, session.clone());
    std::fs::remove_file(rig.run_dir().join(format!("prompts/{old}.json"))).unwrap();
    let messages: Vec<Value> = std::iter::once(brief).chain(extra.iter().map(String::as_str)).map(|content| json!({"role": "user", "content": content})).collect();
    let sent = json!({"session": session, "role": "implementer", "task": "T1", "model": "p::m", "system": system, "messages": messages, "tools": [], "cut": false});
    rig.put(&format!("prompts/{session}.json"), &sent.to_string());
    (rig, session)
}

async fn archive_text(rig: &Rig) -> String {
    let archive = super::super::tar::pack(&rig.build().await, 0).unwrap();
    String::from_utf8_lossy(&super::super::tar::tests::gunzip(&archive)).into_owned()
}

fn absent(raw: &str) {
    for words in PLANTED {
        assert!(!raw.contains(words), "\"{words}\" is in the archive");
    }
}

fn left_out(manifest: &Value, session: &str) -> Vec<String> {
    let rows = manifest["leftOut"].as_array().unwrap().iter().filter(|r| r["session"] == session);
    rows.map(|r| r["what"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn the_memory_and_the_digest_are_in_no_byte_of_the_archive() {
    let block = prompt_block(MEMORY, "a small box", &[]);
    let brief = job_text(DIGEST, "Implement the shed door.", &block);
    let system = format!("You are KAgent.\nToday: Monday.\n\n{block}\n{SUBAGENT_HEAD}Implement. KEPT-SUBAGENT-BLOCK\n");
    let before = ["You are KAgent.", "Today: Monday."];
    let recalled = note(&[entry(&RecalledMemory { name: "printer".into(), body: RECALLED.into() })]).content;
    let (rig, session) = planted(&brief, &system, &[recalled]).await;
    absent(&archive_text(&rig).await);
    let (files, manifest) = rig.files().await;
    let stored = &files[&format!("prompts/{session}/stored.md")];
    assert!(stored.contains("[left out of the export: the digest") && stored.contains("[left out of the export: the owner's memory]"), "{stored}");
    assert!(stored.contains("Your job:\nImplement the shed door."), "the job stays: {stored}");
    let sent = &files[&format!("prompts/{session}/sent.json")];
    assert!(sent.contains("KEPT-SUBAGENT-BLOCK") && !before.iter().any(|w| sent.contains(w)) && sent.contains("Implement the shed door."), "{sent}");
    assert_eq!(left_out(&manifest, &session), ["digest", "identity", "memory"]);
}

#[tokio::test]
async fn a_coders_memory_behind_the_job_is_left_out_and_the_rules_stay() {
    let memory = format!("{CODER_HEADING}\n- ferns: {MEMORY}");
    let (rig, session) = planted(&coder_job_text(DIGEST, "Implement the shed door.", &memory), "", &[]).await;
    absent(&archive_text(&rig).await);
    let (files, manifest) = rig.files().await;
    let stored = &files[&format!("prompts/{session}/stored.md")];
    assert!(stored.contains("Implement the shed door.") && stored.contains("You were started by KAgent"), "{stored}");
    assert_eq!(left_out(&manifest, &session), ["digest", "memory"]);
}

#[tokio::test]
async fn a_block_without_its_end_goes_with_everything_after_it() {
    // Another form: no `Your job:`, no closing rules, and a system text without the subagent's own block.
    let block = prompt_block(MEMORY, "", &[]);
    let brief = format!("{}\nAFTER-THE-DIGEST {MEMORY}", job_text(DIGEST, "x", "").split("\n\nYour job:").next().unwrap());
    let coder = format!("Your job:\nKEPT-JOB\n\n{CODER_HEADING}\n- a: {MEMORY}\nAFTER-THE-CODER-BLOCK {RECALLED}");
    let (rig, session) = planted(&brief, &format!("BEFORE-THE-BLOCK\n{block}AFTER-THE-BLOCK {RECALLED}"), &[coder]).await;
    let raw = archive_text(&rig).await;
    absent(&raw);
    for gone in ["AFTER-THE-DIGEST", "BEFORE-THE-BLOCK", "AFTER-THE-BLOCK", "AFTER-THE-CODER-BLOCK"] {
        assert!(!raw.contains(gone), "{gone}");
    }
    assert!(raw.contains("KEPT-JOB"), "what stands before a block stays");
    assert_eq!(left_out(&rig.files().await.1, &session), ["digest", "identity", "memory"]);
}

#[tokio::test]
async fn a_brief_without_the_blocks_is_whole_and_nothing_is_listed() {
    let brief = "Your job:\nRead `About the owner and this machine` in the text of one line.";
    let (rig, session) = planted(brief, &format!("{SUBAGENT_HEAD}Plan."), &[]).await;
    let (files, manifest) = rig.files().await;
    assert!(files[&format!("prompts/{session}/stored.md")].contains(brief));
    assert_eq!(manifest["leftOut"], json!([]));
}
