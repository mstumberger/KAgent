use super::*;

#[test]
fn the_listening_socket_is_found_by_port_and_traced_to_the_child_or_its_descendants() {
    let tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4242 1\n   1: 0100007F:1F91 0100007F:9C40 01 00000000:00000000 00:00000000 00000000  1000        0 5151 1\n   2: 00000000:1F92 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 6161 1\n";
    assert_eq!(listen_inode(tcp, 8080), Some(4242));
    assert_eq!(listen_inode(tcp, 8081), None, "not listening");
    assert_eq!(listen_inode(tcp, 8082), None, "not on loopback");
    // A big-endian machine prints the same address the other way round.
    assert_eq!((loopback_hex(false), loopback_hex(true)), ("0100007F", "7F000001"));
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
    assert!(is_our_router(&cmd(&["llama-server", "--models-preset", "/data/kagent//models/presets.ini"]), presets), "a doubled slash");
    // The data folder reached through a link: the same file.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("models")).unwrap();
    std::fs::write(dir.path().join("models/presets.ini"), "version = 1\n").unwrap();
    std::os::unix::fs::symlink(dir.path().join("models"), dir.path().join("link")).unwrap();
    let through = dir.path().join("link/presets.ini").display().to_string();
    assert!(is_our_router(&cmd(&["llama-server", "--models-preset", &through]), &dir.path().join("models/presets.ini")), "through a link");
    assert!(!is_our_router(&cmd(&["llama-server", "--models-preset", &dir.path().join("models/other.ini").display().to_string()]), &dir.path().join("models/presets.ini")));
}
