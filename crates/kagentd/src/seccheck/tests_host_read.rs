//! What is read of this PC and what is kept of an environment (security-checks.md section 19.7 H2 and H3), on a fake `/proc`.

use std::path::Path;

use super::host_env::{signs_of, CERT_VARS, PROXY_VARS};
use super::host_read::{Root, ENVIRON_MAX, PROCS_MAX};
use super::test_host::{environ, Fake, EVERYWHERE, LOOPBACK};

#[test]
fn of_an_environment_only_the_fixed_names_the_certificate_paths_and_a_count_are_kept() {
    let mut vars: Vec<(&str, &str)> = PROXY_VARS.iter().map(|p| (*p, "http://somebody:word@192.0.2.1:8080")).collect();
    vars.extend(CERT_VARS.iter().map(|c| (*c, "/tmp/one.pem")));
    vars.extend([("NODE_EXTRA_CA_CERTS", "/tmp/second.pem"), ("ARTEX_LANG", "en"), ("ARTEX_X", ""), ("XARTEX_Y", "1"), ("HOME", "/home/x"), ("http_proxyx", "a")]);
    let signs = signs_of(environ(&vars), false, &["ARTEX_", "OTHER_"]);
    assert_eq!(signs.proxies, PROXY_VARS);
    assert_eq!(signs.certs.iter().map(|c| c.0).collect::<Vec<_>>(), CERT_VARS);
    assert!(signs.certs.iter().all(|c| c.1 == Path::new("/tmp/one.pem")), "the first one counts");
    assert_eq!(signs.prefixed, [2, 0]);
}

#[test]
fn an_empty_proxy_and_a_value_that_is_no_absolute_path_are_nothing() {
    let long = format!("/{}", "a".repeat(5000));
    let signs = signs_of(environ(&[("HTTPS_PROXY", ""), ("SSL_CERT_FILE", "certs/one.pem"), ("CURL_CA_BUNDLE", "https://a:b@example.org/x"), ("GIT_SSL_CAINFO", &long)]), false, &[]);
    assert!(signs.proxies.is_empty() && signs.certs.is_empty());
}

#[test]
fn an_entry_cut_by_the_cap_is_not_read() {
    let mut bytes = environ(&[("HTTP_PROXY", "x")]);
    bytes.extend_from_slice(b"SSL_CERT_FILE=/tmp/half-of-a-pa");
    let signs = signs_of(bytes.clone(), true, &[]);
    assert_eq!((signs.proxies.len(), signs.certs.len()), (1, 0));
    assert_eq!(signs_of(bytes, false, &[]).certs.len(), 1, "a whole file ends where it ends");
}

#[test]
fn another_users_environment_is_not_read() {
    let fake = Fake::new();
    fake.process(7, "curl", &[("HTTP_PROXY", "x")]);
    let ours = fake.root().processes(&[]);
    assert_eq!((ours.processes.len(), ours.processes[0].env.as_ref().map(|e| e.proxies.len())), (1, Some(1)));
    let other = Root::new(fake.proc(), fake.uid() + 1);
    let seen = other.processes(&[]);
    assert_eq!((seen.processes[0].comm.as_str(), seen.processes[0].env.is_none(), seen.unread), ("curl", true, 0));
    // The listing, the folder's owner and the name: nothing more was opened.
    assert_eq!(other.opened(), 3);
}

#[test]
fn an_environment_that_cannot_be_opened_is_counted() {
    let fake = Fake::new();
    fake.process(7, "curl", &[]);
    std::fs::remove_file(fake.proc().join("7/environ")).unwrap();
    let seen = fake.root().processes(&[]);
    assert_eq!((seen.processes.len(), seen.unread, seen.processes[0].env.is_none()), (1, 1, true));
}

#[test]
fn processes_past_the_cap_are_counted() {
    let fake = Fake::new();
    for pid in 1..=PROCS_MAX as u32 + 1 {
        let folder = fake.proc().join(pid.to_string());
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("comm"), "x\n").unwrap();
    }
    let seen = fake.root().processes(&[]);
    assert_eq!((seen.processes.len(), seen.beyond), (PROCS_MAX, 1));
    assert_eq!(seen.processes.last().map(|p| p.pid), Some(PROCS_MAX as u32));
}

#[test]
fn of_an_environment_at_most_128_kib_are_read() {
    let fake = Fake::new();
    let filler = "f".repeat(ENVIRON_MAX);
    // The proxy stands before the filler, the certificate variable past the cap.
    fake.process(7, "curl", &[("HTTP_PROXY", "x"), ("FILLER", &filler), ("SSL_CERT_FILE", "/tmp/one.pem")]);
    assert!(std::fs::metadata(fake.proc().join("7/environ")).unwrap().len() > ENVIRON_MAX as u64);
    let seen = fake.root().processes(&[]);
    let env = seen.processes[0].env.as_ref().unwrap();
    assert_eq!((env.proxies.len(), env.certs.len()), (1, 0));
}

#[test]
fn only_listeners_on_loopback_count() {
    let fake = Fake::new();
    fake.listeners(&[(LOOPBACK, 8787), (EVERYWHERE, 8788), ("0A00A8C0", 9000)]);
    let row = "   0: 00000000000000000000000001000000:2254 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 9 1 0000000000000000 100 0 0 10 0\n";
    std::fs::write(fake.proc().join("net/tcp6"), format!("header\n{row}")).unwrap();
    assert_eq!(fake.root().loopback_ports().into_iter().collect::<Vec<_>>(), [8787, 8788]);
}

#[test]
fn the_folder_of_a_program_is_where_its_exe_points() {
    let fake = Fake::new();
    fake.process(7, "curl", &[]);
    assert_eq!(fake.root().program_folder(7), None);
    fake.exe(7, Path::new("/opt/tool/bin"));
    assert_eq!(fake.root().program_folder(7).as_deref(), Some(Path::new("/opt/tool")));
}
