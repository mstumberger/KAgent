//! Remote access: the settings, the address classes and the check of a mode (remote.md sections 3 and 4). Pure: the daemon runs it when a
//! setting is saved, the Gateway when it starts, so both say the same sentence. Security work: a condition that fails or cannot be read is
//! a refusal, never a weaker mode, another address or another port.

mod check;
mod classify;
pub mod pair;
mod refusal;
mod settings;
pub mod shown;
pub mod step_up;
pub mod suggest;
#[cfg(test)]
mod tests;
pub mod wire;

pub use check::{check, Around, Listen, SourceRule};
pub use classify::{classify, AddressClass};
pub use refusal::{one_line, Refusal, Unsafe};
pub use settings::{Mode, PushSection, RemoteSection, ACKNOWLEDGEMENT, KEY};

/// The Gateway's own folder under KAgent's config folder (sections 5.3 and 6.1).
pub const FOLDER: &str = "gateway";
/// The Gateway key in that folder: the daemon writes it, the Gateway reads it.
pub const KEY_FILE: &str = "gateway-key.secret";

/// The port of the daemon's API when nothing says otherwise.
pub const DAEMON_PORT: u16 = 7878;
