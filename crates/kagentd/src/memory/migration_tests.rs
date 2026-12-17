//! The first-start migration of the flat store into the tree (memory.md section 13.3).
//! Every test fabricates its own `tempfile` store: the owner's real memory is never read
//! or moved here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{today, MemorySource, MemoryStore, MemoryType};

/// The relative path and bytes of every file under `dir`, so two trees can be compared.
fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).unwrap().flatten() {
            let ft = entry.file_type().unwrap();
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file() {
                let rel = entry.path().strip_prefix(dir).unwrap().to_string_lossy().to_string();
                out.insert(rel, std::fs::read(entry.path()).unwrap());
            }
        }
    }
    out
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A fabricated flat store of mixed types, the two core files, a linked memory, an
/// unknown type and a project memory, laid out flat under `mem`. Returns the repository
/// path used by the project memory.
fn fabricate(mem: &Path) -> PathBuf {
    std::fs::create_dir_all(mem).unwrap();
    // The two core files are written without frontmatter, as the store writes them.
    write(&mem.join("user.md"), "I am the owner. I like short answers.\n");
    write(&mem.join("machine.md"), "A ThinkPad; the NAS is at 192.168.88.10.\n");
    // Nine of each known topic type, named so the folder can be checked.
    for i in 0..9 {
        for (kind, folder) in [("feedback", "feedback"), ("machine", "machine"), ("reference", "reference")] {
            let name = format!("{folder}-{i}");
            write(&mem.join(format!("{name}.md")), &format!("---\nname: {name}\ndescription: note {i}\ntype: {kind}\ncreated: 2026-11-01\nupdated: 2026-11-02\nsource: agent\nreviewed: true\n---\nbody of {name}\n"));
        }
    }
    // A user (people) memory that links to another memory.
    write(&mem.join("linked.md"), "---\nname: linked\ndescription: a person\ntype: user\n---\nWorks with [[feedback-0]] on the NAS.\n");
    // An unknown type: it must land in reference/ marked needs review.
    write(&mem.join("weird.md"), "---\nname: weird\ndescription: mystery\ntype: bogus\nsource: user\nreviewed: true\n---\nno one knows what this is\n");
    // A project memory: a repository with one of the fixed B.1a files.
    let repo = mem.parent().unwrap().join("acme corp");
    std::fs::create_dir_all(repo.join("docs/specs")).unwrap();
    std::fs::write(repo.join("AGENTS.md"), "agents\n").unwrap();
    write(&mem.join("acme-build.md"), &format!("---\nname: acme-build\ndescription: how acme builds\ntype: project\nproject: {}\n---\nmake release\n", repo.display()));
    repo
}

#[test]
fn a_flat_store_migrates_into_the_tree_backed_up_and_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let mem = dir.path().join("memory");
    let repo = fabricate(&mem);
    let names: Vec<String> = {
        // Every memory name the fabricated store holds (to check each still resolves).
        let mut v = vec!["user".to_string(), "machine".into(), "linked".into(), "weird".into(), "acme-build".into()];
        for i in 0..9 {
            for f in ["feedback", "machine", "reference"] {
                v.push(format!("{f}-{i}"));
            }
        }
        v
    };
    assert_eq!(names.len(), 5 + 27, "a flat store of about 30 files");
    let before = snapshot(&mem);

    let store = MemoryStore::new(mem.clone());
    assert!(store.migrate().unwrap(), "a flat store migrates");

    // The backup was made first and equals the pre-migration contents.
    let bak = dir.path().join(format!("memory.bak-{}", today().format("%Y%m%d")));
    assert!(bak.is_dir(), "the backup folder exists");
    assert_eq!(snapshot(&bak), before, "the backup equals the pre-migration store");

    // Every name still resolves through the by-name lookup.
    for name in &names {
        assert!(store.get(name).is_some(), "name resolves after the migration: {name}");
    }

    // The folder is derived from the type; the core files go to core/.
    assert!(mem.join("core/user.md").exists() && mem.join("core/machine.md").exists());
    assert!(mem.join("feedback/feedback-0.md").exists() && mem.join("machine/machine-0.md").exists() && mem.join("reference/reference-0.md").exists());
    assert!(mem.join("people/linked.md").exists(), "a user memory beyond the core files is in people/");
    assert!(mem.join("projects/acme corp/acme-build.md").exists(), "a project memory is under projects/<leaf>/");
    assert_eq!(store.get("acme-build").and_then(|m| m.project), Some(repo.display().to_string()), "the project key is kept");

    // An unknown type lands in reference/ and is marked needs review.
    assert!(mem.join("reference/weird.md").exists() && !mem.join("weird.md").exists());
    let weird = store.get("weird").unwrap();
    assert_eq!((weird.r#type, weird.reviewed, weird.source), (MemoryType::Reference, false, MemorySource::User), "unknown type -> reference/, needs review");

    // The links still resolve (the target memory exists) and are surfaced in the index.
    assert!(store.get("feedback-0").is_some(), "the link target is there");
    let people_index = std::fs::read_to_string(mem.join("people/INDEX.md")).unwrap();
    assert!(people_index.contains("- linked: a person (updated "), "{people_index}");
    assert!(people_index.contains("see also: [[feedback-0]]"), "the body link is surfaced: {people_index}");

    // The project's INDEX.md points at the repository file that exists.
    let proj_index = std::fs::read_to_string(mem.join("projects/acme corp/INDEX.md")).unwrap();
    assert!(proj_index.contains("## Project files\n") && proj_index.contains("- AGENTS.md: instructions for coding agents\n"), "{proj_index}");

    // A second start changes nothing: no new backup, a byte-identical tree.
    let after = snapshot(&mem);
    assert!(!store.migrate().unwrap(), "a second start is a no-op");
    assert_eq!(snapshot(&mem), after, "the tree is byte-identical after a second start");
    let baks: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("memory.bak-")).collect();
    assert_eq!(baks.len(), 1, "no second backup, and the first is never deleted");
}

#[test]
fn an_already_migrated_store_is_left_alone_and_a_fresh_store_does_not_migrate() {
    // A store that is already a tree (no flat files) is a no-op, even with folders present.
    let dir = tempfile::tempdir().unwrap();
    let mem = dir.path().join("memory");
    write(&mem.join("core/user.md"), "owner\n");
    write(&mem.join("feedback/f1.md"), "---\ntype: feedback\n---\nbody\n");
    let store = MemoryStore::new(mem.clone());
    assert!(!store.migrate().unwrap(), "a tree is not migrated again");
    assert!(!dir.path().join(format!("memory.bak-{}", today().format("%Y%m%d"))).exists(), "no backup for a tree");

    // A fresh (empty, or not-yet-created) store never migrates and never makes a backup.
    let empty = tempfile::tempdir().unwrap();
    let store = MemoryStore::new(empty.path().join("memory"));
    assert!(!store.migrate().unwrap());
}
