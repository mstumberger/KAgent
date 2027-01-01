//! The machine of section 13F.3 on made-up folders: a fake `/proc` with the owner's own router (the shape of this machine on
//! 2026-12-23, plan 1.1), KAgent's router and its child, unit files, and the recorded `ldconfig -p` lines. Nothing real is read.

use std::path::Path;
use std::sync::Arc;

use super::detect::*;
use super::Fixed;
use crate::local_models::tests::rig;

/// Recorded on this machine (2026-12-23), `ldconfig -p`: the head line and two entries.
const LDCONFIG: &str = "2160 libs found in cache `/etc/ld.so.cache'\n\tlibvulkan.so.1 (libc6,x86-64) => /usr/lib/x86_64-linux-gnu/libvulkan.so.1\n\tlibc.so.6 (libc6,x86-64) => /usr/lib/x86_64-linux-gnu/libc.so.6\n";

#[test]
fn the_glibc_version_is_two_numbers_or_nothing() {
    assert_eq!(super::detect::parse_glibc("glibc 2.35\n"), Some((2, 35)));
    for no in ["", "undefined", "musl 1.2", "glibc", "glibc 2", "glibc x.y"] {
        assert_eq!(super::detect::parse_glibc(no), None, "{no}");
    }
}

#[test]
fn the_vulkan_loader_in_the_recorded_ldconfig_lines() {
    assert!(ldconfig_has_vulkan(LDCONFIG));
    assert!(!ldconfig_has_vulkan(&LDCONFIG.replace("libvulkan.so.1 ", "libvulkan_lvp.so ")));
    assert!(!ldconfig_has_vulkan(""));
}

/// One process of the fake `/proc`.
pub(super) fn process(root: &Path, pid: u32, ppid: u32, args: &[&str], cgroup: &str, sockets: &[u64]) {
    let dir = root.join(pid.to_string());
    std::fs::create_dir_all(dir.join("fd")).unwrap();
    let mut cmdline = args.join("\0").into_bytes();
    cmdline.push(0);
    std::fs::write(dir.join("cmdline"), cmdline).unwrap();
    std::fs::write(dir.join("stat"), format!("{pid} (llama-server) S {ppid} {pid} {pid} 0 -1\n")).unwrap();
    std::fs::write(dir.join("cgroup"), cgroup).unwrap();
    for (n, inode) in sockets.iter().enumerate() {
        std::os::unix::fs::symlink(format!("socket:[{inode}]"), dir.join("fd").join((n + 3).to_string())).unwrap();
    }
}

const OWNER_UNIT: &str = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/llama-cpp-router.service\n";
const OWNER_BIN: &str = "/run/media/virus/root2/models/bench-llama/llama-b13435-cuda/llama-server";

/// The owner's router (pid 100, port 8080, its unit) with one model process, KAgent's router (pid 200) with one, and a shell.
pub(super) fn machine(root: &Path, presets: &Path) {
    machine_for(root, presets, 100);
}

/// `machine` with the owner's router at `owner` (its model process at `owner + 1`): a test that starts a real process puts its pid here.
pub(super) fn machine_for(root: &Path, presets: &Path, owner: u32) {
    let serve = "/run/media/virus/root2/models/bench-llama/router/serve.ini";
    process(root, owner, 1, &[OWNER_BIN, "--models-preset", serve, "--models-max", "1", "--host", "127.0.0.1", "--port", "8080"], OWNER_UNIT, &[5555]);
    process(root, owner + 1, owner, &[OWNER_BIN, "--host", "127.0.0.1", "--port", "43275", "--alias", "qwen4-35b-a3b"], OWNER_UNIT, &[5556]);
    let ours = presets.to_string_lossy().into_owned();
    process(root, 200, 1, &["/home/u/.local/share/kagent/llama/builds/b13435-cuda-12.8/llama-server", "--models-preset", &ours, "--port", "40001"], "0::/user.slice/user-1000.slice/user@1000.service/app.slice/kagentd.service\n", &[7777]);
    process(root, 201, 200, &["/home/u/.local/share/kagent/llama/builds/b13435-cuda-12.8/llama-server", "--port", "40002"], "0::/x\n", &[7778]);
    process(root, 300, 1, &["/bin/bash"], "0::/x\n", &[]);
    std::fs::create_dir_all(root.join("net")).unwrap();
    let head = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
    let tcp = format!("{head}   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 5555 1 0 100 0 0 10 0\n   1: 0100007F:A90B 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 5556 1 0 100 0 0 10 0\n   2: 0100007F:9C41 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 7777 1 0 100 0 0 10 0\n   3: 0100007F:1F91 0100007F:9999 01 00000000:00000000 00:00000000 00000000  1000        0 5555 1 0 100 0 0 10 0\n");
    std::fs::write(root.join("net/tcp"), tcp).unwrap();
    std::fs::write(root.join("net/tcp6"), head).unwrap();
}

#[test]
fn the_owners_router_is_foreign_with_its_port_unit_and_stop_command_and_kagents_is_not() {
    let d = tempfile::tempdir().unwrap();
    let presets = d.path().join("data/models/presets.ini");
    machine(&d.path().join("proc"), &presets);
    let found = foreign_servers(&d.path().join("proc"), &presets);
    assert_eq!(found.len(), 1, "{found:?}");
    let f = &found[0];
    assert_eq!((f.pid, f.ports.as_slice(), f.unit.as_deref(), f.scope, f.children), (100, &[8080u16][..], Some("llama-cpp-router.service"), Some("user"), 1));
    assert_eq!(f.program, OWNER_BIN);
    assert_eq!(f.stop, "systemctl --user stop llama-cpp-router.service; to keep it off: systemctl --user disable llama-cpp-router.service");
    // Its model process (pid 101) is folded into it; KAgent's router (200) and its child (201) are not listed; a shell is not a server.
    assert!(found.iter().all(|f| ![101, 200, 201, 300].contains(&f.pid)));
    // An unreadable or empty `/proc` lists nothing.
    assert!(foreign_servers(&d.path().join("no-such-proc"), &presets).is_empty());
}

#[test]
fn the_unit_of_a_process_and_the_command_for_it() {
    assert_eq!(unit_of(OWNER_UNIT), Some(("llama-cpp-router.service".into(), "user")));
    assert_eq!(unit_of("0::/system.slice/llama.service\n"), Some(("llama.service".into(), "system")));
    assert_eq!(unit_of("12:pids:/system.slice/old.service\n"), Some(("old.service".into(), "system")), "cgroup v1");
    assert_eq!(unit_of("0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-x.scope\n"), None, "the user manager itself is no unit");
    assert_eq!(unit_of(""), None);
    assert_eq!(stop_command(7, Some(&("llama.service".into(), "system"))), "sudo systemctl stop llama.service; to keep it off: sudo systemctl disable llama.service");
    assert_eq!(stop_command(7, None), "kill 7");
    // A name that could carry a second command, or an option, gets no command.
    for odd in ["a;rm -rf ~.service", "x$(id).service", "-H evil.service", "a b.service", ""] {
        assert!(!plain_unit(odd), "{odd}");
        let said = stop_command(7, Some(&(odd.to_string(), "user")));
        assert!(!said.contains("systemctl") && said.contains("unusual name"), "{said}");
    }
}

#[test]
fn what_is_shown_of_a_text_is_one_cut_line() {
    let long = format!("/opt/{}\n--api-key\x1b[31m", "a/b ".repeat(100));
    let s = shown(&long, 200);
    assert_eq!(s.chars().count(), 200);
    assert!(!s.contains('\n') && !s.contains('\x1b'));
}

#[test]
fn unit_files_that_start_a_llama_server() {
    let d = tempfile::tempdir().unwrap();
    let user = d.path().join("user");
    let system = d.path().join("system");
    std::fs::create_dir_all(&user).unwrap();
    std::fs::create_dir_all(&system).unwrap();
    // The ExecStart of the owner's unit (plan 1.1, `systemctl --user cat`).
    std::fs::write(user.join("llama-cpp-router.service"), format!("[Service]\nExecStart={OWNER_BIN} --models-preset /x/serve.ini --models-max 1 --host 127.0.0.1 --port 8080\nRestart=on-failure\n")).unwrap();
    std::fs::write(user.join("other.service"), "[Service]\nExecStart=/usr/bin/sleep 1\n# ExecStart=/opt/llama-server\n").unwrap();
    std::fs::write(user.join("notes.txt"), "ExecStart=/opt/llama-server\n").unwrap();
    std::fs::write(system.join("llama.service"), "[Service]\nExecStart=-/usr/local/bin/llama-server --port 9000\n").unwrap();
    std::os::unix::fs::symlink("/etc/passwd", user.join("linked.service")).unwrap();
    let foreign = vec![Foreign { pid: 100, program: OWNER_BIN.into(), ports: vec![8080], url: None, router: true, wants_key: false, unit: Some("llama-cpp-router.service".into()), scope: Some("user"), children: 1, stop: String::new() }];
    let units = llama_units(&[(user, "user"), (system, "system")], &foreign);
    assert_eq!(units, vec![UnitFile { unit: "llama-cpp-router.service".into(), scope: "user", running: true }, UnitFile { unit: "llama.service".into(), scope: "system", running: false }]);
    assert!(starts_llama_server("ExecStart=@/usr/bin/llama-server llama-server\n"));
    assert!(!starts_llama_server("ExecStart=/usr/bin/llama-server-wrapper\nExecStartPre=/usr/bin/llama-server\n"));
}

#[tokio::test]
async fn the_view_lists_the_foreign_server_and_reads_nothing_of_this_machine_in_a_test() {
    let mut r = rig(None, 8000).await;
    Arc::get_mut(&mut r.lm).unwrap().router_cfg.search_path = false;
    // Fixed hardware and no fixed machine: nothing is read.
    let info = r.lm.llama_info().await;
    assert_eq!((info["foreign"].as_array().map(Vec::len), info["units"].as_array().map(Vec::len)), (Some(0), Some(0)));
    let root = r._dir.path().join("proc");
    machine(&root, &r.lm.presets_file());
    *r.lm.setup.fixed.lock().unwrap() = Some(Fixed { proc_root: Some(root), ..Default::default() });
    let info = r.lm.llama_info().await;
    let f = &info["foreign"][0];
    assert_eq!((f["pid"].as_u64(), f["ports"][0].as_u64(), f["unit"].as_str(), f["children"].as_u64()), (Some(100), Some(8080), Some("llama-cpp-router.service"), Some(1)));
    assert_eq!(info["foreign"].as_array().unwrap().len(), 1);
    assert_eq!(info["installed"], false);
}

#[tokio::test]
async fn the_view_shows_what_a_setup_would_fetch_when_no_llama_server_is_found() {
    use kagent_core::platform::gpu::NvidiaDriver;
    let mut r = rig(None, 8000).await;
    Arc::get_mut(&mut r.lm).unwrap().router_cfg.search_path = false;
    let facts = Facts { arch: "x86_64".into(), nvidia: Some(NvidiaDriver { version: "580.196.07".into(), cuda: (13, 0) }), nvidia_card: true, vulkan_loader: true, tar: true, ..Default::default() };
    *r.lm.setup.fixed.lock().unwrap() = Some(Fixed { facts: facts.clone(), ..Default::default() });
    let plan = r.lm.llama_info().await["setup"]["plan"].clone();
    assert_eq!((plan["backend"].as_str(), plan["tag"].as_str(), plan["stop"].as_str()), (Some("cuda-12.8"), Some("b13435"), None));
    let names: Vec<&str> = plan["assets"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz", "cudart-llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz"]);
    assert_eq!(plan["diskNeededMb"].as_u64(), Some((3 * (243_208_307u64 + 594_379_621)).div_ceil(1024 * 1024)));
    assert_eq!(plan["diskFreeMb"].as_u64(), Some(500_000));
    // No driver answers for an NVIDIA card: the sentence, nothing to fetch.
    *r.lm.setup.fixed.lock().unwrap() = Some(Fixed { facts: Facts { nvidia: None, ..facts.clone() }, ..Default::default() });
    let plan = r.lm.llama_info().await["setup"]["plan"].clone();
    assert!(plan["stop"].as_str().unwrap().contains("install the NVIDIA driver") && plan["assets"].as_array().unwrap().is_empty());
    // No tar: the choice stands and the sentence says what is missing.
    *r.lm.setup.fixed.lock().unwrap() = Some(Fixed { facts: Facts { tar: false, ..facts }, ..Default::default() });
    assert!(r.lm.llama_info().await["setup"]["plan"]["stop"].as_str().unwrap().contains("`tar` is not installed"));
}
