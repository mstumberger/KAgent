//! The built-in task (health.md section 9.1): made from the settings, off by default, cannot be deleted, only its switch changes, and its run.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{Local, TimeZone};
use kagent_core::protocol::AgentEvent;
use serde_json::json;
use tokio::sync::broadcast;

use super::settings::{Day, WeeklySection};
use super::sync_task;
use crate::notify::Notification;
use crate::sections::TasksSection;
use crate::tasks::runner::{CheckRunner, Deliverer, Runner, TaskRunner, TurnEnd};
use crate::tasks::store::{RunStatus, SessionPolicy, Task, TaskStore, KIND_HEALTH, WEEKLY_HEALTH, WEEKLY_HEALTH_ID};

fn store() -> (Arc<TaskStore>, tempfile::TempDir, broadcast::Receiver<AgentEvent>) {
    let dir = tempfile::tempdir().unwrap();
    let (events, rx) = broadcast::channel(64);
    (TaskStore::load(dir.path(), events, TasksSection::default()), dir, rx)
}

#[test]
fn the_task_is_made_off_by_default_with_sunday_ten_and_follows_the_settings() {
    let (store, dir, _rx) = store();
    assert!(sync_task(&store, &WeeklySection::default()), "made");
    let t = store.builtin(WEEKLY_HEALTH).unwrap();
    assert_eq!((t.id.as_str(), t.kind.as_str(), t.enabled, t.builtin.as_deref()), (WEEKLY_HEALTH_ID, KIND_HEALTH, false, Some(WEEKLY_HEALTH)));
    assert_eq!(t.schedule_text(), "sun at 10:00");
    assert!(t.next_run.is_some());
    assert!(!sync_task(&store, &WeeklySection::default()), "nothing changed: nothing is saved");
    // The settings switch it on and move it.
    assert!(sync_task(&store, &WeeklySection { enabled: true, day: Day::Friday, hour: 7, ..Default::default() }));
    let t = store.builtin(WEEKLY_HEALTH).unwrap();
    assert!(t.enabled);
    assert_eq!(t.schedule_text(), "fri at 07:00");
    assert_eq!(store.list().len(), 1, "one task, never a second");
    // It is in the file, with its mark, and a restart reads it back.
    let (events, _) = broadcast::channel(4);
    let again = TaskStore::load(dir.path(), events, TasksSection::default());
    assert_eq!(again.builtin(WEEKLY_HEALTH).unwrap().builtin.as_deref(), Some(WEEKLY_HEALTH));
    assert!(TaskStore::view(&again.builtin(WEEKLY_HEALTH).unwrap())["builtin"] == "weekly_health", "the Tasks page can mark it");
}

#[test]
fn it_cannot_be_deleted_and_only_its_switch_changes_and_the_switch_reaches_the_setting() {
    let (store, _dir, _rx) = store();
    sync_task(&store, &WeeklySection::default());
    let now = Local::now();
    let e = store.delete(WEEKLY_HEALTH_ID).unwrap_err().to_string();
    assert!(e.contains("cannot be deleted") && e.contains("System -> Health check"), "{e}");
    assert!(store.builtin(WEEKLY_HEALTH).is_some());
    for patch in [json!({"title": "x"}), json!({"what": "x"}), json!({"schedule": "every day 08:00"}), json!({"kind": "remind"}), json!({"deliver": ["desktop"]}), json!({"timeoutMin": 5}), json!({"enabled": true, "title": "x"})] {
        let e = store.update(WEEKLY_HEALTH_ID, patch.clone(), now).unwrap_err().to_string();
        assert!(e.contains("changes only its switch here"), "{patch}: {e}");
    }
    let seen: Arc<Mutex<Vec<(String, bool)>>> = Default::default();
    let sink = seen.clone();
    store.set_builtin_hook(Arc::new(move |name, on| sink.lock().unwrap().push((name.to_string(), on))));
    assert!(store.update(WEEKLY_HEALTH_ID, json!({"enabled": true}), now).unwrap().enabled);
    assert_eq!(*seen.lock().unwrap(), [("weekly_health".to_string(), true)], "the setting is told");
    // An ordinary task is untouched by all of this.
    let plain = store.add(crate::tasks::store::TaskInput::parse(json!({"what": "x", "kind": "remind"})).unwrap(), now).unwrap();
    store.update(&plain.id, json!({"title": "renamed"}), now).unwrap();
    assert_eq!(seen.lock().unwrap().len(), 1);
    store.delete(&plain.id).unwrap();
}

struct Never(broadcast::Sender<AgentEvent>);

#[async_trait]
impl TaskRunner for Never {
    async fn session(&self, _: SessionPolicy, _: &str, _: Option<&str>) -> anyhow::Result<String> {
        unreachable!("a health check is no turn")
    }
    async fn leave_out(&self, _: &str, _: &kagent_core::session::context_off::ContextOff) -> anyhow::Result<()> {
        unreachable!()
    }
    async fn send(&self, _: &str, _: &str) -> anyhow::Result<()> {
        unreachable!()
    }
    async fn wait_idle(&self, _: &str) -> TurnEnd {
        unreachable!()
    }
    async fn cancel(&self, _: &str) -> bool {
        unreachable!()
    }
    async fn deny(&self, _: &str, _: &str) -> bool {
        unreachable!()
    }
    async fn parent_of(&self, _: &str) -> Option<String> {
        unreachable!()
    }
    async fn open_children(&self, _: &str) -> Vec<String> {
        unreachable!()
    }
    fn waiting_cards(&self) -> Vec<kagent_core::permission::ApprovalRequest> {
        unreachable!()
    }
    fn events(&self) -> broadcast::Receiver<AgentEvent> {
        self.0.subscribe()
    }
}

struct Silent;

#[async_trait]
impl Deliverer for Silent {
    async fn deliver(&self, _: Notification) {
        unreachable!("the check's notice is its own, the runner announces nothing")
    }
}

struct Line(String, std::sync::atomic::AtomicBool);

#[async_trait]
impl CheckRunner for Line {
    async fn run(&self, _: &Task) -> Result<String, String> {
        if self.1.load(std::sync::atomic::Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        Ok(self.0.clone())
    }
}

fn runner(store: &Arc<TaskStore>, check: Arc<dyn CheckRunner>) -> Arc<Runner> {
    let now = Local.with_ymd_and_hms(2026, 11, 29, 10, 0, 0).unwrap();
    Arc::new(Runner { store: store.clone(), runner: Arc::new(Never(broadcast::channel(4).0)), deliver: Arc::new(Silent), now: Arc::new(move || now), checks: Some(check), workflows: None, self_job: None })
}

#[tokio::test]
async fn run_now_runs_a_switched_off_task_and_records_the_line_and_uses_no_agent_slot() {
    let (store, _dir, _rx) = store();
    sync_task(&store, &WeeklySection::default());
    let now = Local.with_ymd_and_hms(2026, 11, 29, 10, 0, 0).unwrap();
    assert!(store.claim(now, 1).is_empty(), "off: not due");
    store.request_run(WEEKLY_HEALTH_ID).unwrap();
    // Another agent task running does not hold it back: a check takes no slot of tasks.maxConcurrent.
    let claimed = store.claim(now, 1);
    assert_eq!(claimed.len(), 1);
    let r = runner(&store, Arc::new(Line("2 things need a look: a; b".into(), Default::default())));
    r.run(&claimed[0], Duration::from_secs(60)).await;
    let t = store.builtin(WEEKLY_HEALTH).unwrap();
    assert_eq!((t.last_status, t.last_result.as_deref()), (Some(RunStatus::Ok), Some("2 things need a look: a; b")));
    assert_eq!(t.runs.last().unwrap().result.as_deref(), Some("2 things need a look: a; b"), "the line is in the run history");
    assert!(!t.enabled, "a run now does not switch it on");
}

#[tokio::test]
async fn the_kill_switch_stops_a_running_check() {
    let (store, _dir, _rx) = store();
    sync_task(&store, &WeeklySection::default());
    let now = Local.with_ymd_and_hms(2026, 11, 29, 10, 0, 0).unwrap();
    store.request_run(WEEKLY_HEALTH_ID).unwrap();
    let claimed = store.claim(now, 1).remove(0);
    let r = runner(&store, Arc::new(Line(String::new(), true.into())));
    let go = tokio::spawn({
        let r = r.clone();
        async move { r.run(&claimed, Duration::from_secs(600)).await }
    });
    while !store.is_running(WEEKLY_HEALTH_ID) {
        tokio::task::yield_now().await;
    }
    assert_eq!(store.stop_kind(KIND_HEALTH), 1);
    tokio::time::timeout(Duration::from_secs(5), go).await.expect("the run ended").unwrap();
    let t = store.builtin(WEEKLY_HEALTH).unwrap();
    assert_eq!(t.last_status, Some(RunStatus::Cancelled));
    assert_eq!(store.stop_kind(KIND_HEALTH), 0, "nothing left to stop");
}
