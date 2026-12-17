//! Grouping by cause (docs/specs/health.md section 3), on the samples.

use std::path::PathBuf;

use super::group::*;
use super::model::*;
use super::parse::*;
use super::samples::*;
use super::tests::{machine, test_env};

fn blank<T>() -> Probe<T> {
    Probe { command: String::new(), value: None, unavailable: None }
}

pub fn empty_facts() -> Facts {
    Facts {
        crashes: Probe::ok("coredumpctl list --json=short --since=-30d", vec![]),
        crash_reports: blank(),
        failed_system: Probe::ok("systemctl --failed", vec![]),
        failed_user: Probe::ok("systemctl --user --failed", vec![]),
        journal_bytes: blank(),
        pkg_cache: blank(),
        containers: blank(),
        flatpak: blank(),
        snap: blank(),
        kernels: blank(),
        trash: blank(),
        caches: blank(),
        home_big: blank(),
        ram: blank(),
        mem: blank(),
        procs: blank(),
        swap: blank(),
        session: Probe::ok("autostart and saved-session entries", vec![]),
        own_journals: blank(),
    }
}

fn find<'a>(c: &'a [Cause], id: &str) -> &'a Cause {
    c.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no {id} in {:?}", c.iter().map(|c| &c.id).collect::<Vec<_>>()))
}

#[test]
fn the_triage_is_one_cause_with_its_count_size_and_the_login_pattern() {
    let d = tempfile::tempdir().unwrap();
    let env = test_env(d.path());
    std::fs::create_dir_all(env.home.join(".config/session")).unwrap();
    std::fs::write(env.home.join(".config/session/ksmserver_1_2"), TRIAGE_SESSION).unwrap();
    let mut f = empty_facts();
    f.crashes = Probe::ok("coredumpctl list --json=short --since=-30d", parse_coredumps(&triage_json(env.now)).unwrap());
    f.session = Probe::ok("autostart and saved-session entries", super::session::read_session(&env.home));
    let causes = group_causes(&f, &env);
    assert_eq!(causes.len(), 1, "one cause behind all of it: {:?}", causes.iter().map(|c| &c.id).collect::<Vec<_>>());
    let c = &causes[0];
    assert_eq!(c.id, "crash:jcef_helper");
    assert_eq!(c.count, 285);
    assert_eq!(c.bytes, 285 * 117_440_512);
    for word in ["285 times", "signal 6 ABRT", "117 MB each", "at every login", "5 bursts", "2 saved-session or autostart entries restore it"] {
        assert!(c.summary.contains(word), "{word} missing in: {}", c.summary);
    }
    assert_eq!(c.confidence, Confidence::High);
    assert!(c.evidence.iter().any(|e| e.command.starts_with("coredumpctl") && e.count == Some(285)));
    // the three kinds: the no-root session edit, the root commands for the dumps, and why it is not ours
    assert!(matches!(c.actions[0], Action::NoRoot { reversible: true, .. }));
    let Action::OwnerCommand { commands } = &c.actions[1] else { panic!("owner commands") };
    assert!(commands.iter().all(|k| k.root && k.text.contains("sudo")));
    assert!(matches!(c.actions[2], Action::NotFixable { .. }));
    assert_eq!(c.items.len(), 2);
    // and the text the model reads says so
    let r = super::render::render_cause(c);
    assert!(r.contains("285") && r.contains("health fix crash:jcef_helper") && r.contains("KAgent never runs these"), "{r}");
}

#[test]
fn one_offs_are_one_low_confidence_cause_that_is_not_fixable() {
    let env = test_env(std::path::Path::new("/x"));
    let mut f = empty_facts();
    f.crashes = Probe::ok("coredumpctl", parse_coredumps(COREDUMPS_UBUNTU).unwrap().into_iter().map(|mut e| { e.time = env.now - 3600; e }).collect());
    let causes = group_causes(&f, &env);
    let c = find(&causes, "crash:other");
    assert_eq!((c.count, c.confidence), (4, Confidence::Low));
    assert!(matches!(c.actions.last(), Some(Action::NotFixable { reason }) if reason.contains("One-off")));
    assert!(!c.has_no_root());
    assert_eq!(c.bytes, 2_097_152, "only the dump that is present counts");
}

#[test]
fn an_empty_machine_has_no_causes_and_nothing_is_listed_as_unavailable() {
    let env = test_env(std::path::Path::new("/x"));
    let f = empty_facts();
    assert!(group_causes(&f, &env).is_empty());
    assert!(unavailable(&f).is_empty(), "a probe nobody asked for is not 'not available'");
}

#[tokio::test]
async fn unavailable_areas_are_listed_with_their_reason() {
    let d = tempfile::tempdir().unwrap();
    let env = Env { pm: crate::platform::PackageManager::Unknown, ..test_env(d.path()) };
    let m = machine(None, "", "Archived and active journals take up 8.0M in the file system.\n", None, None);
    let (report, _) = super::scan_with(&m, &env, super::collect::ALL_AREAS).await;
    let a = |area: &str| report.unavailable.iter().find(|u| u.area == area).map(|u| u.reason.clone());
    assert_eq!(a("crashes").as_deref(), Some("coredumpctl is not installed"));
    assert_eq!(a("containers").as_deref(), Some("no container tool (docker, podman) is installed"));
    assert_eq!(a("package cache").as_deref(), Some("no known package manager"));
    assert_eq!(a("memory").as_deref(), Some("cannot be read"));
    assert!(report.causes.is_empty(), "nothing found is not an error: {:?}", report.causes.len());
    assert!(super::render::render_report(&report).contains("not available here"));
}

#[test]
fn failed_units_split_by_scope_with_the_right_kind_of_action() {
    let env = test_env(std::path::Path::new("/x"));
    let mut f = empty_facts();
    f.failed_system = Probe::ok("systemctl --failed", parse_failed_units(FAILED_FEDORA));
    f.failed_user = Probe::ok("systemctl --user --failed", parse_failed_units(FAILED_ARCH));
    let c = group_causes(&f, &env);
    assert!(matches!(&find(&c, "units:system").actions[0], Action::OwnerCommand { commands } if commands[0].text == "sudo systemctl reset-failed"));
    assert!(matches!(&find(&c, "units:user").actions[0], Action::NoRoot { reversible: false, .. }));
}

#[test]
fn disk_causes_follow_the_package_manager_and_the_thresholds() {
    let env = test_env(std::path::Path::new("/x"));
    let mut f = empty_facts();
    f.journal_bytes = Probe::ok("journalctl --disk-usage", 3_900_000_000);
    f.pkg_cache = Probe::ok("size", PkgCache { manager: crate::platform::PackageManager::Pacman, path: "/var/cache/pacman/pkg".into(), bytes: 2_000_000_000 });
    f.containers = Probe::ok("docker system df", parse_container_df("docker", DOCKER_DF).unwrap());
    f.trash = Probe::ok("trash", 100 * MB);
    f.caches = Probe::ok("caches", vec![SizedPath { path: "/home/u/.cache/pip".into(), bytes: 300 * MB }]);
    let c = group_causes(&f, &env);
    assert!(matches!(&find(&c, "disk:pkgcache").actions[0], Action::OwnerCommand { commands } if commands[0].text.contains("paccache")));
    assert!(find(&c, "disk:journal").bytes == 3_900_000_000);
    let cont = find(&c, "disk:containers");
    assert_eq!(cont.bytes, 2_100_000_000 + 1_800_000_000);
    assert!(cont.evidence.iter().any(|e| e.note.contains("volumes are never touched")));
    assert!(find(&c, "disk:caches").has_no_root());
    assert!(c.iter().all(|c| c.id != "disk:trash"), "100 MB of trash is under the threshold");
    // biggest first
    assert!(c.windows(2).all(|w| w[0].bytes >= w[1].bytes));
}

#[test]
fn leftover_folders_split_into_free_and_held() {
    let env = test_env(std::path::Path::new("/x"));
    let mk = |name: &str, held: Vec<u32>, uid: u32| RamEntry { path: PathBuf::from("/tmp").join(name), uid, is_dir: true, is_symlink: false, bytes: 40 * MB, pattern: super::guard::leftover_pattern(name).map(String::from), prefix: super::guard::name_prefix(name), held_by: held };
    let mut f = empty_facts();
    f.ram = Probe::ok("entries of /tmp", vec![mk("puppeteer_dev_a", vec![], env.uid), mk("puppeteer_dev_b", vec![77], env.uid), mk("playwright_x", vec![], env.uid + 1), mk("kagent-abc", vec![], env.uid), mk("systemd-private-1", vec![], 0)]);
    let c = group_causes(&f, &env);
    let ram = find(&c, "ram:leftovers");
    assert_eq!(ram.count, 3);
    assert!(ram.summary.contains("1 are held") || ram.summary.contains("; 1 are held"), "{}", ram.summary);
    assert!(ram.actions.iter().any(|a| matches!(a, Action::NoRoot { reversible: false, what } if what.contains("Remove 1 leftover"))), "{:?}", ram.actions);
    assert!(ram.items.iter().any(|i| i.contains("held by pid 77")));
    assert_eq!(find(&c, "kagent:temp").count, 1);
    let free = removable_ram(f.ram.get().unwrap(), env.uid, None);
    let names: Vec<_> = free.iter().map(|e| e.path.file_name().unwrap().to_string_lossy().to_string()).collect();
    assert_eq!(names, vec!["puppeteer_dev_a", "kagent-abc"], "held, another owner and unknown patterns are never free");
}

#[test]
fn memory_pressure_names_the_biggest_processes() {
    let env = test_env(std::path::Path::new("/x"));
    let mut f = empty_facts();
    f.mem = Probe::ok("/proc/meminfo", parse_meminfo(MEMINFO));
    f.procs = Probe::ok("procs", vec![parse_status_rss(1, STATUS).unwrap()]);
    let c = group_causes(&f, &env);
    let m = find(&c, "mem:pressure");
    assert!(m.summary.contains("idea") && m.summary.contains("swap"), "{}", m.summary);
    assert!(matches!(m.actions[0], Action::NotFixable { .. }));
}

fn idle_swap(unreadable: u32) -> crate::platform::procmem::SwapUse {
    use crate::platform::procmem::{SwapGroup, SwapUse};
    SwapUse { groups: vec![SwapGroup { name: "java".into(), procs: 2, swap_kb: 5_000_000, rss_kb: 600_000, top_pid: 10 }], sum_kb: 5_000_000, read: 80, unreadable, swap_total_kb: 8_388_604, swap_free_kb: 3_388_604 }
}

#[test]
fn swap_held_while_memory_is_free_is_a_cause_with_the_programs_and_nothing_to_run() {
    let env = test_env(std::path::Path::new("/x"));
    let mut f = empty_facts();
    f.mem = Probe::ok("/proc/meminfo", parse_meminfo("MemTotal:       32000000 kB\nMemAvailable:   24000000 kB\nShmem:           300000 kB\nSwapTotal:       8388604 kB\nSwapFree:        3388604 kB\n"));
    f.swap = Probe::ok("VmSwap", idle_swap(2));
    let c = group_causes(&f, &env);
    let s = find(&c, "swap:idle");
    assert!(s.summary.contains("java") && s.summary.contains("Not readable: 2 processes"), "{}", s.summary);
    assert!(s.items[0].contains("biggest pid 10"), "{:?}", s.items);
    assert!(matches!(s.actions[0], Action::NotFixable { .. }) && s.actions.len() == 1);
    assert!(c.iter().all(|x| x.id != "mem:pressure"), "RAM is free: not memory pressure");
}

#[test]
fn swap_is_not_idle_when_memory_is_short_or_the_swap_is_small() {
    let env = test_env(std::path::Path::new("/x"));
    let mut f = empty_facts();
    f.swap = Probe::ok("VmSwap", idle_swap(0));
    // Memory is short (5 of 32 GB): the pressure cause covers it.
    f.mem = Probe::ok("/proc/meminfo", parse_meminfo(MEMINFO));
    assert!(group_causes(&f, &env).iter().all(|x| x.id != "swap:idle"));
    // Under 1 GiB used: nothing to say.
    f.mem = Probe::ok("/proc/meminfo", parse_meminfo("MemTotal:       32000000 kB\nMemAvailable:   24000000 kB\nSwapTotal:       2000000 kB\nSwapFree:        1100000 kB\n"));
    assert!(group_causes(&f, &env).iter().all(|x| x.id != "swap:idle"));
}
