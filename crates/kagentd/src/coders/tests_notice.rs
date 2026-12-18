//! The notice at the end of a coder run (coders.md section 8.4): by each rule, on the channels its keys switch on, once, without the
//! run's output. A fake sink stands in for `notify.rs`; fake tools only. Part of `tests.rs`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kagent_core::agent::children::{ChildStatus, CoderEnd, CoderTool};
use kagent_core::protocol::AgentEvent;
use kagent_core::session::SessionOrigin;

use super::super::notice::{decide, plain, text, Outcome};
use super::super::settings::CodersSection;
use super::rig;
use crate::notify::{Channel, Notification};

fn end(status: ChildStatus, error: Option<&str>) -> CoderEnd {
    CoderEnd { status, text: "the report SECRET123".into(), detail: String::new(), error: error.map(str::to_string), usage: Default::default() }
}

fn minutes(m: u64) -> Duration {
    Duration::from_secs(m * 60)
}

#[test]
fn a_done_run_is_noticed_from_the_threshold_a_failure_always_a_stop_and_a_workflow_never() {
    let cfg = CodersSection::default();
    assert_eq!(cfg.notify_after_min, 2);
    let done = end(ChildStatus::Done, None);
    assert_eq!(decide(&cfg, &done, Duration::from_secs(119), SessionOrigin::Chat), None, "below");
    assert_eq!(decide(&cfg, &done, minutes(2), SessionOrigin::Chat), Some(Outcome::Done), "at");
    assert_eq!(decide(&cfg, &done, minutes(30), SessionOrigin::Voice), Some(Outcome::Done), "above");
    let zero = CodersSection { notify_after_min: 0, ..cfg.clone() };
    assert_eq!(decide(&zero, &done, Duration::ZERO, SessionOrigin::Chat), Some(Outcome::Done), "0: every run");
    assert_eq!(decide(&cfg, &end(ChildStatus::Failed, Some("the tool exited 1")), Duration::ZERO, SessionOrigin::Chat), Some(Outcome::Failed));
    assert_eq!(decide(&cfg, &end(ChildStatus::Failed, Some("timed out after 60 min")), minutes(60), SessionOrigin::Chat), Some(Outcome::TimedOut));
    assert_eq!(decide(&cfg, &end(ChildStatus::Failed, Some("usage limit reached: resets 3pm")), minutes(1), SessionOrigin::Task), Some(Outcome::UsageLimit));
    assert_eq!(decide(&cfg, &end(ChildStatus::Cancelled, None), minutes(30), SessionOrigin::Chat), None, "the owner stopped it");
    assert_eq!(decide(&cfg, &done, minutes(30), SessionOrigin::Run), None, "a workflow run has its own notices");
    assert_eq!(decide(&cfg, &end(ChildStatus::Failed, Some("x")), minutes(30), SessionOrigin::Run), None);
}

#[test]
fn the_text_names_the_job_the_tool_the_folder_and_the_end_and_reads_no_markup() {
    let (head, body) = text(CoderTool::Claude, "Fix <b>the</b> parser & tests\nsecond line", "/home/me/code/app", Outcome::Done, minutes(7));
    assert_eq!(head, "Claude Code finished: Fix b the /b parser tests second line");
    assert_eq!(body, "app, done after 7 min");
    let (head, body) = text(CoderTool::Codex, "x", "/p/<img src=x>", Outcome::UsageLimit, minutes(1));
    assert_eq!((head.as_str(), body.as_str()), ("Codex failed: x", "img src=x, stopped at its usage limit after 1 min"));
    assert_eq!(plain(&"a".repeat(200), 80).len(), 80);
    assert_eq!(plain("tab\tand\u{1b}[31m", 80), "tab and [31m");
}

#[tokio::test]
async fn a_long_run_that_ends_sends_one_toast_and_one_notification_on_the_channels_that_are_on_without_its_output() {
    let r = rig().await;
    let sent: Arc<Mutex<Vec<Notification>>> = Arc::default();
    let into = sent.clone();
    r.coders.attach_notifier(Arc::new(move |n| into.lock().unwrap().push(n)));
    r.settings.write().unwrap().patch(serde_json::json!({"coders": {"notifyAfterMin": 0, "notifyTelegram": true}})).unwrap();
    let mut events = r.events.subscribe();
    r.tool("echo '{\"k\":\"final\",\"ok\":true,\"text\":\"done SECRET123\"}'");
    let child = r.start("job-notice").await;
    r.wait(&child.id, ChildStatus::Done).await;
    let got = sent.lock().unwrap().clone();
    assert_eq!(got.len(), 1, "one notice per run end: {got:?}");
    assert_eq!(got[0].title, "Claude Code finished: job-notice");
    assert_eq!(got[0].body, "project, done after 0 min");
    assert_eq!(got[0].channels, vec![Channel::Desktop, Channel::Telegram]);
    assert!(!format!("{got:?}").contains("SECRET") && !format!("{got:?}").contains("done SECRET"), "no output of the run");
    let mut toasts = Vec::new();
    while let Ok(ev) = events.try_recv() {
        if let AgentEvent::Notice { key: Some(key), text, session_id, level, .. } = ev {
            if key == format!("coder:{}:ended", child.id) {
                toasts.push((text, session_id, level));
            }
        }
    }
    assert_eq!(toasts, vec![("Claude Code finished: job-notice (project, done after 0 min)".to_string(), Some(r.parent.clone()), "info".to_string())]);
    // Below the threshold nothing is sent; with both channels off only the toast remains.
    r.settings.write().unwrap().patch(serde_json::json!({"coders": {"notifyAfterMin": 5}})).unwrap();
    let short = r.start("job-short").await;
    r.wait(&short.id, ChildStatus::Done).await;
    assert_eq!(sent.lock().unwrap().len(), 1, "a short run is not noticed");
    r.settings.write().unwrap().patch(serde_json::json!({"coders": {"notifyDesktop": false, "notifyTelegram": false}})).unwrap();
    r.tool("exit 3");
    let failed = r.start("job-fail").await;
    r.wait(&failed.id, ChildStatus::Failed).await;
    assert_eq!(sent.lock().unwrap().len(), 1, "both channels off: no notification, the toast only");
}
