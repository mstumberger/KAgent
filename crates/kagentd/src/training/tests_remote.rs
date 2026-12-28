//! A training run a Paired device started (remote.md section 10.2): it ends with the device, another's goes on.

use std::sync::Arc;

use kagent_core::audit::remote::{self, RemoteOrigin};
use tokio::sync::Semaphore;

use super::tests::{local_teacher, rig_with, Rig, Scripted};
use super::types::tests::test_config;
use super::types::RunState;
use crate::local_models::pull::Refusal;

/// A teacher whose first answer never comes: the run goes on until it is stopped.
fn rig_that_goes_on() -> Rig {
    let r = rig_with(Scripted::new(|_, _| anyhow::bail!("never asked twice")), local_teacher());
    *r.teacher.hold.lock().unwrap() = Some(Arc::new(Semaphore::new(0)));
    r
}

#[tokio::test]
async fn the_run_of_a_revoked_device_is_cancelled_and_one_of_the_window_goes_on() {
    let phone = RemoteOrigin { device: "d_a".into(), name: "Pixel".into(), ..Default::default() };
    let of_phone = |by: Option<&RemoteOrigin>| by.is_some_and(|by| by.device == "d_a");
    let r = rig_that_goes_on();
    let s = remote::scope(Some(phone.clone()), async { r.t.start(test_config()) }).await.unwrap();
    assert_eq!(r.t.stop_started_by(&|by| by.is_some_and(|by| by.device == "d_b")), 0);
    assert_eq!(r.t.stop_started_by(&of_phone), 1);
    assert_eq!(r.t.stop_started_by(&of_phone), 0, "not counted twice");
    r.t.wait_idle().await;
    assert_eq!(r.t.state(&s.id).unwrap().state, RunState::Cancelled);
    assert!(r.t.store.log_tail(&s.id, 50).join("\n").contains(remote::REVOKED));

    phone.stay.end();
    assert!(matches!(remote::scope(Some(phone), async { r.t.start(test_config()) }).await, Err(Refusal::Conflict(m)) if m == remote::REVOKED));
    assert!(r.t.live_id().is_none());

    let own = r.t.start(test_config()).unwrap();
    assert_eq!(r.t.stop_started_by(&|by| by.is_some()), 0);
    assert_eq!(r.t.live_id(), Some(own.id.clone()));
    r.t.cancel(&own.id).unwrap();
    r.t.wait_idle().await;
}
