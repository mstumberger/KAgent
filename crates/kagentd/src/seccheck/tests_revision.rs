//! The revision of the section (security-checks.md section 4, R1 to R5): what moves it, what it is not, and how a request names it.

use std::collections::HashSet;

use serde_json::{json, Value};

use super::revision;
use super::settings::Kind;
use super::test_rig::{rig, Rig};

fn now(r: &Rig) -> String {
    revision::of(&r.settings.read().unwrap())
}

#[test]
fn every_change_of_the_section_moves_it_and_nothing_else_does() {
    let r = rig();
    let server = r.sec.add_target(Kind::Server, "web1", None).unwrap();
    let mut seen = HashSet::from([now(&r)]);
    for section in [
        json!({"cloudReports": true}),
        json!({"signs": {"trusted": ["198.51.100.7"]}}),
        json!({"signs": {"trustedPrograms": ["proxy"]}}),
        json!({"signs": {"servers": [{"target": server.id}]}}),
        json!({"signs": {"servers": [{"target": server.id, "behindProxy": true}]}}),
        json!({"signs": {"thisPc": true}}),
        json!({"enabled": false}),
    ] {
        r.owner_sets(section.clone());
        assert!(seen.insert(now(&r)), "{section}");
    }
    r.sec.remove_target(&server.id).unwrap();
    assert!(seen.insert(now(&r)), "a target that went");

    let before = now(&r);
    r.settings.write().unwrap().patch(json!({"approvalTimeoutSec": 77})).unwrap();
    assert_eq!(now(&r), before, "another setting");
    assert!(before.len() == 64 && before.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(Some(before), r.sec.store.seal().unwrap(), "it does not tell the seal");
}

/// A switch that counts as off while the section waits for a confirm is in the revision as it stands.
#[test]
fn it_is_of_the_section_as_it_stands_not_as_it_counts() {
    let r = rig();
    let before = now(&r);
    r.settings.write().unwrap().patch(json!({"seccheck": {"cloudReports": true}})).unwrap();
    assert!(!r.sec.config().cloud_reports);
    assert_ne!(now(&r), before);
}

#[test]
fn a_section_that_cannot_be_read_has_one_and_a_repair_is_held_to_it() {
    let r = rig();
    let hold = |trusted: &str| r.settings.write().unwrap().extra.insert("seccheck".into(), json!({"signs": {"trusted": [trusted]}}));
    hold("nonsense");
    assert!(r.settings.read().unwrap().seccheck_section().is_err());
    let old = now(&r);
    hold("other nonsense");
    assert_ne!(now(&r), old);
    let held = r.settings.read().unwrap();
    assert_eq!(revision::check(Some(&old), &held).unwrap_err().code, "revision_changed");
    assert!(revision::check(Some(&revision::of(&held)), &held).is_ok() && revision::check(None, &held).is_ok());
}

#[test]
fn it_is_taken_out_of_a_patch_and_one_that_is_no_text_is_refused() {
    let mut patch = json!({"seccheck": {"revision": "abc", "enabled": true}, "approvalTimeoutSec": 5});
    assert_eq!(revision::take(&mut patch).unwrap().as_deref(), Some("abc"));
    assert_eq!(patch, json!({"seccheck": {"enabled": true}, "approvalTimeoutSec": 5}));
    assert_eq!(revision::take(&mut patch).unwrap(), None);
    for wrong in [Value::Null, json!(1), json!(["abc"])] {
        assert_eq!(revision::take(&mut json!({"seccheck": {"revision": wrong}})).unwrap_err().code, "bad_revision");
    }
    for (body, seen) in [("", None), ("{}", None), (r#"{"revision":"abc"}"#, Some("abc"))] {
        assert_eq!(revision::of_confirm(body.as_bytes()).unwrap().as_deref(), seen, "{body}");
    }
    for body in ["null", "[]", "x", r#"{"revision":null}"#, r#"{"Revision":"abc"}"#, r#"{"revision":"abc","also":1}"#] {
        let refused = revision::of_confirm(body.as_bytes()).unwrap_err();
        assert_eq!((refused.code, refused.status().as_u16()), ("bad_revision", 400), "{body}");
    }
}
