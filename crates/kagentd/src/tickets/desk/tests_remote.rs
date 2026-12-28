//! The plans a Paired device started (remote.md section 10.2): by a ticket it made ready, by an edit of a planned ticket, by "work on your
//! todo". Each starts in a task of its own and is the device's all the same.

use std::time::{Duration, Instant};

use kagent_core::agent::behind::StoppedWork;
use kagent_core::audit::remote::{scope, RemoteOrigin};
use serde_json::json;

use super::store::Phase;
use super::tests::{rig, Rig};
use crate::tickets::{By, Kind, Update};

fn phone() -> RemoteOrigin {
    RemoteOrigin { device: "d_a".into(), name: "Pixel".into(), ..Default::default() }
}

/// The run that goes on is of the phone: it is stopped for the phone, and for nobody else.
async fn is_the_phones(r: &Rig, starts: usize) {
    let end = Instant::now() + Duration::from_secs(20);
    while r.starts().len() < starts {
        assert!(Instant::now() < end, "the plan was not started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(r.agent.stop_started_by(&|by| by.is_some_and(|by| by.device == "d_b")).await, StoppedWork::default());
    assert_eq!(r.agent.stop_started_by(&|by| by.is_some_and(|by| by.device == "d_a")).await, StoppedWork { turns: 0, runs: 1 });
}

#[tokio::test]
async fn a_plan_is_of_the_phone_that_made_the_ticket_ready_or_changed_it() {
    let r = rig().await;
    r.settings.write().unwrap().patch(json!({"issues": {"onChange": "do"}})).unwrap();
    let own = r.create(Kind::Project, None);
    r.phase(&own.key, Phase::Planned).await;

    r.tool("exec sleep 60\n");
    let t = scope(Some(phone()), async { r.create(Kind::Project, None) }).await;
    is_the_phones(&r, 2).await;
    r.phase(&t.key, Phase::Failed).await;

    scope(Some(phone()), async { r.tickets.update(&own.key, Update { description: Some("something quite different".into()), ..Default::default() }, By::Owner) }).await.unwrap();
    is_the_phones(&r, 3).await;

    let gone = phone();
    gone.stay.end();
    scope(Some(gone), async { r.create(Kind::Project, None) }).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(r.starts().len(), 3, "a phone that is out starts none");
}
