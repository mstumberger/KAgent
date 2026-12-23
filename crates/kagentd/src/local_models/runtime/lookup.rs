//! KAgent's own build first, then PATH (local-models.md section 13F.2). The build is the `active` one of `installed.json`; its folder is
//! built from the record's checked tag and backend and passes the trust walk and the tree rule at every lookup. A refused build is
//! reported as refused, never passed over in silence for one on PATH.

use super::install::{check_build, read_installed, Trust};
use crate::local_models::router_binary::{Binary, Owner};
use crate::local_models::LocalModels;

/// The order of the lookup: KAgent's own build when there is one, else what `path` finds (PATH is not asked then).
pub fn lookup_order(own: Option<Binary>, path: impl FnOnce() -> Binary) -> Binary {
    own.unwrap_or_else(path)
}

impl LocalModels {
    /// KAgent's own build checked, or `None` when there is no record (or it could not be read: `installed_error` says why).
    pub(crate) fn own_build(&self) -> Option<Binary> {
        let layout = self.llama_layout();
        let active = read_installed(&layout).ok().flatten()?.active;
        let dir = layout.build_dir(&active.tag, active.backend)?;
        let owner = Owner::of_this_process();
        Some(check_build(&dir, &Trust { owner: &owner, stop: self.router_cfg.trust_root.as_deref() }))
    }

    /// Why `installed.json` was not read, when it was not.
    pub(crate) fn installed_error(&self) -> Option<String> {
        read_installed(&self.llama_layout()).err()
    }

    /// `kagent` when `bin` is KAgent's own build, `path` otherwise.
    pub(crate) fn llama_source(&self, bin: &std::path::Path) -> &'static str {
        let builds = self.llama_layout().builds();
        // The build is returned by its real path (`check_build`): a link in `<data>` is resolved the same way here.
        let real = std::fs::canonicalize(&builds).unwrap_or_else(|_| builds.clone());
        if bin.starts_with(&builds) || bin.starts_with(&real) { "kagent" } else { "path" }
    }
}
