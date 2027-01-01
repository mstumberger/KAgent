//! The module on a temporary folder: a fake resolver and fetcher (no network), a clock the test moves.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use async_trait::async_trait;
use reqwest::Url;

use super::proof::{Answer, Fetcher};
use super::runs::Auditor;
use super::settings::{Kind, Target};
use super::{Deps, SecCheck};
use crate::settings::Settings;
use crate::web::guard::Resolver;

pub const DAY: i64 = 86_400;
pub const START: i64 = 1_800_000_000;

#[derive(Default)]
pub struct Net {
    /// What every name resolves to; empty: the public address of the fixtures.
    pub addresses: Mutex<Vec<String>>,
    pub answer: Mutex<Option<Result<Answer, String>>>,
    /// Every URL fetched.
    pub fetched: Mutex<Vec<String>>,
    /// Run when a fetch starts.
    pub on_fetch: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl Net {
    pub fn answer(&self, status: u16, body: &str) {
        *self.answer.lock().unwrap() = Some(Ok(Answer { status, body: body.as_bytes().to_vec(), ..Default::default() }));
    }

    pub fn resolves_to(&self, addresses: &[&str]) {
        *self.addresses.lock().unwrap() = addresses.iter().map(|a| a.to_string()).collect();
    }

    pub fn fetches(&self) -> usize {
        self.fetched.lock().unwrap().len()
    }
}

#[async_trait]
impl Resolver for Net {
    async fn resolve(&self, _host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
        let set = self.addresses.lock().unwrap().clone();
        let set = if set.is_empty() { vec!["93.184.216.34".to_string()] } else { set };
        Ok(set.iter().map(|a| SocketAddr::new(a.parse().unwrap(), port)).collect())
    }
}

#[async_trait]
impl Fetcher for Net {
    async fn get(&self, url: &Url, pinned: &[SocketAddr]) -> Result<Answer, String> {
        assert!(!pinned.is_empty(), "a request goes to a pinned address only");
        self.fetched.lock().unwrap().push(url.to_string());
        if let Some(f) = self.on_fetch.lock().unwrap().as_ref() {
            f();
        }
        self.answer.lock().unwrap().clone().unwrap_or_else(|| Ok(Answer { status: 404, ..Default::default() }))
    }
}

/// The audit records of the rig; `broken` makes every write fail.
#[derive(Default)]
pub struct Records {
    pub broken: std::sync::atomic::AtomicBool,
    pub kept: Mutex<Vec<serde_json::Value>>,
}

impl Auditor for Records {
    fn record(&self, mut data: serde_json::Value) -> anyhow::Result<()> {
        // As the real log does it (`audit/remote.rs` `stamp`).
        if let Some(by) = kagent_core::audit::remote::current() {
            data["remote"] = serde_json::json!(by);
        }
        anyhow::ensure!(!self.broken.load(Ordering::SeqCst), "the disk is full");
        self.kept.lock().unwrap().push(data);
        Ok(())
    }
}

pub struct Rig {
    pub records: Arc<Records>,
    pub dir: tempfile::TempDir,
    pub home: PathBuf,
    pub net: Arc<Net>,
    pub clock: Arc<AtomicI64>,
    pub settings: Arc<RwLock<Settings>>,
    pub sec: Arc<SecCheck>,
}

/// The real sandbox of this machine, probed once for the tests.
pub fn sandbox() -> Arc<kagent_core::sandbox::Cached> {
    static PROBED: std::sync::OnceLock<Arc<kagent_core::sandbox::Cached>> = std::sync::OnceLock::new();
    PROBED.get_or_init(Default::default).clone()
}

pub fn deps(dir: &std::path::Path, net: &Arc<Net>, clock: &Arc<AtomicI64>, settings: &Arc<RwLock<Settings>>, records: &Arc<Records>) -> Deps {
    let c = clock.clone();
    Deps {
        settings: settings.clone(),
        settings_path: dir.join("settings.json"),
        data: dir.join("data/seccheck"),
        home: dir.join("home"),
        resolver: net.clone(),
        fetcher: net.clone(),
        clock: Arc::new(move || c.load(Ordering::SeqCst)),
        audit: records.clone(),
        sandbox: sandbox(),
        // The rig's site checks reach nothing: every address is refused. A test with a fake site gives its own.
        site: Arc::new(super::site_fetch::Net::test(|_| true, 1, 1, None, Default::default())),
        // No program is there until a test writes its fake: nothing here reaches the real ssh.
        ssh: super::tests_server_rig::ssh_in(dir),
    }
}

pub fn rig() -> Rig {
    let dir = tempfile::Builder::new().prefix("kagent-s2-").tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let (net, clock, settings) = (Arc::new(Net::default()), Arc::new(AtomicI64::new(START)), Arc::new(RwLock::new(Settings::defaults())));
    let records = Arc::new(Records::default());
    let sec = SecCheck::new(deps(dir.path(), &net, &clock, &settings, &records)).unwrap();
    let rig = Rig { records, dir, home, net, clock, settings, sec };
    rig.owner_sets(serde_json::json!({"enabled": true}));
    rig
}

impl Rig {
    /// The owner's own change of the section (`PUT /api/settings`): saved and sealed.
    pub fn owner_sets(&self, section: serde_json::Value) {
        self.settings.write().unwrap().patch(serde_json::json!({ "seccheck": section })).unwrap();
        self.sec.seal_current();
    }

    pub fn pass(&self, seconds: i64) {
        self.clock.fetch_add(seconds, Ordering::SeqCst);
    }

    /// A folder in the home with a new repository: what the registration rules ask for.
    pub fn folder_with_git(&self, name: &str) -> PathBuf {
        let p = self.home.join(name);
        std::fs::create_dir_all(&p).unwrap();
        let out = kagent_core::gitsafe::command(&p, "init", &["-q"]).unwrap().output().unwrap();
        assert!(out.status.success());
        p
    }

    pub fn site(&self, host: &str) -> (Target, String) {
        let t = self.sec.add_target(Kind::Site, host, None).unwrap();
        let token = self.sec.store.proof(&t).unwrap().token;
        (t, token)
    }
}
