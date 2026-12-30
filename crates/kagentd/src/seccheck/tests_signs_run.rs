//! The passes of the attack signs (security-checks.md section 19.1): who is read, how often, what a failure ends in and what is kept.
//! The server is the fake ssh of the rig; its two logs are files the test writes from fields.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::settings::{Kind, Target};
use super::signs_cursor::WEB_RIGHTS;
use super::signs_run::*;
use super::signs_settings::{Network, SERVERS_MAX, TRUSTED_MAX};
use super::test_rig::{rig, Rig, DAY};
use super::tests_server_rig::{ran, Fake};
use crate::watch::{Alert, AlertManager};

pub(super) struct Watch {
    pub(super) r: Rig,
    pub(super) fake: Fake,
    pub(super) t: Target,
    pub(super) alerts: Arc<AlertManager>,
    pub(super) signs: Arc<Signs>,
    /// Bytes of the web log that the fake server has handed out.
    size: Mutex<u64>,
    /// How far the server's clock is from ours, in seconds.
    pub(super) skew: Mutex<i64>,
}

/// The shell of the fake: the proof line, else the two rows from the files of the folder. It notes a second copy of itself.
fn play(dir: &std::path::Path, token: &str) -> String {
    let d = dir.display();
    let one = |id: &str| format!("echo \"@$T b {id}\"\ncat '{d}/{id}'\necho\necho \"@$T r {id} 0\"\necho \"@$T e {id} $(cat '{d}/{id}.status')\"\n");
    format!(
        "if [ -z \"$T\" ]; then [ -e '{d}/slowproof' ] && sleep 1; echo 'kagent-check={token}'; exit 0; fi\n[ -e '{d}/slowread' ] && {{ sleep 3; touch '{d}/finished'; }}\nmkdir '{d}/open' 2>/dev/null || touch '{d}/overlap'\n[ -e '{d}/slow' ] && sleep 0.3\n[ -e '{d}/broken' ] && {{ rmdir '{d}/open'; echo 'Host key verification failed.' >&2; exit 255; }}\n{}{}echo \"@$T b clock\"\ncat '{d}/clock'\necho\necho \"@$T e clock 0\"\nrmdir '{d}/open'\n",
        one("auth"),
        one("access")
    )
}

pub(super) async fn watch() -> Watch {
    let r = rig();
    let fake = Fake::new(r.dir.path(), "printf ''");
    let t = r.sec.add_target(Kind::Server, "web1", Some("My server")).unwrap();
    let token = r.sec.store.proof(&t).unwrap().token;
    fake.plays(&play(r.dir.path(), &token));
    r.sec.verify(&t.id, "owner").await.unwrap();
    let (events, _) = tokio::sync::broadcast::channel(64);
    let alerts = AlertManager::new(r.dir.path().join("alerts.json"), events, None, false);
    let signs = Signs::new(r.sec.clone(), alerts.clone());
    let w = Watch { r, fake, t, alerts, signs, size: Mutex::new(1000), skew: Mutex::new(0) };
    w.says("auth", "");
    w.web_log("");
    w.clock();
    w.status("auth", 0);
    w.status("access", 0);
    w
}

impl Watch {
    pub(super) fn file(&self, name: &str) -> PathBuf {
        self.r.dir.path().join(name)
    }

    pub(super) fn says(&self, row: &str, text: &str) {
        std::fs::write(self.file(row), text).unwrap();
    }

    pub(super) fn status(&self, row: &str, status: i32) {
        std::fs::write(self.file(&format!("{row}.status")), status.to_string()).unwrap();
    }

    /// These lines are what the web log grew by since the last pass.
    pub(super) fn web_log(&self, new: &str) {
        let mut size = self.size.lock().unwrap();
        *size += new.len() as u64;
        self.says("access", &format!("7 {size}\n{new}"));
    }

    pub(super) fn switch(&self, behind_proxy: bool, trusted: &[&str]) {
        self.r.owner_sets(json!({"signs": {"servers": [{"target": self.t.id, "behindProxy": behind_proxy}], "trusted": trusted}}));
    }

    /// Connections for the logs: the proof reads have no token.
    pub(super) fn reads(&self) -> usize {
        self.fake.calls().iter().filter(|c| c.input.starts_with("T=")).count()
    }

    /// A pass that is due.
    pub(super) async fn tick(&self) {
        self.r.pass(PASS_SECS as i64);
        self.clock();
        self.signs.tick().await;
    }

    /// What `date` says on the server now.
    pub(super) fn clock(&self) {
        let now = self.r.sec.now() + *self.skew.lock().unwrap();
        std::fs::write(self.file("clock"), format!("{now}\n")).unwrap();
    }

    pub(super) fn raised(&self) -> Vec<Alert> {
        self.alerts.list(false, 100)
    }

    pub(super) fn state(&self) -> Option<String> {
        self.r.sec.store.signs_record(&self.t.id).unwrap().and_then(|r| r.last).map(|l| l.state)
    }

    /// What the fake server says it is now.
    pub(super) fn now(&self) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(self.r.sec.now(), 0).unwrap()
    }
}

/// `n` requests for pages that are not there, as nginx writes them.
pub(super) fn missing(w: &Watch, source: &str, n: usize, path: &str, agent: &str) -> String {
    let at = w.now().format("%d/%b/%Y:%H:%M:%S +0000");
    (0..n).map(|i| format!("{source} - - [{at}] \"GET {path}{i}x HTTP/1.1\" 404 10 \"-\" \"{agent}\"\n")).collect()
}

pub(super) fn failed(w: &Watch, source: &str, account: &str) -> String {
    let at = w.now().format("%Y-%m-%dT%H:%M:%S+0000");
    format!("{at} web1 sshd[5]: Failed password for invalid user {account} from {source} port 22 ssh2\n")
}

#[tokio::test]
async fn nothing_is_read_unless_the_owner_switched_this_server_on() {
    let w = watch().await;
    w.tick().await;
    assert_eq!(w.reads(), 0, "empty by default");
    w.switch(false, &[]);
    w.r.owner_sets(json!({"enabled": false}));
    w.tick().await;
    assert_eq!(w.reads(), 0, "the feature is off");
    w.r.owner_sets(json!({"enabled": true}));
    w.tick().await;
    assert_eq!(w.reads(), 1);
    // A change from outside counts as off.
    w.r.settings.write().unwrap().patch(json!({"seccheck": {"signs": {"trusted": ["198.51.100.7"]}}})).unwrap();
    w.tick().await;
    assert_eq!(w.reads(), 1);
}

#[tokio::test]
async fn a_target_that_is_no_proven_server_is_never_read() {
    let w = watch().await;
    let other = w.r.sec.add_target(Kind::Server, "web2", None).unwrap();
    let (site, _) = w.r.site("example.org");
    w.r.owner_sets(json!({"signs": {"servers": [{"target": other.id}, {"target": site.id}, {"target": "t_00000000"}]}}));
    w.tick().await;
    assert_eq!(w.fake.calls().len(), 1, "only the Verify of the rig");
    assert_eq!(w.r.sec.config().signs.servers.len(), 3, "the entries stay");
}

#[tokio::test]
async fn an_old_proof_is_read_again_and_a_failed_one_stops_the_read() {
    let w = watch().await;
    w.switch(false, &[]);
    w.r.pass(2 * DAY);
    w.tick().await;
    assert_eq!((w.fake.calls().len(), w.reads()), (3, 1), "Verify, the proof again, the logs");
    w.r.pass(2 * DAY);
    w.fake.plays("printf 'kagent-check=other'");
    w.tick().await;
    assert_eq!((w.fake.calls().len(), w.reads()), (4, 1), "no script after a failed proof");
    assert_eq!(w.state().unwrap(), super::server_check::NO_MATCH);
}

#[tokio::test]
async fn the_first_pass_judges_nothing_and_off_then_on_starts_again() {
    let w = watch().await;
    w.switch(false, &[]);
    w.web_log(&missing(&w, "203.0.113.9", 40, "/a", "x"));
    w.tick().await;
    assert!(w.raised().is_empty(), "written before the click");
    w.web_log(&missing(&w, "203.0.113.9", 40, "/b", "x"));
    w.tick().await;
    assert_eq!(w.raised().iter().map(|a| a.rule.as_str()).collect::<Vec<_>>(), ["srv-probe-burst"]);
    assert_eq!(w.state().unwrap(), READ);
    w.r.owner_sets(json!({"signs": {"servers": []}}));
    w.r.sec.signs_prune();
    assert_eq!(w.state(), None);
    w.switch(false, &[]);
    w.web_log(&missing(&w, "203.0.113.50", 40, "/c", "x"));
    w.tick().await;
    assert_eq!(w.raised().len(), 1);
}

#[tokio::test]
async fn one_pass_in_five_minutes_three_failures_one_alert_then_one_an_hour() {
    let w = watch().await;
    w.switch(false, &[]);
    w.signs.tick().await;
    w.r.pass(PASS_SECS as i64 - 1);
    w.signs.tick().await;
    assert_eq!(w.reads(), 1, "not twice in five minutes");
    std::fs::write(w.file("broken"), "").unwrap();
    for _ in 0..3 {
        w.tick().await;
    }
    assert_eq!(w.reads(), 4);
    let unread: Vec<Alert> = w.raised();
    assert_eq!(unread.len(), 1);
    assert_eq!((unread[0].rule.as_str(), unread[0].cause.as_str(), unread[0].proposal.as_str()), (UNREAD_RULE, super::server_ssh::UNKNOWN_HOST, ""));
    for _ in 0..11 {
        w.tick().await;
    }
    assert_eq!(w.reads(), 4, "an hour apart now");
    w.tick().await;
    assert_eq!((w.reads(), w.raised().len(), w.raised()[0].count), (5, 1, 1), "no second alert");
    // A success goes back to five minutes and a new count.
    std::fs::remove_file(w.file("broken")).unwrap();
    w.r.pass(BACKOFF_SECS as i64);
    w.signs.tick().await;
    w.tick().await;
    assert_eq!(w.reads(), 7);
    assert_eq!(w.r.sec.store.signs_record(&w.t.id).unwrap().unwrap().failures, 0);
}

#[tokio::test]
async fn never_two_connections_of_the_feature_at_once() {
    let w = watch().await;
    let second = w.r.sec.add_target(Kind::Server, "web2", None).unwrap();
    // The same fake answers for both, so it takes web2's token for its proof.
    w.fake.plays(&play(w.r.dir.path(), &w.r.sec.store.proof(&second).unwrap().token));
    w.r.sec.verify(&second.id, "owner").await.unwrap();
    w.r.owner_sets(json!({"signs": {"servers": [{"target": w.t.id}, {"target": second.id}]}}));
    std::fs::write(w.file("slow"), "").unwrap();
    w.r.pass(PASS_SECS as i64);
    tokio::join!(w.signs.tick(), w.signs.tick());
    assert_eq!(w.reads(), 2);
    assert!(!w.file("overlap").exists());
}

/// One lock per target, shared with the runs.
#[tokio::test]
async fn a_run_and_a_pass_of_one_server_never_overlap() {
    let w = watch().await;
    w.switch(false, &[]);
    let held = w.r.sec.claim(&w.t.id, "r_0123").unwrap();
    w.tick().await;
    assert_eq!(w.reads(), 0, "a run holds the server");
    drop(held);
    let held = w.r.sec.claim(&w.t.id, SLOT).unwrap();
    let refused = w.r.sec.start(&w.t.id, "server-listen", "owner").await.err().unwrap();
    assert_eq!(refused.code, "busy");
    assert!(refused.message.contains("logs"), "{}", refused.message);
    assert_eq!(w.r.sec.stop(SLOT).unwrap_err().code, "not_found", "a pass is no run to stop");
    drop(held);
    ran(&w.r, &w.t, "server-listen").await;
}

#[tokio::test]
async fn a_pass_is_audited_before_it_connects_and_without_the_record_nothing_is_read() {
    let w = watch().await;
    w.switch(false, &[]);
    w.r.records.broken.store(true, Ordering::SeqCst);
    w.tick().await;
    assert_eq!(w.reads(), 0);
    w.r.records.broken.store(false, Ordering::SeqCst);
    w.tick().await;
    let last = w.r.records.kept.lock().unwrap().last().unwrap().clone();
    assert_eq!((last["phase"].as_str(), last["target"].as_str(), &last["rows"]), (Some("signs"), Some(w.t.id.as_str()), &json!(["auth", "access", "clock"])));
}

#[tokio::test]
async fn trusted_addresses_and_a_proxy_come_from_the_settings() {
    let w = watch().await;
    w.switch(false, &["203.0.113.0/24"]);
    w.tick().await;
    w.web_log(&missing(&w, "203.0.113.9", 40, "/a", "x"));
    w.tick().await;
    assert!(w.raised().is_empty(), "trusted");
    w.switch(true, &[]);
    w.web_log(&missing(&w, "198.51.100.9", 40, "/a", "x"));
    w.says("auth", &(0..8).map(|i| failed(&w, "198.51.100.9", &format!("user{i}"))).collect::<String>());
    w.tick().await;
    assert_eq!(w.raised().iter().map(|a| a.rule.as_str()).collect::<Vec<_>>(), ["srv-login-spray"], "behind a proxy only the login rules");
    let last = w.r.sec.store.signs_record(&w.t.id).unwrap().unwrap().last.unwrap();
    assert!(last.notes.contains(&PROXY.to_string()), "{last:?}");
    assert_eq!(last.judged, 8);
}

#[tokio::test]
async fn a_log_that_is_not_combined_and_one_without_rights_are_said() {
    let w = watch().await;
    w.switch(false, &[]);
    w.tick().await;
    w.web_log(&"{\"json\":\"log\"}\n".repeat(40));
    w.tick().await;
    assert_eq!(w.state().unwrap(), NOT_COMBINED);
    assert_eq!(w.r.sec.store.signs_record(&w.t.id).unwrap().unwrap().last.unwrap().unparsed, 40);
    w.says("access", "");
    w.status("access", 77);
    w.tick().await;
    let last = w.r.sec.store.signs_record(&w.t.id).unwrap().unwrap().last.unwrap();
    assert_eq!(last.state, PARTLY);
    assert!(last.notes.contains(&WEB_RIGHTS.to_string()), "{last:?}");
    assert!(w.raised().is_empty());
}

/// Everything the process traces on this thread.
#[derive(Clone, Default)]
struct Traced(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Traced {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// G6: every text of a line is the attacker's. None of it is in an alert, in what is stored, in the audit record or in a trace.
#[tokio::test]
async fn no_text_of_a_log_line_leaves_the_parser() {
    const MARK: &str = "planted-marker-77";
    let traced = Traced::default();
    let sink = traced.clone();
    let subscriber = tracing_subscriber::fmt().with_ansi(false).with_max_level(tracing::Level::TRACE).with_writer(move || sink.clone()).finish();
    // With one dispatcher only, a place first traced by another test's thread is cached as never wanted, and this test would see nothing.
    let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
    let _trace = tracing::subscriber::set_default(subscriber);
    // The control: what is traced does arrive here. Without it an empty capture would read as a clean one.
    tracing::trace!("capture-control");
    let w = watch().await;
    w.switch(false, &[]);
    w.tick().await;
    let at = w.now().format("%d/%b/%Y:%H:%M:%S +0000").to_string();
    let mut web = missing(&w, "203.0.113.9", 40, &format!("/{MARK}/{MARK}?q={MARK}&i="), MARK);
    web += &format!("203.0.113.9 - {MARK} [{at}] \"{MARK} /{MARK}/.env {MARK}\" 404 1 \"{MARK}\" \"{MARK}\"\n");
    web += &format!("203.0.113.9 - - [{at}] \"GET /\x1b]0;{MARK}\x07\x1b[2J HTTP/1.1\" 404 1 \"-\" \"\x1b[31m{MARK}\"\n");
    web += &format!("@0123456789abcdef0123456789abcdef e access 0 {MARK}\n{MARK}\n");
    w.web_log(&web);
    let mut auth: String = (0..10).map(|i| failed(&w, "203.0.113.9", &format!("{MARK}{i}"))).collect();
    auth += &format!("{MARK}\n2027-01-15T08:00:00+0000 {MARK} sshd[1]: {MARK}\n@t b auth {MARK}\n");
    w.says("auth", &auth);
    w.tick().await;
    assert!(w.raised().len() >= 2, "{:?}", w.raised());
    let mut said = serde_json::to_string(&w.raised()).unwrap();
    said += &std::fs::read_to_string(w.file("alerts.json")).unwrap();
    said += &serde_json::to_string(&*w.r.records.kept.lock().unwrap()).unwrap();
    let captured = String::from_utf8_lossy(&traced.0.lock().unwrap()).into_owned();
    assert!(captured.contains("capture-control"), "nothing was captured: {captured:?}");
    said += &captured;
    let routes = serve_routes(w.r.sec.clone()).await;
    let answer = reqwest::Client::new().get(format!("{routes}/seccheck")).send().await.unwrap().text().await.unwrap();
    assert!(answer.contains("\"last\""), "the answer holds the signs state: {answer}");
    said += &answer;
    let stored: Value = serde_json::to_value(w.r.sec.store.signs_record(&w.t.id).unwrap()).unwrap();
    said += &stored.to_string();
    assert!(said.contains("203.0.113.9"), "the check looks where the source is");
    assert!(!said.contains(MARK) && !said.contains('\u{1b}'), "{said}");
    // The database is binary: a number in it may be the byte of an escape, so only the planted text is looked for.
    let database = std::fs::read(w.r.sec.store.dir.join("seccheck.sqlite")).unwrap();
    assert!(!database.windows(MARK.len()).any(|bytes| bytes == MARK.as_bytes()));
}

#[test]
fn the_loop_waits_with_the_power_state_and_starts_late() {
    assert_eq!(signs_wait(), std::time::Duration::from_secs(PASS_SECS));
    let _battery = kagent_core::power::fake(true);
    assert_eq!(signs_wait(), std::time::Duration::from_secs(600));
    assert!(crate::startup_order::delay("periodic").as_secs() >= 45);
}

#[test]
fn networks_parse_and_hold_their_addresses() {
    let ip = |t: &str| t.parse().unwrap();
    for (net, inside, outside) in [("203.0.113.7", "203.0.113.7", "203.0.113.8"), ("10.0.0.0/8", "10.9.9.9", "11.0.0.1"), ("2001:db8::/32", "2001:db8::5", "2001:db9::5"), ("::ffff:10.0.0.0/104", "10.1.2.3", "11.0.0.1")] {
        let n = Network::parse(net).unwrap();
        assert!(n.holds(ip(inside)) && !n.holds(ip(outside)), "{net}");
    }
    for bad in ["", "example.org", "10.0.0.0/33", "::/129", "10.0.0.0/", "10.0.0.0/+8", "10.0.0/8", " 10.0.0.1"] {
        assert!(Network::parse(bad).is_none(), "{bad:?}");
    }
}

/// The routes of the security checks on a port of this computer.
async fn serve_routes(sec: Arc<super::SecCheck>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, super::http::routes::<()>(sec)).await });
    format!("http://{address}")
}

/// What the page is told: the switch, the box and the last pass of each server, and the trusted addresses.
#[tokio::test]
async fn the_view_holds_the_switch_the_last_pass_and_the_trusted_addresses() {
    let w = watch().await;
    let server = serve_routes(w.r.sec.clone()).await;
    let get = || async { reqwest::Client::new().get(format!("{server}/seccheck")).send().await.unwrap().json::<Value>().await.unwrap() };
    let before = get().await;
    assert_eq!((&before["targets"][0]["signs"], &before["trusted"]), (&json!({"on": false, "behindProxy": false}), &json!([])));
    w.switch(true, &["198.51.100.7"]);
    w.tick().await;
    let after = get().await;
    let signs = &after["targets"][0]["signs"];
    assert_eq!((signs["on"].as_bool(), signs["behindProxy"].as_bool(), signs["last"]["state"].as_str()), (Some(true), Some(true), Some(READ)));
    assert_eq!(after["trusted"], json!(["198.51.100.7"]));
}

/// G1: the owner's route writes `signs`; a bad entry fails the save; the `settings` tool and a turn's note show nothing of it.
#[test]
fn only_the_owners_route_changes_signs_and_no_model_sees_it() {
    let r = rig();
    let providers = Arc::new(kagent_providers::ProviderStore::load(r.dir.path().join("providers.json"), kagent_providers::ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    let path = r.dir.path().join("settings.json");
    let put = |v| crate::settings_apply::patch_and_save(&r.settings, &providers, &path, v, |_| {}).map(|_| ()).map_err(|e| e.2);
    let server = json!({"target": "t_0a1b2c3d"});
    put(json!({"seccheck": {"signs": {"servers": [server], "trusted": ["198.51.100.7", "10.0.0.0/8"]}}})).unwrap();
    r.sec.seal_current();
    assert_eq!(r.sec.config().signs.servers.len(), 1);
    for bad in [
        json!({"trusted": ["not an address"]}),
        json!({"trusted": ["0.0.0.0/0"]}),
        json!({"trusted": ["::/0"]}),
        json!({"trusted": ["10.0.0.0/7"]}),
        json!({"trusted": ["2000::/15"]}),
        json!({"trusted": ["::ffff:0:0/96"]}),
        json!({"trusted": vec!["10.0.0.1"; TRUSTED_MAX + 1]}),
        json!({"servers": (0..=SERVERS_MAX).map(|i| json!({"target": format!("t_{i:08x}")})).collect::<Vec<_>>()}),
        json!({"servers": [server, server]}),
        json!({"servers": [{"target": "web1"}]}),
        json!({"servers": [{"target": "t_0a1b2c3d", "other": 1}]}),
        json!({"other": []}),
    ] {
        assert!(put(json!({"seccheck": {"signs": bad}})).is_err(), "{bad}");
    }
    assert!(matches!(crate::remote::class::of_body("/api/settings", br#"{"seccheck":{"signs":{}}}"#), crate::remote::class::Class::Refused(_)));
    let view = crate::settings_tool::keys::full_view(&r.settings.read().unwrap());
    assert_eq!(view["seccheck"], json!({"enabled": true}));
    assert!(crate::settings_tool::keys::is_protected("seccheck.signs"));
    let mut phone = serde_json::to_value(&*r.settings.read().unwrap()).unwrap();
    super::settings::for_phone(&mut phone);
    assert_eq!(phone["seccheck"], json!({"enabled": true}));
    // A section without the field is as it was before the field existed: its seal holds.
    put(json!({"seccheck": {"signs": {"servers": [], "trusted": []}}})).unwrap();
    assert_eq!(serde_json::to_value(r.sec.config()).unwrap().get("signs"), None);
}
