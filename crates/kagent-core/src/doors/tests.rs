use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;

use super::{door_of, Door};
use crate::content_rule::{ContentGate, ContentRules, TurnScope};

/// Every tool name `group_of` knows: the quoted names left of a `=>` in its body. A tool the daemon registers is in it (else it is
/// in no group and hidden when groups are filtered), so this and the core's registry are every tool there is.
fn grouped_names() -> Vec<String> {
    let source = include_str!("../tools/mod.rs");
    let body = source.split("pub fn group_of").nth(1).and_then(|b| b.split("\n}\n").next()).expect("group_of's body");
    let mut out = Vec::new();
    for line in body.lines().filter(|l| l.contains("=>")) {
        let left = line.split("=>").next().unwrap_or("");
        out.extend(left.split('"').skip(1).step_by(2).map(str::to_string));
    }
    out
}

#[test]
fn every_tool_has_a_decision_about_project_rules() {
    let mut names: Vec<String> = crate::tools::builtin_registry().contracts().into_iter().map(|c| c.name).collect();
    let grouped = grouped_names();
    assert!(grouped.len() > 100 && grouped.iter().any(|n| n == "web_search") && grouped.iter().any(|n| n == "time"), "the walk reads group_of: {grouped:?}");
    names.extend(grouped);
    names.extend(["mcp__someone__tool".to_string(), "mcp__code-graph__query".to_string()]);
    let undecided: Vec<&String> = names.iter().filter(|n| door_of(n, &json!({})).is_none()).collect();
    assert!(undecided.is_empty(), "a tool without a decision about project rules (routes.md 12.12.1): decide it in doors/mod.rs: {undecided:?}");
    assert_eq!(door_of("a_tool_from_tomorrow", &json!({})), None, "a new tool has no decision until somebody makes one");
}

#[test]
fn what_each_kind_of_call_is() {
    assert!(matches!(door_of("web_search", &json!({})), Some(Door::Outside(_))));
    assert!(matches!(door_of("research", &json!({})), Some(Door::Outside(_))));
    assert!(matches!(door_of("mcp__github__create_issue", &json!({})), Some(Door::Outside(_))));
    assert_eq!(door_of("mcp__code-graph__query", &json!({})), Some(Door::Inside), "KAgent's own code graph runs here");
    assert!(matches!(door_of("open", &json!({"target": "https://example.org/x"})), Some(Door::Outside(_))));
    assert_eq!(door_of("open", &json!({"target": "/home/o/a.pdf"})), Some(Door::Inside));
    assert!(matches!(door_of("read_text", &json!({"image": {"screen": {}}})), Some(Door::Screen(_))));
    assert_eq!(door_of("read_text", &json!({"image": {"file": "/tmp/a.png"}})), Some(Door::Files));
    assert_eq!(door_of("read_text", &json!({"image": {"image": "img1"}})), Some(Door::Inside));
    assert!(matches!(door_of("ui", &json!({"action": "snapshot"})), Some(Door::Screen(_))));
    assert_eq!(door_of("ui", &json!({"action": "show"})), Some(Door::Inside));
    assert!(matches!(door_of("tasks", &json!({"action": "add"})), Some(Door::Outside(_))));
    assert_eq!(door_of("tasks", &json!({"action": "list"})), Some(Door::Inside));
    assert_eq!(door_of("read_file", &json!({})), Some(Door::Files));
    assert_eq!(door_of("create_image", &json!({})), Some(Door::Own));
    assert_eq!(door_of("shell", &json!({})), Some(Door::Unbounded));
    // The sentences name the rule, the tool and the kind of place: never what the model wrote.
    let no = super::refusal("project acme allows only local providers", "web_search", "the search query to the search engine", false);
    assert!(no.starts_with("not executed: project acme allows only local providers; web_search") && no.contains("allow it once"), "{no}");
}

/// `/w/acme` allows only `local::m`.
struct Gate;
impl ContentGate for Gate {
    fn allows(&self, project: &str, scope: &TurnScope) -> bool {
        project != "/w/acme" || (!scope.refs.is_empty() && scope.refs.iter().all(|r| r == "local::m"))
    }
    fn restricts(&self, project: &str) -> bool {
        project == "/w/acme"
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    home: PathBuf,
    dirs: (PathBuf, PathBuf),
    rules: Arc<ContentRules>,
}

/// KAgent's folders under a temporary home: `.config/kagent` and `.local/share/kagent`, a session `a` of acme and `b` of none.
fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let dirs = (home.join(".config/kagent"), home.join(".local/share/kagent"));
    let sessions = dirs.1.join("sessions");
    std::fs::create_dir_all(sessions.join("a")).unwrap();
    std::fs::create_dir_all(&dirs.0).unwrap();
    std::fs::write(sessions.join("a.meta.json"), r#"{"id":"a","project":"/w/acme"}"#).unwrap();
    std::fs::write(sessions.join("a.jsonl"), "{\"role\":\"user\",\"content\":\"acme's plan\"}\n").unwrap();
    std::fs::write(sessions.join("b.meta.json"), r#"{"id":"b"}"#).unwrap();
    std::fs::write(sessions.join("b.jsonl"), "{}\n").unwrap();
    std::fs::write(dirs.1.join("audit.jsonl"), "{}\n").unwrap();
    let rules = Arc::new(ContentRules::default());
    rules.set_gate(Arc::new(Gate));
    rules.set_dirs(dirs.0.clone(), dirs.1.clone());
    rules.set_ruled(Arc::new(|| Ok(vec!["/w/acme".to_string()])));
    Rig { _dir: dir, home, dirs, rules }
}

fn scope(project: Option<&str>, refs: &[&str]) -> TurnScope {
    TurnScope { project: project.map(String::from), refs: refs.iter().map(|r| r.to_string()).collect() }
}

#[test]
fn kagent_data_is_given_by_the_project_of_what_is_read() {
    let r = rig();
    let remote = scope(None, &["remote::m"]);
    let local = scope(None, &["local::m"]);
    let s = |p: &str| r.dirs.1.join("sessions").join(p).display().to_string();
    let no = |scope: &TurnScope, path: &str, search: bool| super::data::refusal(&r.rules, Some(scope), &r.dirs, path, search, true);
    // A conversation's files: by its project.
    for f in ["a.jsonl", "a.meta.json", "a/artifact.png"] {
        assert!(no(&remote, &s(f), false).is_some(), "{f}");
        assert!(no(&local, &s(f), false).is_none(), "{f}");
    }
    assert!(no(&remote, &s("b.jsonl"), false).is_none(), "a conversation with no project");
    assert!(no(&scope(Some("/w/acme"), &["remote::m"]), &s("a.jsonl"), false).is_none(), "acme's own turn");
    // A link to a conversation's file is its real place.
    let link = r.home.join("innocent.txt");
    std::os::unix::fs::symlink(s("a.jsonl"), &link).unwrap();
    assert!(no(&remote, &link.display().to_string(), false).is_some(), "a link into the sessions");
    // Anything else of KAgent's folders: only where every ruled project allows the turn.
    let audit = r.dirs.1.join("audit.jsonl").display().to_string();
    assert!(no(&remote, &audit, false).is_some() && no(&local, &audit, false).is_none());
    assert!(no(&remote, &r.dirs.0.join("memory/x.md").display().to_string(), false).is_some(), "the config folder too");
    assert!(no(&remote, &r.dirs.1.join("sessions").display().to_string(), false).is_some(), "the sessions folder itself");
    // A search from the home folder: rg leaves the hidden folders out; without rg it goes in.
    let home = r.home.display().to_string();
    assert!(no(&remote, &home, true).is_none(), "rg does not enter .local");
    assert!(super::data::refusal(&r.rules, Some(&remote), &r.dirs, &home, true, false).is_some(), "grep -r does");
    assert!(no(&remote, &home, false).is_none(), "a list of the home folder names no project's content");
    // Elsewhere nothing changes; and with no ruled project nothing is refused.
    assert!(no(&remote, "/etc/hostname", false).is_none());
    let free = ContentRules::default();
    free.set_gate(Arc::new(Gate));
    free.set_dirs(r.dirs.0.clone(), r.dirs.1.clone());
    free.set_ruled(Arc::new(|| Ok(Vec::new())));
    assert!(super::data::refusal(&free, Some(&remote), &r.dirs, &audit, false, true).is_none(), "no rule anywhere: as before");
    // The sentence names the path the model gave, never the content.
    let why = no(&remote, &s("a.jsonl"), false).unwrap();
    assert!(why.starts_with("not executed: ") && !why.contains("acme's plan"), "{why}");
}

#[test]
fn the_exports_of_runs_are_kagents_data_too() {
    let r = rig();
    let remote = scope(None, &["remote::m"]);
    let local = scope(None, &["local::m"]);
    let exports = r.home.join("Documents/KAgent/runs");
    let file = exports.join("run_x-2026-01-01.tar.gz").display().to_string();
    let home = r.home.display().to_string();
    let no = |scope: &TurnScope, path: &str, search: bool| super::data::refusal_with(&r.rules, Some(scope), &r.dirs, &exports, path, search, true);
    assert!(no(&remote, &home, true).is_none(), "no export yet: a search of the home is as before");
    std::fs::create_dir_all(&exports).unwrap();
    assert!(no(&remote, &file, false).is_some() && no(&local, &file, false).is_none(), "as <data>/runs");
    assert!(no(&remote, &exports.display().to_string(), false).is_some(), "the folder itself");
    assert!(no(&remote, &home, true).is_none() && no(&remote, &home, false).is_none(), "a search from above runs: it leaves the folder out");
    assert!(no(&remote, &exports.join("deeper").display().to_string(), true).is_some(), "a search in the folder");
    // A boxed worker's search without a path, and a relative one, read its own folder.
    let worktree = r.home.join("app/.kagent/worktrees/w1");
    for input in [serde_json::json!({"pattern": "x"}), serde_json::json!({"pattern": "x", "path": "."})] {
        let paths = super::data::paths_of("search_files", &input, Some(&worktree));
        assert!(paths.len() == 1 && std::path::Path::new(&paths[0]).starts_with(&worktree), "{paths:?}");
    }
    // The folder a tool call is checked against is the one the export writes to.
    let real = crate::tools::files::expand("~/Documents/KAgent/runs/run_x.tar.gz");
    assert!(super::data::refusal(&r.rules, Some(&remote), &r.dirs, &real, false, true).is_some());
}

/// `read_text` opens the trimmed path from the daemon's folder, whatever box a worker has: it is judged where it reads.
#[test]
fn read_text_is_judged_where_it_reads() {
    let own = std::path::Path::new("/w/tree");
    for (written, read) in [("../../x.pdf", "../../x.pdf"), ("  /data/a.png ", "/data/a.png")] {
        let input = serde_json::json!({"image": {"file": written}});
        assert_eq!(super::data::paths_of("read_text", &input, Some(own)), vec![read.to_string()]);
    }
}
