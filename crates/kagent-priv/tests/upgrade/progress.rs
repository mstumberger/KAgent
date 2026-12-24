//! The progress phases of a package run, stop and info, and the watcher the tests of a real child share (moved from upgrade.rs).

use super::*;
use kagent_priv::upgrade::{classify, Kind, Progress};

#[test]
fn progress_phases_and_stop_only_before_installing() {
    let mut s = Fake::apt().reply("-s -q upgrade", APT_SIM).reply("-y -q", APT_RUN);
    let r = go(&mut s, json!({"op": "package_upgrade"}));
    assert!(r["ok"].as_bool().unwrap());
    let ev: Vec<Value> = s.emitted.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
    let get = ev.iter().find(|e| e["progress"].as_str().unwrap().starts_with("Get:1")).unwrap();
    assert_eq!((get["phase"].as_str(), get["stoppable"].as_bool()), (Some("download"), Some(true)));
    let unpack = ev.iter().find(|e| e["progress"].as_str().unwrap().starts_with("Unpacking")).unwrap();
    assert_eq!((unpack["phase"].as_str(), unpack["stoppable"].as_bool()), (Some("install"), Some(false)));
    assert!(ev.iter().skip_while(|e| e["phase"] != "install").all(|e| e["stoppable"] == false), "never stoppable again once installing");

    // Stop while downloading: stopped, nothing installed.
    let mut s = Fake::apt().reply("-s -q upgrade", APT_SIM).reply("-y -q", APT_RUN);
    s.stop_after = Some(8);
    let r = go(&mut s, json!({"op": "package_upgrade"}));
    assert_eq!(code(&r), "stopped", "{r}");
    // Stop while installing: refused, the run goes on to its end.
    let mut s = Fake::apt().reply("-s -q upgrade", APT_SIM).reply("-y -q", APT_RUN);
    s.stop_after = Some(13);
    let r = go(&mut s, json!({"op": "package_upgrade"}));
    assert!(r["ok"].as_bool().unwrap(), "{r}");
    assert!(s.emitted.iter().any(|l| l.contains("cannot be stopped safely")));

    // An unknown line is not safe to stop at until a known download line comes.
    let mut w = Progress::new(Pm::Apt, false, true);
    w.line("Get:1 http://x a [1 kB]");
    assert!(w.stoppable());
    w.line("W: something unexpected");
    assert!(!w.stoppable());
    w.line("Get:2 http://x b [1 kB]");
    assert!(w.stoppable());
    assert_eq!(classify(Pm::Dnf, "  Upgrading        : curl-8.21.0-9.fc45.x86_64     1/4"), Kind::Install);
    assert_eq!(classify(Pm::Dnf, "[3/5] Upgrading curl-0:8.21.0-9.fc45.x86_64 100% |"), Kind::Install);
    assert_eq!(classify(Pm::Dnf, "(1/2): curl-8.21.0-9.fc45.x86_64.rpm   1.2 MB/s | 300 kB  00:00"), Kind::Download);
    assert_eq!(classify(Pm::Pacman, "(1/2) upgrading gpgme"), Kind::Install);
    assert_eq!(classify(Pm::Pacman, " gpgme-2.3.1-1-x86_64 downloading..."), Kind::Download);
}

#[test]
fn stop_and_info() {
    let mut s = Fake::apt();
    assert_eq!(code(&go(&mut s, json!({"op": "package_stop"}))), "not_allowed", "nothing runs");
    s.files.insert("/run/kagent-priv/package.json".into(), json!({"pid": 777, "op": "package_upgrade"}).to_string());
    s.dirs.insert("/proc/777".into());
    assert!(go(&mut s, json!({"op": "package_stop"}))["ok"].as_bool().unwrap());
    assert!(s.files.contains_key(Path::new("/run/kagent-priv/stop")));
    let r = go(&mut s, json!({"op": "info"}));
    assert_eq!(r["info"]["api"], 3);
    assert!(r["info"]["ops"].as_array().unwrap().iter().any(|o| o == "net_capture"));
    assert_eq!(r["info"]["rootShell"], false);
    assert!(r["info"]["ops"].as_array().unwrap().iter().any(|o| o == "package_upgrade"));
    s.files.insert("/etc/kagent/allow-root-shell".into(), String::new());
    assert_eq!(go(&mut s, json!({"op": "info"}))["info"]["rootShell"], true);
    assert!(s.runs.is_empty());
}

pub(super) struct Collect(pub(super) Vec<String>, pub(super) Option<usize>);

impl Watch for Collect {
    fn line(&mut self, line: &str) -> Flow {
        self.0.push(line.to_string());
        Flow::Go
    }
    fn stop_requested(&mut self) -> Flow {
        self.1 = Some(self.0.len());
        Flow::Stop
    }
    fn drain(&mut self) -> Vec<String> {
        Vec::new()
    }
}
