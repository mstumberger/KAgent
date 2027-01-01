//! A change of the security checks between a look and a write is never lost (security-checks.md section 4, R1 to R5): for each list and for
//! the confirm, from the window and from a phone, through the production door.

use kagent_core::audit::remote::{scope, RemoteOrigin};

use super::tests::PHONE;
use super::tests_door::Answer;
use super::tests_seccheck::{answer, Phone};
use super::*;
use crate::seccheck::settings::Kind;
use crate::seccheck::test_rig;

const SETTINGS: &str = "/api/settings";
const CONFIRM: &str = "/api/seccheck/settings/confirm";

#[derive(Debug, Clone, Copy, PartialEq)]
enum From {
    Window,
    Phone,
}

impl From {
    fn other(self) -> Self {
        if self == Self::Window { Self::Phone } else { Self::Window }
    }

    async fn look(self, p: &Phone) -> Value {
        let Answer(status, seen) = match self {
            Self::Window => p.window("GET", "/api/seccheck", "").await,
            Self::Phone => p.plain("GET", "/api/seccheck", "").await,
        };
        assert_eq!(status, 200, "{seen}");
        seen
    }

    async fn sends(self, p: &Phone, method: &str, target: &str, body: Value) -> Answer {
        match self {
            Self::Window => p.window(method, target, &body.to_string()).await,
            Self::Phone => answer(p.signed(method, target, &body.to_string()).await).await,
        }
    }

    async fn saves(self, p: &Phone, revision: Option<&Value>, signs: &Value) -> Answer {
        let mut section = json!({"signs": signs});
        if let Some(revision) = revision {
            section["revision"] = revision.clone();
        }
        self.sends(p, "PUT", SETTINGS, json!({"seccheck": section})).await
    }
}

fn file(p: &Phone) -> Vec<u8> {
    std::fs::read(p.sec.dir.path().join("settings.json")).unwrap()
}

#[tokio::test]
async fn a_list_changed_after_the_look_is_not_put_back() {
    let p = Phone::new().await;
    let sec = p.sec.sec.clone();
    let [one, two] = ["web1", "web2"].map(|alias| sec.add_target(Kind::Server, alias, None).unwrap().id);
    let watched = |ids: &[&String]| json!({"servers": ids.iter().map(|id| json!({"target": id, "behindProxy": false})).collect::<Vec<_>>()});
    // What stands at the look, what the other one leaves of it, and what would be sent from the old look.
    let lists = [
        (json!({"trusted": ["198.51.100.7", "203.0.113.9"]}), json!({"trusted": ["198.51.100.7"]}), json!({"trusted": ["198.51.100.7", "203.0.113.9", "192.0.2.1"]})),
        (json!({"trustedPrograms": ["mine", "gone"]}), json!({"trustedPrograms": ["mine"]}), json!({"trustedPrograms": ["mine", "gone", "more"]})),
        (watched(&[&one, &two]), watched(&[&one]), watched(&[&two, &one])),
    ];
    for who in [From::Window, From::Phone] {
        for (stands, left, sent) in &lists {
            let case = format!("{who:?} {sent}");
            assert_eq!(who.saves(&p, None, stands).await.0, 204, "{case}: without a revision as before");
            let seen = who.look(&p).await["revision"].clone();
            assert!(seen.is_string(), "{case}: {seen}");
            let theirs = who.other().look(&p).await["revision"].clone();
            assert_eq!(theirs, seen, "{case}: one revision for everybody");
            assert_eq!(who.other().saves(&p, Some(&theirs), left).await.0, 204, "{case}");

            let (section, on_disk) = (sec.config(), file(&p));
            assert_eq!(who.saves(&p, Some(&seen), sent).await.code(), (409, "revision_changed"), "{case}");
            assert_eq!(sec.config(), section, "{case}");
            assert_eq!(file(&p), on_disk, "{case}");
            assert!(!sec.changed_outside(), "{case}");

            let again = who.look(&p).await["revision"].clone();
            assert_eq!(who.saves(&p, Some(&again), sent).await.0, 204, "{case}: after a new look");
            assert!(!String::from_utf8(file(&p)).unwrap().contains("revision"), "{case}: it is not stored");
        }
    }
}

#[tokio::test]
async fn a_refused_revision_saves_no_other_setting_of_the_same_request() {
    let p = Phone::new().await;
    let timeout = p.sec.settings.read().unwrap().approval_timeout_sec;
    let body = json!({"approvalTimeoutSec": timeout + 1, "seccheck": {"revision": "0".repeat(64), "cloudReports": true}});
    assert_eq!(From::Phone.sends(&p, "PUT", SETTINGS, body).await.code(), (409, "revision_changed"));
    assert!(p.sec.settings.read().unwrap().approval_timeout_sec == timeout && !p.sec.sec.config().cloud_reports);
    let wrong = json!({"seccheck": {"revision": null, "cloudReports": true}});
    assert_eq!(From::Phone.sends(&p, "PUT", SETTINGS, wrong).await.code(), (400, "bad_revision"));
    assert!(!p.sec.sec.config().cloud_reports);
}

#[tokio::test]
async fn a_confirm_seals_only_the_section_that_was_looked_at() {
    for who in [From::Window, From::Phone] {
        let p = Phone::new().await;
        let sec = p.sec.sec.clone();
        // Past the owner's routes, as a program that writes the file.
        let outside = |section: Value| p.sec.settings.write().unwrap().patch(json!({ "seccheck": section })).unwrap();
        outside(json!({"signs": {"trusted": ["198.51.100.7"]}}));
        let seen = who.look(&p).await;
        assert!(seen["changedOutside"] == true && seen["pending"]["cloudReports"] == false, "{seen}");
        outside(json!({"cloudReports": true}));
        assert_eq!(who.sends(&p, "POST", CONFIRM, json!({"revision": seen["revision"]})).await.code(), (409, "revision_changed"), "{who:?}");
        assert!(sec.changed_outside() && !sec.config().cloud_reports, "{who:?}");
        assert!(p.sec.records.kept.lock().unwrap().iter().all(|r| r["phase"] != "settings-confirm"), "{who:?}: nothing was put in force");

        // The other one changes a list: it is saved and waits too.
        let seen = who.look(&p).await["revision"].clone();
        assert_eq!(who.other().saves(&p, Some(&seen), &json!({"trusted": []})).await.0, 204, "{who:?}");
        assert_eq!(who.sends(&p, "POST", CONFIRM, json!({"revision": seen})).await.code(), (409, "revision_changed"), "{who:?}");
        assert!(sec.changed_outside(), "{who:?}");

        let seen = who.look(&p).await["revision"].clone();
        assert_eq!(who.sends(&p, "POST", CONFIRM, json!({"revision": seen})).await.0, 204, "{who:?}");
        assert!(!sec.changed_outside() && sec.config().cloud_reports && sec.config().signs.trusted.is_empty(), "{who:?}");
    }
}

/// An app and a page from before the revision.
#[tokio::test]
async fn a_confirm_without_a_revision_is_taken_as_before() {
    for who in [From::Window, From::Phone] {
        for body in ["", "{}"] {
            let p = Phone::new().await;
            p.sec.settings.write().unwrap().patch(json!({"seccheck": {"cloudReports": true}})).unwrap();
            assert!(p.sec.sec.changed_outside());
            let Answer(status, said) = match who {
                From::Window => p.window("POST", CONFIRM, body).await,
                From::Phone => answer(p.signed("POST", CONFIRM, body).await).await,
            };
            assert_eq!(status, 204, "{who:?} {body}: {said}");
            assert!(!p.sec.sec.changed_outside());
        }
    }
}

/// The other change comes when the request was let in and recorded, right before its save: the comparison is under the lock of the save.
#[tokio::test]
async fn a_change_between_the_record_and_the_save_is_kept() {
    let r = test_rig::rig();
    r.owner_sets(json!({"signs": {"trusted": ["198.51.100.7", "203.0.113.9"]}}));
    let seen = crate::seccheck::revision::of(&r.settings.read().unwrap());
    let patch = json!({"seccheck": {"revision": seen, "signs": {"trusted": ["198.51.100.7", "203.0.113.9", "192.0.2.1"]}}});
    let providers = kagent_providers::ProviderStore::load(r.dir.path().join("providers.json"), kagent_providers::ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    let (sec, settings, path, change) = (r.sec.clone(), r.settings.clone(), r.dir.path().join("settings.json"), patch.clone());
    let apply = async move {
        settings.write().unwrap().patch(json!({"seccheck": {"signs": {"trusted": ["198.51.100.7"]}}})).unwrap();
        sec.seal_current();
        crate::settings_apply::patch_and_save(&settings, &providers, &path, change, |_| {}).map(|_| ())
    };
    let phone = RemoteOrigin { device: PHONE.into(), name: "Pixel".into(), ..Default::default() };
    let refused = scope(Some(phone), r.sec.with_settings(&patch, apply)).await.unwrap_err();
    assert_eq!((refused.0.as_u16(), refused.1), (409, "revision_changed"));
    assert!(r.sec.config().signs.trusted == ["198.51.100.7"] && !r.sec.changed_outside());
    let records = r.records.kept.lock().unwrap().clone();
    assert_eq!(records.len(), 2, "{records:?}");
    assert_eq!((&records[0]["changed"], &records[1]["refused"]), (&json!({"signs.trusted": "changed"}), &json!("revision_changed")));
}
