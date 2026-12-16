//! The reader of GitHub Copilot CLI sessions (import.md section 1): `~/.copilot/session-state/<id>/events.jsonl` with `workspace.yaml` beside
//! it. The shapes are from the `import-sessions` skill's description, from documentation, not recorded. Pure over a reader; entries go to the
//! callback as they are read. The events that carry a tool's RESULT are not documented and are not read.

use std::io::{BufRead, Read};
use std::path::Path;

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::lines::{read_line, Line};
use super::model::{compact, Entry, Part, Role, Summary};

/// A line over this is dropped and counted (same as the other readers).
pub const MAX_LINE: usize = 8 * 1024 * 1024;
/// A session file over this is skipped, whole, with a reason.
pub const MAX_FILE: u64 = 1024 * 1024 * 1024;
const MAX_META: u64 = 64 * 1024;
const O_NOFOLLOW: i32 = 0o400000;
/// Linux's `O_NONBLOCK` (x86_64 and aarch64).
const O_NONBLOCK: i32 = 0o4000;
pub const R_TOO_BIG: &str = "file over 1 GiB";
pub const R_LINK: &str = "is a link";
pub const R_NOT_FILE: &str = "is not a regular file";

/// What `workspace.yaml` says: only these four keys, as lines of `key: value`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meta {
    pub name: Option<String>,
    pub cwd: Option<String>,
    pub created: Option<DateTime<Utc>>,
    pub updated: Option<DateTime<Utc>>,
}

fn time(v: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(v).ok().map(|t| t.with_timezone(&Utc))
}

/// The four keys of a `workspace.yaml`; a block scalar (`|` or `>`) gives its first line; nothing else is interpreted.
pub fn parse_meta(text: &str) -> Meta {
    let mut m = Meta::default();
    let mut block: Option<String> = None;
    for line in text.lines() {
        if line.starts_with([' ', '\t']) {
            if let Some(key) = block.take() {
                if !line.trim().is_empty() {
                    set(&mut m, &key, line.trim());
                } else {
                    block = Some(key);
                }
            }
            continue;
        }
        block = None;
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if v.starts_with(['|', '>']) {
            block = Some(k.to_string());
            continue;
        }
        let v = if v.len() > 1 && v.starts_with(['"', '\'']) && v.ends_with(v.chars().next().unwrap_or(' ')) { &v[1..v.len() - 1] } else { v };
        set(&mut m, k, v);
    }
    m
}

fn set(m: &mut Meta, key: &str, value: &str) {
    if value.is_empty() {
        return;
    }
    match key {
        "name" => m.name = Some(value.chars().take(200).collect()),
        "cwd" => m.cwd = Some(value.to_string()),
        "created_at" => m.created = time(value),
        "updated_at" => m.updated = time(value),
        _ => {}
    }
}

/// `workspace.yaml` of a session folder: a regular file, never a link, at most 64 KiB. A missing or odd one is an empty meta.
pub fn read_meta(dir: &Path) -> Meta {
    let path = dir.join("workspace.yaml");
    let Ok(meta) = std::fs::symlink_metadata(&path) else { return Meta::default() };
    if !meta.is_file() || meta.len() > MAX_META {
        return Meta::default();
    }
    open_nofollow(&path).ok().and_then(|f| {
        let mut text = String::new();
        f.take(MAX_META).read_to_string(&mut text).ok().map(|_| parse_meta(&text))
    }).unwrap_or_default()
}

/// Open a regular file as what it is: never through a link, and never waiting on a FIFO or a device (`O_NONBLOCK`; a regular file
/// reads as before). What the open handle is, is checked on the handle itself, so a swap after a check cannot slip in.
pub fn open_nofollow(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"));
    }
    Ok(file)
}

/// The file as a reader that ends after `cap` bytes: a file that grew after it was checked is still read only up to the limit.
pub fn open_bounded(path: &Path, cap: u64) -> std::io::Result<impl BufRead> {
    Ok(std::io::BufReader::with_capacity(256 * 1024, open_nofollow(path)?.take(cap)))
}

/// Why `events.jsonl` is not read at all, or `Ok(size)`.
pub fn check_file(path: &Path) -> Result<u64, &'static str> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| R_NOT_FILE)?;
    if meta.file_type().is_symlink() {
        return Err(R_LINK);
    }
    if !meta.is_file() {
        return Err(R_NOT_FILE);
    }
    if meta.len() > MAX_FILE {
        return Err(R_TOO_BIG);
    }
    Ok(meta.len())
}

fn time_of(record: &Value) -> Option<DateTime<Utc>> {
    record.get("timestamp").and_then(Value::as_str).and_then(time)
}

/// Read the events. `meta` gives the title and the folder.
pub fn parse_copilot<R: BufRead>(mut reader: R, meta: &Meta, sink: &mut dyn FnMut(Entry)) -> Summary {
    let mut summary = Summary { title: meta.name.clone().filter(|n| !n.trim().is_empty()), folder: meta.cwd.clone(), ..Default::default() };
    summary.touch(meta.created);
    summary.touch(meta.updated);
    loop {
        let line = match read_line(&mut reader, MAX_LINE) {
            Ok(Line::Text(t)) => t,
            Ok(Line::TooLong) => {
                summary.lines += 1;
                summary.bad_lines += 1;
                continue;
            }
            Ok(Line::Eof) => break,
            Err(_) => {
                summary.bad_lines += 1;
                break;
            }
        };
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        summary.lines += 1;
        let Ok(record) = serde_json::from_slice::<Value>(&line) else {
            summary.bad_lines += 1;
            continue;
        };
        let Some(kind) = record.get("type").and_then(Value::as_str) else {
            summary.bad_lines += 1;
            continue;
        };
        summary.recognized = true;
        let at = time_of(&record);
        match kind {
            "user.message" | "assistant.message" => {
                let Some(data) = record.get("data").filter(|d| d.is_object()) else {
                    summary.bad_lines += 1;
                    continue;
                };
                summary.touch(at);
                let role = if kind == "user.message" { Role::User } else { Role::Assistant };
                let mut emit = |role: Role, part: Part| {
                    summary.entries += 1;
                    sink(Entry { role, part, at });
                };
                if let Some(text) = data.get("content").and_then(Value::as_str).filter(|t| !t.trim().is_empty()) {
                    emit(role, Part::Text(text.to_string()));
                }
                if role == Role::Assistant {
                    for request in data.get("toolRequests").and_then(Value::as_array).into_iter().flatten() {
                        let name = request.get("name").and_then(Value::as_str).unwrap_or("?").to_string();
                        emit(Role::Assistant, Part::ToolCall { name, input: compact(request.get("arguments").unwrap_or(&Value::Null)) });
                    }
                }
            }
            _ => {}
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From documentation, not recorded: the shape the `import-sessions` skill describes.
    pub const EVENTS: &str = r#"{"type":"session.start","data":{"x":1},"timestamp":"2026-11-20T10:00:00Z"}
{"type":"user.message","data":{"content":"Why is the test red?"},"timestamp":"2026-11-20T10:00:05Z"}
{"type":"assistant.message","data":{"content":"Let me run it.","toolRequests":[{"name":"bash","arguments":{"command":"cargo test"}}]},"timestamp":"2026-11-20T10:00:09Z"}
{"type":"tool.execution_complete","data":{"result":"not read"},"timestamp":"2026-11-20T10:00:12Z"}
not json
{"type":"assistant.message","data":{"content":"The mock is stale."},"timestamp":"2026-11-20T10:01:00Z"}
{"type":"assistant.message","timestamp":"2026-11-20T10:01:01Z"}
{"type":"user.message","data":{"content":"Fix it"},"timestamp":"2026-11-20T10:02:00Z"}
{"type":"user.message","data":{"content":"cut off"#;

    const YAML: &str = "id: abc\ncwd: \"/home/me/code/app\"\nname: |-\n  Fix the red test\n  more\ncreated_at: 2026-11-20T10:00:00Z\nupdated_at: 2026-11-20T10:02:00Z\nclient_name: cli\n";

    #[test]
    fn the_four_keys_of_workspace_yaml_are_read_and_nothing_else() {
        let m = parse_meta(YAML);
        assert_eq!((m.name.as_deref(), m.cwd.as_deref()), (Some("Fix the red test"), Some("/home/me/code/app")));
        assert_eq!(m.created.unwrap().to_rfc3339(), "2026-11-20T10:00:00+00:00");
        assert_eq!(parse_meta("garbage\n::\n"), Meta::default());
    }

    fn read(text: &str) -> (Vec<Entry>, Summary) {
        let mut entries = Vec::new();
        let s = parse_copilot(text.as_bytes(), &parse_meta(YAML), &mut |e| entries.push(e));
        (entries, s)
    }

    #[test]
    fn user_and_assistant_messages_and_tool_requests_are_read_the_rest_is_ignored() {
        let (entries, s) = read(EVENTS);
        let parts: Vec<(Role, &Part)> = entries.iter().map(|e| (e.role, &e.part)).collect();
        assert_eq!(parts[0], (Role::User, &Part::Text("Why is the test red?".into())));
        assert_eq!(parts[1], (Role::Assistant, &Part::Text("Let me run it.".into())));
        assert_eq!(parts[2], (Role::Assistant, &Part::ToolCall { name: "bash".into(), input: r#"{"command":"cargo test"}"#.into() }));
        assert_eq!(parts[3], (Role::Assistant, &Part::Text("The mock is stale.".into())));
        assert_eq!(parts[4], (Role::User, &Part::Text("Fix it".into())));
        assert_eq!(entries.len(), 5, "the result event is not read");
        assert_eq!(s.bad_lines, 3, "not JSON, a message without data, the truncated line");
        assert!(s.recognized && s.title.as_deref() == Some("Fix the red test") && s.folder.as_deref() == Some("/home/me/code/app"));
        assert_eq!(s.updated.unwrap().to_rfc3339(), "2026-11-20T10:02:00+00:00");
    }

    #[test]
    fn a_file_is_read_only_up_to_the_cap_even_if_it_grew() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        std::fs::write(&path, EVENTS).unwrap();
        let first = EVENTS.lines().take(2).map(|l| l.len() + 1).sum::<usize>() as u64;
        let mut n = 0;
        let s = parse_copilot(open_bounded(&path, first).unwrap(), &Meta::default(), &mut |_| n += 1);
        assert_eq!((n, s.lines), (1, 2), "the rest of the file is not read");
        let mut all = 0;
        parse_copilot(open_bounded(&path, MAX_FILE).unwrap(), &Meta::default(), &mut |_| all += 1);
        assert!(all > n);
    }

    #[test]
    fn a_file_of_nothing_known_is_not_a_session_and_a_huge_line_is_one_bad_line() {
        let (e, s) = read("hello\n[1]\n{\"a\":1}\n");
        assert_eq!((e.len(), s.lines, s.bad_lines, s.recognized), (0, 3, 3, false));
        let huge = format!("{}\n{}\n", "x".repeat(MAX_LINE + 5), r#"{"type":"user.message","data":{"content":"after"}}"#);
        let (e, s) = read(&huge);
        assert_eq!((e.len(), s.bad_lines), (1, 1));
    }
}
