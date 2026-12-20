//! The owner's coder profiles (coders.md section 3.1): JSON files `<config>/coders/<name>.json` that the owner makes on the Coders page.
//! Everything that reaches a command line comes from a FIXED table of the tool (`flag_table`, `env_table`) or from a pattern (the
//! model); nothing the owner types is passed through. The binary is never in a profile: it is the tool's (`coders.<tool>Binary`).
//! Files are typed (`deny_unknown_fields`), checked again when they are read, and a file that is not valid is listed and not used.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kagent_core::agent::children::{CoderMode, CoderProfile, CoderTool};
use serde::{Deserialize, Serialize};

use super::settings::valid_profile_name;

/// At most this many profiles of the owner.
pub const MAX_PROFILES: usize = 50;
const MAX_FILE: u64 = 16 * 1024;
/// Names the routes of `/api/coders/...` use themselves, and `in-place`, the marker of the rule key of a run in the owner's own
/// checkout (coders.md section 8.1): a profile of that name would stand where the marker stands.
const RESERVED: [&str; 3] = ["test", "terminal", "in-place"];
/// The sentence the owner confirms to make a profile that skips the tool's own checks.
pub const SKIP_SENTENCE: &str = "I understand this tool can do anything I can";
const EFFORT: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// One flag the owner may switch on: its value is one of `values`, or none when `values` is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlagDef {
    pub flag: &'static str,
    pub values: &'static [&'static str],
}

/// The flags a profile of `tool` may carry (coders.md section 3.1). Read from `claude --help` 2.1.337, `agy --help` 1.5.18 and the
/// Codex documentation; a flag the installed version does not print fails with the tool's own message and the Test shows it.
pub fn flag_table(tool: CoderTool) -> &'static [FlagDef] {
    match tool {
        CoderTool::Claude => &[FlagDef { flag: "--effort", values: EFFORT }, FlagDef { flag: "--strict-mcp-config", values: &[] }],
        CoderTool::Agy => &[FlagDef { flag: "--effort", values: EFFORT }],
        CoderTool::Opencode => &[],
        CoderTool::Codex => &[FlagDef { flag: "--skip-git-repo-check", values: &[] }, FlagDef { flag: "--ephemeral", values: &[] }],
    }
}

/// The variable names a profile of `tool` may pass on: their values are the daemon's own, never the profile's.
pub fn env_table(tool: CoderTool) -> &'static [&'static str] {
    match tool {
        CoderTool::Codex => &["CODEX_CA_CERTIFICATE", "RUST_LOG"],
        _ => &[],
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlagUse {
    pub flag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OwnerProfile {
    pub name: String,
    pub description: String,
    pub tool: CoderTool,
    pub mode: CoderMode,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub flags: Vec<FlagUse>,
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub skip_permissions: bool,
}

/// `^[A-Za-z0-9][A-Za-z0-9._:/@+-]{0,99}$`
pub fn valid_model(model: &str) -> bool {
    let mut chars = model.chars();
    model.len() <= 100 && chars.next().is_some_and(|c| c.is_ascii_alphanumeric()) && chars.all(|c| c.is_ascii_alphanumeric() || "._:/@+-".contains(c))
}

impl OwnerProfile {
    /// Whether the profile is allowed; `shipped` are the names of the shipped profiles (which it cannot take).
    pub fn validate(&self, shipped: &[String]) -> Result<(), String> {
        if !valid_profile_name(&self.name) {
            return Err(format!("name '{}': lower case letters, digits and hyphens, at most 64, starting with a letter or digit", self.name));
        }
        if RESERVED.contains(&self.name.as_str()) || shipped.contains(&self.name) {
            return Err(format!("name '{}' is taken by a shipped profile or a route, or reserved", self.name));
        }
        let d = self.description.trim().chars().count();
        if d == 0 || d > 500 || self.description.chars().any(char::is_control) {
            return Err("description: 1 to 500 characters, no control characters".into());
        }
        if !self.model.is_empty() && !valid_model(&self.model) {
            return Err(format!("model '{}': letters, digits and . _ : / @ + - only, at most 100, not starting with a symbol", self.model));
        }
        let table = flag_table(self.tool);
        if self.flags.len() > 8 {
            return Err("at most 8 flags".into());
        }
        for (i, f) in self.flags.iter().enumerate() {
            let Some(def) = table.iter().find(|d| d.flag == f.flag) else {
                let known: Vec<&str> = table.iter().map(|d| d.flag).collect();
                return Err(format!("flag '{}' is not one {} may carry ({})", f.flag, self.tool.label(), if known.is_empty() { "it has none".to_string() } else { known.join(", ") }));
            };
            if self.flags[..i].iter().any(|o| o.flag == f.flag) {
                return Err(format!("flag {} is there twice", f.flag));
            }
            match (def.values.is_empty(), f.value.as_deref()) {
                (true, None) => {}
                (true, Some(_)) => return Err(format!("flag {} takes no value", f.flag)),
                (false, Some(v)) if def.values.contains(&v) => {}
                (false, v) => return Err(format!("flag {} takes one of {} (not {})", f.flag, def.values.join(", "), v.unwrap_or("nothing"))),
            }
        }
        let names = env_table(self.tool);
        if self.env.len() > 8 {
            return Err("at most 8 environment names".into());
        }
        for (i, n) in self.env.iter().enumerate() {
            if !names.contains(&n.as_str()) || super::env::never(n) {
                return Err(format!("environment name '{n}' is not one {} may pass ({})", self.tool.label(), if names.is_empty() { "it has none".to_string() } else { names.join(", ") }));
            }
            if self.env[..i].contains(n) {
                return Err(format!("environment name {n} is there twice"));
            }
        }
        if self.mode == CoderMode::Research {
            return Err("mode research is KAgent's own profile only (claude-research): its command and tools are fixed".into());
        }
        if self.skip_permissions && self.mode != CoderMode::Edit {
            return Err("skipPermissions needs mode edit: a plan profile changes nothing".into());
        }
        Ok(())
    }

    /// The words appended to the tool's command: the flags and their values, nothing else.
    pub fn argv(&self) -> Vec<String> {
        self.flags.iter().flat_map(|f| std::iter::once(f.flag.clone()).chain(f.value.clone())).collect()
    }

    /// The variables a run passes on: the names of the table whose value `get` finds (the daemon's own; never a value of the profile).
    pub fn env_pairs(&self, get: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
        self.env.iter().filter(|n| env_table(self.tool).contains(&n.as_str()) && !super::env::never(n)).filter_map(|n| get(n).map(|v| (n.clone(), v))).collect()
    }

    pub fn as_profile(&self) -> CoderProfile {
        CoderProfile { name: self.name.clone(), description: self.description.trim().to_string(), tool: self.tool, mode: self.mode, model: self.model.clone(), skip_permissions: self.skip_permissions }
    }
}

/// A file that is not a valid profile, with the reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Invalid {
    pub file: String,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct Loaded {
    pub profiles: Vec<OwnerProfile>,
    pub invalid: Vec<Invalid>,
}

/// `<config>/coders`: read for a second, written one at a time.
pub struct Store {
    dir: PathBuf,
    cache: Mutex<Option<(Instant, Arc<Loaded>)>>,
    pub lock: Mutex<()>,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, cache: Mutex::new(None), lock: Mutex::new(()) }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.json"))
    }

    /// The valid files and the others with their reasons; `shipped` are the shipped names (a file cannot take one).
    pub fn load(&self, shipped: &[String]) -> Arc<Loaded> {
        if let Some((at, loaded)) = &*self.cache.lock().unwrap() {
            if at.elapsed() < Duration::from_secs(1) {
                return loaded.clone();
            }
        }
        let mut out = Loaded::default();
        let mut files: Vec<PathBuf> = std::fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        files.sort();
        for path in files {
            let file = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if file.starts_with('.') || !file.ends_with(".json") {
                continue;
            }
            match read_one(&path, &file, shipped) {
                Ok(p) if out.profiles.len() < MAX_PROFILES => out.profiles.push(p),
                Ok(_) => out.invalid.push(Invalid { file, reason: format!("more than {MAX_PROFILES} profiles") }),
                Err(reason) => out.invalid.push(Invalid { file, reason }),
            }
        }
        let loaded = Arc::new(out);
        *self.cache.lock().unwrap() = Some((Instant::now(), loaded.clone()));
        loaded
    }

    /// Write the profile (the caller holds `lock` and has checked it).
    pub fn save(&self, p: &OwnerProfile) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let text = serde_json::to_vec_pretty(p).map_err(std::io::Error::other)?;
        kagent_core::atomic::write_with(&self.path(&p.name), &text, kagent_core::atomic::Options::PRIVATE_SYNCED)?;
        *self.cache.lock().unwrap() = None;
        Ok(())
    }

    pub fn delete(&self, name: &str) -> std::io::Result<()> {
        std::fs::remove_file(self.path(name))?;
        *self.cache.lock().unwrap() = None;
        Ok(())
    }
}

fn read_one(path: &Path, file: &str, shipped: &[String]) -> Result<OwnerProfile, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err("not a plain file under 16 KB".into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let p: OwnerProfile = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if format!("{}.json", p.name) != file {
        return Err(format!("the file name is not the profile's name '{}'", p.name));
    }
    p.validate(shipped)?;
    Ok(p)
}
