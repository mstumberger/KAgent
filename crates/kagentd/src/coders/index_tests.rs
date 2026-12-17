//! The session index on temporary homes (coders.md section 11, S37; scenario S37 item 1). The files are written here from
//! documentation, not recorded (`transcript_tests.rs` has the samples). No folder of the owner is read.

use std::fs::{File, FileTimes};
use std::time::{Duration, SystemTime};

use super::super::transcript::tests::{CLAUDE, CODEX};
use super::*;

pub const ID_A: &str = "0199a213-81c0-7800-8aa1-bbab2a035a53";
pub const ID_B: &str = "1234abcd-81c0-7800-8aa1-bbab2a035a53";
pub const ID_C: &str = "5678abcd-81c0-7800-8aa1-bbab2a035a53";

pub struct Home {
    pub dir: tempfile::TempDir,
    pub index: Index,
}

impl Home {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let index = Index::new(Roots { claude: dir.path().join(".claude"), codex: dir.path().join(".codex") });
        index.set_proc(dir.path().join("proc"));
        Self { dir, index }
    }

    /// A Claude Code conversation in the folder `key`, written an hour ago.
    pub fn claude(&self, key: &str, id: &str, text: &str) -> PathBuf {
        let dir = self.dir.path().join(".claude/projects").join(key);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{id}.jsonl"));
        std::fs::write(&path, text).unwrap();
        old(&path);
        path
    }

    pub fn codex(&self, id: &str, text: &str) -> PathBuf {
        let dir = self.dir.path().join(".codex/sessions/2026/11/11");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("rollout-2026-11-11T10-00-00-{id}.jsonl"));
        std::fs::write(&path, text).unwrap();
        old(&path);
        path
    }

    pub fn folder(&self, name: &str) -> PathBuf {
        let p = self.dir.path().join(name);
        std::fs::create_dir_all(&p).unwrap();
        std::fs::canonicalize(p).unwrap()
    }
}

pub fn old(path: &Path) {
    let f = File::options().write(true).open(path).unwrap();
    f.set_times(FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(3600))).unwrap();
}

fn known<'a>(projects: &'a [PathBuf], made: &'a HashMap<String, (String, String)>, busy: &'a [String], held: &'a Held, names: &'a HashMap<String, String>) -> Known<'a> {
    Known { projects, made, busy, held, names }
}

fn with_cwd(text: &str, cwd: &Path) -> String {
    text.replace("/work/app", &cwd.display().to_string()).replace("/work/api", &cwd.display().to_string())
}

#[test]
fn a_folder_is_encoded_per_utf16_unit() {
    assert_eq!(encode("/home/me/proj"), "-home-me-proj");
    assert_eq!(encode("/home/me/a.b_c d"), "-home-me-a-b-c-d");
    assert_eq!(encode("/p/čšž"), "-p----", "one unit each");
    assert_eq!(encode("/p/\u{1F600}"), "-p---", "two units");
}

#[test]
fn a_record_belongs_to_the_project_its_cwd_names_and_two_that_encode_alike_are_told_apart_by_it() {
    let h = Home::new();
    let (ab, a_b) = (h.folder("w/a/b"), h.folder("w/a-b"));
    assert_eq!(encode(&ab.to_string_lossy()), encode(&a_b.to_string_lossy()), "the two encode alike");
    let key = encode(&ab.to_string_lossy());
    h.claude(&key, ID_A, &with_cwd(CLAUDE, &ab.join("src")));
    h.claude(&key, ID_B, "{\"type\":\"user\",\"timestamp\":\"2026-11-10T09:00:00Z\",\"message\":{\"content\":\"no cwd here\"}}\n");
    let walk = h.index.walk(None);
    let projects = vec![ab.clone(), a_b.clone()];
    let (made, held, names) = (HashMap::new(), Held::default(), HashMap::new());
    let k = known(&projects, &made, &[], &held, &names);
    let a = record(walk.found.iter().find(|f| f.id == ID_A).unwrap(), &k);
    assert_eq!(a.project.as_deref(), Some(ab.to_str().unwrap()), "the cwd decides, also from a folder inside the project");
    let b = record(walk.found.iter().find(|f| f.id == ID_B).unwrap(), &k);
    assert_eq!((b.project, b.folder), (None, None), "without a cwd two that encode alike give no project");
    let only = vec![ab.clone()];
    let b = record(walk.found.iter().find(|f| f.id == ID_B).unwrap(), &known(&only, &made, &[], &held, &names));
    assert_eq!(b.project.as_deref(), Some(ab.to_str().unwrap()), "one project that encodes to the name: decoded");
}

#[test]
fn codex_rollouts_are_found_by_date_folders_with_their_id_and_thread_name() {
    let h = Home::new();
    let api = h.folder("w/api");
    h.codex(ID_C, &with_cwd(&CODEX.replace("0199A213-81C0-7800-8AA1-BBAB2A035A53", ID_C), &api));
    std::fs::write(h.dir.path().join(".codex/session_index.jsonl"), format!("{{\"id\":\"{ID_C}\",\"thread_name\":\"Health   route\"}}\nnot json\n")).unwrap();
    let walk = h.index.walk(Some(CoderTool::Codex));
    assert_eq!(walk.found.len(), 1);
    let names = h.index.codex_names();
    let (projects, made, held) = (vec![api.clone()], HashMap::new(), Held::default());
    let r = record(&walk.found[0], &known(&projects, &made, &[], &held, &names));
    assert_eq!((r.tool, r.id.as_str(), r.title.as_str(), r.project.as_deref()), (CoderTool::Codex, ID_C, "Health route", Some(api.to_str().unwrap())));
}

#[test]
fn sub_agents_forks_links_and_names_that_are_no_id_are_left_out_and_a_broken_file_with_its_reason() {
    let h = Home::new();
    h.claude("-p", ID_A, CLAUDE);
    h.claude("-p", ID_B, "{\"type\":\"user\",\"isSidechain\":true,\"message\":{\"content\":\"sub\"}}\n");
    h.claude("-p", "agent-1234", CLAUDE);
    let target = h.claude("-q", ID_C, CLAUDE);
    std::os::unix::fs::symlink(&target, h.dir.path().join(".claude/projects/-p/9999abcd-81c0-7800-8aa1-bbab2a035a53.jsonl")).unwrap();
    std::fs::create_dir_all(h.dir.path().join(".claude/projects/-p/sub")).unwrap();
    std::fs::write(h.dir.path().join(".claude/projects/-p/sub/8888abcd-81c0-7800-8aa1-bbab2a035a53.jsonl"), CLAUDE).unwrap();
    h.codex(ID_B, &CODEX.replace("\"source\":\"exec\"", "\"source\":\"exec\",\"forked_from_id\":\"x\""));
    let unreadable = h.claude("-r", "7777abcd-81c0-7800-8aa1-bbab2a035a53", CLAUDE);
    std::fs::set_permissions(&unreadable, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    let walk = h.index.walk(None);
    let mut ids: Vec<&str> = walk.found.iter().map(|f| f.id.as_str()).collect();
    ids.sort();
    assert_eq!(ids, vec![ID_A, ID_C], "the sub-agent's, the fork, the link, the folder inside and the unreadable file are not listed");
    let reasons: Vec<String> = walk.skipped.iter().map(|s| format!("{}: {}", Path::new(&s.file).file_name().unwrap().to_string_lossy(), s.reason)).collect();
    assert!(reasons.iter().any(|r| r.starts_with("agent-1234.jsonl: not a session id")), "{reasons:?}");
    assert!(reasons.iter().any(|r| r.starts_with("9999abcd") && r.contains("a link")), "{reasons:?}");
    assert!(reasons.iter().any(|r| r.starts_with("7777abcd") && r.contains("not readable")), "{reasons:?}");
    std::fs::set_permissions(&unreadable, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
}

#[test]
fn a_failed_read_changes_nothing_and_keeps_no_stale_record() {
    let h = Home::new();
    let path = h.claude("-p", ID_A, CLAUDE);
    assert_eq!(h.index.walk(None).found.len(), 1);
    std::fs::write(&path, format!("{CLAUDE}{{\"type\":\"ai-title\",\"aiTitle\":\"New\"}}\n")).unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    let walk = h.index.walk(None);
    assert!(walk.found.is_empty() && walk.skipped.len() == 1, "a changed file that cannot be read is not listed from the cache");
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().ends_with("\"New\"}\n"), "the file is as it was");
    let names: Vec<String> = std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert_eq!(names, vec![format!("{ID_A}.jsonl")], "nothing was written in the tool's folder");
    assert_eq!(h.index.walk(None).found[0].facts.ai.as_deref(), Some("New"), "readable again: read again");
}

#[test]
fn the_walk_is_bounded_in_files_and_in_time() {
    let h = Home::new();
    let dir = h.dir.path().join(".claude/projects/-p");
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..MAX_FILES + 3 {
        std::fs::write(dir.join(format!("{i:08x}-0000-0000-0000-000000000000.jsonl")), "{}\n").unwrap();
    }
    assert_eq!(h.index.walk(None).found.len(), MAX_FILES, "the newest MAX_FILES only");
    h.index.set_budget(Duration::ZERO);
    let walk = h.index.walk(None);
    assert!(walk.cut && walk.found.is_empty(), "the time is up: cut, and said so");
}

#[test]
fn the_state_says_running_in_use_folder_gone_or_idle() {
    let h = Home::new();
    let app = h.folder("w/app");
    let gone = h.dir.path().join("w/gone");
    h.claude("-a", ID_A, &with_cwd(CLAUDE, &app));
    h.claude("-b", ID_B, &with_cwd(CLAUDE, &gone));
    let recent_one = h.claude("-c", ID_C, &with_cwd(CLAUDE, &app));
    let f = File::options().write(true).open(&recent_one).unwrap();
    f.set_times(FileTimes::new().set_modified(SystemTime::now())).unwrap();
    let held_id = "4444abcd-81c0-7800-8aa1-bbab2a035a53";
    h.claude("-d", held_id, &with_cwd(CLAUDE, &app));
    std::fs::create_dir_all(h.dir.path().join("proc/77")).unwrap();
    std::fs::write(h.dir.path().join("proc/77/cmdline"), format!("claude\0--resume\0{held_id}\0")).unwrap();
    let walk = h.index.walk(None);
    let held = h.index.held();
    let (projects, made, names) = (vec![app.clone()], HashMap::new(), HashMap::new());
    let busy = vec![ID_A.to_string()];
    let k = known(&projects, &made, &busy, &held, &names);
    let state = |id: &str| record(walk.found.iter().find(|f| f.id == id).unwrap(), &k).state;
    assert_eq!(state(ID_A), SessionState::Running);
    assert_eq!(state(ID_B), SessionState::FolderGone);
    assert_eq!(state(ID_C), SessionState::InUse, "written a moment ago");
    assert_eq!(state(held_id), SessionState::InUse, "another program names it");
    let nobody = Held::default();
    let idle = known(&projects, &made, &[], &nobody, &names);
    assert_eq!(record(walk.found.iter().find(|f| f.id == ID_A).unwrap(), &idle).state, SessionState::Idle);
}
