//! KAgent's Gateway (docs/specs/remote.md): the only program of KAgent with a network listener. It starts in the mode of
//! `settings.remote` or refuses with one sentence, never runs as root, and answers over TLS 1.3 only.
//!
//! Security work. A phone is let in by its certificate and the daemon's list (`door::Paired`); its requests go to the daemon on loopback with
//! the Gateway key and its id (`pass`).

pub mod answer;
pub mod apk;
pub mod authority;
pub mod body;
pub mod control;
pub mod counts;
pub mod daemon;
pub mod door;
pub mod download;
pub mod files;
pub mod head;
pub mod health;
pub mod identity;
pub mod line;
pub mod pairing;
pub mod pass;
pub mod quota;
pub mod serve;
pub mod sessions;
pub mod socket;
pub mod start;
pub mod target;
pub mod waits;

#[cfg(test)]
mod apk_tests;
#[cfg(test)]
mod daemon_tests;
#[cfg(test)]
mod door_tests;
#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod identity_tests;
#[cfg(test)]
mod limit_tests;
#[cfg(test)]
mod pairing_tests;
#[cfg(test)]
mod pass_tests;
#[cfg(test)]
mod serve_tests;
#[cfg(test)]
mod socket_tests;
#[cfg(test)]
mod start_tests;
#[cfg(test)]
mod test_rig;

/// The commit this program was built from: 12 hex digits, or `unknown`.
pub const COMMIT: &str = env!("KAGENT_COMMIT");

/// The same, only when the build was that commit and nothing else.
pub fn built_from() -> Option<&'static str> {
    (env!("KAGENT_TREE") == "clean" && COMMIT != "unknown").then_some(COMMIT)
}

/// `kagent-gateway <version> commit <12 characters or unknown> <clean|dirty|unknown>`, as `kagentd --version`.
pub fn version_line() -> String {
    format!("kagent-gateway {} commit {} {}", env!("CARGO_PKG_VERSION"), COMMIT, env!("KAGENT_TREE"))
}
