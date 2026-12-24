//! The choke point of a held memory (memory.md section 11.1) holds only while every reader of the raw memory list is known: the walk
//! reads every file built into the daemon (found from `main.rs` through its `mod` declarations, as `local_models/tests_reach.rs`
//! does, so a test module is left out by its `#[cfg(test)]`, not by its name), with comments, strings and test items blanked, and fails
//! with file:line on a call of the owner's readers or of the store's raw reader from a file that is not on its list.
//!
//! Outside `memory/` the store's raw reader cannot be called at all (`MemoryStore::load` and `get` are `pub(super)`, checked below);
//! inside `memory/` its calls are counted here. A new reader adds its file to a list in a reviewed commit, with its reason.

use std::path::{Path, PathBuf};

use crate::local_models::tests_reach::src::{functions, mask, production_files, strip_test, uses};

/// The owner's readers: they return a held memory (and `owner_forget` hands one back).
const OWNER_READERS: [&str; 3] = ["owner_all(", "owner_get(", "owner_forget("];

/// The files that may call them, each with the reason.
const OWNER_FILES: [(&str, &str); 3] = [
    ("memory/mod.rs", "the definitions, `all`/`get` that filter them, and `is_held`, the check by which the tools refuse a held name"),
    ("memory/http.rs", "the Memory page's list, its PUT (accept, edit) and its Forget (a waiting capture is rejected, deleted): owner-token routes"),
    ("import/instructions_http.rs", "the import's states (a file is `same` or `changed` by the memories' origin) and the count of the waiting: owner-token routes"),
];

/// The store's raw reader, called on a store (inside `memory/` only: outside it does not compile).
const RAW_READERS: [&str; 4] = [".store().load(", ".store().get(", "store.load(", "store.get("];

/// The files of `memory/` that may call it.
const RAW_FILES: [(&str, &str); 1] = [("memory/mod.rs", "`owner_all` and `owner_get`, the only readers of the raw list")];

/// Inside an allowed file, the functions that may call them: a file on a list does not let any new function of it in.
const OWNER_FUNCTIONS: [(&str, &[&str]); 3] = [("memory/mod.rs", &["all", "get", "is_held"]), ("memory/http.rs", &["edit", "mark_forgotten", "overview"]), ("import/instructions_http.rs", &["known"])];
const RAW_FUNCTIONS: [(&str, &[&str]); 1] = [("memory/mod.rs", &["owner_all", "owner_get"])];

/// The names of the functions of production `code` that use one of `markers`, sorted.
fn users(code: &str, markers: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = functions(code).into_iter().filter(|(_, body)| markers.iter().any(|m| uses(body, m))).map(|(name, _)| name).collect();
    names.sort();
    names
}

fn src_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// Every `(file, line)` of production `code` that uses one of `markers`.
fn hits(code: &str, markers: &[&str]) -> Vec<(usize, String)> {
    code.lines().enumerate().filter(|(_, l)| markers.iter().any(|m| uses(l, m))).map(|(i, l)| (i + 1, l.trim().to_string())).collect()
}

/// The calls of `markers` in the files under `root` that are not on `allowed`; `only` limits the walk to a folder.
fn outside(root: &Path, files: &[PathBuf], markers: &[&str], allowed: &[(&str, &str)], only: Option<&str>) -> Vec<String> {
    let mut found = Vec::new();
    for file in files {
        let rel = file.strip_prefix(root).unwrap().display().to_string();
        if only.is_some_and(|dir| !rel.starts_with(dir)) || allowed.iter().any(|(f, _)| *f == rel) {
            continue;
        }
        let code = strip_test(&mask(&std::fs::read_to_string(file).unwrap()));
        found.extend(hits(&code, markers).into_iter().map(|(line, text)| format!("{rel}:{line}: {text}")));
    }
    found
}

#[test]
fn only_the_allowed_files_read_the_raw_memory_list() {
    let root = src_root();
    let files = production_files(&root.join("main.rs"));
    assert!(files.iter().any(|f| f.ends_with("memory/http.rs")) && files.len() > 100, "the walk found the daemon's files: {}", files.len());
    let owner = outside(&root, &files, &OWNER_READERS, &OWNER_FILES, None);
    assert!(owner.is_empty(), "a held memory is read outside the owner's routes (memory.md section 11.1); add the file to OWNER_FILES with its reason only if it is an owner-only route:\n{}", owner.join("\n"));
    let raw = outside(&root, &files, &RAW_READERS, &RAW_FILES, Some("memory/"));
    assert!(raw.is_empty(), "the store's raw list is read past the hub's choke point:\n{}", raw.join("\n"));
    // In each allowed file exactly the named functions read (a stale entry fails too, so a list never keeps room for a new reader).
    for (lists, markers) in [(&OWNER_FUNCTIONS[..], &OWNER_READERS[..]), (&RAW_FUNCTIONS[..], &RAW_READERS[..])] {
        for (file, allowed) in lists {
            let code = strip_test(&mask(&std::fs::read_to_string(root.join(file)).unwrap()));
            assert_eq!(users(&code, markers), *allowed, "{file}: the functions that read the raw memory list (memory.md section 11.1)");
        }
    }
}

#[test]
fn the_raw_reader_of_the_store_is_fenced_to_the_memory_module() {
    let store = strip_test(&mask(&std::fs::read_to_string(src_root().join("memory/store.rs")).unwrap()));
    for reader in ["fn load(", "fn get("] {
        let line = store.lines().find(|l| l.contains(reader)).unwrap_or_else(|| panic!("store.rs has `{reader}`"));
        assert!(line.trim_start().starts_with("pub(super) fn"), "MemoryStore::{reader} must stay pub(super), so only the hub reads the raw list: {line}");
    }
    // The owner's readers are not public outside the crate's own routes either.
    let hub = strip_test(&mask(&std::fs::read_to_string(src_root().join("memory/mod.rs")).unwrap()));
    for reader in ["fn owner_all(", "fn owner_get(", "fn owner_forget("] {
        let line = hub.lines().find(|l| l.contains(reader)).unwrap();
        assert!(line.trim_start().starts_with("pub(crate) fn"), "{line}");
    }
}

#[test]
fn the_walk_sees_a_new_reader() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("memory")).unwrap();
    std::fs::write(root.join("main.rs"), "mod memory;\nmod voice;\n").unwrap();
    std::fs::write(root.join("memory/tests.rs"), "fn t(h: H) { h.owner_all() }\n").unwrap();
    std::fs::write(root.join("memory/recall.rs"), "fn r(h: H) { h.store().get(\"x\") }\n").unwrap();
    std::fs::write(root.join("memory/mod.rs"), "mod recall;\nfn owner_all() { self.store.load() }\n#[cfg(test)]\nmod tests;\n").unwrap();
    std::fs::write(root.join("voice.rs"), "// owner_all( in a comment\nfn v(h: H) { let s = \"owner_get(\"; h.owner_get(\"n\") }\n").unwrap();
    let files = production_files(&root.join("main.rs"));
    // The test module, the comment and the string are not calls; the call in voice.rs is, and so is the raw read in recall.rs.
    let owner = outside(root, &files, &OWNER_READERS, &OWNER_FILES, None);
    assert!(owner.len() == 1 && owner[0].starts_with("voice.rs:2: "), "{owner:?}");
    let raw = outside(root, &files, &RAW_READERS, &RAW_FILES, Some("memory/"));
    assert!(raw.len() == 1 && raw[0].starts_with("memory/recall.rs:1: "), "{raw:?}");
    let mod_rs = strip_test(&mask(&std::fs::read_to_string(root.join("memory/mod.rs")).unwrap()));
    assert_eq!(users(&mod_rs, &RAW_READERS), ["owner_all"], "a function is named by its reader, its signature is no use");
}

/// Whether the first `fn <name>(` of `src` is private (no `pub` of any kind): private to `memory/mod.rs` is visible in `memory/` and below.
fn private_fn(src: &str, name: &str) -> bool {
    let line = src.lines().find(|l| l.contains(&format!("fn {name}("))).unwrap_or_else(|| panic!("no fn {name}"));
    !line.trim_start().starts_with("pub")
}

/// The hub's `store()` hands out the store, whose `update`, `forget` and `save` pass a held memory to their caller, and the hub's own `update`
/// does the same: outside `memory/` neither can be named, so a new tool cannot read or change a held memory past the owner's routes.
#[test]
fn the_hubs_store_and_its_update_are_private_to_the_memory_module() {
    let hub = strip_test(&mask(&std::fs::read_to_string(src_root().join("memory/mod.rs")).unwrap()));
    for name in ["store", "update"] {
        assert!(private_fn(&hub, name), "MemoryHub::{name} must stay private to memory/ (memory.md section 11.1)");
    }
    // The check itself: a public one is seen as public.
    assert!(!private_fn("    pub fn store(&self) -> &Arc<MemoryStore> {", "store"));
    assert!(!private_fn("    pub(crate) fn update(&self, name: &str) {", "update"));
    assert!(private_fn("    fn update(&self, name: &str) {", "update"));
}

/// Every public function of `memory/` that returns a `Memory` (one, a list, in a `Result` or a tuple), with how it keeps a held one
/// out: the marker its body must use. `store.rs`, `file.rs` and `tree.rs` are left out: the store is reached only through the hub's
/// private `store()` (checked above) and the other two are `pub(super)`.
const RETURNS_MEMORY: [(&str, &str, &str); 17] = [
    ("mod.rs", "all", "held()"),
    ("mod.rs", "get", "held()"),
    ("mod.rs", "owner_all", "store.load("),
    ("mod.rs", "owner_get", "store.get("),
    ("mod.rs", "search", "search_for("),
    ("mod.rs", "search_for", "self.all()"),
    // Writes the caller's new memory; the one it replaces is never held (`plan_new`), tested by `held_tests.rs`.
    ("mod.rs", "save", "store.save("),
    ("mod.rs", "forget", "forget_as(name, false)"),
    ("mod.rs", "owner_forget", "forget_as(name, true)"),
    ("rule.rs", "get_in_turn", "self.get("),
    ("rule.rs", "search_in_turn", "search_semantic_for("),
    ("rule.rs", "search_unruled", "self.all()"),
    ("semantic.rs", "topics", "self.all()"),
    ("semantic.rs", "search_semantic", "search_semantic_for("),
    ("semantic.rs", "search_semantic_for", "search_for("),
    // The owner's routes, walked as readers above: the new memory of the owner's POST, the PUT and the Forget.
    ("http.rs", "insert", "MemorySource::User"),
    ("http.rs", "edit", "owner_get("),
];
const RETURNS_MEMORY_OWNER: [(&str, &str, &str); 1] = [("http.rs", "mark_forgotten", "owner_forget(")];

/// `(file, name)` of the public methods (`&self`) of `code` whose return type names `Memory` as a word: what reads the store and hands
/// memories out. A free function only transforms the memories it is given, read through one of these. The owner's routes in `http.rs`
/// take the hub as an argument and are matched by `hub: &MemoryHub` as well.
fn memory_returning(file: &str, code: &str) -> Vec<(String, String)> {
    let head = regex::Regex::new(r"pub(\([a-z]+\))?\s+(async\s+)?fn\s+([a-z_0-9]+)").unwrap();
    let word = regex::Regex::new(r"\bMemory\b").unwrap();
    let mut out = Vec::new();
    for c in head.captures_iter(code) {
        let rest = &code[c.get(0).unwrap().end()..];
        let sig = &rest[..rest.find('{').unwrap_or(rest.len())];
        let method = sig.contains("&self") || sig.contains("hub: &MemoryHub");
        if method && sig.split_once("->").is_some_and(|(_, ret)| word.is_match(ret)) {
            out.push((file.to_string(), c[3].to_string()));
        }
    }
    out
}

#[test]
fn every_public_function_that_returns_a_memory_goes_through_the_choke_point() {
    let root = src_root().join("memory");
    let mut found = Vec::new();
    for e in std::fs::read_dir(&root).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.ends_with(".rs") || name.contains("tests") || ["store.rs", "file.rs", "tree.rs"].contains(&name.as_str()) {
            continue;
        }
        let code = strip_test(&mask(&std::fs::read_to_string(e.path()).unwrap()));
        found.extend(memory_returning(&name, &code));
    }
    found.sort();
    let mut listed: Vec<(String, String)> = RETURNS_MEMORY.iter().chain(RETURNS_MEMORY_OWNER.iter()).map(|(f, n, _)| (f.to_string(), n.to_string())).collect();
    listed.sort();
    assert_eq!(found, listed, "a public function of memory/ returns a Memory: it must read through `all`/`get` (memory.md section 11.1) and be listed in RETURNS_MEMORY with the marker that proves it");
    for (file, name, marker) in RETURNS_MEMORY.iter().chain(RETURNS_MEMORY_OWNER.iter()) {
        let code = strip_test(&mask(&std::fs::read_to_string(root.join(file)).unwrap()));
        let body = functions(&code).into_iter().find(|(n, _)| n == name).map(|(_, b)| b).unwrap_or_else(|| panic!("{file}: no fn {name}"));
        assert!(body.contains(marker), "{file} {name}: its body no longer uses `{marker}`, the way it keeps a held memory out");
    }
    // The check itself: a new one is seen, a function that returns something else is not.
    let seen = memory_returning("x.rs", "    pub fn leak(&self) -> Option<Memory> {\n    pub async fn many(&self) -> Vec<Memory> {\n    pub fn view(&self) -> MemoryView {\n");
    assert_eq!(seen, [("x.rs".to_string(), "leak".to_string()), ("x.rs".to_string(), "many".to_string())]);
}
