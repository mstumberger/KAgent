//! A voice session that a phone opened (remote.md section 9.4, remote-app.md section 3.2): who is behind its work, and what is said of a
//! card that only a Step-up allows. SECURITY: a task of its own does not inherit the device of the task that starts it, and work without
//! a device is the owner's at the machine. So every task of `live/` begins with `spawn` (a test below reads the sources), and the broker,
//! not a sentence here, refuses the spoken yes.

use std::future::Future;

use kagent_core::audit::remote;
use kagent_core::permission::{needs_step_up, ApprovalDecision, ApprovalRequest};
use tokio::task::JoinHandle;

pub(super) const ON_PHONE: &str = "It is on your phone: confirm it there.";

/// Whether the voice session of the running code is a phone's.
pub(super) fn is_behind() -> bool {
    remote::current().is_some()
}

/// Whether no spoken word of this session answers the card with a yes.
pub(super) fn confirms(card: &ApprovalRequest) -> bool {
    is_behind() && needs_step_up(card, &ApprovalDecision::AllowOnce)
}

/// `tokio::spawn` for the work of a voice session: the device behind the caller is behind the task too.
pub(super) fn spawn<F>(work: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    tokio::spawn(remote::scope(remote::current(), work))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::audit::remote::{scope, RemoteOrigin};

    #[tokio::test]
    async fn a_task_of_the_session_has_its_phone_behind_it() {
        let phone = RemoteOrigin { device: "d_1a2b3c4d".into(), ..Default::default() };
        let seen = scope(Some(phone.clone()), async { spawn(async { spawn(async { remote::current() }).await.unwrap() }).await.unwrap() }).await;
        assert_eq!(seen, Some(phone));
        assert_eq!(spawn(async { remote::current() }).await.unwrap(), None);
    }

    /// One task started past `spawn` would answer cards as the owner at the machine.
    #[test]
    fn no_task_of_live_begins_without_it() {
        fn walk(dir: &std::path::Path, seen: &mut usize) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let path = e.path();
                if path.is_dir() {
                    walk(&path, seen);
                    continue;
                }
                let name = path.file_name().unwrap().to_string_lossy().to_string();
                if name.contains("test") || name == "phone.rs" {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                let code = text.split("#[cfg(test)]\nmod tests {").next().unwrap();
                for word in ["tokio::spawn", "task::spawn", "spawn_blocking", "spawn_local", "JoinSet", "thread::spawn"] {
                    assert!(!code.contains(word), "{} has {word}: use phone::spawn", path.display());
                }
                *seen += 1;
            }
        }
        let mut seen = 0;
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/live"), &mut seen);
        assert!(seen > 25, "{seen}");
    }
}
