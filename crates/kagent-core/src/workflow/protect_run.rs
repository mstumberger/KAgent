//! The engine's side of the protected paths of a run (workflows.md section 31, security work).

use std::sync::{Arc, Weak};

use super::engine::Engine;
use super::protect::{self, Source};

impl Engine {
    /// The protected patterns of a run as they are when they are asked for.
    pub(super) fn protected_of(self: &Arc<Self>, run: &str) -> Source {
        let (me, id): (Weak<Engine>, String) = (Arc::downgrade(self), run.to_string());
        Arc::new(move || me.upgrade()?.get(&id).map(|r| protect::patterns(&r.protected)))
    }
}
