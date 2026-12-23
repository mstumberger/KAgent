//! The graphics card and its memory (docs/specs/local-models.md section 1): NVIDIA through
//! `nvidia-smi`, AMD through the sysfs files of the amdgpu driver, and "no GPU" as `None`.
//! The parsers are pure and tested on recorded output; the probe only reads and calls them.

use std::path::Path;
use std::time::Duration;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub name: String,
    pub vram_total_mb: u64,
    pub vram_free_mb: u64,
    /// `nvidia-smi` or `sysfs`.
    pub source: String,
}

/// The arguments of `nvidia-smi` that answer section 1 (one line per card).
pub const NVIDIA_ARGS: [&str; 2] = ["--query-gpu=name,memory.total,memory.used", "--format=csv,noheader,nounits"];

/// The card with the most memory (the first on a tie).
pub fn largest(cards: &[Gpu]) -> Option<Gpu> {
    cards.iter().fold(None::<&Gpu>, |best, g| if best.is_none_or(|b| g.vram_total_mb > b.vram_total_mb) { Some(g) } else { best }).cloned()
}

/// `nvidia-smi --query-gpu=name,memory.total,memory.used --format=csv,noheader,nounits`.
/// A card that does not report its memory (`N/A`, `[N/A]`) is skipped; several cards give
/// the one with the most memory.
pub fn parse_nvidia_smi(out: &str) -> Option<Gpu> {
    largest(&parse_nvidia_smi_all(out))
}

/// Every card of that output, in the order `nvidia-smi` printed them (local-models.md section 8).
pub fn parse_nvidia_smi_all(out: &str) -> Vec<Gpu> {
    let mut all: Vec<Gpu> = Vec::new();
    for line in out.lines() {
        let parts: Vec<&str> = line.rsplitn(3, ',').collect();
        if parts.len() != 3 {
            continue;
        }
        let (used, total, name) = (parts[0].trim(), parts[1].trim(), parts[2].trim());
        let (Ok(total), Ok(used)) = (total.parse::<u64>(), used.parse::<u64>()) else { continue };
        if name.is_empty() || total == 0 {
            continue;
        }
        all.push(Gpu { name: name.to_string(), vram_total_mb: total, vram_free_mb: total.saturating_sub(used), source: "nvidia-smi".into() });
    }
    all
}

/// What `/sys/class/drm/card*/device/` holds for one card.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DrmCard {
    /// `vendor` file, e.g. `0x1002`.
    pub vendor: String,
    /// `product_name` file when the driver gives one.
    pub product: String,
    /// `mem_info_vram_total` (bytes).
    pub vram_total: Option<u64>,
    /// `mem_info_vram_used` (bytes).
    pub vram_used: Option<u64>,
}

/// AMD cards (vendor 0x1002) with a `mem_info_vram_total`; the largest.
pub fn pick_amd(cards: &[DrmCard]) -> Option<Gpu> {
    largest(&pick_amd_all(cards))
}

/// Every AMD card (vendor 0x1002) with a `mem_info_vram_total`, in the order of the folders.
pub fn pick_amd_all(cards: &[DrmCard]) -> Vec<Gpu> {
    cards
        .iter()
        .filter(|c| c.vendor.trim().eq_ignore_ascii_case("0x1002"))
        .filter_map(|c| {
            let total = c.vram_total? / (1024 * 1024);
            if total == 0 {
                return None;
            }
            let used = c.vram_used.unwrap_or(0) / (1024 * 1024);
            let name = if c.product.trim().is_empty() { "AMD graphics card".to_string() } else { c.product.trim().to_string() };
            Some(Gpu { name, vram_total_mb: total, vram_free_mb: total.saturating_sub(used), source: "sysfs".into() })
        })
        .collect()
}

/// The cards of both probes, NVIDIA first (a machine with both lists both).
pub fn combine(nvidia_out: &str, drm: &[DrmCard]) -> Vec<Gpu> {
    let mut all = parse_nvidia_smi_all(nvidia_out);
    all.extend(pick_amd_all(drm));
    all
}

fn read_card(dir: &Path) -> DrmCard {
    let text = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_default();
    let num = |f: &str| text(f).trim().parse::<u64>().ok();
    DrmCard { vendor: text("vendor"), product: text("product_name"), vram_total: num("mem_info_vram_total"), vram_used: num("mem_info_vram_used") }
}

/// The cards under `drm_root` (`/sys/class/drm`): `card0`, `card1` ... (not `card0-DP-1`).
pub fn read_drm(drm_root: &Path) -> Vec<DrmCard> {
    let Ok(rd) = std::fs::read_dir(drm_root) else { return vec![] };
    let mut names: Vec<String> = rd
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.strip_prefix("card").is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit())))
        .collect();
    names.sort();
    names.iter().map(|n| read_card(&drm_root.join(n).join("device"))).collect()
}

/// `MemTotal` of `/proc/meminfo` in MB.
pub fn parse_meminfo_total_mb(text: &str) -> Option<u64> {
    let kb = text.lines().find_map(|l| l.strip_prefix("MemTotal:"))?.split_whitespace().next()?.parse::<u64>().ok()?;
    Some(kb / 1024)
}

/// `MemAvailable` of `/proc/meminfo` in MB: what a program can still get without swapping.
pub fn parse_meminfo_available_mb(text: &str) -> Option<u64> {
    let kb = text.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?.split_whitespace().next()?.parse::<u64>().ok()?;
    Some(kb / 1024)
}

pub fn ram_available_mb() -> u64 {
    parse_meminfo_available_mb(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default()).unwrap_or(0)
}

pub fn ram_total_mb() -> u64 {
    parse_meminfo_total_mb(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default()).unwrap_or(0)
}

/// Every graphics card of this machine, NVIDIA first, then AMD; empty means none (CPU inference).
/// `KAGENT_GPU=none` forces none (tests and a machine whose card must not be used). Read at every
/// call, so a card plugged in or removed shows at the next look.
pub async fn probe_all() -> Vec<Gpu> {
    if std::env::var("KAGENT_GPU").is_ok_and(|v| v == "none") {
        return Vec::new();
    }
    let nvidia = nvidia_smi(&NVIDIA_ARGS).await.unwrap_or_default();
    let cards = tokio::task::spawn_blocking(|| read_drm(Path::new("/sys/class/drm"))).await.unwrap_or_default();
    combine(&nvidia, &cards)
}

/// This machine's largest graphics card, or none.
pub async fn probe() -> Option<Gpu> {
    largest(&probe_all().await)
}

/// The driver of the NVIDIA cards, from the banner of plain `nvidia-smi` (local-models.md section 13F.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NvidiaDriver {
    /// `Driver Version`, digits and dots only.
    pub version: String,
    /// `CUDA Version` as (major, minor): the newest CUDA this driver runs.
    pub cuda: (u32, u32),
}

/// The first word after `label` in `text`.
fn word_after<'a>(text: &'a str, label: &str) -> Option<&'a str> {
    let at = text.find(label)? + label.len();
    text[at..].split_whitespace().next()
}

/// `Driver Version: <v>` and `CUDA Version: <major>.<minor>` of the banner of plain `nvidia-smi`. A version that is not digits and dots,
/// or `N/A`, is none: the output is data, nothing of it is used but these numbers.
pub fn parse_nvidia_banner(out: &str) -> Option<NvidiaDriver> {
    let version = word_after(out, "Driver Version:")?;
    let plain = |s: &str, max: usize| !s.is_empty() && s.len() <= max && s.chars().all(|c| c.is_ascii_digit());
    if version.len() > 32 || !version.split('.').all(|p| plain(p, 8)) {
        return None;
    }
    let (major, minor) = word_after(out, "CUDA Version:")?.split_once('.')?;
    if !plain(major, 4) || !plain(minor, 4) {
        return None;
    }
    Some(NvidiaDriver { version: version.to_string(), cuda: (major.parse().ok()?, minor.parse().ok()?) })
}

/// Whether a card in sysfs is of `vendor` (`0x10de` NVIDIA, `0x1002` AMD): an NVIDIA card shows there even when its driver does not answer.
pub fn has_vendor(cards: &[DrmCard], vendor: &str) -> bool {
    cards.iter().any(|c| c.vendor.trim().eq_ignore_ascii_case(vendor))
}

/// The NVIDIA driver of this machine (plain `nvidia-smi`, 5 s, the first 64 KB), or none. `KAGENT_GPU=none` forces none.
pub async fn probe_nvidia_driver() -> Option<NvidiaDriver> {
    if std::env::var("KAGENT_GPU").is_ok_and(|v| v == "none") {
        return None;
    }
    nvidia_smi(&[]).await.and_then(|text| parse_nvidia_banner(&text))
}

/// The most `nvidia-smi` is read for.
const SMI_CAP: u64 = 64 * 1024;

/// `nvidia-smi args`: the program is found in the system's folders only (`trusted::find`, never `PATH`: a planted one earlier on `PATH`
/// would decide the backend), run with an empty environment, 5 s and at most 64 KB. What it prints is data for the parsers. A card whose
/// `nvidia-smi` is not the system's is none here, as on a machine without one.
pub async fn nvidia_smi(args: &[&str]) -> Option<String> {
    match super::trusted::find("nvidia-smi") {
        super::trusted::Found::Trusted(path) => ask(&path, args, Duration::from_secs(5), SMI_CAP).await,
        _ => None,
    }
}

/// `program args` with an empty environment, no input, `timeout`, and its output read up to `cap` bytes; `None` when it fails, prints more than `cap`, is too
/// slow or cannot start. Killed when this call ends.
async fn ask(program: &Path, args: &[&str], timeout: Duration, cap: u64) -> Option<String> {
    use tokio::io::AsyncReadExt;
    let mut child = crate::footprint::tokio_command(program).args(args).env_clear().stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).kill_on_drop(true).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let work = async {
        let mut buf = Vec::new();
        (&mut out).take(cap + 1).read_to_end(&mut buf).await.ok()?;
        // More than the cap is no answer of `nvidia-smi`.
        if buf.len() as u64 > cap {
            return None;
        }
        // Closed before the wait: a program that prints more than the cap gets a broken pipe, not a full one.
        drop(out);
        child.wait().await.ok()?.success().then_some(buf)
    };
    let buf = tokio::time::timeout(timeout, work).await.ok().flatten()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The top of plain `nvidia-smi`, recorded on the owner's machine (2026-12-23, two RTX 3060).
    const BANNER: &str = "Wed Dec 23 03:16:57 2026       \n+-----------------------------------------------------------------------------------------+\n| NVIDIA-SMI 580.196.07             Driver Version: 580.196.07     CUDA Version: 13.0     |\n+-----------------------------------------+------------------------+----------------------+\n";

    #[test]
    fn the_driver_and_its_cuda_version_from_the_recorded_banner() {
        assert_eq!(parse_nvidia_banner(BANNER), Some(NvidiaDriver { version: "580.196.07".into(), cuda: (13, 0) }));
        // Written from that shape: a newer driver, and the words of a machine without one.
        assert_eq!(parse_nvidia_banner("| NVIDIA-SMI 620.10   Driver Version: 620.10   CUDA Version: 13.5 |").map(|d| d.cuda), Some((13, 5)));
        for bad in [
            "",
            "NVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver.",
            "Driver Version: 580.196.07   CUDA Version: N/A",
            "Driver Version: 580;rm   CUDA Version: 13.0",
            "Driver Version: ../x   CUDA Version: 13.0",
            "Driver Version: 580.196.07   CUDA Version: 13",
            "Driver Version: 580.196.07   CUDA Version: 13.x",
            "Driver Version: 580..1   CUDA Version: 13.0",
        ] {
            assert_eq!(parse_nvidia_banner(bad), None, "{bad}");
        }
    }

    #[tokio::test]
    async fn a_question_to_a_program_has_an_empty_environment_a_cap_and_a_timeout() {
        let d = tempfile::tempdir().unwrap();
        let env = d.path().join("env");
        crate::testkit::write_program(&env, "#!/bin/sh\nenv | grep -v -E '^(PWD|_|SHLVL|OLDPWD)=' | wc -l\n");
        let said = ask(&env, &[], Duration::from_secs(5), 1024).await.unwrap();
        assert_eq!(said.trim(), "0", "no variable of the daemon reaches the program");
        let big = d.path().join("big");
        crate::testkit::write_program(&big, "#!/bin/sh\nyes aaaaaaaa\n");
        assert_eq!(ask(&big, &[], Duration::from_secs(5), 1000).await, None, "more than the cap is refused, and the program is stopped");
        let slow = d.path().join("slow");
        crate::testkit::write_program(&slow, "#!/bin/sh\nexec sleep 30\n");
        assert_eq!(ask(&slow, &[], Duration::from_millis(300), 1000).await, None);
        let fails = d.path().join("fails");
        crate::testkit::write_program(&fails, "#!/bin/sh\necho x\nexit 3\n");
        assert_eq!(ask(&fails, &[], Duration::from_secs(5), 1000).await, None);
    }

    #[test]
    fn a_vendor_in_sysfs() {
        let cards = [DrmCard { vendor: "0x10DE\n".into(), ..Default::default() }, DrmCard { vendor: "0x8086\n".into(), ..Default::default() }];
        assert!(has_vendor(&cards, "0x10de"));
        assert!(!has_vendor(&cards, "0x1002"));
        assert!(!has_vendor(&[], "0x10de"));
    }

    // Recorded on the owner's machine (2026-11-28).
    const ONE: &str = "NVIDIA GeForce RTX 3060, 12288, 2738\n";
    // Written from the documented format (two cards, one without memory reporting).
    const TWO: &str = "NVIDIA GeForce RTX 3060, 12288, 2738\nNVIDIA GeForce RTX 4090, 24564, 512\n";
    const NA: &str = "NVIDIA Tegra Orin, [N/A], [N/A]\nNVIDIA GeForce GTX 1650, 4096, 300\n";

    #[test]
    fn one_card_recorded() {
        let g = parse_nvidia_smi(ONE).unwrap();
        assert_eq!((g.name.as_str(), g.vram_total_mb, g.vram_free_mb, g.source.as_str()), ("NVIDIA GeForce RTX 3060", 12288, 9550, "nvidia-smi"));
    }

    #[test]
    fn several_cards_the_largest() {
        let g = parse_nvidia_smi(TWO).unwrap();
        assert_eq!((g.name.as_str(), g.vram_total_mb, g.vram_free_mb), ("NVIDIA GeForce RTX 4090", 24564, 24052));
    }

    #[test]
    fn card_without_memory_reporting_is_skipped() {
        let g = parse_nvidia_smi(NA).unwrap();
        assert_eq!(g.name, "NVIDIA GeForce GTX 1650");
        assert_eq!(parse_nvidia_smi("NVIDIA Tegra Orin, N/A, N/A\n"), None);
    }

    #[test]
    fn garbage_and_empty_are_none() {
        assert_eq!(parse_nvidia_smi(""), None);
        assert_eq!(parse_nvidia_smi("NVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver.\n"), None);
    }

    #[test]
    fn name_with_a_comma() {
        let g = parse_nvidia_smi("NVIDIA RTX A2000, Laptop, 4096, 100\n").unwrap();
        assert_eq!(g.name, "NVIDIA RTX A2000, Laptop");
    }

    // Written from the amdgpu sysfs format (bytes, one number per file).
    #[test]
    fn amd_sysfs() {
        let gib = 1024u64 * 1024 * 1024;
        let cards = vec![
            DrmCard { vendor: "0x8086\n".into(), product: String::new(), vram_total: None, vram_used: None },
            DrmCard { vendor: "0x1002\n".into(), product: "Radeon RX 7600\n".into(), vram_total: Some(8 * gib), vram_used: Some(gib) },
            DrmCard { vendor: "0x1002\n".into(), product: String::new(), vram_total: Some(gib / 2), vram_used: Some(0) },
        ];
        let g = pick_amd(&cards).unwrap();
        assert_eq!((g.name.as_str(), g.vram_total_mb, g.vram_free_mb, g.source.as_str()), ("Radeon RX 7600", 8192, 7168, "sysfs"));
    }

    #[test]
    fn no_amd_card_is_none() {
        assert_eq!(pick_amd(&[]), None);
        assert_eq!(pick_amd(&[DrmCard { vendor: "0x10de".into(), vram_total: Some(1 << 33), ..Default::default() }]), None);
    }

    #[test]
    fn sysfs_files_are_read() {
        let d = tempfile::tempdir().unwrap();
        let dev = d.path().join("card1/device");
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::create_dir_all(d.path().join("card1-DP-1")).unwrap();
        std::fs::write(dev.join("vendor"), "0x1002\n").unwrap();
        std::fs::write(dev.join("mem_info_vram_total"), "4294967296\n").unwrap();
        std::fs::write(dev.join("mem_info_vram_used"), "1073741824\n").unwrap();
        let cards = read_drm(d.path());
        assert_eq!(cards.len(), 1);
        let g = pick_amd(&cards).unwrap();
        assert_eq!((g.vram_total_mb, g.vram_free_mb), (4096, 3072));
        assert!(read_drm(&d.path().join("missing")).is_empty());
    }

    // Written from the documented format: three NVIDIA cards (one without reporting), in print order.
    const THREE: &str = "NVIDIA GeForce RTX 3060, 12288, 2738\nNVIDIA Tegra Orin, [N/A], [N/A]\nNVIDIA GeForce RTX 3060, 12288, 100\n";

    #[test]
    fn every_card_in_print_order() {
        let all = parse_nvidia_smi_all(TWO);
        assert_eq!(all.iter().map(|g| (g.name.as_str(), g.vram_total_mb, g.vram_free_mb)).collect::<Vec<_>>(), vec![("NVIDIA GeForce RTX 3060", 12288, 9550), ("NVIDIA GeForce RTX 4090", 24564, 24052)]);
        assert_eq!(parse_nvidia_smi_all(ONE).len(), 1);
        let three = parse_nvidia_smi_all(THREE);
        assert_eq!(three.len(), 2, "the card without memory reporting is skipped");
        assert_eq!((three[0].vram_free_mb, three[1].vram_free_mb), (9550, 12188));
        assert!(parse_nvidia_smi_all("").is_empty());
        assert_eq!(largest(&three).unwrap().vram_free_mb, 9550, "the first of two equal cards");
    }

    #[test]
    fn mixed_cards_nvidia_first_then_amd() {
        let gib = 1024u64 * 1024 * 1024;
        let drm = vec![
            DrmCard { vendor: "0x10de\n".into(), product: String::new(), vram_total: None, vram_used: None },
            DrmCard { vendor: "0x1002\n".into(), product: "Radeon RX 7600\n".into(), vram_total: Some(8 * gib), vram_used: Some(gib) },
        ];
        let all = combine(ONE, &drm);
        assert_eq!(all.iter().map(|g| (g.name.as_str(), g.source.as_str())).collect::<Vec<_>>(), vec![("NVIDIA GeForce RTX 3060", "nvidia-smi"), ("Radeon RX 7600", "sysfs")]);
        assert_eq!(largest(&all).unwrap().name, "NVIDIA GeForce RTX 3060");
        assert_eq!(combine("", &drm).len(), 1, "AMD alone");
        assert!(combine("", &[]).is_empty(), "no card at all");
        assert_eq!(pick_amd_all(&[drm[1].clone(), drm[1].clone()]).len(), 2, "two AMD cards");
    }

    #[test]
    fn available_memory() {
        assert_eq!(parse_meminfo_available_mb("MemTotal: 65536000 kB\nMemFree: 1 kB\nMemAvailable:   32768000 kB\n"), Some(32000));
        assert_eq!(parse_meminfo_available_mb("MemTotal: 1 kB\n"), None);
    }

    #[test]
    fn meminfo() {
        assert_eq!(parse_meminfo_total_mb("MemTotal:       65536000 kB\nMemFree: 1 kB\n"), Some(64000));
        assert_eq!(parse_meminfo_total_mb(""), None);
    }
}
