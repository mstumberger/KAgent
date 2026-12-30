//! The content of one file while KAgent runs (backup.md section 4): a whole old or new JSON file, a growing log cut at its last full line,
//! a database as a clean copy. The live files are only read.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use super::collect::{open, Item, Kind, PROVIDERS};

/// A file above this goes through the private folder and not through memory.
const IN_MEMORY: u64 = 32 << 20;
const CHUNK: usize = 1 << 20;

pub enum Content {
    Bytes(Vec<u8>),
    /// A copy in the private folder, removed when it was written.
    Copy(PathBuf, u64),
}

pub enum Taken {
    Content { content: Content, blanked: bool },
    /// Deleted since the walk.
    Vanished,
    Unreadable(String),
}

/// Set by Ctrl+C or a TERM.
pub struct Stop<'a>(pub &'a AtomicBool);

impl Stop<'_> {
    pub fn check(&self) -> std::io::Result<()> {
        if self.0.load(Ordering::Relaxed) { Err(std::io::Error::other("stopped")) } else { Ok(()) }
    }
}

/// `Err` only for the backup's own side (its folder, a stop); what is wrong with the file itself is `Unreadable`.
pub fn take(item: &Item, work: &Path, stop: &Stop) -> std::io::Result<Taken> {
    stop.check()?;
    if item.kind == Kind::Db {
        return database(&item.from, &work.join("db"), stop);
    }
    let file = match open(&item.from) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Taken::Vanished),
        Err(e) => return Ok(Taken::Unreadable(e.to_string())),
    };
    let lines = item.path.ends_with(".jsonl");
    let size = match file.metadata() {
        Ok(m) => m.len(),
        Err(e) => return Ok(Taken::Unreadable(e.to_string())),
    };
    let providers = item.path == PROVIDERS;
    if size > IN_MEMORY && !providers && !item.secret {
        return large(file, size, &work.join("file"), lines, stop);
    }
    let mut bytes = Vec::with_capacity(size as usize);
    if let Err(e) = file.take(size).read_to_end(&mut bytes) {
        return Ok(Taken::Unreadable(e.to_string()));
    }
    if lines {
        bytes.truncate(bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1));
    }
    if providers && !item.secret {
        return Ok(match without_keys(&bytes) {
            Some((clean, blanked)) => Taken::Content { content: Content::Bytes(clean), blanked },
            None => Taken::Unreadable("it is not valid JSON, so its keys cannot be taken out".into()),
        });
    }
    Ok(Taken::Content { content: Content::Bytes(bytes), blanked: false })
}

fn private(path: &Path) -> std::io::Result<File> {
    let _ = std::fs::remove_file(path);
    std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(path)
}

fn large(file: File, size: u64, to: &Path, lines: bool, stop: &Stop) -> std::io::Result<Taken> {
    let (mut from, mut out) = (file.take(size), private(to)?);
    let mut buf = vec![0u8; CHUNK];
    let (mut done, mut line_end) = (0u64, 0u64);
    loop {
        stop.check()?;
        let n = match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return Ok(Taken::Unreadable(e.to_string())),
        };
        out.write_all(&buf[..n])?;
        if let Some(i) = buf[..n].iter().rposition(|b| *b == b'\n') {
            line_end = done + i as u64 + 1;
        }
        done += n as u64;
    }
    if lines {
        out.set_len(line_end)?;
        done = line_end;
    }
    out.seek(SeekFrom::Start(0))?;
    Ok(Taken::Content { content: Content::Copy(to.into(), done), blanked: false })
}

/// `VACUUM INTO` through a read-only connection: every committed row, the `-wal` file's too, in one new file. Then its own check.
fn database(from: &Path, to: &Path, stop: &Stop) -> std::io::Result<Taken> {
    if !from.exists() {
        return Ok(Taken::Vanished);
    }
    let _ = std::fs::remove_file(to);
    let copied = (|| {
        let live = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
        live.busy_timeout(Duration::from_secs(5))?;
        live.execute("VACUUM INTO ?1", [to.to_string_lossy()])?;
        let copy = Connection::open_with_flags(to, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        copy.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
    })();
    stop.check()?;
    Ok(match copied {
        Ok(said) if said == "ok" => Taken::Content { content: Content::Copy(to.into(), std::fs::metadata(to)?.len()), blanked: false },
        Ok(said) => Taken::Unreadable(format!("the database is damaged: {}", said.lines().next().unwrap_or(""))),
        Err(e) => Taken::Unreadable(format!("the database: {e}")),
    })
}

/// `providers.json` with every key emptied: `apiKey` anywhere, and the values of headers that carry a sign-in.
pub fn without_keys(bytes: &[u8]) -> Option<(Vec<u8>, bool)> {
    fn secret_header(name: &str) -> bool {
        let n = name.to_ascii_lowercase();
        ["auth", "key", "token", "secret", "cookie", "password"].iter().any(|w| n.contains(w))
    }
    fn blank(v: &mut Value, headers: bool) -> bool {
        match v {
            Value::Object(m) => m.iter_mut().fold(false, |did, (k, v)| {
                if k == "apiKey" || (headers && secret_header(k)) {
                    let had = !v.is_null() && v.as_str() != Some("");
                    if had {
                        *v = Value::String(String::new());
                    }
                    return did | had;
                }
                did | blank(v, k == "headers")
            }),
            Value::Array(a) => a.iter_mut().fold(false, |did, v| did | blank(v, false)),
            _ => false,
        }
    }
    let mut v: Value = serde_json::from_slice(bytes).ok()?;
    if !blank(&mut v, false) {
        return Some((bytes.to_vec(), false));
    }
    serde_json::to_vec_pretty(&v).ok().map(|b| (b, true))
}
