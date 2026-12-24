//! What the Move would bring is not offered as Install (models-folder.md section 13, fix round M4): a model file of KAgent's that sits in
//! the previous folder, in the old layout or in the data folder, and that the Move's plan would put at the place an Install writes to, is
//! shown as "in the old folder" and its Install is refused while that file is there. A second download would be a second copy of one model.
//! The plan is the Move's own (`move_plan`): one list of what KAgent counts as its files, read only.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use kagent_core::models_folder::scan::OWN;
use kagent_core::models_folder::ModelsRoot;

use super::plan::Plan;
use super::super::LocalModels;

/// Said on a card in place of Install, and the start of the answer of an install route.
pub const IN_OLD_FOLDER: &str = "in the old folder: Move brings it (nothing is downloaded)";

/// Where the Move would bring a file from, by its place below `<root>/kagent/`.
#[derive(Debug, Default)]
pub struct Waiting {
    /// `<root>/kagent` by the folder's path and by its real path.
    own: Vec<PathBuf>,
    /// The place below `kagent/` -> the file the Move would bring there.
    from: HashMap<PathBuf, PathBuf>,
}

impl Waiting {
    pub fn of_plan(root: &ModelsRoot, plan: &Plan) -> Self {
        let own = vec![root.path().join(OWN), root.real().join(OWN)];
        let from = plan.files.iter().filter_map(|f| Some((f.to.strip_prefix(&own[0]).ok()?.to_path_buf(), f.from.clone()))).collect();
        Self { own, from }
    }

    /// The same for a folder that is not made yet: `<path>/kagent` is its own place.
    pub fn of_place(path: &Path, plan: &Plan) -> Self {
        let own = vec![path.join(OWN)];
        let from = plan.files.iter().filter_map(|f| Some((f.to.strip_prefix(&own[0]).ok()?.to_path_buf(), f.from.clone()))).collect();
        Self { own, from }
    }

    /// The file the Move would bring to `dest` (an absolute place an Install writes), when there is one.
    pub fn at(&self, dest: &Path) -> Option<&Path> {
        let rel = self.own.iter().find_map(|o| dest.strip_prefix(o).ok())?;
        self.from.get(rel).map(PathBuf::as_path)
    }

    /// The first file the Move would bring into the folder `<root>/kagent/<rel>` (or below it).
    pub fn under(&self, rel: &Path) -> Option<&Path> {
        let mut hits: Vec<(&PathBuf, &PathBuf)> = self.from.iter().filter(|(to, _)| to.starts_with(rel)).collect();
        hits.sort();
        hits.first().map(|(_, f)| f.as_path())
    }

    /// The answer of an install route for `what` when the Move would bring `from`.
    pub fn refusal(what: &str, from: &Path) -> String {
        format!("{what} is {IN_OLD_FOLDER}: {} (Settings -> Local models, Move from the old folder)", from.display())
    }
}

impl LocalModels {
    /// The Move's plan as a lookup for a view: nothing is made; empty while the models folder is not ready.
    pub(crate) fn waiting_for_move(&self) -> Waiting {
        match self.models_root() {
            Ok(root) => Waiting::of_plan(&root, &self.move_plan(&root)),
            Err(_) => Waiting::default(),
        }
    }

    /// For an install route, off the request's thread (the plan reads the folders). `make`: the route makes the default `~/models`
    /// anyway (speech, OCR), so it is made first; a Hub download makes it only in the transfer, and with no folder yet there is no old
    /// layout in it (its place is planned read only, nothing is made: models-folder.md section 13). A folder that is not ready
    /// gives an empty lookup, and the install is refused for that reason anyway.
    pub(crate) async fn waiting_now(self: &std::sync::Arc<Self>, make: bool) -> Waiting {
        let me = self.clone();
        tokio::task::spawn_blocking(move || {
            match if make { me.models_root_to_write() } else { me.models_root() } {
                Ok(root) => Waiting::of_plan(&root, &me.move_plan(&root)),
                // The default folder is not made yet: plan against its place, read only, so a previous folder's file is seen and no
                // folder is made for a download that is refused (fix round B).
                Err(_) => match me.models_root_to_queue() {
                    Ok(path) if !make && !path.exists() => Waiting::of_place(&path, &me.move_plan_missing(&path)),
                    _ => Waiting::default(),
                },
            }
        })
        .await
        .unwrap_or_default()
    }
}
