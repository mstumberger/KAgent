//! Hash-chained audit log (config.md section 6): every tool call, approval and
//! change leaves a record; each line hashes the previous one.

pub mod remote;

use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditKind {
    ToolCall,
    /// A tool call that is not read-only is about to run (config.md section 6). Its `ToolCall` record follows when it ended.
    ToolStart,
    Approval,
    Change,
    Undo,
    Alert,
    Containment,
    Start,
    Stop,
    /// A hook command ran (hooks.md section 2).
    Hook,
    /// Telegram: a stranger refused, a pairing, an unpairing (bots.md section 10). Never a message's text.
    Telegram,
    /// A request of an outside agent to `/api/agent/*`, with the token's name (agent-integration.md section 4).
    Agent,
    /// A write to the owner's Jira worklogs by his click on the Time view (time-tracker.md section 13.8). Never the comment's text.
    Worklog,
    /// Remote access: its key, its devices and their requests (remote.md section 13). Never a key, a hash, a code, a query or a body.
    Remote,
    /// The owner's click on Free GPU and memory, with what was let go (resources.md section 3).
    Resources,
    /// A security check of the owner's own target: written before it starts and when it ends (security-checks.md section 7).
    Seccheck,
}

impl AuditKind {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Hook => "hook",
            Self::Telegram => "telegram",
            Self::Agent => "agent",
            Self::Worklog => "worklog",
            Self::Remote => "remote",
            Self::Resources => "resources",
            Self::Seccheck => "seccheck",
            Self::ToolCall => "toolCall",
            Self::ToolStart => "toolStart",
            Self::Approval => "approval",
            Self::Change => "change",
            Self::Undo => "undo",
            Self::Alert => "alert",
            Self::Containment => "containment",
            Self::Start => "start",
            Self::Stop => "stop",
        }
    }
}

/// Input fields whose values are never written in clear.
const REDACT_KEYS: [&str; 5] = ["password", "apikey", "token", "secret", "content"];

pub fn redact_input(input: &Value) -> Value {
    match input {
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| {
                let lower = k.to_lowercase();
                if REDACT_KEYS.contains(&lower.as_str()) {
                    let prefix = hash_hex(v).chars().take(8).collect::<String>();
                    (k.clone(), json!(format!("<redacted:{prefix}>")))
                } else {
                    (k.clone(), redact_input(v))
                }
            })
            .collect::<serde_json::Map<String, Value>>()
            .into(),
        Value::Array(a) => Value::Array(a.iter().map(redact_input).collect()),
        other => other.clone(),
    }
}

fn hash_hex(v: &Value) -> String {
    let mut h = Sha256::new();
    h.update(v.to_string().as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Canonical JSON: keys sorted, no whitespace (serde_json maps are BTreeMap-ordered
/// when using the preserve_order feature off, which is our default).
pub(crate) fn canonical(v: &Value) -> String {
    serde_json::to_string(&sorted(v)).unwrap_or_default()
}

fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for k in keys {
                out.insert(k.clone(), sorted(&map[k]));
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

/// The file and the hash of its last record, under one lock: two records written at once
/// can never name the same `prev`.
struct Tail {
    file: std::fs::File,
    last_hash: String,
    /// Bytes in the live file.
    size: u64,
}

/// A live file this big is sealed (docs/specs/footprint.md section 7.5); `auditRotateMb` of the settings.
pub const DEFAULT_ROTATE_BYTES: u64 = 50 * 1024 * 1024;

pub struct AuditLog {
    path: std::path::PathBuf,
    tail: Mutex<Tail>,
    /// The file the sync thread flushes: the live one (replaced when the log is sealed).
    synced: std::sync::Arc<Mutex<std::fs::File>>,
    /// Asks the sync thread for an `fsync` of the file; dropped with the log, which ends it.
    sync: Mutex<std::sync::mpsc::Sender<()>>,
    /// 0: never sealed.
    rotate_at: std::sync::atomic::AtomicU64,
}

impl AuditLog {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let last = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| s.lines().rfind(|l| !l.trim().is_empty()).map(str::to_string))
            .and_then(|line| serde_json::from_str::<Value>(&line).ok())
            .and_then(|v| v.get("hash").and_then(Value::as_str).map(str::to_string));
        // A live file that is empty after a seal (the daemon stopped before the first record) continues the newest sealed one.
        let last = last.or_else(|| sealed_siblings(path).last().and_then(|p| last_hash_of(p))).unwrap_or_else(|| GENESIS.to_string());
        let file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        let synced = std::sync::Arc::new(Mutex::new(file.try_clone()?));
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        // The `fsync` runs on a thread of its own, never on an async worker: an append only
        // writes its line. Requests that queued up meanwhile share one `fsync`.
        let thread_file = synced.clone();
        std::thread::Builder::new().name("audit-sync".into()).spawn(move || {
            while rx.recv().is_ok() {
                while rx.try_recv().is_ok() {}
                thread_file.lock().unwrap().sync_data().ok();
            }
        })?;
        Ok(Self { path: path.to_path_buf(), tail: Mutex::new(Tail { file, last_hash: last, size }), synced, sync: Mutex::new(tx), rotate_at: std::sync::atomic::AtomicU64::new(DEFAULT_ROTATE_BYTES) })
    }

    /// The size at which the live file is sealed (0: never). Read at every append, so a settings change counts at once.
    pub fn set_rotate_at(&self, bytes: u64) {
        self.rotate_at.store(bytes, std::sync::atomic::Ordering::Relaxed);
    }

    /// Seal the live file as `<stem>.<UTC time>.<ext>` and start a new one. The chain is the in-memory `last_hash`, so the next record
    /// names the last record of the sealed file as its `prev` and nothing else is written.
    fn seal(&self, tail: &mut Tail) -> anyhow::Result<()> {
        tail.file.sync_all().ok();
        let stem = self.path.file_stem().and_then(|s| s.to_str()).unwrap_or("audit");
        let ext = self.path.extension().and_then(|s| s.to_str()).unwrap_or("jsonl");
        let sealed = self.path.with_file_name(format!("{stem}.{}.{ext}", chrono::Utc::now().format("%Y%m%dT%H%M%S%3fZ")));
        std::fs::rename(&self.path, &sealed)?;
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?;
        *self.synced.lock().unwrap() = file.try_clone()?;
        tail.file = file;
        tail.size = 0;
        Ok(())
    }

    pub fn append(&self, kind: AuditKind, session_id: &str, data: Value) -> anyhow::Result<String> {
        let data = remote::stamp(kind, data);
        let mut tail = self.tail.lock().unwrap();
        let limit = self.rotate_at.load(std::sync::atomic::Ordering::Relaxed);
        if limit > 0 && tail.size >= limit {
            if let Err(e) = self.seal(&mut tail) {
                // The record is still written to the old file: an audit log that cannot rotate does not stop.
                tracing::warn!("the audit log could not be sealed: {e}");
            }
        }
        let prev = tail.last_hash.clone();
        let record = json!({
            "ts": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            "kind": kind.as_str(),
            "sessionId": session_id,
            "data": data,
            "prev": prev,
        });
        let hash = {
            let mut h = Sha256::new();
            h.update(prev.as_bytes());
            h.update(b"\n");
            h.update(canonical(&record).as_bytes());
            h.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>()
        };
        let mut line = record;
        line["hash"] = json!(hash);
        // One write of the whole line: a record is never split by another one.
        let text = format!("{line}\n");
        tail.file.write_all(text.as_bytes())?;
        tail.size += text.len() as u64;
        tail.last_hash = hash.clone();
        drop(tail);
        let _ = self.sync.lock().unwrap().send(());
        Ok(hash)
    }

    /// `append`, and the record is on the disk when this returns: for a record that must precede what it names. It blocks for one
    /// `fsync`.
    pub fn append_synced(&self, kind: AuditKind, session_id: &str, data: Value) -> anyhow::Result<String> {
        let hash = self.append(kind, session_id, data)?;
        self.synced.lock().unwrap().sync_data()?;
        Ok(hash)
    }

    /// Convenience for daemon start records.
    pub fn append_start(&self, version: &str) -> anyhow::Result<String> {
        self.append(AuditKind::Start, "", json!({"version": version}))
    }
}

fn last_hash_of(path: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    let line = raw.lines().rfind(|l| !l.trim().is_empty())?;
    serde_json::from_str::<Value>(line).ok()?.get("hash").and_then(Value::as_str).map(str::to_string)
}

/// The sealed files next to `live` (`audit.20261204T070000123Z.jsonl` for `audit.jsonl`), oldest first.
pub fn sealed_siblings(live: &Path) -> Vec<std::path::PathBuf> {
    let (Some(dir), Some(stem), Some(ext)) = (live.parent(), live.file_stem().and_then(|s| s.to_str()), live.extension().and_then(|s| s.to_str())) else { return Vec::new() };
    let (prefix, suffix) = (format!("{stem}."), format!(".{ext}"));
    let mut v: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.starts_with(&prefix) && n.ends_with(&suffix) && n.len() > prefix.len() + suffix.len() && n[prefix.len()..n.len() - suffix.len()].chars().all(|c| c.is_ascii_digit() || c == 'T' || c == 'Z')
        })
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// Verify the chain; on break, `(line_number, reason)` (1-based). The sealed files next to `path` come first, then `path` itself, as one chain.
pub fn verify(path: &Path) -> Result<usize, (usize, String)> {
    let mut prev = GENESIS.to_string();
    let mut count = 0usize;
    for part in sealed_siblings(path).into_iter().chain(std::iter::once(path.to_path_buf())) {
        let sealed = part != path;
        let (n, last) = verify_file(&part, prev).map_err(|(line, why)| (line, if sealed { format!("{why} (in {})", part.file_name().and_then(|n| n.to_str()).unwrap_or("?")) } else { why }))?;
        count += n;
        prev = last;
    }
    Ok(count)
}

fn verify_file(path: &Path, start: String) -> Result<(usize, String), (usize, String)> {
    let raw = std::fs::read_to_string(path).unwrap_or_default();
    let mut prev = start;
    let mut count = 0usize;
    for (i, line) in raw.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        count += 1;
        let v: Value = serde_json::from_str(line).map_err(|e| (i + 1, format!("unparsable line: {e}")))?;
        let hash = v.get("hash").and_then(Value::as_str).ok_or((i + 1, "missing hash".into()))?;
        let prev_field = v.get("prev").and_then(Value::as_str).ok_or((i + 1, "missing prev".into()))?;
        if prev_field != prev {
            return Err((i + 1, format!("prev {prev_field:.12}... does not chain to previous hash")));
        }
        let mut without = v.clone();
        without.as_object_mut().unwrap().remove("hash");
        let mut h = Sha256::new();
        h.update(prev_field.as_bytes());
        h.update(b"\n");
        h.update(canonical(&without).as_bytes());
        let want: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if want != hash {
            return Err((i + 1, "hash mismatch (record tampered)".into()));
        }
        prev = hash.to_string();
    }
    Ok((count, prev))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_and_tamper_detection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = AuditLog::open(&path).unwrap();
        log.append_start("0.1").unwrap();
        for i in 0..3 {
            log.append(
                AuditKind::ToolCall,
                "s1",
                json!({"callId": format!("c{i}"), "tool": "shell", "input": {"command": "ls"}, "status": "ok"}),
            )
            .unwrap();
        }
        assert_eq!(verify(&path).unwrap(), 4);

        // Tamper with one byte in line 3.
        let raw = std::fs::read_to_string(&path).unwrap();
        let mut lines: Vec<String> = raw.lines().map(str::to_string).collect();
        let flip = if lines[2].as_bytes()[60] == b'a' { "b" } else { "a" };
        lines[2].replace_range(60..61, flip);
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        match verify(&path) {
            Err((line, _)) => assert_eq!(line, 3),
            Ok(n) => panic!("tamper not detected ({n} records)"),
        }
    }

    /// v0.0.2 section 4: appends from many threads at once still make one chain, and the
    /// sync thread keeps up without being waited for.
    #[test]
    fn appends_from_many_threads_make_one_chain() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = std::sync::Arc::new(AuditLog::open(&path).unwrap());
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let log = log.clone();
                std::thread::spawn(move || {
                    for i in 0..25 {
                        log.append(AuditKind::ToolCall, "s", json!({"t": t, "i": i})).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(verify(&path).unwrap(), 200);
        // A log opened again goes on from the last hash.
        drop(log);
        AuditLog::open(&path).unwrap().append_start("0.2").unwrap();
        assert_eq!(verify(&path).unwrap(), 201);
    }

    #[test]
    fn redaction() {
        let input = json!({"password": "hunter2", "apiKey": "sk-x", "nested": {"token": "t"}, "cmd": "ls"});
        let out = redact_input(&input);
        assert!(out["password"].as_str().unwrap().starts_with("<redacted:"));
        assert!(out["apiKey"].as_str().unwrap().starts_with("<redacted:"));
        assert!(out["nested"]["token"].as_str().unwrap().starts_with("<redacted:"));
        assert_eq!(out["cmd"], "ls");
    }

    #[test]
    fn a_full_file_is_sealed_and_the_chain_goes_on_across_the_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = AuditLog::open(&path).unwrap();
        log.set_rotate_at(600);
        log.append_start("0.1").unwrap();
        for i in 0..12 {
            log.append(AuditKind::ToolCall, "s1", json!({"callId": format!("c{i}"), "tool": "shell", "status": "ok"})).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let sealed = sealed_siblings(&path);
        assert!(sealed.len() >= 2, "{sealed:?}");
        assert_eq!(verify(&path).unwrap(), 13, "one chain over the sealed files and the live one");
        // The first record of the live file chains to the last of the newest sealed one.
        let first: Value = serde_json::from_str(std::fs::read_to_string(&path).unwrap().lines().next().unwrap()).unwrap();
        assert_eq!(first["prev"].as_str(), last_hash_of(sealed.last().unwrap()).as_deref());
        // A new log opened over the same files goes on with that chain.
        drop(log);
        let again = AuditLog::open(&path).unwrap();
        again.append(AuditKind::Stop, "", json!({})).unwrap();
        assert_eq!(verify(&path).unwrap(), 14);
        // A sealed file that was edited, or removed, breaks the chain.
        let target = &sealed[0];
        let mut raw = std::fs::read_to_string(target).unwrap();
        raw = raw.replacen("shell", "sheII", 1);
        std::fs::write(target, raw).unwrap();
        let err = verify(&path).unwrap_err();
        assert!(err.1.contains("tampered") && err.1.contains("audit."), "{err:?}");
        std::fs::remove_file(&sealed[1]).unwrap();
        std::fs::write(target, std::fs::read_to_string(target).unwrap().replacen("sheII", "shell", 1)).unwrap();
        assert!(verify(&path).unwrap_err().1.contains("does not chain"));
    }

    #[test]
    fn rotation_off_never_seals_and_an_empty_live_file_continues_the_sealed_chain() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = AuditLog::open(&path).unwrap();
        log.set_rotate_at(0);
        for _ in 0..20 {
            log.append_start("x").unwrap();
        }
        assert!(sealed_siblings(&path).is_empty());
        // Seal by hand, leave the live file empty, reopen.
        drop(log);
        std::fs::rename(&path, dir.path().join("audit.20260101T000000000Z.jsonl")).unwrap();
        let log = AuditLog::open(&path).unwrap();
        log.append_start("y").unwrap();
        assert_eq!(verify(&path).unwrap(), 21);
        // A file that merely starts with the stem is not a sealed one.
        std::fs::write(dir.path().join("audit.notes.jsonl"), "junk").unwrap();
        assert_eq!(sealed_siblings(&path).len(), 1);
    }
}
