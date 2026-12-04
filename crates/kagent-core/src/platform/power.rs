//! Is the machine on battery (docs/specs/footprint.md section 7.3)? Read from `/sys/class/power_supply` through a root path, so a test
//! feeds a temporary tree. No process and no D-Bus. On a doubt the answer is "not on battery": nothing is slowed on a guess.

use std::path::Path;

use serde::Serialize;

pub const SYS_ROOT: &str = "/sys/class/power_supply";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    /// A battery of the machine is discharging and no mains supply is online.
    pub on_battery: bool,
    /// The machine has a battery of its own (a desktop has none).
    pub battery_present: bool,
    /// Charge of the battery, when it says.
    pub percent: Option<u8>,
}

fn text(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).map(|t| t.trim().to_string()).unwrap_or_default()
}

/// The reading of the supplies under `root`.
pub fn read(root: &Path) -> Reading {
    let Ok(rd) = std::fs::read_dir(root) else { return Reading::default() };
    let mut r = Reading::default();
    let (mut discharging, mut mains_online) = (false, false);
    for e in rd.flatten() {
        let dir = e.path();
        let kind = text(&dir, "type");
        match kind.as_str() {
            // A mouse or a headset reports `scope` Device: not the machine's battery.
            "Battery" if text(&dir, "scope") != "Device" => {
                r.battery_present = true;
                discharging |= text(&dir, "status") == "Discharging";
                r.percent = r.percent.or_else(|| text(&dir, "capacity").parse::<u8>().ok().filter(|p| *p <= 100));
            }
            "Mains" | "USB" | "USB_C" | "USB_PD" | "USB_DCP" | "USB_CDP" | "USB_ACA" => mains_online |= text(&dir, "online") == "1",
            _ => {}
        }
    }
    r.on_battery = r.battery_present && discharging && !mains_online;
    r
}

/// This machine, now.
pub fn system() -> Reading {
    read(Path::new(SYS_ROOT))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supply(root: &Path, name: &str, files: &[(&str, &str)]) {
        let d = root.join(name);
        std::fs::create_dir_all(&d).unwrap();
        for (k, v) in files {
            std::fs::write(d.join(k), format!("{v}\n")).unwrap();
        }
    }

    #[test]
    fn a_laptop_that_discharges_with_no_mains_is_on_battery() {
        let d = tempfile::tempdir().unwrap();
        supply(d.path(), "BAT0", &[("type", "Battery"), ("status", "Discharging"), ("capacity", "63"), ("scope", "System")]);
        supply(d.path(), "AC", &[("type", "Mains"), ("online", "0")]);
        assert_eq!(read(d.path()), Reading { on_battery: true, battery_present: true, percent: Some(63) });
    }

    #[test]
    fn mains_charging_full_and_not_charging_are_not_battery() {
        for (status, online) in [("Charging", "1"), ("Full", "1"), ("Not charging", "1"), ("Unknown", "0"), ("Not charging", "0"), ("Discharging", "1")] {
            let d = tempfile::tempdir().unwrap();
            supply(d.path(), "BAT0", &[("type", "Battery"), ("status", status), ("capacity", "90")]);
            supply(d.path(), "ADP1", &[("type", "Mains"), ("online", online)]);
            assert!(!read(d.path()).on_battery, "{status} online={online}");
        }
        // USB-C power delivery counts as mains too.
        let d = tempfile::tempdir().unwrap();
        supply(d.path(), "BAT0", &[("type", "Battery"), ("status", "Discharging")]);
        supply(d.path(), "ucsi-source-psy-USBC000:001", &[("type", "USB"), ("online", "1")]);
        assert!(!read(d.path()).on_battery);
    }

    #[test]
    fn a_desktop_a_peripheral_battery_and_an_unreadable_folder_are_not_battery() {
        let d = tempfile::tempdir().unwrap();
        supply(d.path(), "hidpp_battery_0", &[("type", "Battery"), ("status", "Discharging"), ("scope", "Device"), ("capacity", "40")]);
        assert_eq!(read(d.path()), Reading::default());
        supply(d.path(), "AC", &[("type", "Mains"), ("online", "1")]);
        assert!(!read(d.path()).battery_present);
        assert_eq!(read(Path::new("/nonexistent/power_supply")), Reading::default());
        let empty = tempfile::tempdir().unwrap();
        assert!(!read(empty.path()).on_battery);
    }

    #[test]
    fn a_recorded_laptop_tree() {
        // FIXTURE: from documentation (the kernel's power_supply sysfs ABI), not recorded on a machine: a ThinkPad's names and values.
        let d = tempfile::tempdir().unwrap();
        supply(d.path(), "BAT0", &[("type", "Battery"), ("status", "Discharging"), ("present", "1"), ("capacity", "87"), ("capacity_level", "Normal"), ("scope", "System")]);
        supply(d.path(), "AC", &[("type", "Mains"), ("online", "0")]);
        assert!(read(d.path()).on_battery);
        std::fs::write(d.path().join("AC/online"), "1\n").unwrap();
        assert!(!read(d.path()).on_battery);
    }
}
