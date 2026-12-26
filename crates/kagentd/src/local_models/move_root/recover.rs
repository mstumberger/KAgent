//! A Move the daemon stopped in (models-folder.md section 8.1, the table "Recovery"): at the next start, after the port is bound and the
//! migration's recovery, every file of a journal with no end is brought to "not moved" or "moved", never neither. Recovery never hashes:
//! it removes a source only when the destination is the file that was placed before the stop (its device, inode and size) and the source
//! is still the file of the plan. The journal is data: a path in it outside the Move's own folders is refused and nothing is done with it.

use std::path::{Path, PathBuf};

use kagent_core::protocol::AgentEvent;

use super::journal::{self, temp_of, Entry, How, RunState, Step};
use super::plan::plain;
use super::step::{is_file_of, source_is_planned};
use super::super::migrate::journal as lock;
use super::super::LocalModels;

/// The folders a journal's paths may name: `to` under `<root>/kagent/`, `from` under the folder, the previous folder or `<data>/speech`,
/// `<data>/ocr` (outside `kagent/` of the folder).
struct Bounds {
    own: PathBuf,
    from: Vec<PathBuf>,
}

impl Bounds {
    fn below(p: &Path, base: &Path) -> bool {
        p.strip_prefix(base).is_ok_and(plain)
    }

    fn ok(&self, e: &Entry) -> bool {
        Self::below(&e.to, &self.own) && !e.from.starts_with(&self.own) && self.from.iter().any(|b| Self::below(&e.from, b))
    }
}

impl LocalModels {
    /// Recover the last Move when it has no end. Only while the folder it moved into is ready (else it is tried again at the next start
    /// and at the next Move: a stopped file is never decided on a disk that is not there).
    pub fn recover_moves(&self) {
        if lock::held_elsewhere(&self.dirs.data) {
            tracing::warn!("a migration lock is held by another running process: no Move is recovered");
            return;
        }
        let mut j = match journal::load(&self.dirs.data) {
            Ok(Some(j)) if j.ended_at.is_none() => j,
            Ok(_) => return,
            Err(e) => return tracing::warn!("the last Move is not recovered: {e}"),
        };
        let root = match self.models_root() {
            Ok(r) if r.path() == j.root => r,
            Ok(_) => return tracing::warn!("the last Move went into {}, which is not the models folder now: it is not recovered", j.root.display()),
            Err(u) => return tracing::warn!("the last Move is recovered when its folder is back: {u}"),
        };
        let mut from = vec![root.path().to_path_buf(), self.dirs.data.join("speech"), self.dirs.data.join("ocr")];
        if let Some(p) = kagent_core::models_folder::Pin::load(&self.previous_pin_file()) {
            from.push(p.path);
        }
        let bounds = Bounds { own: root.path().join(kagent_core::models_folder::scan::OWN), from };
        for e in j.files.iter_mut() {
            if e.state.is_final() || e.state == Step::Planned {
                continue;
            }
            if !bounds.ok(e) {
                e.state = Step::Failed;
                e.why = Some("the journal names a path outside the Move's folders: refused, nothing was done with it".into());
                continue;
            }
            self.recover_one(e);
        }
        j.state = RunState::Interrupted;
        j.ended_at = Some(chrono::Utc::now().to_rfc3339());
        j.error = Some("the daemon stopped during the Move: every file was brought back to moved or not moved".into());
        if let Err(e) = j.save(&self.dirs.data) {
            tracing::warn!("{e}");
        }
        let lockfile = lock::root(&self.dirs.data).join(lock::LOCK);
        if std::fs::symlink_metadata(&lockfile).is_ok() {
            let _ = std::fs::remove_file(&lockfile);
        }
        let moved = j.files.iter().filter(|f| f.state == Step::Recorded).count();
        let text = format!("The Move was stopped by the daemon's stop and recovered: {moved} of {} files are in the models folder; Move again for the rest.", j.files.len());
        tracing::info!("{text}");
        let _ = self.events.send(AgentEvent::keyed_notice("info", text, "local-models:move"));
    }

    fn recover_one(&self, e: &mut Entry) {
        let not_moved = |e: &mut Entry, why: &str| {
            e.state = Step::Planned;
            e.why = Some(why.into());
        };
        match e.state {
            Step::Linking if is_file_of(&e.to, (e.dev, e.ino), e.size_bytes) => self.recover_placed(e),
            Step::Linking => not_moved(e, "the daemon stopped before this file was moved"),
            Step::Copying | Step::Copied => {
                remove_temp(&e.to);
                not_moved(e, "the daemon stopped while this file was copied: the copy was removed, the file stays where it was");
            }
            Step::Verified => match (e.temp_dev, e.temp_ino) {
                (Some(d), Some(i)) if is_file_of(&e.to, (d, i), e.size_bytes) => {
                    remove_temp(&e.to);
                    self.recover_placed(e);
                }
                _ => {
                    remove_temp(&e.to);
                    not_moved(e, "the daemon stopped before the checked copy was put in place: it was removed, the file stays where it was");
                }
            },
            Step::Placed => self.recover_placed(e),
            Step::Duplicate if std::fs::symlink_metadata(&e.from).is_ok() => not_moved(e, "the daemon stopped before the second copy was removed: both are kept, Move again"),
            Step::Duplicate | Step::SourceGone => {
                self.move_records(&e.from, &e.to);
                e.state = Step::Recorded;
                e.why = None;
            }
            _ => {}
        }
    }

    /// The destination is the placed file: the source goes when it is still the planned file, then the records.
    fn recover_placed(&self, e: &mut Entry) {
        let id = match e.how {
            How::Rename => Some((e.dev, e.ino)),
            How::Copy => e.temp_dev.zip(e.temp_ino),
        };
        if !id.is_some_and(|id| is_file_of(&e.to, id, e.size_bytes)) {
            e.state = Step::Failed;
            e.why = Some("after the stop the destination is not the file that was placed: the source is kept".into());
            return;
        }
        if std::fs::symlink_metadata(&e.from).is_ok() {
            if !source_is_planned(e) {
                e.state = Step::Failed;
                e.why = Some("after the stop the source is not the planned file: both are kept".into());
                return;
            }
            if let Err(err) = std::fs::remove_file(&e.from) {
                e.state = Step::Failed;
                e.why = Some(format!("the source could not be removed ({err}): both are kept"));
                return;
            }
            if let Some(d) = e.from.parent() {
                let _ = journal::sync_dir(d);
            }
        }
        self.move_records(&e.from, &e.to);
        e.state = Step::Recorded;
        e.why = None;
    }
}

/// The temp of `to`, removed only when it is a regular file of its own.
fn remove_temp(to: &Path) {
    let t = temp_of(to);
    if std::fs::symlink_metadata(&t).is_ok_and(|m| m.file_type().is_file()) {
        let _ = std::fs::remove_file(&t);
    }
}
