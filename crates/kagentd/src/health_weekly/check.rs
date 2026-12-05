//! The daemon's side of the weekly check: the `CheckRunner` of the task runner, and the real places the notice goes.

use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use kagent_core::protocol::AgentEvent;

use super::announce::{self, Held, Out};
use super::run::{run_check, Parts};
use crate::notify::Notification;
use crate::tasks::runner::CheckRunner;
use crate::tasks::store::Task;
use crate::AppState;

/// The notice the quiet hours hold: one for the daemon.
fn held() -> &'static Held {
    static HELD: OnceLock<Held> = OnceLock::new();
    HELD.get_or_init(Held::default)
}

/// The real channels: the events of the daemon, the notifier, the quiet hours of the alerts, `telegram.notifyAlerts`.
pub struct Real(pub Arc<AppState>);

#[async_trait]
impl Out for Real {
    fn event(&self, event: AgentEvent) {
        let _ = self.0.events.send(event);
    }
    async fn notify(&self, notification: Notification) {
        let _ = self.0.notifier.send(notification).await;
    }
    fn quiet(&self) -> bool {
        self.0.alerts.quiet_now()
    }
    fn telegram_goes(&self) -> bool {
        self.0.settings.read().unwrap().telegram_config().notify_alerts
    }
}

pub struct Check {
    st: Arc<AppState>,
}

impl Check {
    pub fn new(st: Arc<AppState>) -> Self {
        Self { st }
    }
}

#[async_trait]
impl CheckRunner for Check {
    async fn run(&self, _task: &Task) -> Result<String, String> {
        let cfg = self.st.settings.read().unwrap().health_config().weekly;
        let mut ctx = kagent_core::tool::ToolContext::standalone(std::time::Duration::from_secs(60), 24_000);
        ctx.services = Some(self.st.services.clone());
        let env = kagent_core::health::real_env(&ctx);
        let runner = kagent_core::health::collect::ExecRunner::new(&ctx);
        let ocr_tmp = self.st.ocr.loc.root.join("tmp");
        let checked = run_check(&Parts { runner: &runner, env: &env, cfg: &cfg, ocr_tmp: Some(&ocr_tmp), remember: true, history: self.st.tasks.data_dir().map(|d| d.join(HISTORY_FILE)).as_deref() }).await;
        if let (Some(dir), Some(report)) = (self.st.tasks.data_dir(), kagent_core::health::last_report()) {
            if let Err(e) = kagent_core::health::save_report(&dir.join(REPORT_FILE), &report) {
                tracing::warn!("the weekly health report could not be saved: {e}");
            }
        }
        announce::announce(&Real(self.st.clone()), held(), &checked.findings).await;
        Ok(checked.line)
    }
}

/// The two small files of the weekly check, beside the task file.
pub const HELD_FILE: &str = "health-weekly-held.txt";
pub const HISTORY_FILE: &str = "health-weekly-history.json";
pub const REPORT_FILE: &str = "health-weekly-report.json";

/// At the start of the daemon: the held notice and the last report of the weekly scan come back from the data folder.
pub fn restore(st: &AppState) {
    let Some(dir) = st.tasks.data_dir() else { return };
    held().bind(dir.join(HELD_FILE));
    kagent_core::health::restore_report(&dir.join(REPORT_FILE));
}

pub async fn release_held(st: &Arc<AppState>) {
    announce::release(&Real(st.clone()), held()).await;
}
