//! The adapters this build has, registered in the order the page lists the tools (coders.md section 1).


use std::sync::Arc;

use super::Coders;

pub fn register_all(coders: &Coders) {
    coders.register(Arc::new(super::claude::Claude));
    coders.register(Arc::new(super::agy::Agy));
    coders.register(Arc::new(super::opencode::OpenCode));
    coders.register(Arc::new(super::codex::Codex));
}
