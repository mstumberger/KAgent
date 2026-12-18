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
    assert_eq!(decide(&cfg, &end(ChildStatus::Failed, Some("usage limit reached: resets 3pm")), minutes(1), SessionOrigin::Telegram), Some(Outcome::UsageLimit));
    assert_eq!(decide(&cfg, &end(ChildStatus::Failed, Some("x")), minutes(1), SessionOrigin::Task), None, "a scheduled task delivers its own result");
    assert_eq!(decide(&cfg, &done, minutes(30), SessionOrigin::Task), None);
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
    let mut events = r.events.subscribe();
    let failed = r.start("job-fail").await;
    r.wait(&failed.id, ChildStatus::Failed).await;
    assert_eq!(sent.lock().unwrap().len(), 1, "both channels off: no notification, the toast only");
    let toast = std::iter::from_fn(|| events.try_recv().ok()).find_map(|ev| match ev {
        AgentEvent::Notice { key: Some(key), text, level, .. } if key == format!("coder:{}:ended", failed.id) => Some((text, level)),
        _ => None,
    });
    assert_eq!(toast, Some(("Claude Code failed: job-fail (project, failed after 0 min)".to_string(), "warn".to_string())), "the failure toast");
}

#[tokio::test]
async fn a_run_stopped_before_its_end_is_recorded_sends_no_notice() {
    // A Stop that lands while KAgent commits and reads the review: the run ended as stopped, and that decides (coders.md section 8.4).
    let r = rig().await;
    let sent: Arc<Mutex<Vec<Notification>>> = Arc::default();
    let into = sent.clone();
    r.coders.attach_notifier(Arc::new(move |n| into.lock().unwrap().push(n)));
    r.settings.write().unwrap().patch(serde_json::json!({"coders": {"notifyAfterMin": 0}})).unwrap();
    let mut events = r.events.subscribe();
    r.tool("sleep 30");
    let child = r.start("job-stopped").await;
    r.agent.cancel_child(&r.parent, &child.id).await.unwrap();
    let run = super::super::notice::RunEnd { id: &child.id, parent: &r.parent, tool: CoderTool::Claude, title: "job-stopped", ran: minutes(5) };
    let cfg = r.coders.settings();
    super::super::notice::at_end(r.coders.notifier.get().cloned(), &cfg, &r.coders.bursts, &r.agent, &run, &end(ChildStatus::Done, None)).await;
    assert!(sent.lock().unwrap().is_empty(), "no notification");
    assert!(!std::iter::from_fn(|| events.try_recv().ok()).any(|ev| matches!(ev, AgentEvent::Notice { key: Some(k), .. } if k.starts_with("coder:"))), "no toast");
}

#[tokio::test]
async fn failures_of_one_conversation_within_the_window_make_one_more_notice_not_one_each() {
    // No sleeping: the window is a minute, held failures wait, and the test calls the window's end itself.
    let r = rig().await;
    let sent: Arc<Mutex<Vec<Notification>>> = Arc::default();
    let into = sent.clone();
    let sink: super::super::notice::Sink = Arc::new(move |n| into.lock().unwrap().push(n));
    r.coders.attach_notifier(sink.clone());
    r.tool("exit 3");
    for job in ["job-f1", "job-f2", "job-f3"] {
        let c = r.start(job).await;
        r.wait(&c.id, ChildStatus::Failed).await;
    }
    let titles = |s: &Arc<Mutex<Vec<Notification>>>| s.lock().unwrap().iter().map(|n| n.title.clone()).collect::<Vec<_>>();
    assert_eq!(titles(&sent), vec!["Claude Code failed: job-f1".to_string()], "the first at once, the others held");
    super::super::notice::flush(Some(sink), vec![Channel::Desktop], &r.coders.bursts, &r.agent, &r.parent).await;
    let got = sent.lock().unwrap().clone();
    assert_eq!(got.len(), 2, "{got:?}");
    let title = r.agent.store().meta(&r.parent).await.unwrap().title;
    assert_eq!((got[1].title.clone(), got[1].body.clone()), ("2 more coder runs failed".to_string(), format!("in \"{}\"", plain(&title, 80))));
    assert!(!got[1].body.contains("project"), "no folder: the runs may be in different folders");
    let c = r.start("job-f4").await;
    r.wait(&c.id, ChildStatus::Failed).await;
    assert_eq!(titles(&sent).last().map(String::as_str), Some("Claude Code failed: job-f4"), "after the window's notice a failure is noticed at once again");
}

#[test]
fn a_failure_after_the_window_but_before_its_notice_joins_it_and_old_entries_are_dropped() {
    use super::super::notice::{Bursts, Step, WINDOW};
    let b = Bursts::default();
    let t0 = std::time::Instant::now();
    assert_eq!(b.step("p", t0), Step::Now);
    assert_eq!(b.step("p", t0 + Duration::from_secs(10)), Step::Held { timer: Some(t0 + WINDOW) });
    // The window ended, its timer has not fired yet: the failure joins the held ones and starts no second timer.
    assert_eq!(b.step("p", t0 + WINDOW + Duration::from_millis(5)), Step::Held { timer: None });
    assert_eq!(b.take("p"), 2, "both held failures are in the one notice");
    // A conversation whose window is over and that holds nothing is dropped at the next step of any conversation.
    assert_eq!(b.step("q", t0), Step::Now);
    assert_eq!(b.step("r", t0 + WINDOW + Duration::from_secs(1)), Step::Now);
    assert_eq!(b.len(), 1, "only r is kept");
    assert_eq!(b.step("q", t0 + WINDOW + Duration::from_secs(2)), Step::Now, "q starts a new window");
}
