//! The break reminders through a whole `Tracker`: what is delivered, how, and to whom.

use std::sync::atomic::Ordering;

use serde_json::json;

use super::attend::{rig, TRig};
use super::*;
use crate::notify::Urgency;

fn code() -> Scene {
    at("code", "notes.md - Visual Studio Code")
}

/// A rig on a Monday at 08:00 with the switching question out of the way.
fn quiet(patch: serde_json::Value) -> TRig {
    let mut r = rig(patch);
    r.local = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap().and_hms_opt(8, 0, 0).unwrap();
    r
}

/// The break reminders: not the switching question and not the review notice (section 13.6), which have their own tests.
fn breaks_only(r: &mut TRig) -> Vec<(String, Vec<String>, Option<u64>)> {
    r.notices().into_iter().filter(|n| !n.0.contains("seem to be") && !n.0.contains("go through today's hours")).collect()
}

#[tokio::test]
async fn a_stretch_is_a_notice_with_three_buttons_and_a_desktop_notification_and_not_spoken_by_default() {
    let mut r = quiet(json!({"tracker": {"breaks": {"eyes": {"on": false, "min": 20}}}}));
    r.env.voice.store(true, Ordering::SeqCst);
    r.work(51, code()).await;
    let got = breaks_only(&mut r);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].0.contains("Time to stretch"), "{got:?}");
    assert_eq!(got[0].1, ["Done", "Snooze 10 min", "Not now"]);
    assert_eq!(r.env.notes.lock().unwrap().len(), 1);
    assert!(r.env.said.lock().unwrap().is_empty(), "spoken only when the owner turned it on");
}

#[tokio::test]
async fn spoken_when_the_owner_turned_it_on_through_a_voice_that_exists_else_a_notice_only() {
    let mut r = quiet(json!({"tracker": {"breaks": {"spoken": true, "eyes": {"on": false, "min": 20}}}}));
    r.env.voice.store(true, Ordering::SeqCst);
    r.work(51, code()).await;
    assert_eq!(r.env.said.lock().unwrap().len(), 1, "said through the voice that exists");
    assert!(r.env.said.lock().unwrap()[0].contains("stretch"));
    let mut r = quiet(json!({"tracker": {"breaks": {"spoken": true, "eyes": {"on": false, "min": 20}}}}));
    r.work(51, code()).await;
    assert!(r.env.said.lock().unwrap().is_empty(), "no live session and no text-to-speech provider: nothing was said");
    assert_eq!(breaks_only(&mut r).len(), 1, "the notice still came");
    assert_eq!(r.env.notes.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn in_a_call_a_reminder_is_quiet_never_spoken_and_a_low_notification() {
    let mut r = quiet(json!({"tracker": {"breaks": {"spoken": true, "eyes": {"on": false, "min": 20}}}}));
    r.env.voice.store(true, Ordering::SeqCst);
    r.work(51, at("zoom", "Zoom Meeting")).await;
    assert!(r.env.said.lock().unwrap().is_empty(), "never spoken in a call");
    assert_eq!(*r.env.urgencies.lock().unwrap(), [Urgency::Low], "a quiet notification");
    assert_eq!(breaks_only(&mut r).len(), 1);
}

#[tokio::test]
async fn eyes_is_a_quiet_notice_and_a_tray_hint_and_never_spoken() {
    let mut r = quiet(json!({"tracker": {"breaks": {"spoken": true, "stretch": {"on": false, "min": 50}}}}));
    r.env.voice.store(true, Ordering::SeqCst);
    assert!(r.t.hint().is_none());
    r.work(21, code()).await;
    let got = breaks_only(&mut r);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].0.contains("Look away") && got[0].1.is_empty(), "no buttons: {got:?}");
    assert!(r.env.said.lock().unwrap().is_empty() && r.env.notes.lock().unwrap().is_empty(), "no voice and no desktop notification");
    assert!(r.t.hint().is_some_and(|h| h.contains("Look away")), "a hint for the tray");
}

#[tokio::test]
async fn the_answer_to_a_reminder_is_taken_and_a_bad_one_is_refused() {
    let mut r = quiet(json!({"tracker": {"breaks": {"eyes": {"on": false, "min": 20}}}}));
    r.work(51, code()).await;
    breaks_only(&mut r);
    assert!(r.t.reply("nap", "done").is_err() && r.t.reply("stretch", "later").is_err());
    r.t.reply("stretch", "snooze").unwrap();
    r.t.reply("stretch", "done").unwrap();
    // The stretch starts over after Done: nothing more for 49 minutes.
    r.work(40, code()).await;
    assert!(breaks_only(&mut r).is_empty());
}

#[tokio::test]
async fn the_end_of_the_day_is_told_from_the_clock_with_the_hours_worked() {
    let mut r = quiet(json!({"tracker": {"workFolders": [], "breaks": {"eyes": {"on": false, "min": 20}, "stretch": {"on": false, "min": 50}, "lunch": false}}}));
    r.work(30, code()).await;
    r.local = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap().and_hms_opt(16, 29, 50).unwrap();
    r.step(5, code()).await;
    r.step(10, code()).await;
    let got = breaks_only(&mut r);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].0.starts_with("That is 0 h 30 min of work today."), "{got:?}");
}
