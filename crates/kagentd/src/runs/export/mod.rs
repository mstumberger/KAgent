//! The export of a run (workflows.md section 33): the run's files are collected (`collect.rs`), each passes the scrub (`scrub.rs`), and
//! the manifest lists every one with its size and hash. `tar.rs` packs them, `http.rs` is the owner's route.

mod collect;
mod forms;
pub mod http;
mod identity;
pub(super) mod left_out;
mod scrub;
mod tar;

#[cfg(test)]
mod tests;
mod urls;

use std::collections::BTreeSet;
use std::path::Path;

use chrono::{DateTime, Utc};
use kagent_core::session::SessionStore;
use kagent_core::workflow::Run;
use serde::Serialize;

use crate::runs::http::Redactor;
use collect::Body;
pub use scrub::{CleanPath, Scrubbed};
use scrub::{Clean, Digest, Scrubber};

#[derive(Serialize)]
pub struct FileRow {
    path: CleanPath,
    role: &'static str,
    step: Option<&'static str>,
    task: Option<Clean>,
    attempt: Option<u32>,
    round: Option<u32>,
    writer: Clean,
    bytes: usize,
    sha256: Digest,
}

#[derive(Serialize)]
pub struct Missing {
    session: Clean,
    role: &'static str,
    what: Clean,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Redaction {
    scrubbed: usize,
    withheld: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    format: &'static str,
    version: u32,
    run: Clean,
    workflow: Clean,
    state: Clean,
    partial: bool,
    exported_at: DateTime<Utc>,
    engine: &'static str,
    files: Vec<FileRow>,
    not_recorded: Vec<Missing>,
    left_out: Vec<Missing>,
    redaction: Redaction,
}

/// What an export reads besides the run.
pub struct Sources<'a> {
    /// `<data>/runs/<id>`.
    pub run_dir: &'a Path,
    pub sessions: &'a SessionStore,
    pub redact: Option<Redactor>,
    /// Values removed wherever they stand (the key that signs the pins).
    pub secrets: Vec<String>,
    pub identity: identity::Identity,
    pub now: DateTime<Utc>,
}

/// The files of the archive, each under the run's folder, the manifest first.
pub async fn build(run: &Run, sources: Sources<'_>) -> std::io::Result<Vec<(CleanPath, Scrubbed)>> {
    let collected = collect::collect(run, sources.run_dir, sources.sessions, collect::MAX_TOTAL).await;
    let mut scrubber = Scrubber::new(sources.redact, sources.secrets).with_identity(sources.identity);
    let top = scrubber.folder(&run.id);
    let mut taken = BTreeSet::from([Scrubber::manifest_path()]);
    let (mut files, mut entries, mut scrubbed) = (Vec::new(), Vec::new(), 0);
    for item in collected.items {
        scrubber.took_something();
        let folders: Vec<&str> = item.folders.iter().map(String::as_str).collect();
        let path = scrubber.path(&folders, &item.stem, item.extension, &mut taken);
        let body = match item.body {
            Body::Json(v) => scrubber.json(v).map_err(std::io::Error::other)?,
            Body::Text(t) => scrubber.text(&t),
        };
        let task = item.task.as_deref().map(|t| scrubber.clean(t));
        let writer = scrubber.clean(&item.writer);
        scrubbed += usize::from(scrubber.took_something());
        files.push(FileRow { path: path.clone(), role: item.role, step: item.step, task, attempt: item.attempt, round: item.round, writer, bytes: body.bytes().len(), sha256: body.digest() });
        entries.push((path.under(&top), body));
    }
    let mut about = |rows: Vec<collect::Note>| rows.into_iter().map(|m| Missing { session: scrubber.clean(&m.session), role: m.role, what: scrubber.clean(&m.what) }).collect();
    let (not_recorded, left_out) = (about(collected.not_recorded), about(collected.left_out));
    let manifest = Manifest {
        format: "kagent-run-export",
        version: 1,
        run: scrubber.clean(&run.id),
        workflow: scrubber.clean(&run.workflow),
        state: scrubber.clean(run.state.word()),
        partial: !run.state.is_final(),
        exported_at: sources.now,
        engine: env!("CARGO_PKG_VERSION"),
        files,
        not_recorded,
        left_out,
        redaction: Redaction { scrubbed, withheld: collected.withheld },
    };
    let body = Scrubber::manifest(&manifest).map_err(std::io::Error::other)?;
    entries.insert(0, (Scrubber::manifest_path().under(&top), body));
    Ok(entries)
}
