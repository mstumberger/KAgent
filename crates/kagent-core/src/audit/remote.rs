//! The Paired device behind what runs now (remote.md sections 6.2 and 13). The daemon's door puts a remote request in `scope`; a turn
//! keeps the device of the message that started it (`agent/spawn.rs`), because a task of its own does not inherit the scope.

use std::future::Future;

use serde::Serialize;
/// A request that came through the Gateway: which Paired device, and in which Remote session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteOrigin {
    pub device: String,
    pub name: String,
    pub remote_session: Option<String>,
}

tokio::task_local! {
    static BEHIND: Option<RemoteOrigin>;
}

/// The device behind the running code; `None`: the machine itself.
pub fn current() -> Option<RemoteOrigin> {
    BEHIND.try_with(Clone::clone).ok().flatten()
}

/// Run `f` with `origin` behind it.
pub async fn scope<F: Future>(origin: Option<RemoteOrigin>, f: F) -> F::Output {
    BEHIND.scope(origin, f).await
}
