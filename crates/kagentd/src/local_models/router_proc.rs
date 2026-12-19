//! The small parts of the router's process (local-models.md section 13.4): the binary and its help, the key file, a free port, the
//! pipes, the signals to its process group and the run record a crashed daemon leaves.

use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;

use super::LocalModels;

const HELP_TIMEOUT: Duration = Duration::from_secs(10);

/// The words when the binary is not there (local-models.md section 13.1).
pub const NOT_INSTALLED: &str = "llama.cpp's llama-server is not installed. Install it from your distribution or build it from github.com/ggml-org/llama.cpp, then press Refresh. KAgent installs nothing.";

/// The run record `<data>/models/router.json`.
#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub pid: u32,
    pub port: u16,
}

impl LocalModels {
    pub fn llama_binary(&self) -> Option<PathBuf> {
        self.router_cfg.bin.clone().or_else(|| self.router_cfg.search_path.then(|| kagent_core::tools::xdg::which("llama-server")).flatten())
    }

    /// `llama-server --help` of the installed binary, stdout and stderr together.
    pub(crate) async fn llama_help(&self, bin: &Path) -> String {
        let run = kagent_core::footprint::tokio_command(bin).arg("--help").kill_on_drop(true).output();
        match tokio::time::timeout(HELP_TIMEOUT, run).await {
            Ok(Ok(o)) => format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
            _ => String::new(),
        }
    }

    pub(crate) fn router_dir(&self) -> PathBuf {
        self.dirs.data.join("models")
    }

    pub(crate) fn key_file(&self) -> PathBuf {
        self.router_dir().join("router.key")
    }

    pub(crate) fn presets_file(&self) -> PathBuf {
        self.router_dir().join("presets.ini")
    }

    pub(crate) fn cache_dir(&self) -> PathBuf {
        self.dirs.data.join("prompt-cache")
    }

    fn record_file(&self) -> PathBuf {
        self.router_dir().join("router.json")
    }

    pub(crate) fn write_record(&self, r: Option<&Record>) {
        let f = self.record_file();
        match r {
            Some(r) => {
                let _ = std::fs::create_dir_all(self.router_dir());
                let _ = std::fs::write(&f, serde_json::to_string(r).unwrap_or_default());
            }
            None => {
                let _ = std::fs::remove_file(f);
            }
        }
    }

    /// At startup: a router (or an M3 server, `servers.json`) the last daemon left is stopped if it still is a `llama-server`.
    pub async fn stop_leftover_router(&self) {
        for file in [self.record_file(), self.router_dir().join("servers.json")] {
            let Some(pid) = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| v["pid"].as_u64()) else { continue };
            let pid = pid as u32;
            let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            if pid > 1 && String::from_utf8_lossy(&cmdline).contains("llama-server") {
                tracing::info!("stopping the llama-server (pid {pid}) a crashed daemon left");
                crate::coders::runner::kill(pid).await;
            }
            let _ = std::fs::remove_file(file);
        }
    }
}

/// The router's key: kept in `file` (0600, one line of 64 hex characters), made when it is missing or not a key. A file with a wider
/// mode is narrowed first. The key is never logged.
pub fn ensure_key(file: &Path) -> std::io::Result<String> {
    if let Ok(meta) = std::fs::symlink_metadata(file) {
        if meta.file_type().is_symlink() {
            return Err(std::io::Error::other(format!("{} is a symbolic link: it is not used as the router's key", file.display())));
        }
        if meta.permissions().mode() & 0o077 != 0 {
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))?;
        }
        let text = std::fs::read_to_string(file)?;
        let key = text.lines().next().unwrap_or("").trim().to_string();
        if key.len() == 64 && key.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(key);
        }
        std::fs::remove_file(file)?;
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let bytes: [u8; 32] = rand::random();
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file)?;
    f.write_all(format!("{key}\n").as_bytes())?;
    Ok(key)
}

pub fn free_port() -> std::io::Result<u16> {
    Ok(std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

/// Read a pipe to its end so the process never blocks on it; the last 8000 characters of `keep` are kept. The handle ends with the pipe.
pub fn drain<R: tokio::io::AsyncRead + Unpin + Send + 'static>(pipe: Option<R>, keep: Option<Arc<Mutex<String>>>) -> Option<tokio::task::JoinHandle<()>> {
    let mut pipe = pipe?;
    Some(tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        while let Ok(n) = pipe.read(&mut buf).await {
            if n == 0 {
                break;
            }
            if let Some(k) = &keep {
                let mut k = k.lock().unwrap();
                k.push_str(&String::from_utf8_lossy(&buf[..n]));
                if k.len() > 16_000 {
                    let cut = k.len() - 8_000;
                    let at = (cut..k.len()).find(|i| k.is_char_boundary(*i)).unwrap_or(k.len());
                    k.drain(..at);
                }
            }
        }
    }))
}

/// The last line of a process's stderr that says something.
pub fn last_line(text: &str) -> String {
    text.lines().rev().find(|l| !l.trim().is_empty()).map(|l| l.trim().to_string()).unwrap_or_else(|| "it ended without saying why".into())
}

fn signal_group(pid: u32, signal: &str) {
    let _ = kagent_core::footprint::std_command("kill").args([format!("-{signal}"), format!("-{pid}")]).status();
}

/// TERM to the process group, up to `wait` for it to end (a router waits for a load in progress), then KILL. True when TERM was enough.
pub async fn stop_group(pid: u32, wait: Duration) -> bool {
    if pid <= 1 {
        return true;
    }
    signal_group(pid, "TERM");
    let end = Instant::now() + wait;
    while Instant::now() < end {
        if !kagent_core::tools::exec::group_alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    signal_group(pid, "KILL");
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_file_is_private_and_kept_and_a_wide_or_bad_one_is_fixed() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("models/router.key");
        let key = ensure_key(&f).unwrap();
        assert_eq!(key.len(), 64);
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(ensure_key(&f).unwrap(), key, "kept across starts");
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(ensure_key(&f).unwrap(), key);
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600, "narrowed");
        std::fs::write(&f, "short\n").unwrap();
        let new = ensure_key(&f).unwrap();
        assert!(new != key && new.len() == 64);
        let link = dir.path().join("link.key");
        std::os::unix::fs::symlink(&f, &link).unwrap();
        assert!(ensure_key(&link).is_err(), "a link is never followed");
    }
}
