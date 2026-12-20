//! The cells that carry an excerpt of the owner's code (training.md section 18.3, security work): which cell carries which excerpt, the
//! checks at Start, and the same checks again just before each request that carries one. What fails sends nothing.

use std::collections::HashSet;
use std::path::Path;

use serde_json::{json, Value};

use super::code_source::{self, Excerpt};
use super::teacher::TeacherInfo;
use super::types::{Cell, RunConfig};
use super::Training;
use crate::local_models::pull::Refusal;
use crate::project_rules::outside::model_refusal;

/// The excerpt a cell carries: a train cell with `index % 10 < codeShare / 10`, never a held-out one. The excerpts are used in turn: the
/// `k`-th cell that carries one gets excerpt `k % len`.
pub fn excerpt_for<'a>(cell: &Cell, share: u32, excerpts: &'a [Excerpt]) -> Option<&'a Excerpt> {
    let per_ten = share / 10;
    if cell.heldout || excerpts.is_empty() || cell.index % 10 >= per_ten {
        return None;
    }
    let k = (cell.index / 10) as usize * per_ten as usize + (cell.index % 10) as usize;
    excerpts.get(k % excerpts.len())
}

/// What Start writes for the owner's code: the excerpts of every folder (`code.jsonl`) and a line per folder for `sources.json`.
pub struct Prepared {
    pub excerpts: Vec<Excerpt>,
    pub entries: Vec<Value>,
}

impl Training {
    /// The cheap checks of Start for each folder of the run, in the spec's order, before the run is made; the folders become canonical in
    /// `config`. The scan comes after (`scan_code`).
    pub(crate) fn check_code(&self, config: &mut RunConfig, info: &TeacherInfo) -> Result<(), Refusal> {
        let mut seen = HashSet::new();
        for f in config.code.iter_mut() {
            let canonical = code_source::check_folder(&f.folder).map_err(Refusal::Invalid)?;
            if !info.on_this_machine && !f.confirmed_for(&info.model_ref) {
                return Err(Refusal::Invalid(format!("the teacher {} is not on this machine: confirm that excerpts of {} may be sent to it, or choose a teacher on this machine", info.name, f.folder)));
            }
            let shown = canonical.display().to_string();
            if let Some(why) = model_refusal(&self.providers, &shown, &config.teacher) {
                return Err(Refusal::Invalid(why));
            }
            if !seen.insert(shown.clone()) {
                return Err(Refusal::Invalid(format!("the folder {} is named twice", f.folder)));
            }
            f.folder = shown;
        }
        Ok(())
    }

    /// The scan of each folder of a run whose folders `check_code` made canonical: the excerpts and the lines of `sources.json`. It reads
    /// files: it runs off the async executor, after the run holds the slot.
    pub(crate) fn scan_code(&self, config: &RunConfig, info: &TeacherInfo) -> Result<Prepared, String> {
        let max_kb = self.settings.read().unwrap().training_config().max_file_kb;
        let (mut excerpts, mut entries) = (Vec::new(), Vec::new());
        for f in &config.code {
            let scan = code_source::scan(&f.folder, max_kb, config.seed)?;
            entries.push(json!({"folder": f.folder, "tracked": scan.tracked, "files": scan.files.len(), "notRead": scan.not_read, "leftOut": scan.left_out, "sentTo": (!info.on_this_machine).then(|| info.name.clone())}));
            for mut e in scan.excerpts {
                e.n = excerpts.len() as u32;
                excerpts.push(e);
            }
        }
        Ok(Prepared { excerpts, entries })
    }

    /// The checks again, just before a request that carries `excerpt` to the teacher `to` (the model the request goes to), from the run's
    /// config as it is now: `to` is still the run's teacher, the folder is still a source of the run, confirmed for `to` unless `to` is on
    /// this machine, still the canonical top of a repository and no protected place, its project's rule allows `to`, and the excerpt holds
    /// no secret. `Err` says why nothing is sent.
    pub(crate) fn may_send(&self, id: &str, excerpt: &Excerpt, to: &str) -> Result<(), String> {
        let config = self.store.config(id).ok_or("the run's config cannot be read")?;
        if config.teacher != to {
            return Err("the teacher changed since the stage began".into());
        }
        let entry = config.code.iter().find(|c| c.folder == excerpt.folder).ok_or("its folder is no longer a source of the run")?;
        let info = (self.teachers)(to).map_err(|e| format!("the teacher cannot be used: {e}"))?;
        if !info.on_this_machine && !entry.confirmed_for(to) {
            return Err(format!("the teacher {} is not on this machine and excerpts of this folder are not confirmed for it", info.name));
        }
        match code_source::check_folder(&excerpt.folder) {
            Ok(c) if c == Path::new(&excerpt.folder) => {}
            Ok(_) => return Err("its folder leads elsewhere now".into()),
            Err(why) => return Err(why),
        }
        if let Some(why) = model_refusal(&self.providers, &excerpt.folder, to) {
            return Err(why);
        }
        if kagent_core::secrets::find_secret(&excerpt.text).or_else(|| kagent_core::secrets::find_secret(&excerpt.path)).is_some() {
            return Err("the excerpt holds a secret".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(index: u32, heldout: bool) -> Cell {
        Cell { index, concept: "c".into(), task_type: "implement".into(), difficulty: "easy".into(), domain: "d".into(), heldout }
    }

    fn excerpts(n: u32) -> Vec<Excerpt> {
        (0..n).map(|n| Excerpt { n, folder: "/f".into(), path: format!("src/{n}.rs"), text: "fn x() {}".into() }).collect()
    }

    #[test]
    fn the_share_picks_train_cells_by_tens_and_the_excerpts_are_used_in_turn() {
        let ex = excerpts(3);
        let carried: Vec<u32> = (0..40).filter(|i| excerpt_for(&cell(*i, false), 20, &ex).is_some()).collect();
        assert_eq!(carried, vec![0, 1, 10, 11, 20, 21, 30, 31], "20 % of the cells");
        let order: Vec<u32> = carried.iter().map(|i| excerpt_for(&cell(*i, false), 20, &ex).unwrap().n).collect();
        assert_eq!(order, vec![0, 1, 2, 0, 1, 2, 0, 1]);
        assert!(excerpt_for(&cell(0, true), 50, &ex).is_none(), "a held-out cell never carries one");
        assert!(excerpt_for(&cell(0, false), 0, &ex).is_none());
        assert!(excerpt_for(&cell(0, false), 50, &[]).is_none());
    }
}
