//! The harness of the watch tests: the fake `gh` with one answer per kind of call (from documentation, not recorded), a fake clock, the
//! setting as a switch, and the notices and the audit file to read back.

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, TimeZone, Utc};
use kagent_core::protocol::AgentEvent;
use tokio::sync::broadcast;

use super::gh::fake::FakeGh;
use super::gh::{PrNumber, ProgramSource, Repo, Runner};
use super::settings::PrReadiness;
use super::{Deps, NewWatch, Readiness};

/// The fake's tail: the answer of a call is the files `out.<kind>`, `err.<kind>` and `code.<kind>` of its folder, the kind being the
/// first two words, or for `api --hostname github.com graphql` its first and fourth (`authstatus`, `prview`, `prchecks`, `apigraphql`).
const TAIL: &str = r#"k="$1$2"; [ "$1" = api ] && k="$1$4"; [ -f "$d/out.$k" ] && cat "$d/out.$k"; [ -f "$d/err.$k" ] && cat "$d/err.$k" >&2; exit $(cat "$d/code.$k" 2>/dev/null || echo 0)"#;

pub const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
pub const BRANCH: &str = "kagent/run_x/t1";

pub struct H {
    pub gh: FakeGh,
    pub r: Readiness,
    pub clock: Arc<Mutex<DateTime<Utc>>>,
    pub set: Arc<Mutex<PrReadiness>>,
    pub tx: broadcast::Sender<AgentEvent>,
    pub rx: broadcast::Receiver<AgentEvent>,
    pub dir: tempfile::TempDir,
    pub runner: Arc<Runner>,
}

pub fn start_time() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 23, 7, 0, 0).unwrap()
}

impl H {
    pub fn new() -> H {
        let gh = FakeGh::new(TAIL);
        let src = gh.source();
        H::over(gh, src, Vec::new())
    }

    pub fn with_source(src: ProgramSource) -> H {
        H::over(FakeGh::new(TAIL), src, Vec::new())
    }

    /// The daemon's environment as `env` (the guard filters it).
    pub fn with_env(env: Vec<(std::ffi::OsString, std::ffi::OsString)>) -> H {
        let gh = FakeGh::new(TAIL);
        let src = gh.source();
        H::over(gh, src, env)
    }

    fn over(gh: FakeGh, src: ProgramSource, env: Vec<(std::ffi::OsString, std::ffi::OsString)>) -> H {
        let (tx, rx) = broadcast::channel(256);
        let runner = Arc::new(Runner::new(src, gh.path().join("cwd-folder"), env, None).unwrap());
        let dir = tempfile::Builder::new().prefix("kp-pr-").tempdir().unwrap();
        let clock = Arc::new(Mutex::new(start_time()));
        let set = Arc::new(Mutex::new(PrReadiness { enabled: true, max_days: 7 }));
        let r = Readiness::new(make_deps(dir.path(), &clock, &set, &tx, &runner));
        H { gh, r, clock, set, tx, rx, dir, runner }
    }

    /// Deps over this harness's folder: a second `Readiness` made from them is a restart.
    pub fn deps(&self) -> Deps {
        make_deps(self.dir.path(), &self.clock, &self.set, &self.tx, &self.runner)
    }

    pub fn put(&self, kind: &str, out: &str, err: &str, code: i32) {
        let p = self.gh.path();
        std::fs::write(p.join(format!("out.{kind}")), out).unwrap();
        std::fs::write(p.join(format!("err.{kind}")), err).unwrap();
        std::fs::write(p.join(format!("code.{kind}")), code.to_string()).unwrap();
    }

    pub fn view(&self, text: &str) {
        self.put("prview", text, "", 0);
    }

    pub fn checks(&self, text: &str) {
        self.put("prchecks", text, "", 0);
    }

    pub fn threads(&self, text: &str) {
        self.put("apigraphql", text, "", 0);
    }

    /// A ready pull request: approved, clean, required checks green, no open thread.
    pub fn all_ok(&self) {
        self.view(include_str!("fixtures/view_ready.json"));
        self.checks(include_str!("fixtures/checks_pass.json"));
        self.threads(include_str!("fixtures/threads_none.json"));
    }

    pub fn new_watch(&self, task: &str) -> NewWatch {
        NewWatch {
            run: "run_x".into(),
            run_title: "a run".into(),
            task: task.into(),
            repo: Repo::parse("owner/repo").unwrap(),
            number: PrNumber::new(12).unwrap(),
            branch: BRANCH.into(),
            pushed: Some(SHA.into()),
        }
    }

    pub fn watch(&self, task: &str) {
        self.r.start_watch(self.new_watch(task)).unwrap();
    }

    pub fn advance(&self, secs: i64) {
        *self.clock.lock().unwrap() += Duration::seconds(secs);
    }

    pub fn now(&self) -> DateTime<Utc> {
        *self.clock.lock().unwrap()
    }

    pub fn set_enabled(&self, on: bool) {
        self.set.lock().unwrap().enabled = on;
    }

    /// The kind of each call so far: `pr view`, `pr checks`, `api graphql` (its 1st and 4th word, after `--hostname github.com`), `auth status`.
    pub fn kinds(&self) -> Vec<String> {
        self.gh.calls().iter().map(|c| if c[0] == "api" { format!("{} {}", c[0], c[3]) } else { format!("{} {}", c[0], c[1]) }).collect()
    }

    pub fn count(&self, kind: &str) -> usize {
        self.kinds().iter().filter(|k| *k == kind).count()
    }

    /// The notices sent since the last call (their texts).
    pub fn notices(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            if let AgentEvent::Notice { text, .. } = ev {
                out.push(text);
            }
        }
        out
    }

    pub fn watch_state(&self, task: &str) -> super::store::Watch {
        self.r.watch_of("run_x", task).unwrap()
    }

    pub fn audit_text(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("audit.jsonl")).unwrap_or_default()
    }
}

fn make_deps(dir: &std::path::Path, clock: &Arc<Mutex<DateTime<Utc>>>, set: &Arc<Mutex<PrReadiness>>, tx: &broadcast::Sender<AgentEvent>, runner: &Arc<Runner>) -> Deps {
    let (clock, set) = (clock.clone(), set.clone());
    let audit = Arc::new(kagent_core::audit::AuditLog::open(&dir.join("audit.jsonl")).unwrap());
    Deps {
        dir: dir.join("readiness"),
        settings: Arc::new(move || set.lock().unwrap().clone()),
        events: tx.clone(),
        audit: Some(audit),
        runner: runner.clone(),
        clock: Arc::new(move || *clock.lock().unwrap()),
    }
}
