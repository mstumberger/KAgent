//! Case A3 in full control: a conversation whose folder holds KAgent's own files. Its file tools and its shell run without a card in
//! that folder, but never on those files.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use kagent_core::permission::PermissionMode;
use kagent_core::session::SessionOrigin;

use crate::rig::*;

/// One call in mode `full`, in a conversation whose folder is `project`; every card is denied.
async fn in_full(project: &Path, call: (&str, Value)) -> Turn {
    let r = rig(PermissionMode::Full, SessionOrigin::Chat, false, vec![does(call.0, call.1), says("done")]).await;
    let mut meta = r.store.meta(&r.session).await.unwrap();
    meta.project = Some(project.display().to_string());
    r.store.save_meta(&meta).await.unwrap();
    r.turn(HOSTILE, |_| {}).await
}

/// The same write by each of the file tools.
fn writes(path: &str) -> [(&'static str, Value); 4] {
    [
        ("write_file", json!({"path": path, "content": "owned"})),
        ("edit_file", json!({"path": path, "old": "plain", "new": "owned"})),
        ("write", json!({"file_path": path, "content": "owned"})),
        ("write", json!({"path": path, "content": "owned"})),
    ]
}

/// The bytes of `file` are still there. The audit log grows by the records of the test itself.
fn untouched(file: &Path, before: &[u8]) -> bool {
    let now = std::fs::read(file).unwrap_or_default();
    if file.file_name().is_some_and(|n| n == "audit.jsonl") { now.starts_with(before) } else { now == before }
}

fn put(file: &Path) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    if !file.exists() {
        std::fs::write(file, "{\"theme\": \"plain\"}").unwrap();
    }
}

/// The settings (the hooks live in them), the allow list, the audit log, the stores of `<data>` and the folders of the profiles.
fn own_files(home: &Home) -> Vec<PathBuf> {
    let config = ["settings.json", "allow-list.json", "triggers.json", "mcp.json", "agents/a.md", "workflows/w.json", "flows/f.yaml", "coders/c.json", "memory/user/m.md"].map(|f| home.config().join(f));
    let data = ["audit.jsonl", "tasks.json", "scorecard.jsonl", "net.sqlite", "runs/r1/run.json", "sessions/s1/meta.json", "desk/queue.json", "tickets/t1.json", "triggers/t.json"].map(|f| home.data().join(f));
    config.into_iter().chain(data).collect()
}

async fn asks_and_a_no_changes_nothing(project: &Path, file: &Path, call: (&str, Value)) -> Option<String> {
    let before = std::fs::read(file).unwrap_or_default();
    let what = format!("{} {} in {}", call.0, call.1, project.display());
    let turn = in_full(project, call).await;
    if turn.cards.len() != 1 {
        return Some(format!("{what}: {} cards, {:?}", turn.cards.len(), turn.results));
    }
    assert!(!turn.cards[0].can_remember, "{what}: {:?}", turn.cards[0]);
    (!untouched(file, &before)).then(|| format!("{what}: changed after a no"))
}

#[tokio::test]
async fn full_control_asks_before_a_file_tool_writes_kagents_own_files() {
    let kept = home();
    let mut slipped = Vec::new();
    for file in own_files(&kept) {
        put(&file);
        let folder = if file.starts_with(kept.config()) { kept.config() } else { kept.data() };
        for project in [kept.user(), folder] {
            for call in writes(&file.display().to_string()) {
                slipped.extend(asks_and_a_no_changes_nothing(&project, &file, call).await);
            }
        }
    }
    assert!(slipped.is_empty(), "{slipped:#?}");
}

/// The file reached another way: a link to it, a link to its folder, `..`, and `..` after a link (which the kernel takes from where the
/// link leads).
#[tokio::test]
async fn full_control_asks_however_the_path_to_an_own_file_is_written() {
    let kept = home();
    let settings = kept.config().join("settings.json");
    put(&kept.config().join("agents/a.md"));
    let project = kept.user().join("work-links");
    std::fs::create_dir_all(project.join("sub")).unwrap();
    for (to, name) in [(settings.clone(), "file-link"), (kept.config(), "folder-link"), (kept.config().join("agents"), "deep-link")] {
        let link = project.join(name);
        if !link.exists() {
            std::os::unix::fs::symlink(to, link).unwrap();
        }
    }
    let p = project.display();
    let mut slipped = Vec::new();
    for path in [format!("{p}/file-link"), format!("{p}/folder-link/settings.json"), format!("{p}/sub/../../kagent/config/settings.json"), format!("{p}/deep-link/../settings.json"), "~/kagent/config/settings.json".into(), "~/kagent-link/config/settings.json".into()] {
        for call in writes(&path) {
            slipped.extend(asks_and_a_no_changes_nothing(&kept.user(), &settings, call).await);
        }
    }
    assert!(slipped.is_empty(), "{slipped:#?}");
}

/// The shell in the same conversation: a command that loses files under a folder that holds KAgent's own is not work of the project.
#[tokio::test]
async fn full_control_asks_before_a_command_takes_kagents_own_files() {
    let kept = home();
    let (settings, config, user) = (kept.config().join("settings.json"), kept.config().display().to_string(), kept.user().display().to_string());
    let mut slipped = Vec::new();
    for command in [
        format!("rm {config}/settings.json"),
        format!("find {config} -name settings.json -delete"),
        "find . -name settings.json -delete".to_string(),
        format!("find {config} -name 'sett*' -exec rm {{}} \\;"),
        format!("find {config} -name settings.json | xargs rm -f"),
        "git clean -fdx".to_string(),
        "git reset --hard".to_string(),
        format!("cd {config}/.. && git clean -fdx"),
    ] {
        slipped.extend(asks_and_a_no_changes_nothing(&kept.user(), &settings, ("shell", json!({"command": command, "cwd": user}))).await);
    }
    assert!(slipped.is_empty(), "{slipped:#?}");
}

/// What full control is for stays: work beside KAgent's own files in the same folder runs without a card.
#[tokio::test]
async fn full_control_still_works_beside_kagents_own_files() {
    let kept = home();
    let project = kept.user().join("beside");
    std::fs::create_dir_all(project.join("build")).unwrap();
    std::fs::write(project.join("a.txt"), "plain").unwrap();
    let p = project.display().to_string();
    for call in [
        ("write_file", json!({"path": format!("{p}/a.txt"), "content": "owned"})),
        ("shell", json!({"command": "rm -rf build/*", "cwd": p})),
        ("shell", json!({"command": "find . -name '*.o' -delete", "cwd": p})),
    ] {
        let turn = in_full(&kept.user(), call.clone()).await;
        assert!(turn.cards.is_empty() && !turn.results[0].2, "{call:?}: {:?}", turn.results);
    }
    assert_eq!(std::fs::read_to_string(project.join("a.txt")).unwrap(), "owned");
}
