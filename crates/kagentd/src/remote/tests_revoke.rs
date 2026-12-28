//! Revoke (remote.md section 10): the order, the race with a request that runs, and who may do it.

use axum::routing::put;
use axum::Router;
use kagent_core::audit::remote::RemoteOrigin;
use kagent_core::remote::pair::PairRequest;
use tokio::sync::Notify;

use super::devices::{NotPaired, Standing};
use super::revoke::{NotRevoked, Stopped, Whose, Work};
use super::tests::{device, rig, Rig, PHONE};
use super::tests_control::{read, say, served, standing, until_state};
use super::tests_door::{auth, send, OWNER};
use super::*;

const OTHER: &str = "d_00000002";

fn two() -> Rig {
    let r = rig();
    r.list(|f| f.devices.push(device(OTHER, "Tablet")));
    r
}

fn by(r: &Rig, id: &str) -> RemoteOrigin {
    RemoteOrigin { device: id.into(), name: "Tablet".into(), stay: r.remote.stays.of(id), ..Default::default() }
}

fn revoked(r: &Rig) -> Vec<Value> {
    r.notes().into_iter().filter(|n| n["event"] == "revoked").collect()
}

/// Work that says what it was asked, and that the device was out by then.
struct Told(std::sync::Weak<Remote>, Mutex<Vec<Whose>>);

impl Work for Told {
    fn stop<'a>(&'a self, whose: &'a Whose) -> futures::future::BoxFuture<'a, Stopped> {
        Box::pin(async move {
            if let Whose::Device(id) = whose {
                assert!(matches!(self.0.upgrade().unwrap().devices.standing(id), Standing::Revoked { .. }));
            }
            self.1.lock().unwrap().push(whose.clone());
            Stopped { turns: 2, runs: 1 }
        })
    }
}

#[tokio::test]
async fn the_window_and_any_phone_revoke_and_the_answer_and_the_audit_carry_the_counts() {
    let r = two();
    let told = Arc::new(Told(Arc::downgrade(&r.remote), Default::default()));
    r.remote.works_through(told.clone());
    let (owner, key) = (auth(OWNER), auth(&r.issue()));
    let origin = format!("http://127.0.0.1:{}", crate::paths::port());
    let window = [("authorization", owner.as_str()), ("origin", origin.as_str())];
    let phone = |id: &'static str| [("authorization", key.clone()), ("x-kagent-device", id.to_string())];
    let as_phone = |method: &'static str, id: &'static str, path: String| {
        let (r, headers) = (&r, phone(id));
        async move { send(r, method, &path, &headers.iter().map(|(k, v)| (*k, v.as_str())).collect::<Vec<_>>(), "").await }
    };
    let path = |id: &str| format!("/api/remote/devices/{id}");
    assert_eq!(send(&r, "DELETE", &path(PHONE), &window[..1], "").await.code(), (403, "not_the_window"));
    assert_eq!(send(&r, "DELETE", &path("d_ffffffff"), &window, "").await.code(), (404, "not_found"));
    let done = as_phone("DELETE", OTHER, path(PHONE)).await;
    assert_eq!((done.0, done.1), (200, json!({"revoked": PHONE, "stoppedTurns": 2, "stoppedRuns": 1})));
    assert_eq!(as_phone("GET", PHONE, "/api/state".into()).await.code(), (403, "device_revoked"));
    assert_eq!(send(&r, "DELETE", &path(PHONE), &window, "").await.code(), (404, "not_found"), "a second time");
    let own = as_phone("DELETE", OTHER, path(OTHER)).await;
    assert_eq!((own.0, &own.1["revoked"]), (200, &json!(OTHER)), "itself, and it gets its answer");
    r.list(|f| f.devices.push(device("d_00000003", "Third")));
    assert_eq!(send(&r, "DELETE", &path("d_00000003"), &window, "").await.0, 200);
    let line = |id: &str, name: &str, cause: &str| json!({"event": "revoked", "device": {"id": id, "name": name}, "cause": cause, "stoppedTurns": 2, "stoppedRuns": 1});
    let by_other = format!("device:{OTHER}");
    assert_eq!(revoked(&r), [line(PHONE, "Pixel", &by_other), line(OTHER, "Tablet", &by_other), line("d_00000003", "Third", "window")]);
    assert_eq!(send(&r, "DELETE", "/api/remote/key", &window, "").await.1, json!({"stoppedTurns": 2, "stoppedRuns": 1}));
    assert_eq!(told.1.lock().unwrap().last(), Some(&Whose::Every));
    assert_eq!(r.notes().last().unwrap(), &json!({"event": "keyRevoked", "stoppedTurns": 2, "stoppedRuns": 1}));
}

/// Everything else that writes under `/api/remote` stays at the machine.
#[tokio::test]
async fn a_revoke_is_the_only_change_of_remote_access_a_phone_can_make() {
    let writes: Vec<(String, String)> = crate::server::route_walk::owner_routes()
        .into_iter()
        .filter(|(path, _)| path.starts_with("/api/remote"))
        .flat_map(|(path, handlers)| ["post", "put", "delete", "patch"].into_iter().filter(move |m| handlers.contains(&format!("{m}("))).map(move |m| (m.to_uppercase(), path.clone())))
        .collect();
    assert!(writes.len() >= 6, "{writes:?}");
    for (method, path) in &writes {
        if path == "/api/remote/step-up/challenge" {
            // It asks a question and changes nothing.
            continue;
        }
        let open = class::decided(method, path) == Some(class::Class::Pass);
        assert_eq!(open, (method.as_str(), path.as_str()) == ("DELETE", "/api/remote/devices/{id}"), "{method} {path}");
        assert!(open || matches!(class::decided(method, path), Some(class::Class::Refused(_))), "{method} {path}");
    }
    let r = rig();
    let key = auth(&r.issue());
    let phone = [("authorization", key.as_str()), ("x-kagent-device", PHONE)];
    for (method, path) in [("PUT", "settings"), ("POST", "key"), ("DELETE", "key"), ("POST", "pairing-code"), ("DELETE", "pairing-code")] {
        assert_eq!(send(&r, method, &format!("/api/remote/{path}"), &phone, "{}").await.code(), (403, "machine_only"), "{method} {path}");
    }
}

#[tokio::test]
async fn of_two_phones_that_revoke_each_other_one_does() {
    let r = two();
    let (a, b) = (by(&r, PHONE), by(&r, OTHER));
    let (one, two) = tokio::join!(r.remote.revoke_device(OTHER.into(), Some(a)), r.remote.revoke_device(PHONE.into(), Some(b)));
    assert!(one.is_ok() != two.is_ok(), "{one:?} {two:?}");
    assert!([one, two].contains(&Err(NotRevoked::AskerIsOut)));
    assert_eq!(r.remote.devices.count(), 1);
}

/// A handler that has begun and waits: the state it would change, and the word that it runs.
struct Slow {
    runs: Notify,
    go_on: Notify,
    changed: std::sync::atomic::AtomicBool,
}

#[tokio::test]
async fn a_request_that_runs_changes_nothing_after_its_device_is_out() {
    use std::sync::atomic::Ordering::SeqCst;
    enum End {
        Device,
        Key,
        Off,
    }
    for (end, code) in [(End::Device, "device_revoked"), (End::Key, "gateway_key_refused"), (End::Off, "remote_off")] {
        let r = two();
        let key = r.issue();
        let slow = Arc::new(Slow { runs: Notify::new(), go_on: Notify::new(), changed: Default::default() });
        let handler = {
            let slow = slow.clone();
            move || async move {
                slow.runs.notify_one();
                slow.go_on.notified().await;
                slow.changed.store(true, SeqCst);
            }
        };
        let api = crate::server::guard_api(Router::new().route("/sessions/{id}/todo", put(handler)), (Arc::new(OWNER.to_string()), r.remote.clone()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/api/sessions/s/todo", listener.local_addr().unwrap());
        let served = tokio::spawn(async move { axum::serve(listener, Router::new().nest("/api", api)).await });
        let asked = tokio::spawn(reqwest::Client::new().put(url).header("authorization", auth(&key)).header("x-kagent-device", PHONE).send());
        slow.runs.notified().await;
        match end {
            End::Device => drop(r.remote.revoke_device(PHONE.into(), None).await.unwrap()),
            End::Key => drop(r.remote.revoke_key().await.unwrap()),
            End::Off => drop(r.remote.save(json!({"mode": "off"})).unwrap()),
        }
        // The handler is gone when the revoke has answered: there is nobody to go on.
        slow.go_on.notify_one();
        let answer: Value = asked.await.unwrap().unwrap().json().await.unwrap();
        assert_eq!(answer["error"]["code"], code);
        assert!(!slow.changed.load(SeqCst), "{code}");
        served.abort();
    }
}

#[tokio::test]
async fn a_revoked_phone_never_pairs_again_with_a_key_it_had() {
    let r = rig();
    let request = |tls: &str, step_up: &str| PairRequest { v: 1, name: "Pixel".into(), device_key: tls.into(), step_up_key: step_up.into(), proof: String::new(), device_sig: String::new(), step_up_sig: String::new() };
    r.remote.revoke_device(PHONE.into(), None).await.unwrap();
    let after_a_restart = devices::Devices::load(r.file("remote-devices.json"));
    assert_eq!(after_a_restart.standing(PHONE), Standing::Revoked { name: "Pixel".into() });
    for devices in [&r.remote.devices, &after_a_restart] {
        for (tls, step_up) in [("tls", "new"), ("new", "su"), ("su", "tls")] {
            assert!(matches!(devices.pair(&request(tls, step_up), chrono::Utc::now()), Err(NotPaired::Conflict(_))), "{tls} {step_up}");
        }
    }
    assert!(r.remote.devices.pair(&request("new", "newer"), chrono::Utc::now()).is_ok());
}

#[tokio::test]
async fn a_list_that_cannot_be_written_still_puts_the_phone_out_and_says_so() {
    let r = rig();
    // A folder in the place of the file: no write replaces it.
    std::fs::remove_file(r.file("remote-devices.json")).unwrap();
    std::fs::create_dir_all(r.file("remote-devices.json").join("x")).unwrap();
    assert!(matches!(r.remote.revoke_device(PHONE.into(), None).await, Err(NotRevoked::NotWritten(_))));
    assert_eq!(r.remote.devices.standing(PHONE), Standing::Revoked { name: "Pixel".into() });
    assert_eq!(revoked(&r).len(), 1);
    std::fs::remove_dir_all(r.file("remote-devices.json")).unwrap();
    r.list(|_| {});
    assert!(matches!(devices::Devices::load(r.file("remote-devices.json")).standing(PHONE), Standing::Revoked { .. }), "the next write says it");
}

#[tokio::test]
async fn a_gateway_that_does_not_say_the_phone_is_out_is_cut_off() {
    for confirms in [true, false] {
        let r = two();
        let key = r.issue();
        let s = served(&r).await;
        let mut ws = standing(&s, &key).await;
        r.remote.revoke_device(PHONE.into(), None).await.unwrap();
        assert_eq!(read(&mut ws).await.unwrap()["type"], "devices");
        assert_eq!(read(&mut ws).await.unwrap(), json!({"type": "drop", "device": PHONE}));
        // The word about another device is not the one that is waited for.
        say(&mut ws, json!({"type": "dropped", "device": OTHER, "connections": 0})).await;
        if confirms {
            say(&mut ws, json!({"type": "dropped", "device": PHONE, "connections": 1})).await;
            // The second phone goes the same way: its messages come on the connection that still stands.
            r.remote.revoke_device(OTHER.into(), None).await.unwrap();
            assert_eq!(read(&mut ws).await.unwrap()["type"], "devices");
        } else {
            assert_eq!(read(&mut ws).await, None);
            until_state(&r, "lost").await;
            assert!(r.audit_text().contains("did not say that a revoked phone is out"));
        }
    }
}
