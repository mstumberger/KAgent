//! Checks of the Plasma widget's files without Plasma (docs/PLASMA-NATIVE.md "Stage 1b"; security work: the token). No Plasma session,
//! `qmllint` or `plasmoidviewer` is needed or used: the files are read as text. The braces, `openUrlExternally` and `token=` checks are in
//! `no_token_address.rs`; the orb's drawing rules are tested with node by `scripts/test-plasmoid.sh`.

use regex::Regex;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn widget() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plasmoid/org.kde.kagent.voice")
}

fn ui() -> PathBuf {
    widget().join("contents/ui")
}

/// `(file name, text)` of every file of the widget's ui folder with this extension, sorted by name.
fn files(ext: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = std::fs::read_dir(ui())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(ext))
        .map(|e| (e.file_name().to_string_lossy().to_string(), std::fs::read_to_string(e.path()).unwrap()))
        .collect();
    out.sort();
    out
}

fn names(re: &str, text: &str) -> BTreeSet<String> {
    Regex::new(re).unwrap().captures_iter(text).map(|c| c[1].to_string()).collect()
}

#[test]
fn every_config_entry_is_read_and_every_read_entry_exists() {
    let xml = std::fs::read_to_string(widget().join("contents/config/main.xml")).unwrap();
    let entries = names(r#"<entry\s+name="(\w+)""#, &xml);
    let mut used = BTreeSet::new();
    let mut on_page = BTreeSet::new();
    for (name, text) in files(".qml") {
        used.extend(names(r"Plasmoid\.configuration\.(\w+)", &text));
        if name == "configGeneral.qml" {
            on_page.extend(names(r"\bcfg_(\w+)\b", &text).into_iter().filter(|n| !n.ends_with("Default")));
        }
    }
    let read: BTreeSet<String> = used.union(&on_page).cloned().collect();
    assert!(!entries.is_empty(), "main.xml has entries");
    assert_eq!(entries.difference(&read).collect::<Vec<_>>(), Vec::<&String>::new(), "an entry of main.xml that no .qml reads (parsed but never read is a bug)");
    assert_eq!(read.difference(&entries).collect::<Vec<_>>(), Vec::<&String>::new(), "a setting a .qml reads that main.xml does not declare");
}

/// The lines of one `.qml` where the word `token` is still there after the comments, the string texts and the allowed forms are taken
/// out: the path (`tokenPath`, never the token), `loadToken`, and a test of the token against `""`. The `Authorization` line is checked apart.
fn token_offenders(text: &str) -> Vec<String> {
    let comment = Regex::new(r"(^|\s)//.*$").unwrap();
    let string = Regex::new(r#""(?:[^"\\]|\\.)*""#).unwrap();
    let allowed = Regex::new(r#"(?i)\w*loadToken\w*|\w*tokenPath\w*|\b(?:client|daemon|root|full\.client)?\.?token\s*(?:===|!==)\s*\x22\x22|\b(?:client|daemon)\.token\s*=\s*(?:t\b|\x22\x22)|property\s+(?:string|var)\s+token:\s*\x22\x22|property\s+string\s+token:\s*daemon\.token"#).unwrap();
    let mut out = vec![];
    for (i, line) in text.lines().enumerate() {
        // The one place the token goes out (checked apart: exactly one such line, in DaemonClient.qml).
        let l = line.replace("xhr.setRequestHeader(\"Authorization\", \"Bearer \" + token)", "");
        let l = comment.replace(&l, "").to_string();
        let l = string.replace_all(&l, "\"\"").to_string();
        let l = allowed.replace_all(&l, " ").to_string();
        if l.to_lowercase().contains("token") {
            out.push(format!("{}: {}", i + 1, line.trim()));
        }
    }
    out
}

#[test]
fn the_token_is_used_only_in_the_authorization_header() {
    let mut bearer = vec![];
    for (name, text) in files(".qml") {
        let bad = token_offenders(&text);
        assert!(bad.is_empty(), "{name}: the token is used somewhere other than a test against \"\" or the header: {bad:?}");
        for (i, line) in text.lines().enumerate() {
            if line.contains("Bearer") {
                bearer.push(format!("{name}:{}:{}", i + 1, line.trim()));
            }
        }
        for banned in ["console.", "print(", "Qt.openUrlExternally", "?token", "&token"] {
            assert!(!text.contains(banned), "{name}: {banned}");
        }
    }
    assert_eq!(bearer.len(), 1, "the token is sent in exactly one place: {bearer:?}");
    assert!(bearer[0].starts_with("DaemonClient.qml:") && bearer[0].contains("setRequestHeader(\"Authorization\", \"Bearer \" + token)"), "{bearer:?}");
}

#[test]
fn the_token_scan_finds_a_use_it_is_meant_to_find() {
    let bad = "Text { text: client.token }\nlabel.text = \"x\" + token\nconsole.log(token)\nconst u = base + \"?k=\" + token\n";
    assert_eq!(token_offenders(bad).len(), 4, "{:?}", token_offenders(bad));
    let ok = "if (token === \"\") return\nrunning: client.token !== \"\"\n// the token is never shown\ntext: i18n(\"No token found\")\nshell.connectSource(\"cat \" + expandPath(Plasmoid.configuration.tokenPath))\n";
    assert_eq!(token_offenders(ok), Vec::<String>::new());
}

#[test]
fn the_widget_reaches_only_loopback() {
    let any = Regex::new(r"(?i)\b(https?|wss?)://[^\s\x22']*").unwrap();
    let mut seen = 0;
    for (name, text) in files(".qml").into_iter().chain(files(".js")) {
        for m in any.find_iter(&text) {
            seen += 1;
            assert!(m.as_str().starts_with("http://127.0.0.1:"), "{name}: {} is not on loopback with a port", m.as_str());
        }
    }
    assert!(seen >= 1, "the daemon client's address is found");
}

const IMPORTS: [&str; 9] = [
    "QtQuick", "QtQuick.Layouts", "QtQuick.Controls", "org.kde.plasma.plasmoid", "org.kde.plasma.core", "org.kde.plasma.components",
    "org.kde.plasma.plasma5support", "org.kde.kirigami", "org.kde.kcmutils",
];
/// The aliases the widget gives those imports (`import ... as Alias`).
const ALIASES: [&str; 6] = ["PlasmaComponents", "PlasmaCore", "Kirigami", "P5Support", "KCM", "QQC2"];
/// Types of the imports above the widget may use without a prefix (its statement of what the files may use).
const TYPES: [&str; 10] = ["Item", "Rectangle", "Canvas", "Timer", "Connections", "Loader", "ColumnLayout", "RowLayout", "PlasmoidItem", "MouseArea"];

#[test]
fn every_qml_file_imports_only_known_modules() {
    let re = Regex::new(r#"(?m)^import\s+("[^"]+"|[\w.]+)(?:\s+[\d.]+)?(?:\s+as\s+(\w+))?\s*$"#).unwrap();
    let js: Vec<String> = files(".js").into_iter().map(|(n, _)| n).collect();
    for (name, text) in files(".qml") {
        let lines = text.lines().filter(|l| l.starts_with("import ")).count();
        let found: Vec<_> = re.captures_iter(&text).collect();
        assert_eq!(found.len(), lines, "{name}: an import line this check cannot read");
        for c in found {
            let m = &c[1];
            if let Some(file) = m.strip_prefix('"') {
                let file = file.trim_end_matches('"');
                assert!(js.iter().any(|j| j == file) && c.get(2).is_some(), "{name}: import {m} is not a .js file of the widget with an alias");
            } else {
                assert!(IMPORTS.contains(&m), "{name}: import {m} is not on the list of modules the widget may use");
                if let Some(a) = c.get(2) {
                    assert!(ALIASES.contains(&a.as_str()), "{name}: alias {} is not on the list", a.as_str());
                }
            }
        }
    }
}

#[test]
fn every_component_used_is_a_file_of_the_widget_or_an_import() {
    let own: Vec<String> = files(".qml").into_iter().map(|(n, _)| n.trim_end_matches(".qml").to_string()).collect();
    let re = Regex::new(r"(?m)^\s*([A-Z][A-Za-z0-9]*(?:\.[A-Z][A-Za-z0-9]*)*)\s*\{").unwrap();
    let mut count = 0;
    for (name, text) in files(".qml") {
        for c in re.captures_iter(&text) {
            count += 1;
            let t = &c[1];
            let ok = match t.split_once('.') {
                Some((alias, _)) => ALIASES.contains(&alias),
                None => own.iter().any(|o| o == t) || TYPES.contains(&t),
            };
            assert!(ok, "{name}: the type {t} is neither a file of the widget nor a type of a known import");
        }
    }
    assert!(count > 20, "the check sees the widget's types ({count})");
}

#[test]
fn the_js_files_are_pure() {
    let js = files(".js");
    assert!(!js.is_empty(), "the widget has its orb.js");
    let bad = Regex::new(r"\bQt\.|\bPlasmoid\b|XMLHttpRequest|\bimport\b|\bconsole\b").unwrap();
    for (name, text) in js {
        assert!(text.starts_with(".pragma library"), "{name}: starts with .pragma library");
        assert!(!bad.is_match(&text), "{name}: a library file holds no Qt global, no Plasmoid, no request and no import: {:?}", bad.find(&text).map(|m| m.as_str().to_string()));
    }
}
