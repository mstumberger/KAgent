//! The process of one server (mcp-client.md section 2): its command line and allow-listed environment, its own process group and
//! scope, and its stderr in a log of a capped size.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

use super::config::ServerConfig;
use crate::coders::{env, runner};

pub struct Launch {
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    pub dir: PathBuf,
}

/// The command line, the environment and the folder of a server. The environment is the allow list of a coder run and the
/// variables the owner named, with the owner's values: nothing else of the daemon's, never a token or a key (`daemon_env` is
/// read only through the allow list).
pub fn launch(cfg: &ServerConfig, secrets: &BTreeMap<String, String>, daemon_env: &[(String, String)], systemd_run: Option<&Path>, home: &Path) -> Launch {
    let extra: Vec<(String, String)> = cfg.env.iter().filter(|n| !n.starts_with("KAGENT")).filter_map(|n| secrets.get(n).map(|v| (n.clone(), v.clone()))).collect();
    let command = if cfg.command.contains('/') {
        cfg.command.clone()
    } else {
        daemon_env.iter().find(|(k, _)| k == "PATH").and_then(|(_, p)| std::env::split_paths(p).map(|d| d.join(&cfg.command)).find(|c| c.is_file())).map_or_else(|| cfg.command.clone(), |p| p.display().to_string())
    };
    let description = format!("KAgent MCP {}", cfg.name);
    let argv = env::command(&command, &cfg.args, false, "/bin/sh", systemd_run.map(|p| (p, description.as_str())));
    let dir = if cfg.cwd.trim().is_empty() { home.to_path_buf() } else { PathBuf::from(&cfg.cwd) };
    Launch { argv, env: env::build(daemon_env.iter().cloned(), &extra), dir }
}

pub fn spawn(l: &Launch) -> std::io::Result<tokio::process::Child> {
    runner::spawn(&l.argv, &l.env, &l.dir)
}

/// A log file that never grows past `cap` bytes: when it would, the older half goes.
pub struct Log {
    path: PathBuf,
    cap: u64,
}

impl Log {
    pub fn new(path: PathBuf, cap: u64) -> Self {
        Self { path, cap }
    }

    pub fn append(&self, line: &str) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let size = std::fs::metadata(&self.path).map_or(0, |m| m.len());
        if size + line.len() as u64 + 1 > self.cap {
            let keep = std::fs::read(&self.path).unwrap_or_default();
            let tail = &keep[keep.len() / 2..];
            let tail = tail.iter().position(|b| *b == b'\n').map_or(tail, |i| &tail[i + 1..]);
            let _ = std::fs::write(&self.path, tail);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.path) {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
            let _ = writeln!(f, "{line}");
        }
    }

    /// The last `n` lines.
    pub fn tail(&self, n: usize) -> Vec<String> {
        let text = std::fs::read_to_string(&self.path).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        lines[lines.len().saturating_sub(n)..].iter().map(|l| l.to_string()).collect()
    }
}

/// Read stderr to its end into the log, a line at most 2000 characters; the last non-empty line is kept for the error text.
pub fn keep_stderr(stderr: tokio::process::ChildStderr, log: Arc<Log>, last: Arc<Mutex<String>>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr.take(64 * 1024 * 1024)).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let line: String = line.chars().filter(|c| !c.is_control() || *c == '\t').take(2000).collect();
            if !line.trim().is_empty() {
                *last.lock().unwrap() = line.clone();
            }
            log.append(&line);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_stays_under_its_cap_and_keeps_the_newest_lines() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path().join("logs/a.log"), 1000);
        for i in 0..200 {
            log.append(&format!("line number {i:04}"));
        }
        let size = std::fs::metadata(dir.path().join("logs/a.log")).unwrap().len();
        assert!(size <= 1000, "{size}");
        let tail = log.tail(3);
        assert_eq!(tail, ["line number 0197", "line number 0198", "line number 0199"]);
        assert!(log.tail(1000).iter().all(|l| l.starts_with("line number ")), "no half line is left at the cut");
    }
}
