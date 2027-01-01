//! The owner's own Strata server (local-models.md section 13H): whether Strata is installed, and where it answers. Everything comes from
//! `/proc` and Strata's own folder: nothing is sent to that server. Its controls are in `strata_control`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use kagent_providers::ProviderStore;
use serde_json::{json, Value};

use super::detect::{has_flag, listening, read_proc, shown, sockets, url_of};
use super::yours::provider_at;
use crate::local_models::LocalModels;

/// The command that starts it, as text for the owner.
const START: &str = "strata launch";

/// A Strata server process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub pid: u32,
    /// Where it answers on this machine, from its first listening socket.
    pub url: Option<String>,
    /// Its arguments name an API key (the value is never kept).
    pub wants_key: bool,
}

/// Whether the arguments are a Python that runs Strata's server: `-m serve.server`, or the file `serve/server.py` of a folder with
/// `strata` in its path, with the run config every start names.
pub fn is_strata(cmdline: &[u8]) -> bool {
    let args: Vec<&[u8]> = cmdline.split(|b| *b == 0).collect();
    let program = String::from_utf8_lossy(args[0]);
    let python = Path::new(program.as_ref()).file_name().is_some_and(|n| n.to_string_lossy().starts_with("python"));
    let module = args.windows(2).any(|w| w[0] == b"-m" && w[1] == b"serve.server");
    let file = args.iter().skip(1).any(|a| a.ends_with(b"/serve/server.py") && String::from_utf8_lossy(a).to_ascii_lowercase().contains("strata"));
    python && (module || file) && has_flag(cmdline, &["--config"])
}

/// Every Strata server under `root` (`/proc`), those that listen first.
pub fn servers(root: &Path) -> Vec<Server> {
    let mut at: HashMap<u64, SocketAddr> = HashMap::new();
    for f in ["net/tcp", "net/tcp6"] {
        at.extend(listening(&std::fs::read_to_string(root.join(f)).unwrap_or_default()));
    }
    let mut out: Vec<Server> = read_proc(root)
        .iter()
        .filter(|(_, p)| is_strata(&p.cmdline))
        .map(|(pid, p)| {
            let own = sockets(root, *pid).iter().filter_map(|i| at.get(i).copied()).min_by_key(|a| (a.port(), a.ip()));
            Server { pid: *pid, url: own.map(url_of), wants_key: has_flag(&p.cmdline, &["--api-key"]) }
        })
        .collect();
    out.sort_by_key(|s| (s.url.is_none(), s.pid));
    out
}

/// The version of the installed Strata Terminal, from the `VERSION` file of its current folder in `data_home`.
pub fn version(data_home: &Path) -> Option<String> {
    let text = std::fs::read_to_string(data_home.join("strata/terminal/current/VERSION")).ok()?;
    let line = shown(text.lines().next()?.trim(), 40);
    (!line.is_empty()).then_some(line)
}

/// `runtimes.strata`: `{installed, version, state, url, wantsKey, provider, text}`; `state` is `running`, `noPort`, `stopped` or `notInstalled`.
pub fn view(servers: &[Server], version: Option<String>, store: &ProviderStore) -> Value {
    let found = servers.first();
    let url = found.and_then(|s| s.url.as_deref());
    let wants_key = found.is_some_and(|s| s.wants_key);
    let provider = url.map(|u| provider_at(store, u)).unwrap_or(Value::Null);
    let (state, text) = match (found, url) {
        (Some(_), Some(url)) => ("running", running(url, wants_key, &provider)),
        (Some(s), None) => ("noPort", format!("Strata runs (pid {}), but no port it listens on is seen: it is still loading the model, or it belongs to another user. Press Refresh in a moment.", s.pid)),
        (None, _) if version.is_some() => ("stopped", format!("Strata is installed and no server of it runs. Start a saved service below, or make one in a terminal: {START}")),
        (None, _) => ("notInstalled", "Strata is not installed. It is a separate program that runs large models on a small graphics card by keeping a part of them in RAM: github.com/Niko1221/Strata. KAgent does not install it.".into()),
    };
    json!({"installed": version.is_some(), "version": version, "state": state, "url": url, "wantsKey": wants_key, "provider": provider, "text": text})
}

fn running(url: &str, wants_key: bool, provider: &Value) -> String {
    let next = match provider["name"].as_str() {
        Some(name) if provider["enabled"] == true => format!("KAgent uses it as the provider {name} (Settings, Models)."),
        Some(name) => format!("It is the provider {name}, which is switched off in Settings, Models."),
        None if wants_key => "KAgent does not use it yet: add it in Settings, Models, Add provider, Strata, with that address and the API key it was started with.".into(),
        None => "KAgent does not use it yet.".into(),
    };
    format!("Your Strata server runs at {url}. {next}")
}

impl LocalModels {
    /// `runtimes.strata` of `GET /api/local-models`: this machine's, or a test's fixed folders.
    pub async fn strata_info(&self) -> Value {
        let home = self.dirs.home.as_deref().map(PathBuf::from).unwrap_or_default();
        let (root, data_home) = if self.probing() {
            let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
            (Some(PathBuf::from("/proc")), data.unwrap_or_else(|| home.join(".local/share")))
        } else {
            (self.fixed_setup().and_then(|f| f.proc_root), home.join(".local/share"))
        };
        let (found, version) = tokio::task::spawn_blocking(move || (root.map(|r| servers(&r)).unwrap_or_default(), version(&data_home))).await.unwrap_or_default();
        view(&found, version, &self.providers)
    }
}
