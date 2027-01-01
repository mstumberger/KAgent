//! Which model may read a repository (security-checks.md section 21.2, rule A3), and who sets the switch.

use serde_json::json;

use super::checks::Outcome;
use super::deep_model::may_read;
use super::test_deep_rig::*;
use super::tests_code_runs::planted;

const FILE: [(&str, &str); 1] = [("app.py", "x = 1\n")];

#[tokio::test]
async fn a_cloud_model_reads_only_the_repository_whose_switch_is_on() {
    let a = audit(|_, _| text(NONE));
    let (one, two) = (planted(&a.r, "one", &FILE), planted(&a.r, "two", &FILE));
    a.providers.update("here", |p| p.enabled = false).unwrap();
    let refused = |r: Result<super::runs::Ended, super::Refusal>| r.err().map(|e| e.code);
    for model in ["far::m", "route::mixed", "here::big:cloud", "", "nowhere::m"] {
        a.chat_model(model);
        assert_eq!(refused(a.run(&one).await), Some("no_model"), "{model}");
    }
    // Reports for cloud models are another matter.
    a.chat_model("far::m");
    a.r.settings.write().unwrap().extra.get_mut("seccheck").unwrap()["cloudReports"] = json!(true);
    a.r.sec.seal_current();
    assert!(a.r.sec.config().cloud_reports);
    assert_eq!(refused(a.run(&one).await), Some("no_model"));
    // The switch of the other one does not count.
    a.r.sec.set_cloud_code(&two.id, true, "owner").unwrap();
    assert_eq!(refused(a.run(&one).await), Some("no_model"));
    assert_eq!(a.requests(), 0);
    assert_eq!(a.run(&two).await.unwrap().outcome, Outcome::Ran);
    assert!(a.model.asked.lock().unwrap().iter().all(|r| r.model_ref == "far::m"));
    // It goes with its target: the same folder registered again starts without it.
    a.r.sec.remove_target(&two.id).unwrap();
    let again = a.r.sec.add_target(super::settings::Kind::Repo, &two.value, None).unwrap();
    assert_eq!(refused(a.run(&again).await), Some("no_model"));
}

#[tokio::test]
async fn a_local_model_is_taken_before_any_cloud_one_nobody_chose() {
    let a = audit(|_, _| text(NONE));
    let t = planted(&a.r, "one", &FILE);
    let taken = |t| a.r.sec.deep_reader(t).map(|r| (r.model_ref, r.local)).map_err(|e| e.code);
    // The chat model is in the cloud: the enabled local one is used, never the cloud one that comes first in the list.
    a.chat_model("far::m");
    assert_eq!(taken(&t), Ok(("here::m".into(), true)));
    a.chat_model("route::inner");
    assert_eq!(taken(&t), Ok(("here::m".into(), true)));
    // With the switch the owner's choice holds; without a choice no cloud model is picked for them.
    a.r.sec.set_cloud_code(&t.id, true, "owner").unwrap();
    a.chat_model("far::m");
    assert_eq!(taken(&t), Ok(("far::m".into(), false)));
    a.providers.update("here", |p| p.enabled = false).unwrap();
    a.chat_model("");
    assert_eq!(taken(&t), Err("no_model"));
    assert!(may_read(&a.providers, true, &t.value, "far::m").is_some() && may_read(&a.providers, false, &t.value, "far::m").is_none());
}

#[tokio::test]
async fn the_page_names_the_model_before_the_switch_and_the_run_the_one_it_used() {
    let a = audit(|_, _| text(NONE));
    let t = planted(&a.r, "one", &FILE);
    let seen = || {
        let v = a.r.sec.deep_view(&a.r.sec.target(&t.id).unwrap()).unwrap();
        (v["model"]["name"].as_str().map(str::to_string), v["modelIfCloud"].clone())
    };
    // Off, a cloud chat model: the local one reads, and the question names the one that would.
    a.chat_model("far::m");
    assert_eq!(seen(), (Some("Model (here)".into()), json!({"name": "Model (far)", "local": false})));
    // The switch alone sends nothing elsewhere while the chosen model is a local one.
    a.chat_model("here::m");
    assert_eq!(seen().1, json!({"name": "Model (here)", "local": true}));
    a.providers.update("here", |p| p.enabled = false).unwrap();
    a.chat_model("");
    assert_eq!(seen(), (None, json!(null)));
    a.r.sec.set_cloud_code(&t.id, true, "owner").unwrap();
    a.chat_model("far::m");
    assert_eq!(seen(), (Some("Model (far)".into()), json!(null)));
    let (_, note) = a.ran(&t).await;
    assert!(note.contains("read by Model (far)"), "{note}");
    assert_eq!(a.r.records.kept.lock().unwrap().iter().rev().find(|r| r["check"] == "deep-audit" && r["phase"] == "start").unwrap()["model"], "far::m");
}

#[test]
fn local_means_the_same_for_a_report_as_for_an_audit() {
    let a = audit(|_, _| text(NONE));
    let local = |model: &str| super::tool::all_local(&a.providers, Some(&kagent_core::content_rule::TurnScope { project: None, refs: vec![model.into()] }));
    assert!(local("here::m") && local("route::inner"));
    for model in ["here::big:cloud", "far::m", "route::mixed"] {
        assert!(!local(model) && may_read(&a.providers, false, "/x", model).is_none(), "{model}");
    }
}

#[tokio::test]
async fn a_rule_of_the_project_holds_over_the_switch() {
    let a = audit(|_, _| text(NONE));
    let t = planted(&a.r, "one", &FILE);
    a.r.sec.set_cloud_code(&t.id, true, "owner").unwrap();
    a.chat_model("far::m");
    a.providers.update("here", |p| p.enabled = false).unwrap();
    a.r.settings.write().unwrap().patch(json!({"projectRules": {"rules": {&t.value: {"mode": "localOnly"}}}})).unwrap();
    crate::project_rules::install(&a.providers, a.r.settings.clone());
    assert_eq!(a.r.sec.deep_reader(&t).err().map(|e| e.code), Some("no_model"));
}

#[tokio::test]
async fn switching_it_off_ends_a_run_at_the_next_request() {
    let a = std::sync::Arc::new(audit(|r, _| if r.tools.is_empty() { text(NONE) } else { calls(&[("audit_list", json!({}))]) }));
    let t = planted(&a.r, "one", &FILE);
    a.r.sec.set_cloud_code(&t.id, true, "owner").unwrap();
    a.chat_model("far::m");
    a.model.hangs.store(true, std::sync::atomic::Ordering::SeqCst);
    let started = a.r.sec.start_deep_audit(&t.id, "owner").await.unwrap();
    while a.requests() == 0 {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    // The model holds the first request; what follows it is judged anew.
    let reader = a.r.sec.deep_reader(&t).unwrap();
    assert!(a.r.sec.still_may_read(&t, &reader));
    a.r.sec.set_cloud_code(&t.id, false, "owner").unwrap();
    assert!(!a.r.sec.still_may_read(&t, &reader));
    a.r.sec.stop(&started.run_id).unwrap();
    started.done.await.unwrap();
    // A whole run in which the switch goes off at the second request.
    let sec: std::sync::Arc<std::sync::OnceLock<(std::sync::Arc<super::SecCheck>, String)>> = Default::default();
    let seen = sec.clone();
    let b = audit(move |_, n| {
        if n == 2 {
            let (sec, id) = seen.get().unwrap();
            sec.set_cloud_code(id, false, "owner").unwrap();
        }
        calls(&[("audit_list", json!({}))])
    });
    let t = planted(&b.r, "one", &FILE);
    b.r.sec.set_cloud_code(&t.id, true, "owner").unwrap();
    b.chat_model("far::m");
    let _ = sec.set((b.r.sec.clone(), t.id.clone()));
    assert_eq!(b.run(&t).await.unwrap().outcome, Outcome::Failed("the model may no longer read this code".into()));
    assert_eq!(b.requests(), 2);
}

#[test]
fn the_switch_is_the_owners_and_a_change_from_outside_does_not_count() {
    let a = audit(|_, _| text(NONE));
    let t = planted(&a.r, "one", &FILE);
    let (site, _) = a.r.site("example.org");
    assert_eq!(a.r.sec.set_cloud_code(&site.id, true, "owner").err().map(|e| e.code), Some("wrong_kind"));
    // Absent while false, so a section sealed before this field was there still matches.
    assert!(!a.r.settings.read().unwrap().extra["seccheck"].to_string().contains("cloudCode"));
    // No record, no switch.
    a.r.records.broken.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(a.r.sec.set_cloud_code(&t.id, true, "owner").err().map(|e| e.code), Some("audit_failed"));
    assert!(!a.r.sec.cloud_allowed(&t.id));
    a.r.records.broken.store(false, std::sync::atomic::Ordering::SeqCst);
    // PUT /api/settings, which the page's other switches, the settings tool and an agent would use.
    let path = a.r.dir.path().join("settings.json");
    let mut targets = serde_json::to_value(a.r.sec.config().targets).unwrap();
    targets[0]["cloudCode"] = json!(true);
    assert!(crate::settings_apply::patch_and_save(&a.r.settings, &a.providers, &path, json!({"seccheck": {"targets": targets}}), |_| {}).is_err());
    // Written into the file by hand.
    a.r.settings.write().unwrap().extra.get_mut("seccheck").unwrap()["targets"] = targets;
    assert!(!a.r.sec.cloud_allowed(&t.id) && a.r.sec.changed_outside());
    assert_eq!(a.r.sec.set_cloud_code(&t.id, true, "owner").err().map(|e| e.code), Some("changed_outside"));
    a.r.sec.confirm_settings(None).unwrap();
    assert!(!a.r.sec.cloud_allowed(&t.id) && !a.r.sec.changed_outside(), "Confirm does not switch it on");
    a.r.sec.set_cloud_code(&t.id, true, "owner").unwrap();
    assert!(a.r.sec.cloud_allowed(&t.id));
    let last = a.r.records.kept.lock().unwrap().last().cloned().unwrap();
    assert_eq!((last["phase"].as_str(), last["on"].as_bool()), (Some("cloud-code"), Some(true)));
}
