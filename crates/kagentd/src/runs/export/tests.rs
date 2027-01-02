//! The export of a run (workflows.md section 33) on a run folder and sessions in a temporary folder: what is in the archive, what the
//! manifest says, and that no secret is in any byte of it.

mod flow;
mod identity;
mod left_out;
mod limits;
mod not_followed;
mod skipped;
mod wiring;
mod real_prompt;
mod structure;
mod written_forms;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kagent_core::protocol::{Message, Via};
use kagent_core::session::{SessionOrigin, SessionStore};
use kagent_core::workflow::model::{Delivery, Message as RunMessage};
use kagent_core::workflow::pins::{PinnedProfile, Pins, PINS_VERSION};
use kagent_core::workflow::{Run, RunState, Task};
use serde_json::{json, Value};
use sha2::Digest as _;

use super::scrub::{CleanPath, Scrubbed};
use super::{build, Sources};
use crate::runs::http::Redactor;
use crate::runs::tests::sample;

/// Made up. The key and the password are caught by their shape; the token only because the daemon knows its value.
const KEY: &str = "sk-plantedABC123def456ghi789";
const PASSWORD: &str = "password: Tr0ub4dor-and-3";
const TOKEN: &str = "kgt-planted-Zq9";
const PEM: &str = "-----BEGIN RSA PRIVATE KEY-----\nMIIBOgIBAAJBAKj34plantedpem\nshortLastLine==\n-----END RSA PRIVATE KEY-----";
const SECRETS: [&str; 5] = [KEY, "Tr0ub4dor-and-3", TOKEN, "MIIBOgIBAAJBAKj34plantedpem", "shortLastLine"];

struct Rig {
    dir: tempfile::TempDir,
    sessions: SessionStore,
    run: Run,
}

impl Rig {
    fn run_dir(&self) -> PathBuf {
        self.dir.path().join("runs").join(&self.run.id)
    }

    fn put(&self, name: &str, text: &str) {
        let path = self.run_dir().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    async fn session(&self, brief: &str) -> String {
        let id = self.sessions.create_with("job", SessionOrigin::Subagent, None).await.unwrap().id;
        self.sessions.append(&id, &[Message::user(brief).with_via(Via::Agent)]).await.unwrap();
        id
    }

    async fn build(&self) -> Vec<(CleanPath, Scrubbed)> {
        let redact: Redactor = Arc::new(|t: &str| t.replace(TOKEN, "<redacted>"));
        let sources = Sources { run_dir: &self.run_dir(), sessions: &self.sessions, redact: Some(redact), secrets: vec![], identity: Default::default(), now: chrono::Utc::now() };
        build(&self.run, sources).await.unwrap()
    }

    /// The files by their path in the run's folder of the archive, and the manifest.
    async fn files(&self) -> (BTreeMap<String, String>, Value) {
        let top = format!("{}/", self.run.id);
        let mut files: BTreeMap<String, String> = self.build().await.iter().map(|(p, b)| (p.as_str().strip_prefix(&top).expect("under the run's folder").to_string(), String::from_utf8(b.bytes().to_vec()).unwrap())).collect();
        let manifest = serde_json::from_str(&files.remove("manifest.json").expect("a manifest")).unwrap();
        (files, manifest)
    }
}

fn stored(session: &str, role: &str, task: &str, system: &str) -> String {
    json!({"session": session, "role": role, "task": task, "model": "p::m", "system": format!("{}{system}", kagent_core::agent::children::SUBAGENT_HEAD), "messages": [{"role": "user", "content": "do it"}], "tools": ["read_file"], "cut": false}).to_string()
}

/// A finished run: a planner, a task with one attempt, an implementer and a reviewer, a round with a check, a long message.
/// `planted` is put into a prompt, record fields, a check's output, a message, the plan and a file's name.
async fn rig(planted: &str) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let sessions = SessionStore::new(dir.path().join("sessions")).unwrap();
    let mut run = sample("/p", RunState::Done, vec![]);
    run.goal = format!("do the thing {planted}");
    let mut rig = Rig { dir, sessions, run };
    let planner = rig.session("Plan the goal").await;
    let implementer = rig.session(&format!("Implement T1 {planted}")).await;
    let reviewer = rig.session("Review T1").await;
    let now = chrono::Utc::now();
    let worker = |role: &str, session: &str| json!({"role": role, "session": session, "round": 1, "startedAt": now, "attempt": 1});
    let mut task: Task = serde_json::from_value(json!({"id": "T1", "title": "Title T1", "state": "done", "round": 1,
        "workers": [worker("implementer", &implementer), worker("reviewer", &reviewer)],
        "attempts": [{"n": 1, "startedAt": now, "endedAt": now, "worker": "subagent:implementer", "outcome": "done", "reason": planted}],
        "rounds": [{"round": 1, "report": format!("done {planted}"), "verdict": "pass", "commit": "0123456789abcdef0123456789abcdef01234567",
            "checks": [{"name": "tests", "argv": ["cargo", "test"], "required": true, "outcome": "passed", "head": "running", "tail": format!("ok {planted}")}]}]}))
    .unwrap();
    task.description = planted.to_string();
    rig.run.tasks = vec![task];
    rig.run.planner_session = Some(planner.clone());
    rig.run.messages = vec![RunMessage { id: "m_abc123".into(), task: "T1".into(), text: "see the file".into(), state: Delivery::Delivered, at: now, delivered_at: None, file: Some("messages/m_abc123.txt".into()), owner_text: None }];
    rig.put("run.json", &serde_json::to_string(&rig.run).unwrap());
    rig.put("plan.json", &json!({"summary": planted, "tasks": [{"id": "T1", "title": "Title T1", "state": "waiting", "protectBase": {"planted": "PROTECT-HASH"}}]}).to_string());
    rig.put("plan.md", &format!("# Plan\n{planted}\n"));
    rig.put("messages/m_abc123.txt", &format!("a long message {planted}"));
    rig.put(&format!("prompts/{planner}.json"), &stored(&planner, "planner", "", "You plan."));
    rig.put(&format!("prompts/{implementer}.json"), &stored(&implementer, "implementer", "T1", &format!("You implement. {planted}")));
    rig.put(&format!("prompts/{reviewer}.json"), &stored(&reviewer, "reviewer", "T1", "You review."));
    rig
}

fn everything() -> String {
    format!("{KEY} and {PASSWORD} and {TOKEN}\n{PEM}\n")
}

fn row<'a>(manifest: &'a Value, path: &str) -> &'a Value {
    manifest["files"].as_array().unwrap().iter().find(|f| f["path"] == path).unwrap_or_else(|| panic!("no {path} in {manifest}"))
}

#[tokio::test]
async fn the_archive_lists_every_file_and_nothing_else() {
    let rig = rig("plain").await;
    let (files, manifest) = rig.files().await;
    let mut listed: Vec<&str> = manifest["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    listed.sort();
    assert_eq!(listed, files.keys().map(String::as_str).collect::<Vec<_>>());
    for path in ["run.json", "plan.json", "plan.md", "messages/m_abc123.txt", "attempts/T1/1.json"] {
        assert!(files.contains_key(path), "{path}: {listed:?}");
    }
    assert_eq!(listed.iter().filter(|p| p.ends_with("/stored.md")).count(), 3);
    assert_eq!(listed.iter().filter(|p| p.ends_with("/sent.json")).count(), 3);
    assert_eq!((manifest["format"].as_str(), manifest["version"].as_u64(), manifest["state"].as_str(), manifest["partial"].as_bool()), (Some("kagent-run-export"), Some(1), Some("done"), Some(false)));
    assert_eq!(manifest["notRecorded"], json!([]));
    assert!(!files.values().any(|f| f.contains("protectBase") || f.contains("PROTECT-HASH")), "stripped as the run's JSON is");
    let attempt: Value = serde_json::from_str(&files["attempts/T1/1.json"]).unwrap();
    assert_eq!(attempt["rounds"][0]["commit"], "0123456789ab", "a commit id is written short");
    assert_eq!(attempt["rounds"][0]["checks"][0]["tail"], "ok plain");
    assert_eq!(attempt["workers"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn each_file_has_its_role_step_and_writer() {
    let rig = rig("plain").await;
    let (_, manifest) = rig.files().await;
    let planner = rig.run.planner_session.clone().unwrap();
    let implementer = rig.run.tasks[0].workers[0].session.clone();
    let is = |path: &str, want: Value| {
        let f = row(&manifest, path);
        assert_eq!(json!({"role": f["role"], "step": f["step"], "task": f["task"], "attempt": f["attempt"], "round": f["round"], "writer": f["writer"]}), want, "{path}");
    };
    let none = Value::Null;
    is("run.json", json!({"role": "run_record", "step": none, "task": none, "attempt": none, "round": none, "writer": "engine"}));
    is("plan.md", json!({"role": "plan", "step": "planner", "task": none, "attempt": none, "round": none, "writer": format!("planner:{planner}")}));
    is("messages/m_abc123.txt", json!({"role": "message", "step": none, "task": "T1", "attempt": none, "round": none, "writer": "engine"}));
    is("attempts/T1/1.json", json!({"role": "attempt", "step": none, "task": "T1", "attempt": 1, "round": none, "writer": "engine"}));
    is(&format!("prompts/{implementer}/sent.json"), json!({"role": "prompt_sent", "step": "implementer", "task": "T1", "attempt": 1, "round": 1, "writer": "engine"}));
    is(&format!("prompts/{planner}/stored.md"), json!({"role": "prompt_stored", "step": "planner", "task": none, "attempt": none, "round": none, "writer": "engine"}));
}

#[tokio::test]
async fn sizes_and_hashes_match() {
    let rig = rig(&everything()).await;
    let (files, manifest) = rig.files().await;
    for (path, text) in &files {
        let f = row(&manifest, path);
        let hash: String = sha2::Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!((f["bytes"].as_u64().unwrap() as usize, f["sha256"].as_str().unwrap()), (text.len(), hash.as_str()), "{path}");
    }
    assert!(manifest["redaction"]["scrubbed"].as_u64().unwrap() >= 6, "{}", manifest["redaction"]);
}

#[tokio::test]
async fn a_planted_key_a_token_and_a_password_are_in_no_file() {
    let rig = rig(&everything()).await;
    // In a file's name too, and under a key that names a secret.
    rig.put(&format!("messages/{KEY}.txt"), "named like a key");
    rig.put("plan.json", &json!({"summary": "s", "apiKey": "onlyByItsName", KEY: 1, "tasks": []}).to_string());
    let entries = rig.build().await;
    let archive = super::tar::pack(&entries, 0).unwrap();
    let raw = String::from_utf8_lossy(&super::tar::tests::gunzip(&archive)).into_owned();
    for secret in SECRETS.iter().chain(&["onlyByItsName"]) {
        assert!(!raw.contains(secret), "{secret} is in the archive: ...{}...", raw.split(secret).next().unwrap().chars().rev().take(200).collect::<Vec<_>>().into_iter().rev().collect::<String>());
    }
    assert!(raw.contains("[removed]") && raw.contains("a long message") && raw.contains("named like a key"), "the rest is there");
}

#[tokio::test]
async fn a_withheld_prompt_stays_withheld_and_is_counted() {
    let mut rig = rig("plain").await;
    let withheld = PinnedProfile { kind: kagent_core::workflow::Kind::Subagent, name: rig.run.definition.step(kagent_core::workflow::Role::Implementer).and_then(|s| s.worker.as_ref()).unwrap().profile.clone(), hash: "a".repeat(64), model: String::new(), subagent: None, coder: None, withheld: Some("the prompt holds a key: only its hash is recorded".into()) };
    rig.run.pins = Some(Pins { version: PINS_VERSION, engine: "9".into(), definition_hash: "b".repeat(64), checks_hash: "c".repeat(64), profiles: vec![withheld], models: vec![], rerun_of: None, mac: "d".repeat(64) });
    let implementer = rig.run.tasks[0].workers[0].session.clone();
    rig.put(&format!("prompts/{implementer}.json"), &stored(&implementer, "implementer", "T1", "THE WITHHELD PROMPT"));
    let (files, manifest) = rig.files().await;
    assert!(!files.values().any(|f| f.contains("THE WITHHELD PROMPT")), "no file holds it");
    assert!(files[&format!("prompts/{implementer}/sent.json")].contains("[not stored:"));
    assert!(files[&format!("prompts/{implementer}/stored.md")].contains("Not recorded: the prompt holds a key"));
    assert_eq!(manifest["redaction"]["withheld"], 1);
    let pins: Value = serde_json::from_str(&files["pins.json"]).unwrap();
    assert_eq!(pins["definitionHash"], "bbbbbbbbbbbb");
    assert!(!files.values().any(|f| f.contains(&"d".repeat(12))), "the signature is in no file");
    assert!(!files["run.json"].contains("\"pins\""));
}

#[tokio::test]
async fn an_old_run_without_sent_prompts_says_not_recorded() {
    let rig = rig("plain").await;
    std::fs::remove_dir_all(rig.run_dir().join("prompts")).unwrap();
    let (files, manifest) = rig.files().await;
    assert!(!files.keys().any(|p| p.ends_with("sent.json")));
    let missing: Vec<(&str, &str)> = manifest["notRecorded"].as_array().unwrap().iter().map(|m| (m["role"].as_str().unwrap(), m["what"].as_str().unwrap())).collect();
    assert_eq!(missing.len(), 3);
    assert!(missing.iter().all(|(_, what)| *what == "sent"), "{missing:?}");
}

#[tokio::test]
async fn a_run_that_is_still_going_is_marked_partial() {
    let mut rig = rig("plain").await;
    rig.run.state = RunState::Working;
    let (_, manifest) = rig.files().await;
    assert_eq!((manifest["state"].as_str(), manifest["partial"].as_bool()), (Some("working"), Some(true)));
}

#[tokio::test]
async fn a_link_in_the_run_folder_is_not_followed() {
    let rig = rig("plain").await;
    let outside = rig.dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("note.txt"), "OUTSIDE THE RUN").unwrap();
    std::os::unix::fs::symlink(outside.join("note.txt"), rig.run_dir().join("messages/link.txt")).unwrap();
    std::fs::remove_file(rig.run_dir().join("plan.md")).unwrap();
    std::os::unix::fs::symlink(outside.join("note.txt"), rig.run_dir().join("plan.md")).unwrap();
    let (files, _) = rig.files().await;
    assert!(!files.values().any(|f| f.contains("OUTSIDE THE RUN")));
    std::fs::remove_dir_all(rig.run_dir().join("messages")).unwrap();
    std::os::unix::fs::symlink(&outside, rig.run_dir().join("messages")).unwrap();
    let (files, _) = rig.files().await;
    assert!(!files.keys().any(|p| p.starts_with("messages/")));
}

fn hash_of(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        if entry.path().is_dir() {
            out.extend(hash_of(&entry.path()));
        } else {
            out.insert(entry.path(), std::fs::read(entry.path()).unwrap());
        }
    }
    out
}

#[tokio::test]
async fn exporting_twice_changes_nothing_in_the_run_folder() {
    let rig = rig("plain").await;
    let before = hash_of(&rig.run_dir());
    rig.build().await;
    rig.build().await;
    assert_eq!(hash_of(&rig.run_dir()), before);
}

#[tokio::test]
async fn the_system_tar_reads_the_archive() {
    let rig = rig("plain").await;
    let Some(tar) = kagent_core::tools::xdg::which("tar") else {
        println!("NOT RUN: there is no tar program on this machine");
        return;
    };
    let entries = rig.build().await;
    let archive = rig.dir.path().join("e.tar.gz");
    std::fs::write(&archive, super::tar::pack(&entries, 1_700_000_000).unwrap()).unwrap();
    let out = rig.dir.path().join("unpacked");
    std::fs::create_dir_all(&out).unwrap();
    let done = std::process::Command::new(tar).arg("-xzf").arg(&archive).arg("-C").arg(&out).output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    for (path, body) in &entries {
        assert_eq!(std::fs::read(out.join(path.as_str())).unwrap(), body.bytes(), "{}", path.as_str());
    }
}

fn names_in(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

#[tokio::test]
async fn the_written_archive_is_private_and_no_temporary_file_is_left_on_success_or_failure() {
    let rig = rig("plain").await;
    let home = rig.dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let now = chrono::Utc::now();
    let entries = rig.build().await;
    let count = entries.len();
    let (path, files, bytes) = super::http::archive(&home, &rig.run.id, now, entries).unwrap();
    let folder = home.join("Documents/KAgent/runs");
    let day = now.with_timezone(&chrono::Local).format("%Y-%m-%d");
    assert_eq!(path, folder.join(format!("{}-{day}.tar.gz", rig.run.id)));
    assert_eq!((files, bytes as u64), (count, std::fs::metadata(&path).unwrap().len()));
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
    assert_eq!(names_in(&folder), [path.file_name().unwrap().to_string_lossy()]);
    assert_eq!(super::tar::tests::unpack(&std::fs::read(&path).unwrap()).len(), count);
    // A target that cannot be replaced: an error, and nothing half written stays.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir_all(path.join("in-the-way")).unwrap();
    assert!(super::http::write(&home, &rig.run.id, &day.to_string(), b"x").is_err());
    assert_eq!(names_in(&folder), [path.file_name().unwrap().to_string_lossy()]);
}

#[test]
fn a_folder_that_a_link_leads_out_of_the_home_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (home, outside) = (dir.path().join("home"), dir.path().join("outside"));
    std::fs::create_dir_all(home.join("Documents/KAgent")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, home.join("Documents/KAgent/runs")).unwrap();
    let e = super::http::write(&home, "run_x", "2026-01-01", b"x").unwrap_err();
    assert!(e.to_string().contains("leads out of your home folder"), "{e}");
    assert_eq!(names_in(&outside), Vec::<String>::new());
}
