//! Parsers and collectors on recorded samples (docs/specs/health.md section 7).

use std::collections::HashMap;

use async_trait::async_trait;

use super::collect::*;
use super::model::*;
use super::parse::*;
use super::samples::*;

/// A machine that answers each command from a sample; any other command is "not installed".
pub struct Fake(pub HashMap<String, Ran>);

#[async_trait]
impl Runner for Fake {
    async fn run(&self, argv: &[&str]) -> Ran {
        self.0.get(&argv.join(" ")).cloned().unwrap_or_else(|| Ran::Missing(argv[0].to_string()))
    }
}

pub fn machine(core: Option<Ran>, failed: &str, journal: &str, docker: Option<Ran>, podman: Option<Ran>) -> Fake {
    let mut m = HashMap::new();
    if let Some(c) = core {
        m.insert("coredumpctl list --json=short --since=-30d --no-pager".to_string(), c);
    }
    m.insert("systemctl --failed --no-legend --plain --no-pager".into(), Ran::Out(failed.into()));
    m.insert("systemctl --user --failed --no-legend --plain --no-pager".into(), Ran::Out(String::new()));
    m.insert("journalctl --disk-usage".into(), Ran::Out(journal.into()));
    for u in failed.lines().filter_map(|l| l.trim().trim_start_matches('●').split_whitespace().next()) {
        m.insert(format!("systemctl show -p StateChangeTimestamp --value {u}"), Ran::Out(SHOW_SINCE.into()));
    }
    if let Some(d) = docker {
        m.insert("docker system df --format {{json .}}".into(), d);
    }
    if let Some(p) = podman {
        m.insert("podman system df --format json".into(), p);
    }
    Fake(m)
}

#[test]
fn sizes_in_the_units_of_journalctl_and_docker() {
    assert_eq!(parse_size("1.2G"), Some(1_288_490_188));
    assert_eq!(parse_size("512.0M"), Some(536_870_912));
    assert_eq!(parse_size("2.1GB"), Some(2_100_000_000));
    assert_eq!(parse_size("12.29kB"), Some(12_290));
    assert_eq!(parse_size("0B"), Some(0));
    assert_eq!(parse_size("lots"), None);
    assert_eq!(human(117_440_512), "117 MB");
    assert_eq!(human(33_470_000_000), "33.5 GB");
    assert_eq!(human(12), "12 B");
}

#[test]
fn coredumps_of_the_recorded_machine() {
    let rows = parse_coredumps(COREDUMPS_UBUNTU).unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].program(), "anydesk");
    assert_eq!(rows[0].time, 1_794_938_724);
    assert_eq!((rows[0].size, rows[0].corefile.as_str()), (0, "missing"), "a null size is 0, the dump is missing");
    assert_eq!((rows[3].size, rows[3].sig), (2_097_152, 6));
    assert_eq!(parse_coredumps("[]").unwrap().len(), 0);
    assert!(parse_coredumps("No coredumps found.").is_err());
}

#[test]
fn failed_units_with_and_without_the_bullet() {
    let u = parse_failed_units(FAILED_UBUNTU);
    assert_eq!(u.len(), 2);
    assert!(u[0].name.ends_with(".service") && u[0].name.contains("whoopsie"));
    let f = parse_failed_units(FAILED_FEDORA);
    assert_eq!((f.len(), f[1].name.as_str()), (2, "abrt-journal-core.service"));
    assert_eq!(f[0].description, "Network Manager Wait Online");
    assert_eq!(parse_failed_units(FAILED_ARCH)[0].name, "bluetooth.service");
    assert!(parse_failed_units("").is_empty());
    assert!(parse_failed_units("0 loaded units listed.").is_empty());
}

#[test]
fn journal_container_memory_and_proc_samples() {
    assert_eq!(parse_journal_usage(JOURNAL_UBUNTU), Some(4_187_593_113));
    assert_eq!(parse_journal_usage(JOURNAL_ARCH), Some(536_870_912));
    assert_eq!(parse_journal_usage("nothing"), None);
    let d = parse_container_df("docker", DOCKER_DF).unwrap();
    assert_eq!(d.len(), 4);
    let cache = d.iter().find(|r| r.kind == "Build Cache").unwrap();
    assert_eq!((cache.size, cache.reclaimable), (1_800_000_000, 1_800_000_000));
    assert_eq!(d.iter().find(|r| r.kind == "Images").unwrap().reclaimable, 2_100_000_000);
    let p = parse_container_df("podman", PODMAN_DF).unwrap();
    assert_eq!(p.len(), 3);
    assert_eq!(p[0].reclaimable, 800_000_000);
    assert!(parse_container_df("docker", "Cannot connect to the Docker daemon").is_err());
    let m = parse_meminfo(MEMINFO);
    assert_eq!((m.total_kb, m.available_kb, m.swap_total_kb - m.swap_free_kb, m.ram_backed_kb), (32_876_856, 5_000_000, 6_388_604, 3_319_528));
    let s = parse_status_rss(7, STATUS).unwrap();
    assert_eq!((s.name.as_str(), s.rss_kb), ("idea", 2_411_236));
    let maps = parse_maps_paths(MAPS);
    assert_eq!(maps.len(), 2);
    assert!(maps[1].ends_with("puppeteer_dev_chrome_profile-AbC123/Default/Cache/data_1"), "{maps:?}");
    assert_eq!(parse_crash_name("_usr_bin_konsole.1000.crash"), "konsole");
    assert_eq!(parse_crash_name("core.1234"), "core");
}

#[tokio::test]
async fn an_apt_machine_with_everything_installed() {
    let m = machine(Some(Ran::Out(COREDUMPS_UBUNTU.into())), FAILED_UBUNTU, JOURNAL_UBUNTU, Some(Ran::Out(DOCKER_DF.into())), None);
    let c = collect_crashes(&m).await;
    assert_eq!(c.get().unwrap().len(), 4);
    let (sys, user) = collect_failed(&m).await;
    assert_eq!(sys.get().unwrap().len(), 2);
    assert_eq!(sys.get().unwrap()[0].since, "Sat 2026-11-28 10:00:00 CET");
    assert!(user.get().unwrap().is_empty() && user.unavailable.is_none(), "an empty list the command really gave");
    assert_eq!(*collect_journal(&m).await.get().unwrap(), 4_187_593_113);
    assert_eq!(collect_containers(&m).await.get().unwrap().len(), 4);
}

#[tokio::test]
async fn a_dnf_machine_with_podman_and_an_arch_machine_without_a_container_tool() {
    let fedora = machine(Some(Ran::Out("[]".into())), FAILED_FEDORA, JOURNAL_FEDORA, None, Some(Ran::Out(PODMAN_DF.into())));
    let c = collect_containers(&fedora).await;
    assert_eq!(c.get().unwrap()[0].tool, "podman");
    assert_eq!(*collect_journal(&fedora).await.get().unwrap(), 1_610_612_736);
    let arch = machine(Some(Ran::Out("[]".into())), FAILED_ARCH, JOURNAL_ARCH, None, None);
    let none = collect_containers(&arch).await;
    assert!(none.value.is_none());
    assert_eq!(none.unavailable.as_deref(), Some("no container tool (docker, podman) is installed"));
    assert_eq!(collect_failed(&arch).await.0.get().unwrap()[0].name, "bluetooth.service");
}

#[tokio::test]
async fn a_missing_command_is_not_available_here_never_an_empty_success() {
    let m = machine(None, "", JOURNAL_ARCH, None, None);
    let c = collect_crashes(&m).await;
    assert!(c.value.is_none(), "no value");
    assert_eq!(c.unavailable.as_deref(), Some("coredumpctl is not installed"));
    // a command that fails is not available either, with its first line
    let mut f = machine(Some(Ran::Failed { code: Some(1), text: "Failed to open journal\nmore".into() }), "", JOURNAL_ARCH, None, None);
    assert_eq!(collect_crashes(&f).await.unavailable.as_deref(), Some("the command failed: Failed to open journal"));
    // the one failure that is an answer: nothing was recorded
    f.0.insert("coredumpctl list --json=short --since=-30d --no-pager".into(), Ran::Failed { code: Some(1), text: "No coredumps found.\n".into() });
    let empty = collect_crashes(&f).await;
    assert_eq!(empty.get().map(|v| v.len()), Some(0));
    assert!(empty.unavailable.is_none());
    // output that is not JSON
    f.0.insert("coredumpctl list --json=short --since=-30d --no-pager".into(), Ran::Out("garbage".into()));
    assert!(collect_crashes(&f).await.unavailable.unwrap().starts_with("its output could not be read"));
}

#[test]
fn the_collectors_that_read_files_say_when_they_cannot() {
    let d = tempfile::tempdir().unwrap();
    let env = test_env(d.path());
    // no /var/crash: nothing recorded (an empty answer), a folder that cannot be read is not available
    assert_eq!(collect_crash_reports(&env).get().unwrap().len(), 0);
    std::fs::create_dir_all(&env.crash_dir).unwrap();
    std::fs::write(env.crash_dir.join("_usr_bin_konsole.1000.crash"), vec![0u8; 8192]).unwrap();
    std::fs::write(env.crash_dir.join("readme.txt"), "x").unwrap();
    let r = collect_crash_reports(&env);
    assert_eq!(r.get().unwrap().len(), 1);
    assert_eq!(r.get().unwrap()[0].program, "konsole");
    let p = collect_pkg_cache(&env, Some(d.path().join("nope")));
    assert!(p.unavailable.unwrap().starts_with("cannot read"));
    assert!(collect_pkg_cache(&env, None).value.is_none());
    assert_eq!(collect_mem(&Env { proc_root: d.path().join("noproc"), ..env.clone() }).unavailable.as_deref(), Some("cannot be read"));
    assert!(collect_own_journals(&env).value.is_none(), "no journal in this context");
}

pub fn test_env(root: &std::path::Path) -> Env {
    Env {
        home: root.join("home"),
        uid: std::fs::metadata("/proc/self").map(|m| std::os::unix::fs::MetadataExt::uid(&m)).unwrap_or(1000),
        now: 1_800_000_000,
        pm: crate::platform::PackageManager::Apt,
        desktop: crate::platform::Desktop::Kde,
        proc_root: root.join("proc"),
        ram_roots: vec![root.join("tmp")],
        trash: root.join("home/.local/share/Trash"),
        crash_dir: root.join("var-crash"),
        own_journal_dir: None,
    }
}

#[test]
fn the_triage_sample_parses_to_the_recorded_counts() {
    let rows = parse_coredumps(&triage_json(1_800_000_000)).unwrap();
    assert_eq!(rows.len(), 285);
    assert!(rows.iter().all(|r| r.program() == "jcef_helper" && r.sig == 6 && r.size == 117_440_512 && r.corefile == "present"));
    let groups = super::session::parse_session_groups(TRIAGE_SESSION);
    assert_eq!(groups.iter().filter(|g| g.1 == "chrome_crashpad_handler").count(), 2);
}
