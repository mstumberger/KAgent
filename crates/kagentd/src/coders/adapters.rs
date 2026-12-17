//! The adapters this build has, registered in the order the page lists the tools (coders.md section 1). Codex is not here: its
//! adapter comes with S36, and the page lists it as such.

use std::sync::Arc;

use super::Coders;

pub fn register_all(coders: &Coders) {
    coders.register(Arc::new(super::claude::Claude));
    coders.register(Arc::new(super::agy::Agy));
    coders.register(Arc::new(super::opencode::OpenCode));
}
