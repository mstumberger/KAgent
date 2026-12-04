//! The class of a task (workflows.md section 19): `routine` or `hard`. It is a value the planner or the owner sets and the engine reads;
//! it is never a key, a worker name or a model.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskClass {
    #[default]
    Routine,
    Hard,
}

impl TaskClass {
    pub fn word(self) -> &'static str {
        match self {
            Self::Routine => "routine",
            Self::Hard => "hard",
        }
    }
}

use super::definition::{Definition, Role, WorkerRef};

impl Definition {
    /// The worker and the model ref the implementer step gives a task of `class` (workflows.md section 19.3).
    pub fn implementer_for(&self, _class: TaskClass) -> Option<(&WorkerRef, Option<&str>)> {
        let step = self.step(Role::Implementer)?;
        Some((step.worker.as_ref()?, step.model.as_deref()))
    }
}
