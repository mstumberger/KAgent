//! The small parts of the router's process (local-models.md section 13.4): the binary and its help, the key file, a free port, the
//! pipes, the signals to its process group and the run record a crashed daemon leaves.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;

use super::router_binary::{find_binary, Binary, Owner};
use super::router_trust::is_our_router;
use super::LocalModels;

/// The words when the binary is not there (local-models.md section 13.1).
pub const NOT_INSTALLED: &str = "llama.cpp's llama-server is not installed. Press Set up llama.cpp in Settings -> Models -> llama.cpp, or install it from your distribution or build it from github.com/ggml-org/llama.cpp, then press Refresh. KAgent installs nothing of the system.";

/// The run record `<data>/models/router.json`.
#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub pid: u32,
    pub port: u16,
}

impl LocalModels {
    /// The `llama-server` to run: its real absolute path, only when the owner or root alone can change it (section 13.1). A test's
    /// binary first, then KAgent's own build (section 13F.2), then PATH.
    pub fn llama_lookup(&self) -> Binary {
        let path = || find_binary("llama-server", self.router_cfg.bin.as_deref(), self.router_cfg.search_path, self.router_cfg.path_var.clone().or_else(|| std::env::var_os("PATH")), &Owner::of_this_process(), self.router_cfg.trust_root.as_deref());
        if self.router_cfg.bin.is_some() {
            return path();
        }
        super::runtime::lookup_order(self.own_build(), path)
    }

    pub fn llama_binary(&self) -> Option<PathBuf> {
        match self.llama_lookup() {
            Binary::Found(p) => Some(p),
            _ => None,
        }
    }

    /// `llama-server --help` of the installed binary, stdout and stderr together: run as a question (runtime::prove::run_args): in the
    /// binary's own folder, with the router's environment allow list, no input, a timeout and a cap of 1 MiB per stream.
    pub(crate) async fn llama_help(&self, bin: &Path) -> String {
        match super::runtime::prove::run_args(bin, &["--help"], 1024 * 1024).await {
            Ok((_, text)) => text,
            Err(_) => String::new(),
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

    /// The router's cache: an empty folder of KAgent's (models-folder.md section 3), never the user's cache.
    pub(crate) fn no_cache_dir(&self) -> PathBuf {
        self.router_dir().join("router-no-cache")
    }

    /// `XDG_CACHE_HOME` of the router: a second private folder of KAgent's, so no lookup lands in the user's `~/.cache`.
    pub(crate) fn xdg_cache_dir(&self) -> PathBuf {
        self.router_dir().join("router-xdg")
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

    /// At startup: the router the last daemon left is stopped (TERM, the stop wait, then KILL) only when it is exactly KAgent's router
    /// (`is_our_router`); a reused pid or the owner's own llama-server is left alone. M3's `servers.json` is removed, nothing is stopped.
    pub async fn stop_leftover_router(&self) {
        let _ = std::fs::remove_file(self.router_dir().join("servers.json"));
        let file = self.record_file();
        let Some(pid) = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| v["pid"].as_u64()) else { return };
        let pid = pid as u32;
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        if pid > 1 && is_our_router(&cmdline, &self.presets_file()) {
            tracing::info!("stopping the llama.cpp router (pid {pid}) a crashed daemon left");
            stop_group(pid, self.router_cfg.stop_wait).await;
        }
        let _ = std::fs::remove_file(file);
    }
}

/// A new key for this start in `file` (0600, one line of 64 hex characters, made with `create_new`): the old file is removed first, so
/// a key never outlives the router it was made for. A symbolic link there is refused, never followed. The key is never logged.
pub fn new_key(file: &Path) -> std::io::Result<String> {
    if let Ok(meta) = std::fs::symlink_metadata(file) {
        if meta.file_type().is_symlink() {
            return Err(std::io::Error::other(format!("{} is a symbolic link: it is not used as the router's key", file.display())));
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

/// The last line of a process's stderr that says something, as the page and the errors show it: the router's `key` and anything else
/// that looks like a secret removed (`kagent_core::secrets::scrub`).
pub fn last_line(text: &str, key: &str) -> String {
    let line = text.lines().rev().find(|l| !l.trim().is_empty()).map(|l| l.trim().to_string()).unwrap_or_else(|| "it ended without saying why".into());
    let line = if key.is_empty() { line } else { line.replace(key, "[removed]") };
    kagent_core::secrets::scrub(&line)
}

fn signal_group(pid: u32, signal: &str) {
    let _ = kagent_core::footprint::std_command("kill").args([format!("-{signal}"), "--".into(), format!("-{pid}")]).status();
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
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_key_file_is_private_and_a_new_key_is_made_at_every_start() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("models/router.key");
        let key = new_key(&f).unwrap();
        assert!(key.len() == 64 && key.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), format!("{key}\n"));
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        let next = new_key(&f).unwrap();
        assert!(next != key && next.len() == 64, "rotated at the next start");
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600, "a wide old file is replaced by a private one");
        let link = dir.path().join("link.key");
        std::os::unix::fs::symlink(&f, &link).unwrap();
        assert!(new_key(&link).is_err(), "a link is never followed");
        assert_eq!(std::fs::read_to_string(&f).unwrap(), format!("{next}\n"), "the link's target is untouched");
    }
}
