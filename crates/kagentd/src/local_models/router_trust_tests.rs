use super::*;
use std::os::unix::fs::PermissionsExt;

fn me() -> u32 {
    kagent_core::sandbox::grants::uid()
}

fn bin_in(dir: &Path) -> PathBuf {
    let b = dir.join("llama-server");
    kagent_core::testkit::write_program(&b, "#!/bin/sh\nexit 0\n");
    b
}

#[test]
fn the_binary_is_resolved_to_its_real_path_and_refused_when_others_can_change_it() {
    let d = tempfile::tempdir().unwrap();
    let good = d.path().join("good");
    std::fs::create_dir(&good).unwrap();
    std::fs::set_permissions(&good, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    let b = bin_in(&good);
    let real = std::fs::canonicalize(&b).unwrap();
    // On PATH, through a link: the real absolute path is the one run.
    let links = d.path().join("links");
    std::fs::create_dir(&links).unwrap();
    std::os::unix::fs::symlink(&b, links.join("llama-server")).unwrap();
    let path = std::env::join_paths([links.clone()]).unwrap();
    assert_eq!(find_binary(None, true, Some(path), me()), Binary::Found(real.clone()));
    // A relative entry of PATH is never searched.
    let rel = std::env::join_paths([PathBuf::from("relative/bin"), PathBuf::from(".")]).unwrap();
    assert_eq!(find_binary(None, true, Some(rel), me()), Binary::Missing);
    assert_eq!(find_binary(None, false, Some(std::env::join_paths([links]).unwrap()), me()), Binary::Missing);
    // A folder others can write: refused with the path and the reason.
    std::fs::set_permissions(&good, std::fs::Permissions::from_mode(0o777)).unwrap(); // not a program
    let Binary::Refused { path, why } = find_binary(Some(&b), false, None, me()) else { panic!("a world-writable folder is refused") };
    assert_eq!(path, b);
    assert!(why.contains("is not used") && why.contains("can be written by others") && why.contains("folder"), "{why}");
    std::fs::set_permissions(&good, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    // The file itself group-writable: refused (its exec bit plays no part in the check).
    let loose = good.join("loose");
    std::fs::write(&loose, b"x").unwrap();
    std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o664)).unwrap();
    let Binary::Refused { why, .. } = find_binary(Some(&loose), false, None, me()) else { panic!("a group-writable file is refused") };
    assert!(why.contains("can be written by others") && !why.contains("folder"), "{why}");
    // Owned by someone who is neither the owner nor root.
    let Binary::Refused { why, .. } = find_binary(Some(&b), false, None, me().wrapping_add(1)) else { panic!("another user's file is refused") };
    assert!(why.contains("belongs to another user"), "{why}");
    assert_eq!(find_binary(Some(&b), false, None, me()), Binary::Found(real));
}

#[test]
fn the_listening_socket_is_found_by_port_and_traced_to_the_child_or_its_descendants() {
    let tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4242 1\n   1: 0100007F:1F91 0100007F:9C40 01 00000000:00000000 00:00000000 00000000  1000        0 5151 1\n   2: 00000000:1F92 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 6161 1\n";
    assert_eq!(listen_inode(tcp, 8080), Some(4242));
    assert_eq!(listen_inode(tcp, 8081), None, "not listening");
    assert_eq!(listen_inode(tcp, 8082), None, "not on loopback");
    // A process table: 100 (the child) -> 101 (its child, holding the socket); 200 is someone else.
    let proc_root = tempfile::tempdir().unwrap();
    for (pid, ppid, socket) in [(100u32, 1u32, None), (101, 100, Some(4242u64)), (200, 1, Some(9999))] {
        let d = proc_root.path().join(pid.to_string());
        std::fs::create_dir_all(d.join("fd")).unwrap();
        std::fs::write(d.join("stat"), format!("{pid} (llama server) S {ppid} {pid} {pid} 0 -1\n")).unwrap();
        std::os::unix::fs::symlink("/dev/null", d.join("fd/0")).unwrap();
        if let Some(i) = socket {
            std::os::unix::fs::symlink(format!("socket:[{i}]"), d.join("fd/3")).unwrap();
        }
    }
    assert!(holds_socket(proc_root.path(), 100, 4242), "a descendant holds it");
    assert!(holds_socket(proc_root.path(), 101, 4242));
    assert!(!holds_socket(proc_root.path(), 100, 9999), "another program's socket");
    assert!(!holds_socket(proc_root.path(), 200, 4242));
}

#[test]
fn a_socket_this_process_listens_on_is_proven_and_another_pid_proves_nothing() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    assert!(port_is_childs(std::process::id(), port), "this test holds the socket");
    assert!(!port_is_childs(1, port), "pid 1 is never the child");
    drop(l);
    assert!(!port_is_childs(std::process::id(), port), "nothing listens any more");
}

#[test]
fn only_kagents_own_router_is_recognised_as_a_leftover() {
    let presets = Path::new("/data/kagent/models/presets.ini");
    let cmd = |args: &[&str]| args.join("\0").into_bytes();
    assert!(is_our_router(&cmd(&["/usr/bin/llama-server", "--models-preset", "/data/kagent/models/presets.ini", "--port", "1"]), presets));
    assert!(is_our_router(&cmd(&["llama-server", "--models-preset=/data/kagent/models/presets.ini"]), presets));
    assert!(!is_our_router(&cmd(&["/usr/bin/llama-server", "--models-preset", "/home/me/my.ini"]), presets), "the owner's own router");
    assert!(!is_our_router(&cmd(&["/usr/bin/llama-server", "-m", "x.gguf"]), presets));
    assert!(!is_our_router(&cmd(&["/bin/sh", "/usr/bin/llama-server", "--models-preset", "/data/kagent/models/presets.ini"]), presets), "argv[0] is not llama-server");
    assert!(!is_our_router(&cmd(&["/usr/bin/not-llama-server-x", "--models-preset", "/data/kagent/models/presets.ini"]), presets));
    assert!(!is_our_router(b"", presets));
}
