//! Remote access: the settings, the address classes and the check of a mode (remote.md sections 3 and 4). Pure: the daemon runs it when a
//! setting is saved, the Gateway when it starts, so both say the same sentence. Security work: a condition that fails or cannot be read is
//! a refusal, never a weaker mode, another address or another port.

mod check;
mod classify;
mod refusal;
mod settings;
#[cfg(test)]
mod tests;

pub use check::{check, Around, Listen, SourceRule};
pub use classify::{classify, AddressClass};
pub use refusal::{one_line, Refusal, Unsafe};
pub use settings::{Mode, PushSection, RemoteSection, ACKNOWLEDGEMENT, KEY};

/// The port of the daemon's API when nothing says otherwise.
pub const DAEMON_PORT: u16 = 7878;
