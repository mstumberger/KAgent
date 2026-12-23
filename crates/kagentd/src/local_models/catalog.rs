//! The llama.cpp entries of the shipped list (local-models.md section 13B): the id is a Hub repository and a file, the measured flags
//! are the model's defaults in the router's presets. Every entry is DATA: it is checked before any part of it reaches a path, a preset
//! or a request, and one that fails is left out of the list.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::fit::Entry;
use super::hub::repo::valid_repo_id;
use super::presets::Defaults;
use super::{library, LocalModels};

/// The most shards a split model of the list may have.
const MAX_PARTS: u32 = 64;

/// A model's measured flags: the keys of the presets file the fit does not compute (local-models.md section 13.2), named as the keys.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Flags {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_type_k: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_type_v: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flash_attn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub override_tensor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lazy_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_size: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ubatch_size: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_draft_n_max: Option<u32>,
}

impl Flags {
    /// The presets' defaults of the model.
    pub fn defaults(&self) -> Defaults {
        Defaults {
            cache_type_k: self.cache_type_k.clone(),
            cache_type_v: self.cache_type_v.clone(),
            threads: self.threads,
            flash_attn: self.flash_attn.clone(),
            override_tensor: self.override_tensor.clone(),
            load_mode: self.load_mode.clone(),
            lazy_mode: self.lazy_mode.clone(),
            batch_size: self.batch_size,
            ubatch_size: self.ubatch_size,
            reasoning: self.reasoning.clone(),
            spec_type: self.spec_type.clone(),
            spec_draft_n_max: self.spec_draft_n_max,
        }
    }

    /// These flags with every key `over` sets taken from `over`.
    pub fn overlaid(&self, over: &Flags) -> Flags {
        Flags {
            cache_type_k: over.cache_type_k.clone().or_else(|| self.cache_type_k.clone()),
            cache_type_v: over.cache_type_v.clone().or_else(|| self.cache_type_v.clone()),
            threads: over.threads.or(self.threads),
            flash_attn: over.flash_attn.clone().or_else(|| self.flash_attn.clone()),
            override_tensor: over.override_tensor.clone().or_else(|| self.override_tensor.clone()),
            load_mode: over.load_mode.clone().or_else(|| self.load_mode.clone()),
            lazy_mode: over.lazy_mode.clone().or_else(|| self.lazy_mode.clone()),
            batch_size: over.batch_size.or(self.batch_size),
            ubatch_size: over.ubatch_size.or(self.ubatch_size),
            reasoning: over.reasoning.clone().or_else(|| self.reasoning.clone()),
            spec_type: over.spec_type.clone().or_else(|| self.spec_type.clone()),
            spec_draft_n_max: over.spec_draft_n_max.or(self.spec_draft_n_max),
        }
    }

    fn texts(&self) -> [Option<&str>; 8] {
        [&self.cache_type_k, &self.cache_type_v, &self.flash_attn, &self.override_tensor, &self.load_mode, &self.lazy_mode, &self.reasoning, &self.spec_type].map(|v| v.as_deref())
    }
}

/// `author/repo` and the file's path in it, from an id `author/repo/<path of the file>`.
pub fn hub_name(id: &str) -> Option<(&str, &str)> {
    let (author, rest) = id.split_once('/')?;
    let (name, file) = rest.split_once('/')?;
    (!author.is_empty() && !name.is_empty() && !file.is_empty()).then(|| (&id[..author.len() + 1 + name.len()], file))
}

/// `(stem with its folder, part, of, tail)` of a shard name `<stem>-00001-of-00004.gguf`; `tail` is `00004.gguf`.
fn shard_of(file: &str) -> Option<(&str, u32, u32, &str)> {
    let (rest, tail) = file.rsplit_once("-of-")?;
    let (stem, part) = rest.rsplit_once('-')?;
    let of = tail.strip_suffix(".gguf")?;
    let digits = |s: &str| s.len() == 5 && s.chars().all(|c| c.is_ascii_digit());
    (digits(part) && digits(of)).then(|| (stem, part.parse().unwrap_or(0), of.parse().unwrap_or(0), tail))
}

/// The repository paths of every file of a model: each shard of a split model named by its first, or the one file.
pub fn files(file: &str) -> Vec<String> {
    match shard_of(file) {
        Some((stem, 1, of, tail)) if (1..=MAX_PARTS).contains(&of) => (1..=of).map(|k| format!("{stem}-{k:05}-of-{tail}")).collect(),
        _ => vec![file.to_string()],
    }
}

/// Where each file of the model goes under the models folder (local-models.md section 9).
pub fn dests(dir: &Path, repo: &str, file: &str) -> Result<Vec<PathBuf>, String> {
    files(file).iter().map(|f| library::dest_path(dir, repo, f)).collect()
}

fn plain(s: &str, max: usize, extra: &[char]) -> bool {
    !s.is_empty() && s.len() <= max && s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
}

/// Whether an entry of the list may be offered (local-models.md section 13B.1). The reason in words when it may not.
pub fn check(e: &Entry) -> Result<(), String> {
    if !e.is_llama() {
        return match (&e.needs, &e.flags, &e.cuda_flags) {
            (None, None, None) => Ok(()),
            _ => Err(format!("{}: only a llama entry has needs or flags", e.id)),
        };
    }
    let (repo, file) = hub_name(&e.id).ok_or_else(|| format!("{}: the id is not author/repository/file", e.id))?;
    if !valid_repo_id(repo) {
        return Err(format!("{}: {repo} is not a repository", e.id));
    }
    if !file.ends_with(".gguf") {
        return Err(format!("{}: only .gguf files", e.id));
    }
    for part in file.split('/') {
        library::safe_part(part).map_err(|why| format!("{}: {why}", e.id))?;
    }
    if shard_of(file).is_some_and(|(_, part, of, _)| part != 1 || !(1..=MAX_PARTS).contains(&of)) {
        return Err(format!("{}: a split model is named by its first part", e.id));
    }
    dests(Path::new("/m"), repo, file).map_err(|why| format!("{}: {why}", e.id))?;
    if !e.needs.as_deref().is_some_and(|n| plain(n, 40, &[' ', '.'])) {
        return Err(format!("{}: needs is missing or has characters other than letters, digits, spaces and dots", e.id));
    }
    if !(1..=262_144).contains(&e.context) {
        return Err(format!("{}: the context is not between 1 and 262144", e.id));
    }
    // Both sets of flags are data and are checked the same way: the CUDA ones reach the presets of a CUDA build only, but they are checked always.
    for flags in [e.flags.clone().unwrap_or_default(), e.cuda_flags.clone().unwrap_or_default()] {
        if let Some(bad) = flags.texts().into_iter().flatten().find(|v| !plain(v, 64, &['_', '=', ',', '.', '-'])) {
            return Err(format!("{}: the flag value {:?} has characters a preset does not take", e.id, bad.escape_debug().to_string()));
        }
        for (what, n) in [("batch-size", flags.batch_size), ("ubatch-size", flags.ubatch_size)] {
            if n.is_some_and(|n| !(1..=65_536).contains(&n)) {
                return Err(format!("{}: {what} is not between 1 and 65536", e.id));
            }
        }
    }
    Ok(())
}

/// A file of the library that is the first file of a llama entry: its flags and context for the presets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogFile {
    pub path: PathBuf,
    pub defaults: Defaults,
    pub ctx: u64,
}

impl LocalModels {
    /// The places of the llama entries' first files under the models folder now, each with its flags and context. `cuda`: the active build is
    /// a CUDA one, so the flags measured on CUDA are added (local-models.md section 13B.1).
    pub(crate) fn catalog_files(&self, cuda: bool) -> Vec<CatalogFile> {
        let dir = self.models_dir();
        self.list
            .iter()
            .filter(|e| e.is_llama())
            .filter_map(|e| {
                let (repo, file) = hub_name(&e.id)?;
                let path = library::dest_path(&dir, repo, file).ok()?;
                Some(CatalogFile { path, defaults: e.flags_for(cuda).defaults(), ctx: e.context })
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests_catalog.rs"]
mod tests;
