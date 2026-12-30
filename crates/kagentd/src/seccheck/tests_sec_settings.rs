//! Settings that cannot be changed behind the owner's back (security review of the core, commit 3).

use serde_json::json;

use super::settings::{Kind, Target};
use super::test_rig::{rig, Rig};
use super::tests_runs::{repo, run};

fn readable(r: &Rig) -> usize {
    r.settings.read().unwrap().seccheck_section().expect("the section can be read").targets.len()
}

/// Point 3: what a label is cut from never makes the section unreadable.
#[test]
fn a_default_label_from_a_path_is_one_the_section_can_hold() {
    let r = rig();
    let hidden = r.folder_with_git("wo\u{202e}rk");
    r.sec.add_target(Kind::Repo, hidden.to_str().unwrap(), None).unwrap();
    assert_eq!(readable(&r), 1, "a hidden character in the path");
    // A space at the cut: the 60th character of the path.
    let base = std::fs::canonicalize(&r.home).unwrap().to_string_lossy().chars().count();
    let spaced = r.folder_with_git(&format!("{} tail", "a".repeat(58 - base)));
    r.sec.add_target(Kind::Repo, spaced.to_str().unwrap(), None).unwrap();
    assert_eq!(readable(&r), 2, "a space at the cut");
}

#[test]
fn a_host_that_is_too_long_in_punycode_is_refused_and_saved_nowhere() {
    let r = rig();
    // Characters far apart: punycode cannot shorten them.
    let label = |l: u32| (0..11).map(|i| char::from_u32(0x4e00 + (l * 11 + i) * 1009 % 20_000).unwrap()).collect::<String>();
    let long = format!("{}.example", (0..7).map(label).collect::<Vec<_>>().join("."));
    assert!(long.len() <= 253, "short enough as typed: {}", long.len());
    let refused = r.sec.add_target(Kind::Site, &long, None).unwrap_err();
    assert!(refused.code == "bad_target" && refused.message.ends_with("it is too long"), "{}", refused.message);
    assert_eq!(readable(&r), 0);
}

/// Point 11: a proof is the proof of that id, kind and value.
#[tokio::test]
async fn a_verify_that_changes_no_proof_row_is_not_proven() {
    let r = rig();
    let t = repo(&r, "work", &[".env"]);
    let other = std::fs::canonicalize(r.folder_with_git("other")).unwrap();
    let swapped = Target { value: other.to_string_lossy().to_string(), ..t.clone() };
    r.settings.write().unwrap().patch(json!({"seccheck": {"targets": [swapped]}})).unwrap();
    // Sealed here, so that only the proof row is left to say no.
    r.sec.seal_current();
    assert_eq!(r.sec.verify(&t.id, "owner").await.unwrap_err().code, "not_proven");
}

/// Point 17: a section changed behind the owner's back counts as off.
#[tokio::test]
async fn a_section_changed_outside_is_off_and_starts_nothing() {
    let r = rig();
    let t = repo(&r, "work", &[".env"]);
    r.settings.write().unwrap().patch(json!({"seccheck": {"cloudReports": true}})).unwrap();
    assert!(!r.sec.config().enabled && !r.sec.config().cloud_reports, "off, and no cloud model");
    assert_eq!(run(&r, &t.id, "inventory").await.unwrap_err().code, "off");
    assert_eq!(r.sec.verify(&t.id, "owner").await.unwrap_err().code, "changed_outside");
}

/// Point 15: one lock over writing a piece with its row and over removing, so a sweep never takes the file a row is about to name.
#[test]
fn removing_evidence_waits_while_a_write_holds_the_evidence() {
    let r = rig();
    let store = &r.sec.store;
    store.put_evidence("f", "proof", "the same").unwrap();
    let held = store.files();
    std::thread::scope(|threads| {
        let others = [threads.spawn(|| store.sweep_evidence(i64::MAX / 2).unwrap()), threads.spawn(|| store.forget_evidence("t_gone").unwrap()), threads.spawn(|| store.put_evidence("g", "proof", "other").unwrap())];
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(others.iter().all(|o| !o.is_finished()), "one of them did not wait");
        drop(held);
    });
}

/// Point 17: the list is looked at and confirmed; an add does not launder an outside change.
#[test]
fn only_confirm_turns_a_changed_section_on_again_and_it_drops_what_has_no_proof_row() {
    let r = rig();
    let t = repo(&r, "work", &[".env"]);
    let forged = Target { id: "t_0badf00d".into(), value: "/elsewhere".into(), ..t.clone() };
    r.settings.write().unwrap().patch(json!({"seccheck": {"targets": [t.clone(), forged]}})).unwrap();
    assert!(r.sec.changed_outside() && !r.sec.config().enabled);
    r.sec.add_target(Kind::Server, "web1", None).unwrap();
    assert!(r.sec.changed_outside(), "an add is not a confirmation");
    r.sec.confirm_settings().unwrap();
    assert!(!r.sec.changed_outside() && r.sec.config().enabled);
    let left: Vec<String> = r.sec.config().targets.iter().map(|t| t.id.clone()).collect();
    assert!(left.len() == 2 && !left.contains(&"t_0badf00d".to_string()), "{left:?}");
}

#[test]
fn a_first_start_seals_the_default_section_and_no_other() {
    let r = rig();
    let start = |section: Option<serde_json::Value>| {
        let dir = tempfile::tempdir().unwrap();
        let settings = std::sync::Arc::new(std::sync::RwLock::new(crate::settings::Settings::defaults()));
        if let Some(section) = section {
            settings.write().unwrap().patch(json!({ "seccheck": section })).unwrap();
        }
        let sec = super::SecCheck::new(super::test_rig::deps(dir.path(), &r.net, &r.clock, &settings, &r.records)).unwrap();
        sec.changed_outside()
    };
    assert!(!start(None));
    assert!(start(Some(json!({"enabled": true}))));
}

/// The sentences of "Not checked" are for the owner: a target by its label, no build stages.
#[test]
fn not_checked_is_said_in_plain_words() {
    let r = rig();
    r.sec.add_target(Kind::Server, "web1", Some("Mail box")).unwrap();
    let lines = r.sec.not_checked(|_| true).unwrap().join("\n");
    assert!(lines.contains("Mail box: ") && !lines.contains("t_") && !lines.contains("stage") && lines.contains("not built yet"), "{lines}");
}
