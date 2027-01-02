//! The table of stores against what the code names (backup.md section 11).

use super::*;

fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Every first name after `<config>/`, `<data>/` in the texts of the code, and of its own joins, has a class.
#[test]
fn every_name_the_code_uses_has_a_class() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut all = Vec::new();
    files(&root.join("crates"), &mut all);
    let written = regex::Regex::new(r"<(config|data)>/([A-Za-z0-9_.*-]+)").unwrap();
    let joined = regex::Regex::new(r#"(?:^|[^a-z_])(config|data)(?:_dir)?(?:\(\))?\.join\("([^"/]+)"#).unwrap();
    let mut missing = std::collections::BTreeSet::new();
    let mut seen = 0;
    for p in all.iter().filter(|p| !p.to_string_lossy().contains("/src/backup/")) {
        let text = std::fs::read_to_string(p).unwrap();
        for c in written.captures_iter(&text).chain(joined.captures_iter(&text)) {
            let name = c[2].trim_end_matches('.');
            seen += 1;
            let path = format!("{}/{name}", &c[1]);
            // A name can be a folder on the way to deeper entries, or a file whose ending says it all.
            if class(&path, None).is_none() && class(&path, Some(1)).is_none() && !EXAMPLES.contains(&path.as_str()) {
                missing.insert(format!("{path} in {}", p.strip_prefix(&root).unwrap().display()));
            }
        }
    }
    assert!(seen > 200, "the search found {seen} names only");
    assert!(missing.is_empty(), "give these a class in stores.rs and docs/specs/backup.md section 3:\n{missing:#?}");
}

/// What is no entry of the two folders: names made up in a test, the start of a longer name (`voice-<provider>.secret`, `mail-watch-<id>.secret`), folders inside
/// `<data>/triggers` whose code calls that one `data`, `strata`, which lies beside `<data>`, and the folder of a made-up tool in a test of the
/// security checks (`jwt.key`, `traffic`, `transcripts`); `config/` is what is left of a join with `..`.
const EXAMPLES: &[&str] = &[
    "config/", "config/CLAUDE.md", "config/bundled", "config/gatew*", "config/mail-watch-", "config/no-such-token", "config/systemd", "config/voice-", "data/,", "data/\\n", "data/audit", "data/decisions", "data/elsewhere",
    "data/installed.json", "data/jwt.key", "data/no-claude", "data/no-codex", "data/receipts", "data/runtime", "data/shots", "data/state", "data/strata", "data/traffic", "data/transcripts", "data/whisper", "data/work",
];

#[test]
fn each_class_by_its_name_its_folder_and_its_size() {
    for (path, size, want) in [
        ("config/token", Some(9), Some(Key)),
        ("config/anything-new.secret", Some(9), Some(Key)),
        ("config/gateway/tls.crt", Some(9), Some(Key)),
        ("config/settings.json", Some(9), Some(Keep)),
        // A key record that could not be read is moved aside under this name: still a key.
        ("config/remote-devices.damaged", Some(9), Some(Key)),
        ("config/gateway-key.damaged", Some(9), Some(Key)),
        ("config/capture-keys.damaged", Some(9), Some(Key)),
        ("config/agent-tokens.damaged", Some(9), Some(Key)),
        ("config/settings.damaged", Some(9), None),
        // The other names a store gives a record it set aside: a record of keys stays one, any other stays unknown and is named.
        ("config/gateway-key.json.bad", Some(9), Some(Key)),
        ("config/gateway-key.json.bad.2", Some(9), Some(Key)),
        ("config/agent-tokens.json.damaged", Some(9), Some(Key)),
        ("config/capture-keys.json.damaged-20261103T080000.000000Z", Some(9), Some(Key)),
        ("config/settings.json.bad", Some(9), None),
        ("config/gateway-key.json.bad.x", Some(9), None),
        ("config/gateway-key.json.other", Some(9), None),
        ("config/settings.json.tmp", Some(9), Some(Drop)),
        ("config/memory.bak-20260101", None, Some(Keep)),
        ("data/audit.20260101T000000Z.jsonl", Some(9), Some(Keep)),
        ("data/tracker.sqlite", Some(9), Some(Db)),
        ("data/tracker.sqlite-wal", Some(9), Some(Drop)),
        ("data/training", None, Some(Keep)),
        ("data/training/runs/a.json", Some(9), Some(Keep)),
        ("data/training/env/bin/python", Some(9), Some(Drop)),
        ("data/training/a/model.safetensors", Some(60 << 20), Some(Fetch)),
        ("data/training/a/small.bin", Some(9), Some(Keep)),
        ("data/models", None, Some(Keep)),
        ("data/models/router.key", Some(9), Some(Key)),
        ("data/models/root.json", Some(9), Some(Keep)),
        ("data/models/router.json", Some(9), Some(Drop)),
        ("data/migrations/m1", None, Some(Keep)),
        ("data/migrations/m1/backup/token", Some(9), Some(Key)),
        ("data/llama", None, Some(Fetch)),
        ("data/seccheck", None, Some(Keep)),
        ("data/seccheck/seccheck.sqlite", Some(9), Some(Db)),
        ("data/seccheck/seccheck.sqlite-wal", Some(9), Some(Drop)),
        ("data/seccheck/evidence/ab/abcd", Some(9), Some(Keep)),
        ("data/never-heard-of", None, None),
        ("data/sessionsx", None, None),
    ] {
        assert_eq!(class(path, size), want, "{path}");
    }
}
