//! Who may open the microphone (voice-audio.md section 4, rule 1): the walk over the daemon's sources, and the settings that decide where the
//! audio is. The token of the owner's gesture and the program types are named by pieces here, so this file is walked like any other.

use std::path::{Path, PathBuf};

/// The token type, the program types: never written whole in this file.
const TOKEN: &str = concat!("Owner", "Start");
/// The start of a tests module, never written whole in this file (this file is walked like any other).
const MT: &str = concat!("mod ", "tests {");
const PROGRAM_TYPES: [&str; 2] = [concat!("Pw", "Io"), concat!("Pw", "Source")];

/// Outside `audio/`: the files that make the token, and the number of lines in each that name it. EXACT.
/// (The tray's Listen lives in `audio/tray.rs`, so `tray.rs` itself names it no more.)
const OUTSIDE: [(&str, usize); 1] = [("listen_start/start.rs", 1)];
/// Inside `audio/`: the session module (its definition and `start`), the API route and the tray's Listen; no other file of `audio/` names the token.
const INSIDE: [(&str, usize); 3] = [("audio/session.rs", 5), ("audio/http.rs", 3), ("audio/tray.rs", 2)];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// `text` without its `#[cfg(test)]` tests-module blocks (brace matched), and how many tests-module blocks there are WITHOUT the
/// attribute on the line before: those are compiled into release, so they are kept (and counted) and the walk fails on them.
fn without_test_modules(text: &str) -> (String, usize) {
    let mut out = String::new();
    let mut bare = 0;
    let mut rest = text;
    while let Some(i) = rest.find(MT) {
        // A module stands at the start of its line (after a visibility); the text of a string or a comment that holds the words is no module.
        let line = &rest[rest[..i].rfind('\n').map_or(0, |n| n + 1)..i];
        if !matches!(line.trim(), "" | "pub" | "pub(crate)") {
            out.push_str(&rest[..i + MT.len()]);
            rest = &rest[i + MT.len()..];
            continue;
        }
        // The attribute stands on the line before; a visibility (`pub(crate) mod tests`) may stand between.
        let before = rest[..i].trim_end();
        let before = before.strip_suffix("pub(crate)").or_else(|| before.strip_suffix("pub")).unwrap_or(before).trim_end();
        // The attribute is the whole last line: a comment that holds it does not count.
        let carries = before.lines().next_back().is_some_and(|l| l.trim() == "#[cfg(test)]");
        if !carries {
            bare += 1;
            out.push_str(&rest[..i + MT.len()]);
            rest = &rest[i + MT.len()..];
            continue;
        }
        out.push_str(&rest[..i]);
        let mut depth = 0usize;
        let mut end = rest.len();
        for (k, c) in rest[i..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i + k + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    (out, bare)
}

/// Whether `line` holds `word` as an identifier (an alias, a helper's return type and a `use` are all lines that name it).
fn names(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(i, _)| {
        let before = line[..i].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let after = line[i + word.len()..].chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        before && after
    })
}

/// How many lines of the file name `word`, outside its `mod tests` blocks, comments included.
fn count(text: &str, word: &str) -> usize {
    without_test_modules(text).0.lines().filter(|l| names(l, word)).count()
}

#[test]
fn only_the_owners_gestures_name_the_token_and_nothing_outside_audio_names_the_program_types() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    walk(&src, &mut files);
    let mut found: Vec<(String, usize)> = Vec::new();
    for f in files {
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(&f).unwrap();
        assert_eq!(without_test_modules(&text).1, 0, "{rel} has a tests module without `#[cfg(test)]` before it: it is compiled into release (rule 9)");
        if !rel.starts_with("audio/") {
            for t in PROGRAM_TYPES {
                assert_eq!(count(&text, t), 0, "{rel} names {t}: only `audio/` may (rule 1)");
            }
        }
        let n = count(&text, TOKEN);
        if n > 0 {
            found.push((rel, n));
        }
    }
    found.sort();
    let mut want: Vec<(String, usize)> = OUTSIDE.iter().chain(INSIDE.iter()).map(|(f, n)| (f.to_string(), *n)).collect();
    want.sort();
    assert_eq!(found, want, "the files that name the owner's token, with the number of lines (voice-audio.md section 4, rule 1)");
    let session = std::fs::read_to_string(src.join("audio/session.rs")).unwrap();
    assert!(session.contains(&format!("pub struct {TOKEN}(());")) && session.contains("pub(crate) fn new() -> Self"), "a private field, one constructor");
}

/// The test of the test: what a bypass would look like is caught.
#[test]
fn the_walk_catches_an_alias_a_helper_and_a_use_after_a_cfg_test_line() {
    let t = TOKEN;
    let aliased = format!("use crate::audio::session::{t} as Go;\nfn f() {{ let _ = Go::new(); }}\n");
    assert_eq!(count(&aliased, t), 1, "the alias line names it");
    let helper = format!("fn make() -> {t} {{ todo!() }}\n");
    assert_eq!(count(&helper, t), 1);
    let after_cfg = format!("#[cfg(test)]\nfn only_in_tests() {{}}\nfn sneaky() {{ let _ = {t}::new(); }}\n");
    assert_eq!(count(&after_cfg, t), 1, "code after a cfg(test) line is still code");
    let in_tests_mod = format!("fn real() {{}}\n#[cfg(test)]\n{MT}\n    fn t() {{ let _ = {t}::new(); }}\n}}\nfn sneaky() {{ let _ = {t}::new(); }}\n");
    assert_eq!(count(&in_tests_mod, t), 1, "a tests module is stripped, what follows it is not");
    // S6 of the second review: a `mod tests` with no attribute is compiled into release: counted, and flagged.
    let bare = format!("fn real() {{}}\n{MT}\n    pub fn go() {{ let _ = {t}::new(); }}\n}}\n");
    assert_eq!(count(&bare, t), 1, "a bare tests module hides nothing");
    assert_eq!(without_test_modules(&bare).1, 1, "and it is flagged");
    assert_eq!(without_test_modules(&in_tests_mod).1, 0, "a real tests module is not");
    let in_string = format!("let s = \"fn x() {{}}\\n{MT}\\n}}\";\n");
    assert_eq!(without_test_modules(&in_string).1, 0, "the words inside a string are no module");
    let commented = format!("// #[cfg(test)]\n{MT}\n    fn t() {{ let _ = {t}::new(); }}\n}}\n");
    assert_eq!((count(&commented, t), without_test_modules(&commented).1), (1, 1), "a comment is no attribute");
    let visible = format!("#[cfg(test)]\npub(crate) {MT}\n    fn t() {{ let _ = {t}::new(); }}\n}}\n");
    assert_eq!((count(&visible, t), without_test_modules(&visible).1), (0, 0), "a visibility does not hide the attribute");
    assert_eq!(count(&format!("// the {t} word in a comment\n"), t), 1, "comments count too");
    assert_eq!(count(&format!("fn f() {{ NotA{t}Really(); }}\n"), t), 0, "a longer identifier is another word");
    let program = PROGRAM_TYPES[0];
    assert_eq!(count(&format!("use crate::audio::pw::{program};\n"), program), 1);
}

#[test]
fn the_audio_settings_are_protected_keys_a_model_cannot_set() {
    for key in ["voice.audio", "voice.micDevice", "voice.speakerDevice", "voice.echoCancel"] {
        assert!(crate::settings_tool::keys::is_protected(key), "{key}");
    }
}

#[test]
fn the_audio_settings_have_their_defaults_and_their_checks() {
    use crate::sections::{VoiceAudio, VoiceSection};
    let mut s = crate::settings::Settings::defaults();
    let d = s.voice_config();
    assert_eq!((d.audio, d.mic_device.as_str(), d.speaker_device.as_str(), d.echo_cancel), (VoiceAudio::Page, "", "", true), "the window until the owner has checked real hardware");
    s.patch(json!({"voice": {"audio": "daemon", "micDevice": "alsa_input.pci-0000_00_1f.3.analog-stereo", "echoCancel": false}})).unwrap();
    let v: VoiceSection = s.voice_config();
    assert_eq!((v.audio, v.echo_cancel), (VoiceAudio::Daemon, false));
    assert!(s.patch(json!({"voice": {"micDevice": "-o bad"}})).is_err(), "a name that is an option of the program");
    assert!(s.patch(json!({"voice": {"speakerDevice": "a b"}})).is_err());
    assert!(s.patch(json!({"voice": {"audio": "cloud"}})).is_err());
    assert_eq!(s.voice_config().mic_device, "alsa_input.pci-0000_00_1f.3.analog-stereo", "a rejected patch leaves the value");
}

use serde_json::json;
