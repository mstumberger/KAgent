//! Failures of a Paired device in a row (remote.md section 8.4), with the time given by the test.

use chrono::{DateTime, TimeDelta, Utc};
use kagent_core::audit::remote::RemoteOrigin;

use super::devices::Standing;
use super::failures::MOST_FAILURES;
use super::tests::{device, rig, Rig, OLD_PHONE, PHONE};
use super::tests_control::{read, served, standing};
use super::tests_door::{auth, send};
use super::*;

const OTHER: &str = "d_00000002";

/// A wrong method on a known route, and a route nobody decided about.
const UNDECIDED: [(&str, &str); 2] = [("PUT", "/api/sessions"), ("GET", "/api/nobody-decided")];

fn origin(id: &str) -> RemoteOrigin {
    RemoteOrigin { device: id.into(), name: "Pixel".into(), ..Default::default() }
}

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_798_000_000 + seconds, 0).unwrap()
}

/// `n` failures at one moment.
async fn fail(r: &Rig, n: u32, when: DateTime<Utc>) {
    for _ in 0..n {
        r.remote.device_failed(&origin(PHONE), when).await;
    }
}

fn count(r: &Rig) -> u32 {
    r.remote.devices.all()[0].failures
}

fn paired(r: &Rig, id: &str) -> bool {
    matches!(r.remote.devices.standing(id), Standing::Paired { .. })
}

#[tokio::test]
async fn from_the_third_on_a_step_up_waits_twice_as_long_each_time() {
    let r = rig();
    fail(&r, 2, at(0)).await;
    assert_eq!(r.remote.slowed(PHONE, at(0)), None);
    for wait in [2, 4, 8, 16, 32, 64, 128] {
        fail(&r, 1, at(0)).await;
        assert_eq!((r.remote.slowed(PHONE, at(0)), r.remote.slowed(PHONE, at(wait - 1)), r.remote.slowed(PHONE, at(wait))), (Some(wait as u64), Some(1), None));
        assert_eq!(r.remote.slowed(PHONE, at(-500)), Some(wait as u64), "a clock that was set back");
    }
    assert!(paired(&r, PHONE), "nine");
}

#[tokio::test]
async fn the_tenth_in_a_row_unpairs_it_and_nobody_else() {
    let r = rig();
    r.list(|f| f.devices.push(device(OTHER, "Tablet")));
    fail(&r, MOST_FAILURES - 1, at(0)).await;
    assert!(paired(&r, PHONE));
    r.remote.device_failed(&origin(PHONE), at(5)).await;
    assert!(!paired(&r, PHONE) && paired(&r, OTHER) && r.remote.devices.all()[0].failures == 0);
    fail(&r, 3, at(6)).await;
    let revoked: Vec<Value> = r.notes().into_iter().filter(|n| n["event"] == "revoked").collect();
    assert_eq!(revoked, [json!({"event": "revoked", "device": {"id": PHONE, "name": "Pixel"}, "cause": "failures", "stoppedTurns": 0, "stoppedRuns": 0})]);
    let file: Value = serde_json::from_slice(&std::fs::read(r.file("remote-devices.json")).unwrap()).unwrap();
    assert_eq!((&file["revoked"][1]["id"], &file["revoked"][1]["cause"]), (&json!(PHONE), &json!("failures")), "written");
}

#[tokio::test]
async fn what_ends_a_row() {
    let r = rig();
    let day = 24 * 3600;
    fail(&r, 9, at(0)).await;
    r.remote.device_failed(&origin(PHONE), at(day)).await;
    assert!(paired(&r, PHONE) && count(&r) == 1, "a day without a failure");
    fail(&r, 8, at(day)).await;
    r.remote.step_up_accepted(PHONE);
    assert_eq!((count(&r), r.remote.slowed(PHONE, at(day))), (0, None), "a Step-up that was accepted");
    fail(&r, 9, at(day)).await;
    r.remote.device_failed(&origin(PHONE), at(2 * day - 1)).await;
    assert!(!paired(&r, PHONE), "one second less than a day");
}

#[test]
fn the_last_fifty_are_remembered() {
    let r = rig();
    for n in 0..60 {
        let id = format!("d_000000{n:02x}");
        r.list(|f| {
            f.revoked.retain(|r| r.id != id);
            f.devices.push(device(&id, "x"));
            assert!(f.revoke(&id, "failures", at(n)).is_some() && f.revoke(&id, "failures", at(n)).is_none());
        });
    }
    let revoked = r.remote.devices.for_the_gateway().revoked;
    assert_eq!((revoked.len(), revoked[49].as_str(), revoked.contains(&OLD_PHONE.to_string())), (50, "d_0000003b", false));
    let file: Value = serde_json::from_slice(&std::fs::read(r.file("remote-devices.json")).unwrap()).unwrap();
    assert_eq!(file["revokedKeys"].as_array().unwrap().len(), 120, "their keys are never forgotten");
}

#[tokio::test]
async fn through_the_door_only_what_the_table_names_counts_and_an_ordinary_request_ends_no_row() {
    let r = rig();
    let key = auth(&r.issue());
    let phone = [("authorization", key.as_str()), ("x-kagent-device", PHONE)];
    let with_step_up = [phone[0], phone[1], ("x-kagent-step-up", "su_0.a")];
    for (method, path, status) in [("GET", "/api/state", 200), ("POST", "/api/providers", 403), ("GET", "/api/no-such-route", 404)] {
        assert_eq!(send(&r, method, path, &phone, "").await.0, status);
        assert_eq!(count(&r), 0, "{path}");
    }
    // Refused as every other, and no failure: a wrong method on a known route, and a route nobody decided about.
    for (method, path) in UNDECIDED {
        for _ in 0..=MOST_FAILURES {
            assert_eq!(send(&r, method, path, &phone, "").await.code(), (403, "machine_only"), "{method} {path}");
        }
        assert_eq!(count(&r), 0, "{method} {path}");
    }
    for n in 1..=3 {
        assert_eq!(send(&r, "POST", "/api/voice/start", &phone, "").await.code(), (403, "machine_only"));
        assert_eq!(send(&r, "POST", "/api/sessions", &phone, "").await.0, 200);
        assert_eq!(count(&r), n);
    }
    for path in ["/api/providers", "/api/sessions"] {
        assert_eq!(send(&r, "POST", path, &with_step_up, "").await.code(), (429, "slow_down"), "{path}");
    }
    assert_eq!(send(&r, "POST", "/api/providers", &phone, "").await.code(), (403, "step_up_required"), "without one nothing waits");
    r.list(|f| f.devices[0].failed_at = Some(Utc::now() - TimeDelta::seconds(3)));
    assert_eq!(send(&r, "POST", "/api/providers", &with_step_up, "").await.code(), (403, "step_up_unknown"), "the wait is over");
    assert_eq!(count(&r), 4, "and a wrong Step-up counts");
    for _ in 5..=10 {
        assert_eq!(send(&r, "DELETE", "/api/remote/key", &phone, "").await.code(), (403, "machine_only"));
    }
    assert_eq!(send(&r, "GET", "/api/state", &phone, "").await.code(), (403, "device_revoked"));
}

#[tokio::test]
async fn an_unpaired_device_loses_its_connections_and_its_sockets() {
    let r = rig();
    r.list(|f| f.devices.push(device(OTHER, "Tablet")));
    let key = r.issue();
    let s = served(&r).await;
    let mut ws = standing(&s, &key).await;
    let socket = |id: &str| tokio::spawn(r.remote.clone().until_out(id.into(), r.remote.cut()));
    let (own, others) = (socket(PHONE), socket(OTHER));
    fail(&r, MOST_FAILURES, Utc::now()).await;
    let list = read(&mut ws).await.unwrap();
    assert_eq!((&list["devices"][0]["id"], &list["devices"][1], &list["revoked"]), (&json!(OTHER), &Value::Null, &json!([OLD_PHONE, PHONE])));
    assert_eq!(read(&mut ws).await.unwrap(), json!({"type": "drop", "device": PHONE}));
    tokio::time::timeout(Duration::from_secs(5), own).await.expect("its socket ends").unwrap();
    tokio::time::timeout(Duration::from_secs(5), r.remote.clone().until_out(PHONE.into(), r.remote.cut())).await.expect("one that comes too late too");
    assert!(!others.is_finished());
    r.remote.revoke_key().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), others).await.expect("with the key all end").unwrap();
}
