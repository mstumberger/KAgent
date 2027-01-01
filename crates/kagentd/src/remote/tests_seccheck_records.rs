//! What a paired phone leaves behind when it uses the security checks (security-checks.md section 22.3): a record before each change and
//! each read of a secret, with the device and without a secret; and the end of its runs when it is out.

use std::sync::atomic::Ordering::SeqCst;

use kagent_core::audit::remote::{scope, RemoteOrigin, REVOKED};

use super::tests::PHONE;
use super::tests_door::Answer;
use super::tests_seccheck::{answer, Phone};
use super::*;
use crate::seccheck::checks::Outcome;
use crate::seccheck::settings::Kind;
use crate::seccheck::{test_rig, tests_retest};

fn by() -> RemoteOrigin {
    RemoteOrigin { device: PHONE.into(), name: "Pixel".into(), ..Default::default() }
}

#[tokio::test]
async fn each_change_and_each_secret_read_is_recorded_first_with_the_device_and_without_a_secret() {
    let p = Phone::new().await;
    let sec = p.sec.sec.clone();
    let (_, finding) = tests_retest::leaked(&p.sec).await;
    let server = sec.add_target(Kind::Server, "web1", Some("My server")).unwrap();
    p.sec.owner_sets(json!({"signs": {"servers": [{"target": server.id}]}}));
    p.sec.records.kept.lock().unwrap().clear();
    let target = format!("/api/seccheck/targets/{}", server.id);
    let of = format!("/api/seccheck/findings/{}", finding.id);
    let mut asked = vec![
        ("POST", "/api/seccheck/targets".to_string(), json!({"kind": "site", "value": "example.org"}).to_string(), 201, json!({"phase": "target-add", "kind": "site"})),
        ("POST", format!("{target}/decoys"), "{}".into(), 200, json!({"phase": "decoys-make", "target": server.id})),
        ("GET", format!("{target}/secrets"), String::new(), 200, json!({"phase": "read", "what": "secrets", "target": server.id})),
        ("GET", format!("{of}/evidence/{}", finding.evidence[0].sha256), String::new(), 200, json!({"phase": "read", "what": "evidence", "finding": finding.id})),
        ("POST", format!("{of}/state"), json!({"state": "accepted", "reason": "a made-up reason", "until": "2027-02-01"}).to_string(), 200, json!({"phase": "finding", "finding": finding.id, "state": "accepted"})),
        ("GET", format!("{of}/words"), String::new(), 200, json!({"phase": "read", "what": "words", "finding": finding.id})),
        ("POST", format!("{of}/state"), json!({"state": "open"}).to_string(), 200, json!({"phase": "finding", "finding": finding.id, "state": "open"})),
        ("GET", format!("{of}/export?format=md"), String::new(), 200, json!({"phase": "export", "finding": finding.id, "format": "md"})),
        ("POST", format!("{of}/ticket"), json!({"project": "inbox"}).to_string(), 200, json!({"finding": finding.id})),
        ("POST", "/api/seccheck/selftest".into(), json!({"check": "server-listen"}).to_string(), 200, json!({"phase": "selftest", "check": "server-listen"})),
        ("POST", "/api/seccheck/settings/confirm".into(), "{}".into(), 204, json!({"phase": "settings-confirm", "inForce": {"enabled": true, "cloudReports": false, "thisPc": false, "watchedServers": 1}})),
        ("DELETE", format!("{target}/decoys"), String::new(), 204, json!({"phase": "decoys-remove", "target": server.id})),
        ("DELETE", target.clone(), String::new(), 204, json!({"phase": "target-remove", "target": server.id})),
    ];
    let mut secrets: Vec<String> = vec!["example.org".into(), "web1".into(), "My server".into(), "made-up".into(), "config.py".into()];
    for (method, path, body, status, wanted) in asked.drain(..) {
        let before = p.sec.records.kept.lock().unwrap().len();
        let Answer(got, said) = answer(p.signed(method, &path, &body).await).await;
        assert_eq!(got, status, "{method} {path}: {said}");
        let decoys = sec.store.decoys(&server.id).unwrap();
        secrets.extend(decoys.paths().iter().cloned());
        let records = p.sec.records.kept.lock().unwrap()[before..].to_vec();
        assert_eq!(records.len(), 1, "{method} {path}: {records:?}");
        for (key, value) in wanted.as_object().unwrap() {
            assert_eq!(&records[0][key], value, "{method} {path}: {}", records[0]);
        }
        assert_eq!((&records[0]["remote"]["device"], &records[0]["who"]), (&json!(PHONE), &json!(format!("phone:{PHONE}"))), "{method} {path}");
        for secret in &secrets {
            assert!(!records[0].to_string().contains(secret.as_str()), "{secret}: {}", records[0]);
        }
    }
    // What a phone made up is in no record: neither an id that nothing has, nor a word that is no state.
    let before = p.sec.records.kept.lock().unwrap().len();
    for (method, path, body) in [("DELETE", "/api/seccheck/targets/t_made_up", "{}"), ("POST", "/api/seccheck/findings/f_made_up/state", r#"{"state":"open"}"#), ("GET", "/api/seccheck/findings/f_made_up/evidence/00", "")] {
        assert_eq!(answer(p.signed(method, path, body).await).await.0, 404, "{path}");
    }
    assert_eq!(answer(p.signed("POST", &format!("{of}/state"), r#"{"state":"gone away"}"#).await).await.0, 400);
    assert_eq!(p.sec.records.kept.lock().unwrap().len(), before);
}

#[tokio::test]
async fn without_a_record_a_phone_changes_and_reads_nothing_and_the_window_goes_on() {
    let p = Phone::new().await;
    let sec = p.sec.sec.clone();
    let (site, _) = p.sec.site("example.org");
    p.sec.records.broken.store(true, SeqCst);
    let path = format!("/api/seccheck/targets/{}", site.id);
    for (method, path, body) in [("DELETE", path.clone(), ""), ("GET", format!("{path}/secrets"), ""), ("POST", "/api/seccheck/targets".into(), r#"{"kind":"site","value":"example.net"}"#), ("POST", "/api/seccheck/selftest".into(), "{}")] {
        let refused = answer(p.signed(method, &path, body).await).await;
        assert_eq!(refused.code(), (500, "audit_failed"), "{method} {path}");
        assert!(refused.1.get("token").is_none());
    }
    assert_eq!(sec.config().targets.len(), 1);
    // The window: as before this stage. A full disk does not keep the owner from removing something.
    assert_eq!(p.window("GET", &format!("{path}/secrets"), "").await.0, 200);
    assert_eq!(p.window("DELETE", &path, "").await.0, 204);
    assert!(sec.config().targets.is_empty());
}

#[tokio::test]
async fn a_change_that_is_refused_after_its_record_is_recorded_as_refused() {
    let p = Phone::new().await;
    p.sec.site("example.org");
    let twice = answer(p.signed("POST", "/api/seccheck/targets", r#"{"kind":"site","value":"example.org"}"#).await).await;
    assert_eq!(twice.code(), (409, "duplicate"));
    let records = p.sec.records.kept.lock().unwrap().clone();
    assert_eq!((records.len(), &records[0]["refused"], &records[1]["refused"]), (2, &Value::Null, &json!("duplicate")));
    assert_eq!(records[0]["target"], records[1]["target"]);
}

#[tokio::test]
async fn what_waits_for_a_confirm_is_shown_before_it_and_recorded_with_it() {
    let p = Phone::new().await;
    let t = p.sec.sec.add_target(Kind::Server, "web1", None).unwrap();
    p.sec.owner_sets(json!({"enabled": false}));
    assert!(p.plain("GET", "/api/seccheck", "").await.1.get("pending").is_none());
    // A program of the owner's account writes the file: everything on, and a watched server that no proof row knows.
    let signs = json!({"thisPc": true, "servers": [{"target": t.id}, {"target": "t_0badf00d"}]});
    p.sec.settings.write().unwrap().patch(json!({"seccheck": {"enabled": true, "cloudReports": true, "signs": signs}})).unwrap();
    let pending = json!({"enabled": true, "cloudReports": true, "thisPc": true, "watchedServers": 1});
    for (who, seen) in [("phone", p.plain("GET", "/api/seccheck", "").await.1), ("window", p.window("GET", "/api/seccheck", "").await.1)] {
        assert_eq!((&seen["enabled"], &seen["cloudReports"], &seen["changedOutside"], &seen["pending"]), (&json!(false), &json!(false), &json!(true), &pending), "{who}");
    }
    p.sec.records.broken.store(true, SeqCst);
    assert_eq!(answer(p.signed("POST", "/api/seccheck/settings/confirm", "{}").await).await.code(), (500, "audit_failed"));
    assert!(p.sec.sec.changed_outside() && !p.sec.sec.config().enabled, "without its record nothing is confirmed");
    p.sec.records.broken.store(false, SeqCst);
    p.sec.records.kept.lock().unwrap().clear();
    assert_eq!(answer(p.signed("POST", "/api/seccheck/settings/confirm", "{}").await).await.0, 204);
    let records = p.sec.records.kept.lock().unwrap().clone();
    assert_eq!((records.len(), &records[0]["inForce"], &records[0]["remote"]["device"]), (1, &pending, &json!(PHONE)));
    let after = p.plain("GET", "/api/seccheck", "").await.1;
    assert_eq!((&after["enabled"], &after["cloudReports"], &after["thisPc"]["on"], after.get("pending")), (&json!(true), &json!(true), &json!(true), None));
}

#[test]
fn the_record_of_the_switches_names_what_changes_and_no_address_or_program() {
    let r = test_rig::rig();
    let record = |patch: Value| r.sec.switches_record(&json!({"seccheck": patch}));
    assert_eq!(record(json!({"enabled": true})), None, "it is on already");
    assert_eq!(r.sec.switches_record(&json!({"ui": {"theme": "dark"}})), None);
    assert_eq!(record(json!({"targets": []})), None, "refused where it is saved");
    assert_eq!(record(json!({"enabled": false, "cloudReports": true})).unwrap(), json!({"phase": "settings", "changed": {"enabled": false, "cloudReports": true}}));
    let signs = json!({"signs": {"thisPc": true, "trusted": ["198.51.100.7"], "trustedPrograms": ["my-tool"], "servers": [{"target": "t_0a1b2c3d"}]}});
    let changed = record(signs).unwrap();
    assert_eq!(changed["changed"], json!({"signs.thisPc": true, "signs.trusted": "changed", "signs.trustedPrograms": "changed", "signs.servers": "changed"}));
}

#[tokio::test]
async fn a_run_of_a_phone_ends_when_the_phone_is_out_and_no_other_does() {
    let r = test_rig::rig();
    let own = r.folder_with_git("own");
    let of_phone = r.folder_with_git("phone");
    let add = |p: &std::path::Path| r.sec.add_target(Kind::Repo, p.to_str().unwrap(), None).unwrap();
    let (own, of_phone) = (add(&own), add(&of_phone));
    let phone = by();
    // The test runs on one thread: neither check has begun when the phone goes.
    let window = r.sec.start(&own.id, "files", "owner").await.unwrap();
    let started = scope(Some(phone.clone()), r.sec.start(&of_phone.id, "files", "phone")).await.unwrap();
    phone.stay.end();
    let whose = super::revoke::Whose::Device(PHONE.into());
    assert_eq!(r.sec.stop_started_by(&|by| whose.is(by)), 1);
    assert_eq!(started.done.await.unwrap().outcome, Outcome::Skipped(REVOKED.into()));
    let kept = r.sec.store.run(&started.run_id).unwrap().unwrap();
    assert_eq!((kept.state.as_str(), kept.checks[0].why.as_deref()), ("stopped", Some(REVOKED)));
    assert_ne!(window.done.await.unwrap().outcome, Outcome::Skipped(REVOKED.into()));
    let ends: Vec<Value> = r.records.kept.lock().unwrap().iter().filter(|a| a["phase"] == "end").cloned().collect();
    let end = |run: &str| ends.iter().find(|e| e["run"] == run).unwrap();
    assert_eq!((&end(&started.run_id)["remote"]["device"], end(&window.run_id).get("remote")), (&json!(PHONE), None));
    // One that asks when it is already out starts nothing.
    let late = scope(Some(phone), r.sec.start(&of_phone.id, "files", "phone")).await.err().unwrap();
    assert_eq!((late.code, late.message.as_str(), r.sec.is_running(&of_phone.id)), ("stopped", REVOKED, false));
}

#[tokio::test]
async fn the_self_test_answers_its_lines_and_needs_the_switch() {
    let p = Phone::new().await;
    let ask = |body: &'static str| p.window("POST", "/api/seccheck/selftest", body);
    let Answer(status, all) = ask("{}").await;
    let lines: Vec<&str> = all["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect();
    assert_eq!((status, lines[0]), (200, "Self test on built fixtures; no target was touched."));
    assert!(lines.len() > crate::seccheck::checks::CHECKS.len() && !lines.iter().any(|l| l.contains("FAILED")), "{lines:?}");
    assert_eq!(ask(r#"{"check":"server-listen"}"#).await.1["lines"].as_array().unwrap().len(), 2);
    assert_eq!(ask(r#"{"check":"rm -rf"}"#).await.code(), (400, "unknown_check"));
    let (one, two) = tokio::join!(ask("{}"), ask("{}"));
    let mut codes = [one.0, two.0];
    codes.sort();
    assert_eq!(codes, [200, 409], "one at a time");
    p.sec.owner_sets(json!({"enabled": false}));
    assert_eq!(ask("{}").await.code(), (409, "off"));
}
