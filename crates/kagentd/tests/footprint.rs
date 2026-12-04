//! The footprint budgets (docs/specs/footprint.md section 2) as a test. Gated: it starts a real daemon and lets it idle for a
//! minute, so it runs only with `KAGENT_FOOTPRINT=1`:
//!
//!   KAGENT_FOOTPRINT=1 cargo test -p kagentd --test footprint -- --nocapture
//!
//! The daemon is the debug binary of this build, under a temporary `KAGENT_HOME`, on a spare port (`KAGENT_PORT`), with no
//! tray and no notifications. The owner's daemon on 7878 is never touched.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use kagent_core::footprint::budget::{self, Budgets, Window};
use kagent_core::footprint::procfs;

struct Daemon {
    child: Child,
    home: std::path::PathBuf,
    port: u16,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn get(port: u16, token: &str, path: &str) -> Option<serde_json::Value> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n").ok()?;
    let mut text = String::new();
    s.read_to_string(&mut text).ok()?;
    serde_json::from_str(text.split_once("\r\n\r\n")?.1.trim()).ok()
}

fn post(port: u16, token: &str, path: &str) -> Option<serde_json::Value> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    write!(s, "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok()?;
    let mut text = String::new();
    s.read_to_string(&mut text).ok()?;
    serde_json::from_str(text.split_once("\r\n\r\n")?.1.trim()).ok()
}

/// Old files the sweep must remove (section 7.2) in the data folder of the test's daemon: a few hundred screenshots a week old.
fn plant_old_screenshots(home: &Path) -> usize {
    let dir = home.join("data/screenshots");
    std::fs::create_dir_all(&dir).unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(10 * 86_400);
    for i in 0..300 {
        let p = dir.join(format!("old-{i}.png"));
        std::fs::write(&p, vec![0u8; 2048]).unwrap();
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(old).unwrap();
    }
    300
}

fn start() -> Option<Daemon> {
    let port = TcpListener::bind("127.0.0.1:0").ok()?.local_addr().ok()?.port();
    let home = std::env::temp_dir().join(format!("kagent-footprint-{}", std::process::id()));
    std::fs::create_dir_all(&home).ok()?;
    let child = Command::new(env!("CARGO_BIN_EXE_kagentd"))
        .arg("serve")
        .env("KAGENT_HOME", &home)
        .env("KAGENT_PORT", port.to_string())
        .env("KAGENT_NO_TRAY", "1")
        .env("KAGENT_NO_NOTIFY", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    Some(Daemon { child, home, port })
}

#[test]
fn an_idle_daemon_stays_inside_its_budgets() {
    if std::env::var("KAGENT_FOOTPRINT").as_deref() != Ok("1") {
        eprintln!("skipped: set KAGENT_FOOTPRINT=1 (it starts a daemon and idles it for 60 s)");
        return;
    }
    let Some(d) = start() else {
        eprintln!("skipped: no spare port or the daemon did not start");
        return;
    };
    let token_file = d.home.join("config/token");
    let started = Instant::now();
    let token = loop {
        let t = std::fs::read_to_string(&token_file).unwrap_or_default().trim().to_string();
        if !t.is_empty() && get(d.port, &t, "/api/footprint").is_some() {
            break t;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "the daemon did not answer on port {} within 60 s", d.port);
        std::thread::sleep(Duration::from_millis(250));
    };
    let planted = plant_old_screenshots(&d.home);
    let pid = d.child.id().to_string();
    let helpers = |t: &str| get(d.port, t, "/api/footprint").map(|r| r["spawns"]["total"].as_object().map(|o| o.values().filter_map(|v| v.as_u64()).sum::<u64>()).unwrap_or(0)).unwrap_or(0);
    // The start spends its programs once (the unit sync, the first reads); the window begins after that.
    std::thread::sleep(Duration::from_secs(5));
    let (from, h0, t0) = (procfs::sample_at(Path::new("/proc"), &pid).expect("the daemon's /proc entry"), helpers(&token), Instant::now());
    std::thread::sleep(Duration::from_secs(60));
    let (to, h1) = (procfs::sample_at(Path::new("/proc"), &pid).expect("the daemon is still up"), helpers(&token));
    let w = Window { from, to, wall_secs: t0.elapsed().as_secs_f64(), helpers_started: h1.saturating_sub(h0), window: None };
    let budgets = Budgets::for_build();
    let checks = budget::evaluate(&w, &budgets);
    let report = get(d.port, &token, "/api/footprint").unwrap();
    println!("daemon: {:?}", w.to);
    println!("helpers started in the window: {} ({})", w.helpers_started, report["spawns"]["total"]);
    for c in &checks {
        println!("{:<44} {:>8.2} / {:<6.1} {:<12} {}", c.name, c.value, c.limit, c.unit, if c.ok { "ok" } else { "OVER" });
    }
    // `doctor --self` reads the same daemon.
    let doctor = Command::new(env!("CARGO_BIN_EXE_kagentd")).args(["doctor", "--self"]).env("KAGENT_HOME", &d.home).env("KAGENT_PORT", d.port.to_string()).output().unwrap();
    let text = String::from_utf8_lossy(&doctor.stdout);
    println!("{text}");
    assert!(text.contains("Budgets:") && text.contains("programs started"), "doctor --self printed: {text}");
    // The growth sweep (section 7.2) is covered: it trims what was planted, in well under 200 ms, and starts no program.
    let programs_before = helpers(&token);
    let t = Instant::now();
    let swept = post(d.port, &token, "/api/footprint/sweep").expect("the sweep answered");
    let took = t.elapsed();
    let trimmed = swept["trimmed"].as_array().and_then(|a| a.iter().find(|t| t["store"] == "screenshots")).map_or(0, |t| t["files"].as_u64().unwrap_or(0));
    println!("sweep: {trimmed} files in {took:?}, programs started by it: {}", helpers(&token) - programs_before);
    assert_eq!(trimmed as usize, planted, "{swept}");
    assert!(took < Duration::from_millis(200), "the sweep took {took:?}");
    assert_eq!(helpers(&token), programs_before, "a sweep starts no program");
    let growth = get(d.port, &token, "/api/footprint/growth").expect("the growth route answered");
    assert!(growth["sweep"]["at"].as_i64().is_some() && growth["stores"].as_array().is_some_and(|a| !a.is_empty()), "{growth}");
    assert_eq!(growth["power"]["consumers"].as_array().map(Vec::len), Some(8), "the power state lists its consumers: {growth}");
    assert!(growth["power"]["onBattery"].is_boolean() && growth["models"]["keepAliveMinutes"] == 10, "{growth}");
    let over: Vec<&str> = checks.iter().filter(|c| !c.ok).map(|c| c.name).collect();
    assert!(over.is_empty(), "over budget: {over:?}");
}
