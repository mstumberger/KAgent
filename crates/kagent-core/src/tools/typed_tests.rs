use super::*;

fn blank() -> crate::tool::CallAssessment {
    let c = crate::tool::ToolContract::read_only("t", "t", serde_json::json!({}));
    crate::tool::CallAssessment::from_contract(&c, "t".into(), "t".into())
}

// The buffer is one for the process and an unresolved Enter clears all of it: the tests here run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn pieces_typed_without_enter_are_checked_together_when_enter_is_sent() {
    let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    resolve("typed-test-1", "tab-1");
    let t = &key("terminal", "typed-test-1");
    assert_eq!(t, "id:tab-1");
    sent(t, "apt ins", false);
    sent(t, "tall carla", false);
    assert!(runs(t, "", true).lines().any(|l| l == "apt install carla"), "{}", runs(t, "", true));
    assert_eq!(runs(t, " -y", false), " -y", "without Enter only the text itself");
    let mut a = blank();
    check(&mut a, t, "", true);
    assert!(a.full_asks && a.ask_reason.as_deref().unwrap_or("").contains("carla"), "{a:?}");
    sent(t, "", true);
    assert_eq!(waiting(t), "", "Enter clears it");
    sent(t, "apt install x", false);
    sent(t, "\u{3}", false);
    assert_eq!(waiting(t), "", "ctrl+c clears the line");
    sent(t, "echo a\napt inst", false);
    assert_eq!(waiting(t), "apt inst", "what a newline ran is gone");
    sent(t, &"x".repeat(MAX_CHARS + 10), false);
    assert_eq!(waiting(t).chars().count(), MAX_CHARS, "bounded");
    sent(t, "", true);
}

/// Security review 3 (S3): kept across turns, one buffer per tab whatever words name it, `input` joined with it, the destructive check
/// on the joined text.
#[test]
fn pieces_are_kept_until_enter_and_joined_across_names_and_tools() {
    let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    resolve("typed-test-4 claude", "tab-4");
    resolve("konsole tab 4", "tab-4");
    let (a_name, b_name) = (key("terminal", "typed-test-4 claude"), key("terminal", "konsole tab 4"));
    assert_eq!(a_name, b_name, "two names of one tab are one buffer");
    sent(&a_name, "rm -rf ~/", false);
    // A turn ends and another begins: nothing forgets the text.
    let mut d = blank();
    check(&mut d, &b_name, "Documents", true);
    assert!(d.destructive, "the joined text is destructive: {d:?}");
    sent(&b_name, "", true);
    // A window of `input` is never resolved: its Enter joins what waits on a tab too.
    resolve("typed-test-5", "tab-5");
    let tab = key("terminal", "typed-test-5");
    sent(&tab, "flatpak install flathub org.x", false);
    let mut e = blank();
    check_input(&mut e, &serde_json::json!({"action": "key", "window": "typed-test-5-window", "keys": "Return"}));
    assert!(e.full_asks, "an unresolved Enter joins everything: {e:?}");
    sent(&tab, "", true);
}

#[test]
fn the_input_tools_typing_and_its_enter_key_are_checked() {
    let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let typed = serde_json::json!({"action": "type", "window": "typed-test-2", "text": "pip install --user x"});
    let mut a = blank();
    check_input(&mut a, &typed);
    assert!(a.full_asks, "{a:?}");
    let piece = serde_json::json!({"action": "type", "window": "typed-test-3", "text": "flatpak install flathub org.x"});
    input_sent(&serde_json::json!({"action": "type", "window": "typed-test-3", "text": "cd /tmp"}));
    input_sent(&serde_json::json!({"action": "key", "window": "typed-test-3", "keys": "ctrl+u"}));
    let mut b = blank();
    check_input(&mut b, &piece);
    assert!(b.full_asks, "typing it is checked: {b:?}");
    input_sent(&serde_json::json!({"action": "type", "window": "typed-test-3", "text": "snap install y"}));
    let mut c = blank();
    check_input(&mut c, &serde_json::json!({"action": "key", "window": "typed-test-3", "keys": "Return"}));
    assert!(c.full_asks, "Enter runs what waits: {c:?}");
    input_sent(&serde_json::json!({"action": "key", "window": "typed-test-3", "keys": "Return"}));
}

/// Security review 3 (S7 iv): a line typed into a terminal that writes into the conversations folder asks like the shell's.
#[test]
fn typing_a_write_into_kagents_own_folders_asks() {
    let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_, data) = crate::agent::hooks::protect::dirs();
    let line = format!("cp /tmp/forged.jsonl {}/sessions/x.jsonl", data.display());
    let mut a = blank();
    check(&mut a, "?terminal:typed-test-6", &line, true);
    assert!(a.destructive, "{a:?}");
    sent("?terminal:typed-test-6", "", true);
}

