//! The cleanup groups of the Disk page (docs/specs/health.md section 7): developer caches, Docker and Podman, models, virtual machines
//! and old large files. Collected only when the owner (or the agent, read-only) asks for one group; removed only when the owner ticks
//! items and confirms. Nothing here runs by itself, nothing runs root, and the weekly check does not name this module.

pub mod browsers;
pub mod dev;
pub mod docker;
pub mod docker_parse;
pub mod dupes;
pub mod dupes_state;
pub mod guard;
pub mod model;
pub mod models;
pub mod oldfiles;
pub mod own_models;
pub mod remove;
pub mod render;
pub mod scan;
pub mod state;
pub mod vms;

#[cfg(test)]
mod samples;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_remove;
#[cfg(test)]
mod tests_more;
#[cfg(test)]
mod tests_browsers;
#[cfg(test)]
mod tests_own_models;
#[cfg(test)]
mod tests_dupes;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub use model::*;

use super::collect::{ExecRunner, Runner};
use super::procfs::Holders;
use super::Env;
use crate::platform::dirs::Dirs;
use crate::tool::ToolContext;

/// A time limit and a cancel flag, read between items and between directories.
#[derive(Clone)]
pub struct Budget {
    pub deadline: Instant,
    pub cancel: Arc<AtomicBool>,
}

impl Budget {
    pub fn new(secs: u64, cancel: Arc<AtomicBool>) -> Budget {
        Budget { deadline: Instant::now() + Duration::from_secs(secs), cancel }
    }
    /// Why the work must stop, if it must.
    pub fn stop(&self) -> Option<&'static str> {
        if self.cancel.load(Ordering::Relaxed) {
            Some("cancelled")
        } else if Instant::now() > self.deadline {
            Some("time limit")
        } else {
            None
        }
    }
    /// The deadline of one folder walk: the group's, or `secs` from now when that is sooner.
    pub fn within(&self, secs: u64) -> Instant {
        self.deadline.min(Instant::now() + Duration::from_secs(secs))
    }
}

/// What KAgent itself uses or owns: given by the daemon from its settings, so the core never reads them.
#[derive(Debug, Clone, Default)]
pub struct Keep {
    /// The model ids after `::` in every `<provider>::<model>` string of the settings.
    pub model_refs: Vec<String>,
    /// Every string of the settings, lowercase (a file of the models folder is in use when its name appears in one).
    pub settings_strings: Vec<String>,
    pub models_dir: PathBuf,
    /// Files outside `<models_dir>/kagent/` that KAgent's own records say it made (an install made before that folder existed): the only
    /// other files of the models folder that may be offered. Everything else there is another program's.
    pub own_files: Vec<PathBuf>,
    /// `<config>`, `<data>` and the default folders of KAgent: never offered anywhere.
    pub own_dirs: Vec<PathBuf>,
    pub ocr_root: Option<PathBuf>,
    /// `vision.images` is `textFirst` or `textOnly`.
    pub ocr_in_use: bool,
    /// The router's preset ids and their files (`<data>/models/preset-ids.json`): a file whose id a setting names is in use.
    pub presets: Vec<(String, PathBuf)>,
    /// The llama.cpp prompt cache (`<data>/prompt-cache`), listed and never offered.
    pub prompt_cache: Option<PathBuf>,
}

type KeepSource = Box<dyn Fn() -> Keep + Send + Sync>;
static KEEP_SOURCE: OnceLock<KeepSource> = OnceLock::new();

/// The daemon registers where `Keep` comes from, once at its start.
pub fn set_keep_source(f: impl Fn() -> Keep + Send + Sync + 'static) {
    let _ = KEEP_SOURCE.set(Box::new(f));
}

pub fn keep_now() -> Keep {
    KEEP_SOURCE.get().map(|f| f()).unwrap_or_default()
}

/// What the owner may set when asking for a listing.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Params {
    /// `dev`: idle days of a build folder (14 to 3650); `old`: days not read or changed (30 to 3650).
    pub days: Option<u32>,
    /// `old` and `vms`: the size from which a file is listed, in MB (50 to 100 000).
    pub min_mb: Option<u64>,
}

impl Params {
    pub fn check(&self, group: Group) -> Result<(), String> {
        let (lo, hi) = if group == Group::Dev { (14, 3650) } else { (30, 3650) };
        if let Some(d) = self.days {
            if !(lo..=hi).contains(&d) || !matches!(group, Group::Dev | Group::Old) {
                return Err(format!("days is {lo} to {hi} and only for the developer caches and the old files"));
            }
        }
        if let Some(m) = self.min_mb {
            if !(50..=100_000).contains(&m) || !matches!(group, Group::Old | Group::Vms) {
                return Err("minMb is 50 to 100000 and only for the old files and the virtual machines".into());
            }
        }
        Ok(())
    }
    pub fn dev_days(&self) -> i64 {
        self.days.unwrap_or(60) as i64
    }
    pub fn old_days(&self) -> i64 {
        self.days.unwrap_or(365) as i64
    }
    pub fn old_min_bytes(&self) -> u64 {
        self.min_mb.unwrap_or(500) * 1024 * 1024
    }
    pub fn vm_min_bytes(&self) -> u64 {
        self.min_mb.unwrap_or(1024) * 1024 * 1024
    }
}

/// Everything a collector or the remover needs; all of it injected, so tests run on temporary folders and fake programs.
#[derive(Clone)]
pub struct Cx {
    pub env: Env,
    pub dirs: Dirs,
    pub keep: Keep,
    pub runner: Arc<dyn Runner>,
    pub budget: Budget,
    pub params: Params,
}

impl Cx {
    /// This machine. `secs` is the group's deadline.
    pub fn real(ctx: &ToolContext, group: Group, params: Params, cancel: Arc<AtomicBool>) -> Cx {
        let env = super::real_env(ctx);
        Cx { dirs: Dirs::real(&env.home), env, keep: keep_now(), runner: Arc::new(ExecRunner::new(ctx)), budget: Budget::new(group.deadline_secs(), cancel), params }
    }

    pub fn holders(&self) -> Holders {
        Holders::read(&self.env.proc_root)
    }
}

/// Collect one group. The only entry to the collectors.
pub async fn list_group(group: Group, cx: &Cx) -> GroupList {
    let started = Instant::now();
    let mut list = match group {
        Group::Docker => docker::list(cx).await,
        Group::Models => models::list(cx).await,
        _ => {
            let c = cx.clone();
            tokio::task::spawn_blocking(move || match group {
                Group::Dev => dev::list(&c),
                Group::Vms => vms::list(&c),
                Group::Browsers => browsers::list(&c),
                _ => oldfiles::list(&c),
            })
            .await
            .unwrap_or_else(|e| GroupList::unavailable(group, format!("the collector stopped: {e}")))
        }
    };
    list.took_ms = started.elapsed().as_millis() as u64;
    list.listed_at = cx.env.now;
    if let (Some(why), false) = (cx.budget.stop(), list.partial) {
        list = list.cut(why);
    }
    list
}
