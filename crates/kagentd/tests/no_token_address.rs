//! The API token is in no address (token-guard.md section 4.1, shell.md sections 10.4 and 10.14): nothing in the repository opens an
//! address with `#token=`, and the Plasma widget's Open asks the daemon to show its window. Tests, specs and docs may quote the old
//! address (to refuse it); a comment may name it; code may not make one. The same for the sockets (token-guard.md section 4.2): no
//! code opens `/ws` or `/live` with `token=` in the address; they open with a one-time ticket.
//!
//! This file uses the standard library only: `scripts/gate.sh` compiles it alone with `rustc` when a change touches `web/src` and no other
//! file that Rust reads (docs/specs/factory.md section 11.2.1).

use std::path::{Path, PathBuf};

const NEEDLE: &str = "#token=";
const SKIP_DIRS: [&str; 9] = ["target", "node_modules", ".git", "dist", "docs", "plans", "tests", "fixtures", "gen"];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if !SKIP_DIRS.contains(&name.as_str()) {
                walk(&p, out);
            }
        } else if !(name.starts_with("test-") || name.starts_with("test_") || name.starts_with("tests") || name.ends_with("_tests.rs") || name.ends_with(".md") || name.ends_with(".png") || name.ends_with(".pptx") || name == "Cargo.lock") {
            out.push(p);
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// `(file, line)` of every use of the old address that is neither a comment nor inside a test module.
fn offenders(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    for d in ["crates", "web/src", "scripts", "plasmoid", "extension", "integrations", "window/src", "skills", "workflows", "config"] {
        walk(&root.join(d), &mut files);
    }
    for f in ["README.md", "AGENTS.md"] {
        // The docs may name it; they are not scanned. (Listed so a new top-level script is noticed here.)
        let _ = f;
    }
    let mut bad = Vec::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        if !text.contains(NEEDLE) {
            continue;
        }
        let mut in_tests = false;
        for (i, line) in text.lines().enumerate() {
            if line.contains("#[cfg(test)]") {
                in_tests = true;
            }
            let t = line.trim_start();
            let comment = t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") || t.starts_with('#');
            // `${LINE#token=}` is a shell expansion, not an address: an address has a scheme, a browser flag or an opener.
            let address = ["://", "--app", "open"].iter().any(|w| line.contains(w));
            if line.contains(NEEDLE) && address && !in_tests && !comment {
                bad.push(format!("{}:{}", f.strip_prefix(root).unwrap().display(), i + 1));
            }
        }
    }
    bad
}

/// The one file outside tests that opens a socket the old way on purpose: the test library that proves an old page is told to reload.
const OLD_PAGE_PROBES: [&str; 1] = ["scripts/socket_ticket_lib.py"];

/// Whether a line makes the address of a socket with the token in it.
fn socket_with_token(line: &str) -> bool {
    let socket = ["/ws?", "/live?", "ws://", "wss://", "new WebSocket", "websockets.connect"].iter().any(|w| line.contains(w));
    let token = ["token=", "{ token }", "({ token", "\"token\":"].iter().any(|w| line.contains(w));
    socket && token
}

/// `(file, line)` of every socket address with the token, outside comments, test files and test modules.
fn socket_offenders(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    for d in ["crates", "web/src", "scripts", "plasmoid", "extension", "integrations", "window/src"] {
        walk(&root.join(d), &mut files);
    }
    let mut bad = Vec::new();
    for f in files {
        let rel = f.strip_prefix(root).unwrap().display().to_string();
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        if OLD_PAGE_PROBES.contains(&rel.as_str()) {
            continue;
        }
        // A file that opens a socket and puts the token in query parameters (the old voice client) is caught at the parameters.
        let opens = text.contains("new WebSocket") || text.contains("websockets.connect");
        let mut in_tests = false;
        for (i, line) in text.lines().enumerate() {
            if line.contains("#[cfg(test)]") {
                in_tests = true;
            }
            let t = line.trim_start();
            let comment = t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") || t.starts_with('#');
            let params = opens && line.contains("URLSearchParams({ token");
            if (socket_with_token(line) || params) && !in_tests && !comment {
                bad.push(format!("{rel}:{}", i + 1));
            }
        }
    }
    bad.sort();
    bad
}

/// A folder of one test under the temporary folder, removed with it.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kagent-token-scan-{}-{name}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn no_socket_is_opened_with_the_token_in_its_address() {
    let bad = socket_offenders(&root());
    assert!(bad.is_empty(), "a socket is opened with the token in its address here: {bad:?}");
}

#[test]
fn the_socket_scan_finds_the_old_openings() {
    let d = Temp::new("sockets");
    std::fs::create_dir_all(d.path().join("web/src")).unwrap();
    std::fs::write(
        d.path().join("web/src/old.ts"),
        "// the old /ws?token= address\nreturn `${proto}://${location.host}/ws?token=${token}`;\nconst q = new URLSearchParams({ token });\nconst ws = new WebSocket(`${proto}://${location.host}/live?${q}`);\nnew WebSocket(await api.socketUrl(\"events\"));\n",
    )
    .unwrap();
    std::fs::create_dir_all(d.path().join("scripts")).unwrap();
    std::fs::write(d.path().join("scripts/live.py"), "url = f\"ws://127.0.0.1:{P}/live?token={T}&session={s}\"\n").unwrap();
    assert_eq!(socket_offenders(d.path()), ["scripts/live.py:1", "web/src/old.ts:2", "web/src/old.ts:3"], "the comment and the ticket are allowed");
}

#[test]
fn nothing_outside_tests_and_specs_opens_an_address_with_the_token() {
    let bad = offenders(&root());
    assert!(bad.is_empty(), "an address with {NEEDLE} is made or opened here: {bad:?}");
}

#[test]
fn the_scan_finds_a_use_it_is_meant_to_find() {
    let d = Temp::new("addresses");
    std::fs::create_dir_all(d.path().join("scripts")).unwrap();
    std::fs::write(d.path().join("scripts/open.sh"), "# the old line had #token=x\nxdg-open \"http://127.0.0.1:1/#token=$T\"\n").unwrap();
    std::fs::write(d.path().join("scripts/test-open.sh"), "xdg-open \"http://127.0.0.1:1/#token=$T\"\n").unwrap();
    assert_eq!(offenders(d.path()), ["scripts/open.sh:2"], "the comment and the test file are allowed, the opening is not");
}

#[test]
fn the_plasma_widgets_open_asks_the_daemon_to_show_its_window() {
    let ui = root().join("plasmoid/org.kde.kagent.voice/contents/ui");
    let client = std::fs::read_to_string(ui.join("DaemonClient.qml")).unwrap();
    let open = client.split("function openUi()").nth(1).expect("openUi").lines().next().unwrap();
    assert!(open.contains("command(\"/api/ui/window\"") && open.contains("\"mode\": \"full\""), "{open}");
    let main = std::fs::read_to_string(ui.join("main.qml")).unwrap();
    assert!(main.contains("function openUi() { daemon.openUi() }"), "the widget's Open goes through the daemon client");
    // No file of the widget opens an address or puts the token in one; the braces and parentheses of each file balance
    // (no Plasma session here to load them).
    for e in std::fs::read_dir(&ui).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.ends_with(".qml") {
            continue;
        }
        let qml = std::fs::read_to_string(e.path()).unwrap();
        assert!(!qml.contains("openUrlExternally") && !qml.contains("token="), "{name}: no address is opened and no token is put in one");
        let count = |c: char| qml.chars().filter(|x| *x == c).count();
        assert_eq!((count('{'), count('(')), (count('}'), count(')')), "{name}");
    }
}
