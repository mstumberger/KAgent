//! Temperatures from `/sys/class/hwmon` instead of `sensors -j` every 30 s (docs/specs/footprint.md section 4, R3).
//! The same rows the watcher reads from `rules::temperatures`: (label, temperature, limit).

use std::path::Path;

/// `chip/label`, the temperature in degrees, the limit (`temp*_max`, 90 when the chip names none or an implausible one).
pub fn read(root: &Path) -> Vec<(String, f64, f64)> {
    let mut chips: Vec<_> = std::fs::read_dir(root).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    chips.sort();
    let milli = |p: &Path| std::fs::read_to_string(p).ok().and_then(|t| t.trim().parse::<f64>().ok()).map(|m| m / 1000.0);
    let mut out = Vec::new();
    for chip in chips {
        let name = std::fs::read_to_string(chip.join("name")).map(|n| n.trim().to_string()).unwrap_or_default();
        let mut inputs: Vec<String> = std::fs::read_dir(&chip)
            .map(|d| d.flatten().filter_map(|e| e.file_name().to_str().map(String::from)).filter(|n| n.starts_with("temp") && n.ends_with("_input")).collect())
            .unwrap_or_default();
        inputs.sort_by_key(|n| n.trim_start_matches("temp").trim_end_matches("_input").parse::<u32>().unwrap_or(u32::MAX));
        for input in inputs {
            let stem = input.trim_end_matches("_input");
            let Some(t) = milli(&chip.join(&input)) else { continue };
            let label = std::fs::read_to_string(chip.join(format!("{stem}_label"))).map(|l| l.trim().to_string()).unwrap_or_else(|_| stem.to_string());
            let high = milli(&chip.join(format!("{stem}_max"))).filter(|h| *h > 20.0 && *h < 150.0).unwrap_or(90.0);
            out.push((format!("{name}/{label}"), t, high));
        }
    }
    out
}

/// The NVIDIA card is asleep when its runtime power state is not `active`; asking `nvidia-smi` would wake it (and cost watts).
/// `None`: there is no NVIDIA display device here. `Some(true)` also when the state cannot be read: then it is asked as before.
pub fn nvidia_awake(pci: &Path) -> Option<bool> {
    let mut found = None;
    for dev in std::fs::read_dir(pci).ok()?.flatten().map(|e| e.path()) {
        let read = |f: &str| std::fs::read_to_string(dev.join(f)).map(|t| t.trim().to_string()).unwrap_or_default();
        if read("vendor") == "0x10de" && read("class").starts_with("0x03") {
            let awake = std::fs::read_to_string(dev.join("power/runtime_status")).map(|s| s.trim() != "suspended" && s.trim() != "suspending").unwrap_or(true);
            found = Some(found.unwrap_or(false) || awake);
        }
    }
    found
}

/// The lines `lspci` printed for NVIDIA display devices, from `/sys/bus/pci/devices` (the address and the class code).
pub fn nvidia_devices(pci: &Path) -> Vec<String> {
    let mut v = Vec::new();
    for dev in std::fs::read_dir(pci).into_iter().flatten().flatten() {
        let read = |f: &str| std::fs::read_to_string(dev.path().join(f)).map(|t| t.trim().to_string()).unwrap_or_default();
        if read("vendor") == "0x10de" && read("class").starts_with("0x03") {
            v.push(format!("{} NVIDIA display device (class {}, device {})", dev.file_name().to_string_lossy(), read("class"), read("device")));
        }
    }
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::rules::temperatures;

    fn put(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    // The same machine state in the two sources. `sensors -j` of a k10temp and an NVMe drive (recorded sample).
    const SENSORS_J: &str = r#"{"k10temp-pci-00c3":{"Adapter":"PCI adapter","Tctl":{"temp1_input":71.5}},"nvme-pci-0100":{"Adapter":"PCI adapter","Composite":{"temp1_input":45.0,"temp1_max":84.85,"temp1_min":-273.15,"temp1_crit":84.85,"temp1_alarm":0},"Sensor 1":{"temp2_input":47.0,"temp2_max":65261.85}}}"#;

    fn fake_sys(root: &Path) {
        put(root, "hwmon0/name", "k10temp\n");
        put(root, "hwmon0/temp1_input", "71500\n");
        put(root, "hwmon0/temp1_label", "Tctl\n");
        put(root, "hwmon1/name", "nvme\n");
        put(root, "hwmon1/temp1_input", "45000\n");
        put(root, "hwmon1/temp1_label", "Composite\n");
        put(root, "hwmon1/temp1_max", "84850\n");
        put(root, "hwmon1/temp2_input", "47000\n");
        put(root, "hwmon1/temp2_label", "Sensor 1\n");
        put(root, "hwmon1/temp2_max", "65261850\n");
    }

    #[test]
    fn the_files_give_what_sensors_gave() {
        let d = tempfile::tempdir().unwrap();
        fake_sys(d.path());
        let strip = |v: Vec<(String, f64, f64)>| -> Vec<(String, f64, f64)> { v.into_iter().map(|(l, t, h)| (l.split_once('/').unwrap().1.to_string(), t, h)).collect() };
        let mut old = strip(temperatures(SENSORS_J));
        let mut new = strip(read(d.path()));
        old.sort_by(|a, b| a.0.cmp(&b.0));
        new.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(new, old, "same labels, temperatures and limits (an implausible max falls back to 90 in both)");
        assert_eq!(new[0], ("Composite".into(), 45.0, 84.85));
    }

    #[test]
    fn a_chip_without_labels_or_limits_and_a_missing_folder() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "hwmon0/name", "acpitz\n");
        put(d.path(), "hwmon0/temp1_input", "42000\n");
        assert_eq!(read(d.path()), [("acpitz/temp1".to_string(), 42.0, 90.0)]);
        assert!(read(&d.path().join("nope")).is_empty());
    }

    #[test]
    fn the_nvidia_card_is_asleep_when_its_power_state_says_so() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(nvidia_awake(d.path()), None, "no devices");
        put(d.path(), "0000:01:00.0/vendor", "0x10de\n");
        put(d.path(), "0000:01:00.0/class", "0x030000\n");
        put(d.path(), "0000:01:00.0/device", "0x2504\n");
        assert_eq!(nvidia_awake(d.path()), Some(true), "no power file: asked as before");
        put(d.path(), "0000:01:00.0/power/runtime_status", "suspended\n");
        assert_eq!(nvidia_awake(d.path()), Some(false));
        put(d.path(), "0000:01:00.0/power/runtime_status", "active\n");
        assert_eq!(nvidia_awake(d.path()), Some(true));
        put(d.path(), "0000:00:02.0/vendor", "0x8086\n");
        put(d.path(), "0000:00:02.0/class", "0x030000\n");
        assert_eq!(nvidia_devices(d.path()).len(), 1, "Intel's display device is not NVIDIA's");
    }
}
