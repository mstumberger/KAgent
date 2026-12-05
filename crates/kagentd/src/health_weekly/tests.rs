//! The weekly check on fakes (health.md section 9.3, 9.4, 9.6): thresholds, the one notice, the quiet hours, Telegram, and what is removed.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use async_trait::async_trait;
use kagent_core::health::collect::{Ran, Runner};
use kagent_core::health::model::Env;
use kagent_core::platform::{Desktop, PackageManager};
use kagent_core::protocol::AgentEvent;

use super::announce::{announce, release, Held, Out};
use super::run::{run_check, Parts};
use super::settings::WeeklySection;
use crate::notify::{Channel, Notification};

/// A machine that answers each command from a sample; anything else is "not installed".
struct Fake(HashMap<String, Ran>);

#[async_trait]
impl Runner for Fake {
    async fn run(&self, argv: &[&str]) -> Ran {
        self.0.get(&argv.join(" ")).cloned().unwrap_or_else(|| Ran::Missing(argv[0].to_string()))
    }
}

const CORE: &str = "coredumpctl list --json=short --since=-30d --no-pager";
const DF: &str = "df -B1 --output=source,fstype,size,used,avail,target";
const ERRS: &str = "journalctl -p err --since -1d -o cat -q --no-pager";

fn df(used_pct: u64) -> String {
    format!("Filesystem Type 1B-blocks Used Avail Mounted on\n/dev/sda1 ext4 1000 {} {} /\n", used_pct * 10, (100 - used_pct) * 10)
}

fn crashes(program: &str, n: usize, now: i64) -> String {
    let rows: Vec<String> = (0..n).map(|i| format!("{{\"time\":{},\"pid\":{},\"uid\":1000,\"gid\":1000,\"sig\":6,\"corefile\":\"missing\",\"exe\":\"/opt/x/{program}\",\"size\":null}}", (now - 3600 * (i as i64 + 1)) * 1_000_000, 100 + i)).collect();
    format!("[{}]", rows.join(","))
}

/// A quiet machine: nothing crashed, no unit failed, 50 % used, 3 error lines. `tune` changes the answers.
fn machine(now: i64, tune: impl FnOnce(&mut HashMap<String, Ran>)) -> Fake {
    let mut m = HashMap::new();
    m.insert(CORE.to_string(), Ran::Failed { code: Some(1), text: "No coredumps found.".into() });
    m.insert("systemctl --failed --no-legend --plain --no-pager".into(), Ran::Out(String::new()));
    m.insert("systemctl --user --failed --no-legend --plain --no-pager".into(), Ran::Out(String::new()));
    m.insert(DF.into(), Ran::Out(df(50)));
    m.insert(ERRS.into(), Ran::Out("a\nb\nc\n".into()));
    let _ = now;
    tune(&mut m);
    Fake(m)
}

fn env(root: &Path, now: i64) -> Env {
    Env {
        home: root.join("home"),
        uid: std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(root).unwrap()),
        now,
        pm: PackageManager::Unknown,
        desktop: Desktop::Kde,
        proc_root: root.join("proc"),
        ram_roots: vec![root.join("tmp")],
        trash: root.join("home/.local/share/Trash"),
        crash_dir: root.join("var-crash"),
        own_journal_dir: None,
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

async fn check(root: &Path, runner: &Fake, cfg: &WeeklySection, now: i64) -> super::run::Checked {
    for d in ["home", "tmp", "proc"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    run_check(&Parts { runner, env: &env(root, now), cfg, ocr_tmp: Some(&root.join("data/ocr/tmp")), remember: false, history: None }).await
}

#[tokio::test]
async fn under_every_threshold_the_run_says_nothing_to_do_and_there_is_no_notice() {
    let d = tempfile::tempdir().unwrap();
    let t = now();
    let c = check(d.path(), &machine(t, |_| {}), &WeeklySection::default(), t).await;
    assert!(c.findings.is_empty(), "{:?}", c.findings);
    assert_eq!(c.line, "nothing to do");
    let out = Rec::new(false, false);
    announce(&out, &Held::default(), &c.findings).await;
    assert!(out.events.lock().unwrap().is_empty() && out.sent.lock().unwrap().is_empty(), "no notice");
}

#[tokio::test]
async fn over_two_thresholds_there_is_one_notice_with_a_button_and_a_result_line() {
    let d = tempfile::tempdir().unwrap();
    let t = now();
    let m = machine(t, |m| {
        m.insert(CORE.into(), Ran::Out(crashes("jcef_helper", 3, t)));
        m.insert("systemctl --failed --no-legend --plain --no-pager".into(), Ran::Out("● a.service loaded failed failed A\n".into()));
    });
    let c = check(d.path(), &m, &WeeklySection::default(), t).await;
    assert_eq!(c.findings.len(), 2, "{:?}", c.findings);
    assert_eq!(c.line, "2 things need a look: 3 crashes of jcef_helper in 7 days; 1 failed unit");
    let out = Rec::new(false, false);
    announce(&out, &Held::default(), &c.findings).await;
    let events = out.events.lock().unwrap();
    assert_eq!(events.len(), 1, "ONE notice for the run");
    let AgentEvent::Notice { level, text, key, action, .. } = &events[0] else { panic!("a notice") };
    assert_eq!((level.as_str(), key.as_deref()), ("warn", Some("health:weekly")));
    assert_eq!(text, "Health check: 2 things need a look: 3 crashes of jcef_helper in 7 days; 1 failed unit");
    let a = action.as_ref().expect("a button");
    assert_eq!((a.label.as_str(), a.path.as_str()), ("Open", "/api/health/open"));
    let sent = out.sent.lock().unwrap();
    assert_eq!(sent.len(), 1, "and one desktop notification");
    assert_eq!(sent[0].channels, vec![Channel::Desktop], "not Telegram unless the switch says so");
}

#[tokio::test]
async fn the_thresholds_of_the_settings_decide() {
    let d = tempfile::tempdir().unwrap();
    let t = now();
    let m = machine(t, |m| {
        m.insert(CORE.into(), Ran::Out(crashes("brave", 2, t)));
        m.insert(DF.into(), Ran::Out(df(95)));
        m.insert(ERRS.into(), Ran::Out("e\n".repeat(60)));
    });
    let strict = WeeklySection { crashes_per_week: 2, disk_free_percent: 6, journal_errors_per_day: 50, ..Default::default() };
    let c = check(d.path(), &m, &strict, t).await;
    assert_eq!(c.findings.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["crash:brave", "disk:/", "journal"], "2 crashes, 5 % free (under 6 %), 60 error lines");
}

#[tokio::test]
async fn quiet_hours_hold_the_notice_until_they_end_and_telegram_follows_its_switch() {
    let findings = vec![kagent_core::health::weekly::Finding { id: "units".into(), text: "1 failed unit".into(), value: 1 }];
    let out = Rec::new(true, true);
    let held = Held::default();
    announce(&out, &held, &findings).await;
    assert!(out.events.lock().unwrap().is_empty() && out.sent.lock().unwrap().is_empty(), "held in the quiet hours");
    assert_eq!(held.peek().as_deref(), Some("Health check: 1 thing needs a look: 1 failed unit"));
    assert!(!release(&out, &held).await, "still quiet: still held");
    out.quiet.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(release(&out, &held).await, "the hours ended");
    assert_eq!(out.events.lock().unwrap().len(), 1);
    assert_eq!(out.sent.lock().unwrap()[0].channels, vec![Channel::Desktop, Channel::Telegram], "Telegram: notifyAlerts is on");
    assert!(!release(&out, &held).await && held.peek().is_none(), "it goes once");
}

#[tokio::test]
async fn a_held_notice_survives_a_restart_and_goes_once_when_the_hours_end() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("held.txt");
    let findings = vec![kagent_core::health::weekly::Finding { id: "units".into(), text: "1 failed unit".into(), value: 1 }];
    let out = Rec::new(true, false);
    let first = Held::default();
    first.bind(file.clone());
    announce(&out, &first, &findings).await;
    assert!(file.exists(), "held in the quiet hours: written");
    // The daemon restarts inside the quiet hours: a new Held reads the file.
    let second = Held::default();
    second.bind(file.clone());
    assert_eq!(second.peek().as_deref(), Some("Health check: 1 thing needs a look: 1 failed unit"));
    assert!(!release(&out, &second).await, "still quiet");
    out.quiet.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(release(&out, &second).await);
    assert!(std::fs::read_to_string(&file).unwrap().is_empty(), "sent: the file is empty, so a third start does not send it again");
    let third = Held::default();
    third.bind(file);
    assert!(third.peek().is_none());
}

#[test]
fn the_last_weekly_report_is_read_back_and_a_broken_file_is_nothing() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("report.json");
    let r = kagent_core::health::Report { scanned_at: "2026-12-06T10:00:00+00:00".into(), took_ms: 12, causes: vec![], unavailable: vec![] };
    kagent_core::health::save_report(&file, &r).unwrap();
    let back = kagent_core::health::load_report(&file).unwrap();
    assert_eq!((back.scanned_at.as_str(), back.took_ms), ("2026-12-06T10:00:00+00:00", 12));
    std::fs::write(&file, "{ not json").unwrap();
    assert!(kagent_core::health::load_report(&file).is_none());
    assert!(kagent_core::health::load_report(&d.path().join("missing.json")).is_none());
}

#[tokio::test]
async fn a_collector_that_is_missing_is_named_and_is_not_a_zero() {
    let d = tempfile::tempdir().unwrap();
    let t = now();
    let m = machine(t, |m| {
        m.remove(ERRS);
    });
    let c = check(d.path(), &m, &WeeklySection::default(), t).await;
    assert!(c.findings.is_empty());
    assert_eq!(c.line, "nothing to do. Not read: journal: journalctl is not installed");
}

#[tokio::test]
async fn the_run_removes_only_its_own_old_temp_files_and_says_so_and_can_be_switched_off() {
    let d = tempfile::tempdir().unwrap();
    let t = now();
    let (own, theirs, ocr) = (d.path().join("tmp/kagent-old"), d.path().join("tmp/other-old"), d.path().join("data/ocr/tmp/read-old.png"));
    for p in [&own, &theirs] {
        std::fs::create_dir_all(p).unwrap();
    }
    std::fs::create_dir_all(ocr.parent().unwrap()).unwrap();
    std::fs::write(&ocr, "i").unwrap();
    // The check's clock is three days ahead, so everything made now is old enough.
    let later = t + 3 * 86_400;
    let on = check(d.path(), &machine(later, |_| {}), &WeeklySection::default(), later).await;
    assert!(!own.exists() && !ocr.exists() && theirs.exists(), "KAgent's own went, the other folder stayed");
    assert!(on.line.starts_with("nothing to do. removed 2 of KAgent's own temp files ("), "{}", on.line);
    // Switched off: nothing is removed.
    std::fs::create_dir_all(&own).unwrap();
    let off = check(d.path(), &machine(later, |_| {}), &WeeklySection { clean_own_temp: false, ..Default::default() }, later).await;
    assert!(own.exists() && off.line == "nothing to do");
}

#[test]
fn the_run_has_no_way_to_apply_a_fix() {
    // The folder of the weekly check never reaches the modules that change anything but its own temp files.
    for (name, src) in [
        ("run.rs", include_str!("run.rs")),
        ("announce.rs", include_str!("announce.rs")),
        ("check.rs", include_str!("check.rs")),
        ("mod.rs", include_str!("mod.rs")),
        ("http.rs", include_str!("http.rs")),
    ] {
        for banned in ["health::fix", "fix_exec", "health::trash", "trash::", "run_undo", "privileged(", "sudo", "Command::new", "remove_dir", "remove_file", "std::fs::rename"] {
            assert!(!src.lines().filter(|l| !l.trim_start().starts_with("//")).any(|l| l.contains(banned)), "{name} mentions {banned}");
        }
    }
    // And own_temp.rs is the one place that removes, with its two rows.
    let own = include_str!("../../../kagent-core/src/health/own_temp.rs");
    assert_eq!(own.matches("remove_dir_all(").count() + own.matches("remove_file(").count(), 2, "one removal for a folder, one for a file or a link");
}

/// Records what the notice would do.
struct Rec {
    events: Mutex<Vec<AgentEvent>>,
    sent: Mutex<Vec<Notification>>,
    quiet: std::sync::atomic::AtomicBool,
    telegram: bool,
}

impl Rec {
    fn new(quiet: bool, telegram: bool) -> Self {
        Self { events: Default::default(), sent: Default::default(), quiet: quiet.into(), telegram }
    }
}

#[async_trait]
impl Out for Rec {
    fn event(&self, event: AgentEvent) {
        self.events.lock().unwrap().push(event);
    }
    async fn notify(&self, notification: Notification) {
        self.sent.lock().unwrap().push(notification);
    }
    fn quiet(&self) -> bool {
        self.quiet.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn telegram_goes(&self) -> bool {
        self.telegram
    }
}

#[tokio::test]
async fn each_run_is_recorded_and_the_second_says_how_the_problem_moved() {
    let d = tempfile::tempdir().unwrap();
    for x in ["home", "tmp", "proc"] {
        std::fs::create_dir_all(d.path().join(x)).unwrap();
    }
    let file = d.path().join("data/health-weekly-history.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let failed = |n: usize| (0..n).map(|i| format!("● u{i}.service loaded failed failed U\n")).collect::<String>();
    let mut lines = Vec::new();
    for (i, n) in [1usize, 2].into_iter().enumerate() {
        let t = now() + (i as i64) * 7 * 86_400;
        let m = machine(t, |m| {
            m.insert("systemctl --failed --no-legend --plain --no-pager".into(), Ran::Out(failed(n)));
        });
        let cfg = WeeklySection::default();
        let c = run_check(&Parts { runner: &m, env: &env(d.path(), t), cfg: &cfg, ocr_tmp: None, remember: false, history: Some(&file) }).await;
        lines.push(c.line);
    }
    assert!(!lines[0].contains("Trend"), "the first run has nothing to compare: {}", lines[0]);
    assert!(lines[1].starts_with("1 thing needs a look: 2 failed units. Trend: 2 failed units: worse since "), "{}", lines[1]);
    assert_eq!(kagent_core::health::history::History::load(&file).runs.len(), 2);
}
