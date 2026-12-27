//! Remote sessions and the list of devices from the daemon's side (remote.md sections 6.5 and 8.1).

use super::tests::{device, rig, Rig, OLD_PHONE, PHONE};
use super::tests_control::{read, say, served, standing, until_state};
use super::tests_door::{auth, send, OWNER};
use super::*;

fn session(device: &str, id: &str, state: &str, requests: u64) -> Value {
    json!({"type": "remoteSession", "device": device, "id": id, "state": state, "requests": requests, "at": "2027-01-10T19:02:11Z"})
}

fn session_notes(r: &Rig) -> Vec<Value> {
    r.notes().into_iter().filter(|n| n["event"].as_str().unwrap().starts_with("session")).collect()
}

/// Until the daemon wrote `n` lines about sessions.
async fn noted(r: &Rig, n: usize) -> Vec<Value> {
    for _ in 0..1000 {
        if session_notes(r).len() >= n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let notes = session_notes(r);
    assert_eq!(notes.len(), n, "{notes:?}");
    notes
}

#[tokio::test]
async fn a_session_is_noted_shown_and_counts_as_seen() {
    let r = rig();
    r.list(|f| f.devices[0].last_seen = None);
    let key = r.issue();
    let s = served(&r).await;
    let mut ws = standing(&s, &key).await;
    say(&mut ws, session(PHONE, "rs_00000001", "opened", 0)).await;
    let notes = noted(&r, 1).await;
    assert_eq!(notes[0], json!({"event": "sessionOpened", "device": {"id": PHONE, "name": "Pixel"}, "remoteSession": "rs_00000001"}));
    let device = r.remote.view().await["devices"][0].clone();
    assert!(device["connected"] == true && device["lastSeen"].is_string());
    let file: Value = serde_json::from_slice(&std::fs::read(r.file("remote-devices.json")).unwrap()).unwrap();
    assert!(file["devices"][0]["lastSeen"].is_string(), "written: a phone that came is not forgotten");

    // None of these is a session of a Paired device, or the one that is open.
    for odd in [session("d_ffffffff", "rs_00000002", "opened", 0), session(OLD_PHONE, "rs_00000002", "opened", 0), session("x", "rs_00000002", "opened", 0), session(PHONE, "rs_x", "opened", 0), session(PHONE, "rs_0000000f", "closed", 1)] {
        say(&mut ws, odd).await;
    }
    say(&mut ws, session(PHONE, "rs_00000001", "closed", 7)).await;
    let notes = noted(&r, 2).await;
    assert_eq!(notes[1], json!({"event": "sessionClosed", "device": {"id": PHONE, "name": "Pixel"}, "remoteSession": "rs_00000001", "requests": 7, "seconds": 0}));
    assert_eq!(r.remote.view().await["devices"][0]["connected"], false);

    say(&mut ws, session(PHONE, "rs_00000003", "opened", 0)).await;
    noted(&r, 3).await;
    drop(ws);
    until_state(&r, "lost").await;
    assert_eq!(noted(&r, 4).await[3]["requests"], Value::Null, "the Gateway went away before it said");
    assert_eq!(r.remote.view().await["devices"][0]["connected"], false);
}

#[tokio::test]
async fn the_list_is_read_by_both_and_holds_no_key() {
    let r = rig();
    let (owner, gateway) = (auth(OWNER), auth(&r.issue()));
    let window = send(&r, "GET", "/api/remote/devices", &[("authorization", &owner)], "").await;
    let phone = send(&r, "GET", "/api/remote/devices", &[("authorization", &gateway), ("x-kagent-device", PHONE)], "").await;
    assert_eq!((window.0, phone.0), (200, 200));
    let mut names: Vec<&str> = window.1["devices"][0].as_object().unwrap().keys().map(String::as_str).collect();
    names.sort();
    assert_eq!(names, ["connected", "failures", "id", "lastSeen", "name", "pairedAt", "push", "thisDevice"]);
    assert_eq!((&window.1["devices"][0]["thisDevice"], &phone.1["devices"][0]["thisDevice"]), (&json!(false), &json!(true)));
    assert_eq!(send(&r, "GET", "/api/remote", &[("authorization", &gateway), ("x-kagent-device", PHONE)], "").await.1["devices"], phone.1["devices"]);
    assert_eq!(send(&r, "GET", "/api/remote/devices", &[("authorization", &gateway), ("x-kagent-device", OLD_PHONE)], "").await.code(), (403, "device_revoked"));
}

#[tokio::test]
async fn when_a_device_was_seen_is_written_once_a_minute() {
    let r = rig();
    let at = |s: i64| chrono::DateTime::from_timestamp(1_798_000_000 + s, 0).unwrap();
    let seen = |s: i64| {
        r.remote.devices.seen(PHONE, at(s)).unwrap();
        r.remote.devices.all()[0].last_seen
    };
    assert_eq!((seen(0), seen(59), seen(61)), (Some(at(0)), Some(at(0)), Some(at(61))));
    assert_eq!(r.remote.devices.seen("d_ffffffff", at(0)), Ok(()), "nobody");
}

#[tokio::test]
async fn a_change_of_the_list_reaches_the_gateway() {
    let r = rig();
    let key = r.issue();
    let s = served(&r).await;
    let mut ws = standing(&s, &key).await;
    r.list(|f| f.devices.clear());
    r.remote.send_devices();
    assert_eq!(read(&mut ws).await.unwrap(), json!({"type": "devices", "devices": [], "revoked": [OLD_PHONE]}));
}

#[tokio::test]
async fn a_phone_that_never_came_is_forgotten() {
    let r = rig();
    let now = chrono::Utc::now();
    let minutes = |n: i64| now - chrono::TimeDelta::minutes(n);
    let add = |id: &str, paired: i64, seen: Option<i64>| {
        let d = devices::Device { paired_at: minutes(paired), last_seen: seen.map(minutes), ..device(id, "x") };
        r.list(|f| f.devices.push(d));
    };
    add("d_0000000a", 11, None);
    add("d_0000000b", 9, None);
    add("d_0000000c", 500, Some(400));
    r.remote.forget_unseen_later();
    let revoked = || r.notes().into_iter().filter(|n| n["event"] == "revoked").collect::<Vec<_>>();
    for _ in 0..1000 {
        if !revoked().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(revoked(), [json!({"event": "revoked", "device": {"id": "d_0000000a", "name": "x"}, "cause": "unseen", "stoppedTurns": 0, "stoppedRuns": 0})]);
    let left: Vec<String> = r.remote.devices.for_the_gateway().devices.into_iter().map(|d| d.id).collect();
    assert_eq!(left, [PHONE, "d_0000000b", "d_0000000c"]);
}

#[tokio::test]
async fn no_time_opens_the_lock() {
    let r = rig();
    r.section(json!({"mode": "lan", "address": "192.168.1.5"}));
    let key = r.issue();
    let s = served(&r).await;
    let mut ws = standing(&s, &key).await;
    let remote = r.remote.clone();
    let making = tokio::spawn(async move { remote.make_code().await });
    assert_eq!(read(&mut ws).await.unwrap()["open"], true);
    say(&mut ws, json!({"type": "pairingState", "open": true})).await;
    let made = making.await.unwrap().unwrap();
    let qr: Value = serde_json::from_str(&made.payload).unwrap();
    let guess = serde_json::to_vec(&super::tests_pairing::Phone::new().request(&qr, "wrong", "x")).unwrap();
    let refused: Vec<&str> = (0..6).map(|_| r.remote.pair(&guess, None).unwrap_err().1).collect();
    assert_eq!(refused, ["wrong_code", "wrong_code", "wrong_code", "wrong_code", "locked", "no_code"]);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(7 * 24 * 3600)).await;
    assert_eq!((r.remote.pairing_view(), r.remote.pair(&guess, None).unwrap_err().1), ((Value::Null, true), "no_code"));
}
