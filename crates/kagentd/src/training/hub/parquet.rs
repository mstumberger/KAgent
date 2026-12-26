//! The Parquet reader (datasets.md section 8, security work): KAgent's own script (`training/data/parquet_rows.py`, embedded here, never
//! taken from a dataset) run by the training environment's Python with `-I` inside the strict sandbox (bwrap): no network, 2048 MB, 16 tasks,
//! 30 minutes a file, a fresh work folder holding only the script and the output, the one input file bound read-only at `INPUT` (no link and
//! no copy of it), the environment as the read-only toolchain. The
//! script writes its rows to a file of the work folder (the sandbox keeps only the last 200 KB of standard output); the daemon reads that
//! file again with its own bounds, as untrusted data, and writes the rows itself. The sandbox is never loosened to make it run.

use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use serde_json::{Map, Value};

use super::prepare::{mapped, RowsOut, Tally, BYTE_BUDGET, ROW_BUDGET};
use super::types::Mapping;
use super::{formats, HubDatasets};
use crate::training::dataset_rows::{each_object_in, MAX_LINE};
use crate::training::sandbox::{self, Job, Output, Probe};

pub const SCRIPT: &str = include_str!("../data/parquet_rows.py");
pub const NO_ENV: &str = "set up the training environment first: it reads Parquet";
pub const NO_PYARROW: &str = "the training environment has no pyarrow";
const TIMEOUT: Duration = Duration::from_secs(30 * 60);
const MEMORY_MB: u32 = 2048;
const TASKS: u32 = 16;
/// The script's own output is read up to this (the rows are bounded again on the way in).
const OUT_CAP: u64 = 1024 * 1024 * 1024 + 1;
/// The script's exit when it stopped at a budget; its last line of standard output names it.
pub const STOPPED: i32 = 4;
/// Where the input file is inside the sandbox: bound read-only there, outside the writable work folder.
pub const INPUT: &str = "/input/data.parquet";

/// What the script may still write: rows, bytes, and the largest cell (a row with a larger mapped cell is dropped, as the daemon drops it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budgets {
    pub rows: u64,
    pub bytes: u64,
    pub cell: u64,
}

/// The budget the script's last line names (`budget rows` or `budget bytes`); its words are never shown, only mapped to KAgent's own.
pub fn said_budget(stdout: &str) -> &'static str {
    match stdout.lines().rev().find(|l| !l.trim().is_empty()).map(str::trim) {
        Some("budget bytes") => BYTE_BUDGET,
        _ => ROW_BUDGET,
    }
}

pub type Probing = Arc<dyn Fn() -> BoxFuture<'static, Probe> + Send + Sync>;
/// A job with its read-only input files (the host path and the place inside).
pub type Running = Arc<dyn Fn(Probe, Job, Vec<(PathBuf, String)>) -> BoxFuture<'static, Output> + Send + Sync>;

/// How the reader finds the sandbox and runs a job: the validator's cached probe and `sandbox::run` (a test gives its own).
#[derive(Clone)]
pub struct Helper {
    pub probe: Probing,
    pub run: Running,
}

impl Helper {
    pub fn sandboxed(training: Arc<crate::training::Training>) -> Self {
        let probe: Probing = Arc::new(move || {
            let t = training.clone();
            Box::pin(async move { t.probes.get().await })
        });
        // Hub data: the strict sandbox only (bwrap); under the unshare fallback nothing starts.
        let run: Running = Arc::new(|probe, job, ro| Box::pin(async move { sandbox::run_strict(&probe, &job, &ro).await }));
        Self { probe, run }
    }
}

/// Whether the environment holds pyarrow: a `pyarrow` folder in a `site-packages` of its `lib/python3*` (read, never imported here).
pub fn has_pyarrow(env: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(env.join("lib")) else { return false };
    rd.flatten().any(|e| e.file_name().to_string_lossy().starts_with("python3") && e.path().join("site-packages/pyarrow").is_dir())
}

/// The job of one file: the environment's Python (inside the sandbox, at the toolchain place) on the script and the input of the work folder.
/// The places are bwrap's: the job runs in the strict sandbox only. The budgets are numbers in argv, never through a shell.
pub fn job(work: &Path, env: &Path, m: &Mapping, b: Budgets) -> Job {
    let p = sandbox::Mechanism::Bwrap.points();
    let col = |c: &Option<String>| c.clone().unwrap_or_else(|| "-".into());
    let argv = vec![format!("{}/bin/python", p.toolchain), "-I".into(), format!("{}/parquet_rows.py", p.work), INPUT.to_string(), format!("{}/out.jsonl", p.work), m.instruction.clone(), m.solution.clone(), col(&m.tests), col(&m.explanation), b.rows.to_string(), b.bytes.to_string(), b.cell.to_string()];
    let env_vars = [("PATH", format!("{}/bin:/usr/bin:/bin", p.toolchain)), ("HOME", p.work.to_string()), ("LANG", "C.UTF-8".into()), ("PYTHONDONTWRITEBYTECODE", "1".into()), ("PYTHONUNBUFFERED", "1".into()), ("TMPDIR", "/tmp".into())];
    Job { argv, work: work.to_path_buf(), target: None, toolchain: Some(env.to_path_buf()), env: env_vars.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(), timeout: TIMEOUT, memory_mb: MEMORY_MB, tasks_max: TASKS }
}

/// The work folder of one job, removed when the job ends, whatever happens.
struct Work(PathBuf);

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The script's output file, opened only when it is a plain file of the work folder that is not a link (the job has ended: nothing changes it).
fn open_out(path: &Path) -> Result<std::fs::File, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| "the Parquet reader wrote no rows".to_string())?;
    if !meta.file_type().is_file() || meta.nlink() != 1 {
        return Err("the Parquet reader's output is not a plain file: it is not read".into());
    }
    let f = std::fs::File::open(path).map_err(|e| format!("the Parquet reader's output cannot be read ({e})"))?;
    let now = f.metadata().map_err(|e| e.to_string())?;
    if (now.dev(), now.ino()) != (meta.dev(), meta.ino()) {
        return Err("the Parquet reader's output changed: it is not read".into());
    }
    Ok(f)
}

/// The script's keys back to the registry's field names; extra keys are dropped, a value that is not a string drops the row.
fn named(v: &Map<String, Value>, m: &Mapping) -> Option<Map<String, Value>> {
    let mut by_column = Map::new();
    for (key, column) in [("i", Some(&m.instruction)), ("s", Some(&m.solution)), ("t", m.tests.as_ref()), ("e", m.explanation.as_ref())] {
        if let (Some(c), Some(x)) = (column, v.get(key)) {
            by_column.insert(c.clone(), x.clone());
        }
    }
    mapped(&by_column, m)
}

impl HubDatasets {
    /// Why Parquet cannot be read now, if it cannot: the environment, pyarrow, and the strict sandbox (bwrap; the unshare fallback is refused).
    pub(crate) async fn parquet_ready(&self) -> Result<(), String> {
        if self.training.env_python().is_none() {
            return Err(NO_ENV.into());
        }
        if !has_pyarrow(&self.training.env_dir()) {
            return Err(NO_PYARROW.into());
        }
        let probe = (self.helper.probe)().await;
        sandbox::strict(&probe).map(|_| ())
    }

    /// One Parquet file into its rows file. The input is admitted by the models folder's guard (inside the folder, no link on the way), then
    /// bound read-only into the sandbox at `INPUT`: the verified file cannot be changed by the job, and nothing is copied to another disk. The
    /// file work (the guard's walk, the work folder, reading up to 1 GB of output, writing the rows) runs on the blocking pool.
    pub(crate) async fn parquet_file(&self, input: &Path, folder: &Path, data_path: &str, m: &Mapping, t: &mut Tally) -> Result<(), String> {
        let shown = formats::shown_path(data_path);
        // The strict sandbox first, before the file is handed to anything: bwrap or nothing.
        let probe = (self.helper.probe)().await;
        sandbox::strict(&probe)?;
        let root = self.lm.models_root().map_err(|u| u.to_string())?;
        let (input, base) = (input.to_path_buf(), self.training.store.root.join("work"));
        let (admitted, work) = tokio::task::spawn_blocking(move || set_up(&root, &input, &base)).await.map_err(|e| format!("the reading stopped ({e})"))??;
        let caps = self.caps;
        let budgets = Budgets { rows: (caps.rows as u64).saturating_sub(t.written), bytes: caps.bytes.saturating_sub(t.bytes), cell: MAX_LINE as u64 };
        let job = job(&work.0, &self.training.env_dir(), m, budgets);
        let out = (self.helper.run)(probe, job, vec![(admitted.real.clone(), INPUT.to_string())]).await;
        drop(admitted);
        let verdict = verdict(&out, &shown);
        let (folder, data_path, m, mut tally) = (folder.to_path_buf(), data_path.to_string(), m.clone(), *t);
        let after = tokio::task::spawn_blocking(move || {
            let read = verdict.and_then(|cut| read_out(&work.0, &folder, &data_path, &m, &mut tally, caps, cut));
            drop(work);
            read.map(|()| tally)
        })
        .await
        .map_err(|e| format!("the reading stopped ({e})"))??;
        *t = after;
        Ok(())
    }
}

/// The work folder of one job and the admitted input (blocking: the guard's walk and the folders).
fn set_up(root: &kagent_core::models_folder::ModelsRoot, input: &Path, base: &Path) -> Result<(kagent_core::models_folder::Admitted, Work), String> {
    let admitted = root.admit(input, kagent_core::models_folder::Want::File).map_err(|r| r.to_string())?;
    match std::fs::create_dir(base) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("the reader's folder could not be made ({e})")),
    }
    // A new folder of its own (`create_dir` fails on a name that is there).
    let work = base.join(format!("ds-{:016x}", rand::random::<u64>()));
    std::fs::create_dir(&work).map_err(|e| format!("the reader's folder could not be made ({e})"))?;
    let work = Work(work);
    std::fs::write(work.0.join("parquet_rows.py"), SCRIPT).map_err(|e| format!("the reader could not be written ({e})"))?;
    Ok((admitted, work))
}

/// What the job's end means: a refusal in words, or the rows to read with the budget the script said it stopped at.
fn verdict(out: &Output, shown: &str) -> Result<Option<&'static str>, String> {
    if let Some(b) = &out.broken {
        return Err(format!("the sandbox did not start: {}", super::cells::clean_cut(b, 300)));
    }
    if out.timed_out {
        return Err(format!("the Parquet reader took more than 30 minutes on {shown}"));
    }
    // Stopped at a budget: the rows it wrote are read, and the item says where it was cut.
    let helper_cut = (out.code == Some(STOPPED)).then(|| said_budget(&out.stdout));
    if out.code != Some(0) && helper_cut.is_none() {
        let line = super::cells::clean_cut(out.stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no reason given"), 300);
        return Err(format!("{shown} could not be read: {line}"));
    }
    Ok(helper_cut)
}

/// The script's output read again with the daemon's own bounds into the rows file (blocking: up to 1 GB).
fn read_out(work: &Path, folder: &Path, data_path: &str, m: &Mapping, t: &mut Tally, caps: super::prepare::Caps, helper_cut: Option<&'static str>) -> Result<(), String> {
    let shown = formats::shown_path(data_path);
    let mut file = open_out(&work.join("out.jsonl"))?;
    let mut rows = RowsOut::create(folder, data_path).map_err(|e| format!("the rows of {shown} cannot be written ({e})"))?;
    let mut failed = None;
    let mut capped = (&mut file).take(OUT_CAP);
    each_object_in(&mut capped, false, |v| match v.as_ref().and_then(Value::as_object).and_then(|o| named(o, m)) {
        Some(row) => match rows.row(&row, t, caps) {
            Ok(go) => go,
            Err(e) => {
                failed = Some(e.to_string());
                false
            }
        },
        None => {
            t.dropped += 1;
            true
        }
    })
    .map_err(|e| format!("the Parquet reader's output cannot be read ({e})"))?;
    // The daemon's own caps hold whatever the script said (its count is never used).
    if t.written as usize >= caps.rows {
        t.stop(ROW_BUDGET);
    }
    if let Some(budget) = helper_cut {
        t.stop(budget);
    }
    if let Some(e) = failed {
        return Err(format!("the rows of {shown} cannot be written ({e})"));
    }
    rows.finish().map_err(|e| format!("the rows of {shown} cannot be written ({e})"))
}
