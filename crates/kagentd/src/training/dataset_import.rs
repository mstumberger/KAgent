//! The import of a run's datasets (training.md section 18.4, security work): before the teacher's cells, from the run's own record of each
//! dataset (`sources.json`, written at Start), never the registry. Every check of Start runs again on the files as they are now: the place,
//! no link, the licence rule with the setting as it is now, and the SHA-256 of the bytes read, which must equal the record's. The rows go
//! to a staging file first and reach `samples.jsonl` only when every hash matched; a failure imports nothing from that dataset.

use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::dataset_rows::{each_row_in, RowDrop};
use super::datasets::{licence_now, DataFile};
use super::taxonomy::instruction_hash;
use super::types::{Cell, RunConfig, Sample};
use super::Training;

/// A dataset as the run recorded it at Start.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recorded {
    pub id: String,
    pub name: String,
    pub path: String,
    pub files: Vec<DataFile>,
    pub licence: Option<String>,
    pub licence_from: Option<String>,
    /// Hub data (datasets.md section 8): its rows are validated only in the strict sandbox.
    #[serde(default)]
    pub hub: bool,
}

#[derive(Deserialize)]
pub(crate) struct SourcesFile {
    #[serde(default)]
    pub(crate) datasets: Vec<Recorded>,
}

/// A reader that hashes every byte it gives.
struct Hashing<R> {
    inner: R,
    hash: Sha256,
}

impl<R: Read> Read for Hashing<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hash.update(&buf[..n]);
        Ok(n)
    }
}

/// Why a dataset is not imported now: the `dropped` reason and the words of the log.
type Refused = (&'static str, String);

/// The checks of the place, the files and the licence, on the disk as it is now. The files to read, or why not.
fn check_now(r: &Recorded, allow_unknown: bool) -> Result<Vec<(PathBuf, String)>, Refused> {
    let path = Path::new(&r.path);
    if super::code_source::protected(path) {
        return Err(("dataset: protected", "it is a protected place now".into()));
    }
    let canonical = std::fs::canonicalize(path).map_err(|_| ("dataset: changed", "it is gone".to_string()))?;
    if canonical != path {
        return Err(("dataset: link", "its path leads elsewhere now".into()));
    }
    let root = if canonical.is_dir() { canonical.clone() } else { canonical.parent().map(Path::to_path_buf).unwrap_or_default() };
    let mut files = Vec::new();
    for f in &r.files {
        let p = root.join(&f.rel);
        let meta = std::fs::symlink_metadata(&p).map_err(|_| ("dataset: changed", format!("{} is gone", f.rel)))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(("dataset: link", format!("{} is no longer a plain file", f.rel)));
        }
        let real = std::fs::canonicalize(&p).map_err(|_| ("dataset: changed", format!("{} is gone", f.rel)))?;
        if !real.starts_with(&root) {
            return Err(("dataset: link", format!("{} leads outside the dataset", f.rel)));
        }
        if super::code_source::protected(&real) {
            return Err(("dataset: protected", format!("{} is in a protected place", f.rel)));
        }
        files.push((real, f.sha256.clone()));
    }
    let owner = r.licence_from.as_deref() == Some("owner") && r.licence.is_some();
    if !owner && licence_now(&canonical).is_none() && !allow_unknown {
        return Err(("dataset: licence", "it has no known licence now and datasets without one are not allowed".into()));
    }
    Ok(files)
}

/// The normalised hashes of the instructions and solutions a dataset row must not repeat: the held-out samples already in the run and the
/// evaluation's general tasks (training.md section 18.4).
fn held_hashes(samples: &[Sample]) -> HashSet<String> {
    let mut out = HashSet::new();
    for s in samples.iter().filter(|s| s.cell.heldout) {
        out.insert(instruction_hash(&s.instruction));
        out.insert(instruction_hash(&s.solution));
    }
    for t in super::eval::general() {
        out.insert(instruction_hash(&t.instruction));
        out.insert(instruction_hash(&t.solution));
    }
    out
}

/// What every dataset of one import reads against.
struct Ctx<'a> {
    hub: &'a Training,
    id: &'a str,
    existing: HashSet<&'a str>,
    held: HashSet<String>,
}

/// What one dataset gave: the rows kept (with those already in `samples.jsonl`), the rows written now, and the drops by reason.
struct Outcome {
    kept: u32,
    added: u32,
    drops: BTreeMap<String, u32>,
}

/// Before the teacher's cells: each dataset of the run gives its first `max` usable rows as samples (`d<5 digits>`, never held out, not
/// counted toward the teacher's target). A dataset already in the state's `importedDatasets` is not read again; a resumed run skips a row
/// whose id is in `samples.jsonl`.
pub(super) fn import(hub: &Training, id: &str, config: &RunConfig, samples: &[Sample], seen: &mut HashSet<String>) {
    if config.datasets.is_empty() {
        return;
    }
    let done = hub.state(id).map(|s| s.imported_datasets).unwrap_or_default();
    let recorded: Vec<Recorded> = std::fs::read_to_string(hub.store.file(id, "sources.json")).ok().and_then(|t| serde_json::from_str::<SourcesFile>(&t).ok()).map(|f| f.datasets).unwrap_or_default();
    let allow = hub.settings.read().unwrap().training_config().allow_unknown_licence;
    let ctx = Ctx { hub, id, existing: samples.iter().map(|s| s.id.as_str()).collect(), held: held_hashes(samples) };
    for (i, rd) in config.datasets.iter().enumerate() {
        if done.contains(&rd.id) {
            continue;
        }
        let result = match recorded.iter().find(|r| r.id == rd.id) {
            None => Err(("dataset: changed", "the run has no record of it".to_string())),
            Some(r) => check_now(r, allow).and_then(|files| read(&ctx, r, &files, (i as u32, rd.max), seen)),
        };
        let name = recorded.iter().find(|r| r.id == rd.id).map_or(rd.id.clone(), |r| r.name.clone());
        let staging = hub.store.file(id, &format!("import-{}.jsonl", rd.id));
        let _ = std::fs::remove_file(&staging);
        let (kept, drops) = match result {
            Ok(o) => {
                hub.store.log(id, &format!("imported {} rows of the dataset {name} ({} read now)", o.kept, o.added));
                (o.kept, o.drops)
            }
            Err((reason, why)) => {
                hub.store.log(id, &format!("nothing imported from the dataset {name}: {why}"));
                (0, BTreeMap::from([(reason.to_string(), 1)]))
            }
        };
        // The counts and the record of the finished import in one write: a resume neither reads it again nor counts it twice.
        hub.update(id, |s| {
            s.counts.imported += kept;
            s.counts.train += kept;
            for (k, n) in &drops {
                *s.counts.dropped.entry(k.clone()).or_default() += n;
            }
            s.imported_datasets.push(rd.id.clone());
        });
    }
}

/// The rows of one dataset into its staging file, hashing every byte read; then, when every file's hash equals the record's, into
/// `samples.jsonl`.
/// `(i, max)`: the dataset's place in the run (its ids start at `i * 20000`) and how many rows it gives.
fn read(ctx: &Ctx, r: &Recorded, files: &[(PathBuf, String)], (i, max): (u32, u32), seen: &mut HashSet<String>) -> Result<Outcome, Refused> {
    let (hub, id) = (ctx.hub, ctx.id);
    let cant = |e: std::io::Error| ("dataset: changed", format!("it could not be read ({e})"));
    let staging = hub.store.file(id, &format!("import-{}.jsonl", r.id));
    let mut out = std::io::BufWriter::new(std::fs::File::create(&staging).map_err(cant)?);
    let base = i * super::sources_config::MAX_ROWS;
    let (mut kept, mut added, mut drops) = (0u32, 0u32, BTreeMap::<String, u32>::new());
    let mut fresh = HashSet::new();
    let source = format!("dataset:{}", r.id);
    for (path, want) in files {
        if kept >= max {
            break;
        }
        let mut reader = Hashing { inner: std::fs::File::open(path).map_err(cant)?, hash: Sha256::new() };
        let json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
        let mut failed = None;
        each_row_in(&mut reader, json, |row| {
            if kept >= max {
                return false;
            }
            let row = match row {
                Ok(row) => row,
                Err(d) => {
                    *drops.entry(if d == RowDrop::Secret { "dataset: secret" } else { "dataset: schema" }.into()).or_default() += 1;
                    return true;
                }
            };
            let sid = format!("d{:05}", base + kept);
            if ctx.existing.contains(sid.as_str()) {
                kept += 1;
                return true;
            }
            if ctx.held.contains(&instruction_hash(&row.instruction)) || ctx.held.contains(&instruction_hash(&row.solution)) {
                *drops.entry("dataset: held-out".into()).or_default() += 1;
                return true;
            }
            let hash = instruction_hash(&row.instruction);
            if seen.contains(&hash) || !fresh.insert(hash.clone()) {
                *drops.entry("dataset: duplicate".into()).or_default() += 1;
                return true;
            }
            let cell = Cell { index: base + kept, concept: "dataset".into(), task_type: "implement".into(), difficulty: String::new(), domain: String::new(), heldout: false };
            let sample = Sample { id: sid, cell, instruction: row.instruction, solution: row.solution, explanation: row.explanation, tests: row.tests, hash, source: source.clone() };
            match serde_json::to_string(&sample).map(|l| writeln!(out, "{l}")) {
                Ok(Ok(())) => {
                    kept += 1;
                    added += 1;
                    true
                }
                Ok(Err(e)) => {
                    failed = Some(e);
                    false
                }
                Err(_) => true,
            }
        })
        .map_err(cant)?;
        if let Some(e) = failed {
            return Err(cant(e));
        }
        // The rest of the file after the last row taken: the hash covers every byte of it.
        std::io::copy(&mut reader, &mut std::io::sink()).map_err(cant)?;
        if format!("{:x}", reader.hash.finalize()) != *want {
            return Err(("dataset: changed", "its files changed since Start (a SHA-256 differs)".into()));
        }
    }
    out.flush().map_err(cant)?;
    drop(out);
    // A line at a time: the staging file is never held whole.
    for line in std::io::BufRead::lines(std::io::BufReader::new(std::fs::File::open(&staging).map_err(cant)?)) {
        let Ok(sample) = serde_json::from_str::<Sample>(&line.map_err(cant)?) else { continue };
        hub.store.append(id, "samples.jsonl", &sample).map_err(cant)?;
    }
    seen.extend(fresh);
    Ok(Outcome { kept, added, drops })
}
