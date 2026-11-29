//! When the walk for setuid programs runs (docs/specs/footprint.md section 4). The walk of `/usr /opt /home` dragged gigabytes
//! through the page cache every hour. Now `/usr` and `/opt` are walked after a package operation or a boot (and never twice an
//! hour), `/home` once a day. `decide` is pure: the clock and the inputs are arguments.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The least time between two walks of `/usr` and `/opt`.
pub const USR_MIN_INTERVAL: i64 = 3600;
/// `/home` is walked daily: a root-owned setuid file cannot be created there without root.
pub const HOME_INTERVAL: i64 = 24 * 3600;

pub const USR_ROOTS: [&str; 2] = ["/usr", "/opt"];
pub const HOME_ROOTS: [&str; 1] = ["/home"];

/// What says that `/usr` and `/opt` may have changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inputs {
    pub boot_id: String,
    /// The newest modification time (unix seconds) of the package databases and of the folders root installs into.
    pub pkg_stamp: i64,
}

/// What the last walks saw; kept in `<data>/sentinel/scan-state.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    pub boot_id: String,
    pub pkg_stamp: i64,
    pub usr_at: i64,
    pub home_at: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Decision {
    pub usr: bool,
    pub home: bool,
}

impl Decision {
    pub fn any(self) -> bool {
        self.usr || self.home
    }
    /// The roots to walk.
    pub fn roots(self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.usr {
            v.extend(USR_ROOTS);
        }
        if self.home {
            v.extend(HOME_ROOTS);
        }
        v
    }
}

impl State {
    pub fn decide(&self, inputs: &Inputs, now: i64, has_baseline: bool) -> Decision {
        if !has_baseline {
            // The first baseline must hold the setuid programs, or every one would later read as new.
            return Decision { usr: true, home: true };
        }
        let changed = inputs.boot_id != self.boot_id || inputs.pkg_stamp != self.pkg_stamp;
        Decision { usr: changed && now - self.usr_at >= USR_MIN_INTERVAL, home: now - self.home_at >= HOME_INTERVAL }
    }

    /// After the walks of `d`.
    pub fn record(&mut self, d: Decision, inputs: &Inputs, now: i64) {
        if d.usr {
            self.boot_id = inputs.boot_id.clone();
            self.pkg_stamp = inputs.pkg_stamp;
            self.usr_at = now;
        }
        if d.home {
            self.home_at = now;
        }
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, serde_json::to_vec(self).unwrap_or_default());
    }
}

/// The package databases of the three managers and the folders root installs into by hand.
const STAMPS: [&str; 7] = ["/var/lib/dpkg/status", "/var/lib/rpm", "/var/lib/pacman/local", "/usr/local/bin", "/usr/local/sbin", "/opt", "/usr/lib/sysimage/rpm"];

pub fn read_inputs() -> Inputs {
    inputs_from(Path::new("/proc/sys/kernel/random/boot_id"), &STAMPS.map(Path::new))
}

pub fn inputs_from(boot_id: &Path, stamps: &[&Path]) -> Inputs {
    use std::os::unix::fs::MetadataExt;
    Inputs {
        boot_id: std::fs::read_to_string(boot_id).unwrap_or_default().trim().to_string(),
        pkg_stamp: stamps.iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.mtime()).max().unwrap_or(0),
    }
}

/// Whether a path of an item belongs to the `/home` walk (the rest to the `/usr` and `/opt` one).
pub fn is_home_item(path: &str) -> bool {
    path == "/home" || path.starts_with("/home/")
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_800_000_000;
    fn inp(boot: &str, stamp: i64) -> Inputs {
        Inputs { boot_id: boot.into(), pkg_stamp: stamp }
    }
    fn settled() -> State {
        State { boot_id: "b1".into(), pkg_stamp: 100, usr_at: T - 7200, home_at: T - 3600 }
    }

    #[test]
    fn nothing_changed_nothing_is_walked() {
        assert_eq!(settled().decide(&inp("b1", 100), T, true), Decision { usr: false, home: false });
    }

    #[test]
    fn a_package_operation_or_a_boot_walks_usr_and_opt_but_not_home() {
        let s = settled();
        assert_eq!(s.decide(&inp("b1", 150), T, true), Decision { usr: true, home: false }, "a package operation");
        assert_eq!(s.decide(&inp("b2", 100), T, true), Decision { usr: true, home: false }, "a boot");
    }

    #[test]
    fn usr_is_never_walked_twice_within_the_interval_and_is_walked_when_it_has_passed() {
        let mut s = settled();
        s.usr_at = T - 600;
        let changed = inp("b1", 150);
        assert!(!s.decide(&changed, T, true).usr, "ten minutes after the last walk: wait");
        assert!(s.decide(&changed, T + USR_MIN_INTERVAL, true).usr, "the change is not forgotten: the next round after the hour walks");
    }

    #[test]
    fn home_is_daily_and_a_missing_baseline_walks_everything() {
        let s = settled();
        assert!(!s.decide(&inp("b1", 100), T + HOME_INTERVAL - 3601, true).home);
        assert!(s.decide(&inp("b1", 100), T + HOME_INTERVAL, true).home);
        assert_eq!(State::default().decide(&inp("b1", 100), T, false), Decision { usr: true, home: true });
    }

    #[test]
    fn a_walk_is_recorded_and_a_restart_does_not_walk_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sentinel/scan-state.json");
        let mut s = State::load(&file);
        assert_eq!(s, State::default(), "no file: the default state");
        let i = inp("b1", 100);
        let d = s.decide(&i, T, true);
        assert!(d.usr && d.home, "an old baseline with no state walks once");
        s.record(d, &i, T);
        s.save(&file);
        let again = State::load(&file);
        assert_eq!(again.decide(&i, T + 700, true), Decision::default(), "the daemon restarted ten minutes later: no walk");
        assert_eq!(d.roots(), ["/usr", "/opt", "/home"]);
        assert_eq!(Decision { usr: false, home: true }.roots(), ["/home"]);
    }

    #[test]
    fn inputs_read_the_newest_stamp_and_the_boot_id() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("boot_id"), "abc-123\n").unwrap();
        std::fs::write(d.path().join("status"), "x").unwrap();
        let i = inputs_from(&d.path().join("boot_id"), &[&d.path().join("status"), &d.path().join("missing")]);
        assert_eq!(i.boot_id, "abc-123");
        assert!(i.pkg_stamp > 1_700_000_000);
        assert_eq!(inputs_from(&d.path().join("nope"), &[]), Inputs::default());
    }

    #[test]
    fn items_belong_to_their_walk() {
        assert!(is_home_item("/home/me/x") && !is_home_item("/homebrew/x") && !is_home_item("/usr/bin/sudo"));
    }
}
