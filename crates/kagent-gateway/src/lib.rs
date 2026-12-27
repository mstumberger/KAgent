//! KAgent's Gateway (docs/specs/remote.md): the only program of KAgent with a network listener. It starts in the mode of
//! `settings.remote` or refuses with one sentence, never runs as root, and answers over TLS 1.3 only.
//!
//! Security work. Two parts are not built yet and are closed until they are: the control connection to the daemon (`control::NotBuilt`:
//! the listener never opens) and the check of a phone's certificate (`door::Closed`: nobody is let in).

pub mod control;
pub mod door;
pub mod files;
pub mod health;
pub mod identity;
pub mod serve;
pub mod start;

#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod identity_tests;
#[cfg(test)]
mod serve_tests;
#[cfg(test)]
mod start_tests;
#[cfg(test)]
mod test_rig;

/// `kagent-gateway <version> commit <12 characters or unknown> <clean|dirty|unknown>`, as `kagentd --version`.
pub fn version_line() -> String {
    format!("kagent-gateway {} commit {} {}", env!("CARGO_PKG_VERSION"), env!("KAGENT_COMMIT"), env!("KAGENT_TREE"))
}
