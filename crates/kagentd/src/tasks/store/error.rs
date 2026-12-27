//! Why a change of a task is refused.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskError {
    NotFound(String),
    Invalid(String),
    /// The task is doing it already.
    Busy(String),
}

impl std::fmt::Display for TaskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "no task {id}"),
            Self::Invalid(why) | Self::Busy(why) => write!(f, "{why}"),
        }
    }
}

impl From<String> for TaskError {
    fn from(why: String) -> Self {
        Self::Invalid(why)
    }
}
