//! `PUT /api/settings` with the key `seccheck` from a paired phone (security-checks.md section 22.3 P5 and P9): a change is recorded and
//! finished, or not begun.

use std::sync::atomic::Ordering::SeqCst;

use kagent_core::audit::remote::{scope, RemoteOrigin, REVOKED};
use tokio::sync::Notify;

use super::tests::PHONE;
use super::tests_seccheck::{answer, Phone};
use super::*;
use crate::seccheck::settings::Kind;
use crate::seccheck::test_rig;
use crate::server::HttpError;

fn phone() -> RemoteOrigin {
    RemoteOrigin { device: PHONE.into(), name: "Pixel".into(), ..Default::default() }
}

#[tokio::test]
async fn a_switch_that_cannot_be_recorded_is_not_changed_by_a_phone() {
    let p = Phone::new().await;
    let sec = p.sec.sec.clone();
    let (before, file) = (sec.config(), p.sec.dir.path().join("settings.json"));
    let body = json!({"seccheck": {"enabled": false, "cloudReports": true, "signs": {"thisPc": true}}}).to_string();
    assert_eq!(p.plain("PUT", "/api/settings", &body).await.code(), (403, "step_up_required"));
    p.sec.records.broken.store(true, SeqCst);
    assert_eq!(answer(p.signed("PUT", "/api/settings", &body).await).await.code(), (500, "audit_failed"));
    assert!(sec.config() == before && !sec.changed_outside() && !file.exists(), "nothing was changed and nothing saved");
    p.sec.records.broken.store(false, SeqCst);
    assert_eq!(answer(p.signed("PUT", "/api/settings", &body).await).await.0, 204);
    let now = sec.config();
    assert_eq!((now.enabled, now.cloud_reports, now.signs.this_pc, sec.changed_outside()), (false, true, true, false));
    let records = p.sec.records.kept.lock().unwrap().clone();
    assert_eq!((records.len(), &records[0]["changed"], &records[0]["remote"]["device"]), (1, &json!({"enabled": false, "cloudReports": true, "signs.thisPc": true}), &json!(PHONE)));
}

/// The phone goes when the section is saved and not yet sealed.
#[tokio::test]
async fn a_request_that_is_dropped_in_the_middle_leaves_the_section_sealed_and_pruned() {
    let r = test_rig::rig();
    let server = r.sec.add_target(Kind::Server, "web1", None).unwrap();
    r.owner_sets(json!({"signs": {"servers": [{"target": server.id}]}}));
    r.sec.make_decoys(&server.id).unwrap();
    let patch = json!({"seccheck": {"signs": {"servers": []}}});
    let (saved, go_on) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (sec, settings, change, here, wait, by) = (r.sec.clone(), r.settings.clone(), patch.clone(), saved.clone(), go_on.clone(), phone());
    let stay = by.stay.clone();
    let request = tokio::spawn(async move {
        let apply = async move {
            settings.write().unwrap().patch(change).unwrap();
            here.notify_one();
            wait.notified().await;
            Ok::<_, HttpError>(())
        };
        let handler = scope(Some(by.clone()), async move { sec.with_settings(&patch, apply).await.is_ok() });
        tokio::select! { biased; () = by.stay.over() => None, done = handler => Some(done) }
    });
    saved.notified().await;
    stay.end();
    assert_eq!(request.await.unwrap(), None, "the request is gone");
    assert!(r.sec.changed_outside(), "saved and not sealed yet");
    go_on.notify_one();
    for _ in 0..500 {
        if !r.sec.changed_outside() && r.sec.store.decoys(&server.id).unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!r.sec.changed_outside() && r.sec.config().enabled, "sealed");
    assert!(r.sec.store.decoys(&server.id).unwrap().is_empty(), "pruned");
}

#[tokio::test]
async fn a_phone_that_is_out_begins_no_change_and_saves_none() {
    let r = test_rig::rig();
    let out = phone();
    out.stay.end();
    let patch = json!({"seccheck": {"enabled": false}});
    let refused = scope(Some(out.clone()), r.sec.with_settings(&patch, async { panic!("it never begins") as Result<(), HttpError> })).await.unwrap_err();
    assert_eq!((refused.1, refused.2.as_str()), ("stopped", REVOKED));
    assert!(r.records.kept.lock().unwrap().is_empty());

    // It went while the change was being looked at, after its record: the record says that nothing came of it.
    let late = phone();
    let (settings, path, change, stay) = (r.settings.clone(), r.dir.path().join("settings.json"), patch.clone(), late.stay.clone());
    let providers = kagent_providers::ProviderStore::load(r.dir.path().join("providers.json"), kagent_providers::ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    let apply = async move {
        stay.end();
        crate::settings_apply::patch_and_save(&settings, &providers, &path, change, |_| {}).map(|_| ())
    };
    assert_eq!(scope(Some(late), r.sec.with_settings(&patch, apply)).await.unwrap_err().1, "stopped");
    assert!(r.sec.config().enabled && !r.sec.changed_outside() && !r.dir.path().join("settings.json").exists());
    let records = r.records.kept.lock().unwrap().clone();
    assert_eq!((records.len(), &records[1]["refused"]), (2, &json!("stopped")));
}
