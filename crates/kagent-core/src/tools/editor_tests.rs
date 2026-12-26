//! Unit tests of the editor tool (moved from editor.rs).

use super::*;

#[test]
fn argv_per_editor() {
    let p = Path::new("/h/ReelGen");
    let f = Path::new("/h/ReelGen/src/live.ts");
    assert_eq!(editor_argv("vscode", "code", Some(p), Some(f), 42, 0), vec!["code", "/h/ReelGen", "-g", "/h/ReelGen/src/live.ts:42:1"]);
    assert_eq!(editor_argv("kate", "kate", Some(p), Some(f), 42, 5), vec!["kate", "-l", "42", "-c", "4", "/h/ReelGen/src/live.ts"]);
    assert_eq!(editor_argv("idea", "/x/idea.sh", Some(p), Some(f), 7, 0), vec!["/x/idea.sh", "/h/ReelGen", "--line", "7", "/h/ReelGen/src/live.ts"]);
    assert_eq!(editor_argv("zed", "zed", None, Some(f), 3, 2), vec!["zed", "/h/ReelGen/src/live.ts:3:2"]);
    assert_eq!(editor_argv("vscode", "code", Some(p), None, 0, 0), vec!["code", "/h/ReelGen"]);
    assert_eq!(editor_id("VS Code"), Some("vscode"));
    assert_eq!(editor_argv("gnome-text-editor", "gnome-text-editor", Some(p), Some(f), 9, 0), vec!["gnome-text-editor", "+9", "/h/ReelGen/src/live.ts"]);
    assert_eq!(editor_id("Text Editor"), Some("gnome-text-editor"));
    assert_eq!(editor_id("IntelliJ"), Some("idea"));
}

#[test]
fn find_and_search_in_project() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    std::fs::create_dir_all(r.join("src/voice")).unwrap();
    std::fs::create_dir_all(r.join("node_modules/x")).unwrap();
    std::fs::write(r.join("src/voice/live_client.ts"), "import x\nconst ws = new WebSocket(url)\nws.onclose = reconnect\n").unwrap();
    std::fs::write(r.join("node_modules/x/live_client.ts"), "new WebSocket(a)\n").unwrap();
    std::fs::write(r.join("README.md"), "hello\nWe use new WebSocket here\n").unwrap();
    assert_eq!(find_file(r, "live_client.ts"), vec![r.join("src/voice/live_client.ts")]);
    assert_eq!(find_file(r, "voice/live_client.ts"), vec![r.join("src/voice/live_client.ts")]);
    assert_eq!(find_file(r, "live client"), vec![r.join("src/voice/live_client.ts")]);
    let hits = search(&walk(r, 100), r"new websocket", 10).unwrap();
    assert_eq!(hits.len(), 2, "node_modules skipped");
    assert_eq!((hits[0].0.clone(), hits[0].1), (r.join("src/voice/live_client.ts"), 2), "code ranks before docs");
    assert!(snippet(&hits[0].0, 2).contains("    2> const ws"));
}
