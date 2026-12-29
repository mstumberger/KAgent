//! Adding an entry (allow-list.md sections 2 and 4): every class refused when added, the pattern limits, the narrowest
//! entry of a command. Programs of this machine's /usr/bin are used read-only (stat only); nothing runs.

use super::program::resolve_in;
use super::*;

fn lit(v: &str) -> Pattern {
    Pattern::Literal { value: v.into() }
}

fn input(program: &str, args: Vec<Pattern>) -> EntryInput {
    EntryInput { program: program.into(), args, rest: None, note: String::new() }
}

fn refused(program: &str, args: Vec<Pattern>) -> String {
    match check_entry(&input(program, args.clone())) {
        Err(why) => why,
        Ok(e) => panic!("must be refused: {program} {args:?} -> {e:?}"),
    }
}

#[test]
fn a_plain_entry_is_stored_with_its_resolved_program() {
    let e = check_entry(&input("ls", vec![lit("-la")])).unwrap();
    assert!(e.program.starts_with('/') && e.program.ends_with("/ls"), "{}", e.program);
    assert_eq!(e.program, std::fs::canonicalize("/usr/bin/ls").unwrap().to_string_lossy(), "resolved, symlinks followed");
    assert_eq!(e.args, vec![lit("-la")]);
    assert!(entry_words(&e).starts_with("ls (") && entry_words(&e).ends_with(") -la"), "{}", entry_words(&e));
}

#[test]
fn class_a_root_and_other_users_are_refused() {
    for p in ["sudo", "sudoedit", "doas", "pkexec", "su", "run0", "runuser", "setpriv", "chroot", "nsenter", "unshare", "systemd-run", "kagent-priv", "/usr/bin/sudo", "/usr/local/libexec/kagent-priv"] {
        let why = refused(p, vec![lit("ls")]);
        assert!(why.contains("class A"), "{p}: {why}");
    }
    // Any setuid or setgid file, whatever its name.
    for p in ["/usr/bin/passwd", "/usr/bin/chsh", "/usr/bin/newgrp", "/usr/bin/mount"] {
        use std::os::unix::fs::MetadataExt;
        if std::fs::metadata(p).is_ok_and(|m| m.mode() & 0o6000 != 0) {
            assert!(refused(p, vec![]).contains("setuid"), "{p}");
        }
    }
}

#[test]
fn classes_b_c_d_shells_interpreters_starters_and_builders_are_refused() {
    let cases = [
        ("bash", "class B"), ("sh", "class B"), ("zsh", "class B"), ("fish", "class B"), ("busybox", "class B"),
        ("python3", "class C"), ("python3.12", "class C"), ("perl", "class C"), ("node", "class C"), ("ruby", "class C"),
        ("awk", "class C"), ("gawk", "class C"), ("vim", "class C"), ("sqlite3", "class C"), ("php8.1", "class C"),
        ("env", "class D"), ("xargs", "class D"), ("nice", "class D"), ("timeout", "class D"), ("watch", "class D"), ("ssh", "class D"), ("xdg-open", "class D"),
        ("make", "class D2"), ("cargo", "class D2"), ("npm", "class D2"), ("pip3", "class D2"), ("pytest", "class D2"),
    ];
    for (p, class) in cases {
        let why = refused(p, vec![]);
        assert!(why.contains(class), "{p}: {why}");
    }
    // By the file it resolves to as well: `python3` is a link to `python3.x`.
    if let Ok(real) = std::fs::canonicalize("/usr/bin/python3") {
        assert!(refused(&real.to_string_lossy(), vec![]).contains("class C"));
    }
}

/// Class I (network-guard.md S-28): capture and firewall programs, by name and by any ending, from N10 on.
#[test]
fn class_i_capture_and_firewall_programs_are_refused() {
    for p in ["tcpdump", "tshark", "dumpcap", "tcpflow", "ngrep", "nft", "iptables", "iptables-save", "ip6tables", "ip6tables-nft", "ebtables", "arptables", "ufw", "firewall-cmd", "/usr/bin/tcpdump"] {
        let why = refused(p, vec![lit("-i"), lit("any")]);
        assert!(why.contains("class I"), "{p}: {why}");
    }
}

/// Class L (kubernetes.md section 8): cluster programs, by name, by any ending of kubectl, and by the file a link ends at.
#[test]
fn class_l_cluster_programs_are_refused() {
    for p in ["kubectl", "kubectl-neat", "oc", "helm", "k9s", "k3s", "minikube", "rke2", "microk8s.kubectl", "microk8s.helm3", "/usr/local/bin/kubectl"] {
        let why = refused(p, vec![lit("get"), lit("pods")]);
        assert!(why.contains("class L"), "{p}: {why}");
    }
    assert!(super::refuse::file_refusal(std::path::Path::new("/opt/elsewhere/k3s")).unwrap().contains("class L"));
}

#[test]
fn a_firewall_program_by_another_name_is_refused_too() {
    // The multi-call programs behind iptables, ip6tables and their links, and firewalld's offline tool.
    for p in ["xtables-nft-multi", "xtables-legacy-multi", "xtables-multi", "firewall-offline-cmd"] {
        let why = super::refuse::program_refusal(p).unwrap_or_else(|| panic!("{p} must be refused"));
        assert!(why.contains("class I"), "{p}: {why}");
    }
    // A link is judged by the file it ends at as well: any name that resolves to the multi-call program is refused by that file's name,
    // without the file having to be found in the fixed path.
    for real in ["/opt/elsewhere/xtables-nft-multi", "/opt/elsewhere/iptables-legacy", "/opt/elsewhere/firewall-offline-cmd"] {
        let why = super::refuse::file_refusal(std::path::Path::new(real)).unwrap_or_else(|| panic!("{real} must be refused"));
        assert!(why.contains("class I"), "{real}: {why}");
    }
    assert_eq!(super::refuse::file_refusal(std::path::Path::new("/opt/elsewhere/ls-like-tool")), None);
}

#[test]
fn class_e_options_that_run_code_are_refused_in_every_form() {
    let cases: &[(&str, &[&str])] = &[
        ("git", &["-c", "--exec-path=/tmp/x", "--upload-pack", "--config-env"]),
        ("find", &["-exec", "-execdir", "-delete", "-fprint"]),
        ("sed", &["-i", "-ni", "-i.bak", "--in-place", "--in-place=.b", "-f"]),
        ("tar", &["--to-command=x", "-I", "--use-compress-program"]),
        ("rsync", &["-e", "-avze", "--rsh=x"]),
    ];
    for (p, opts) in cases {
        if super::resolve_program(p).is_err() {
            continue;
        }
        for o in *opts {
            let why = refused(p, vec![lit(o)]);
            assert!(why.contains("class E"), "{p} {o}: {why}");
            let why = refused(p, vec![Pattern::OneOf { values: vec!["--version".into(), o.to_string()] }]);
            assert!(why.contains("class E"), "{p} one of {o}: {why}");
        }
    }
    assert!(check_entry(&input("sed", vec![lit("-n"), lit("1p")])).is_ok(), "sed without them is fine");
}

#[test]
fn class_f_destructive_commands_are_refused() {
    for (p, args) in [
        ("rm", vec![Pattern::Name {}]),
        ("shred", vec![]),
        ("kill", vec![Pattern::Integer { min: 1, max: 99999 }]),
        ("shutdown", vec![]),
        ("git", vec![lit("reset"), lit("--hard")]),
        ("git", vec![Pattern::OneOf { values: vec!["status".into(), "clean".into()] }]),
        ("truncate", vec![]),
    ] {
        if super::resolve_program(p).is_err() {
            continue;
        }
        let why = refused(p, args);
        assert!(why.contains("class F"), "{p}: {why}");
    }
    // The same file under another name (`/usr/bin/rm` may be `gnurm` or a multi-call binary's `rm`).
    for p in ["/usr/bin/rm", "/usr/bin/kill", "/usr/bin/bash"] {
        if let Ok(real) = std::fs::canonicalize(p) {
            let why = refused(&real.to_string_lossy(), vec![]);
            assert!(why.contains("class"), "{}: {why}", real.display());
        }
    }
}

#[test]
fn class_g_kagents_own_files_credentials_and_api_are_refused() {
    let (config, data) = crate::agent::hooks::protect::dirs();
    for path in [config.join("token"), config.join("settings.json"), config.join("allow-list.json"), data.join("audit.jsonl"), config.join("gateway/gateway-key.secret"), config.join("gateway-key.json")] {
        let why = refused("cat", vec![lit(&path.to_string_lossy())]);
        assert!(why.contains("class G"), "{}: {why}", path.display());
    }
    let home = std::env::var("HOME").unwrap();
    let why = refused("cat", vec![lit(&format!("{home}/.ssh/id_ed25519"))]);
    assert!(why.contains("class G"), "{why}");
    let why = refused("cat", vec![lit("/etc/shadow")]);
    assert!(why.contains("class G"), "{why}");
    if super::resolve_program("curl").is_ok() {
        let why = refused("curl", vec![lit("http://127.0.0.1:7878/api/state")]);
        assert!(why.contains("class G"), "{why}");
        let why = refused("curl", vec![lit("https://127.0.0.1:7443/api/state")]);
        assert!(why.contains("class G"), "the Gateway's port: {why}");
    }
    // A folder of a path pattern there.
    if config.is_dir() {
        let why = refused("cat", vec![Pattern::Path { under: config.to_string_lossy().to_string() }]);
        assert!(why.contains("class G"), "{why}");
    }
}

#[test]
fn class_h_values_that_are_not_plain_words_are_refused() {
    for v in ["a;b", "a|b", "$(id)", "`id`", "a>b", "*", "x?", "[a]", "{a,b}", "~/x", "a#b", "a\\b", "a b", "'a'", "\"a\"", "a\u{202e}b", "", "a\nb"] {
        let why = refused("ls", vec![lit(v)]);
        assert!(!why.is_empty(), "{v:?}");
    }
}

#[test]
fn a_program_that_could_be_replaced_by_someone_else_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let planted = dir.path().join("ls");
    crate::testkit::write_program(&planted, "#!/bin/sh\necho planted\n");
    let why = refused(&planted.to_string_lossy(), vec![]);
    assert!(why.contains("not owned by root"), "{why}");
    // A folder that comes first in a search path and holds a planted `ls`: refused, never skipped for /usr/bin.
    let first = dir.path().to_string_lossy().to_string();
    assert!(resolve_in("ls", &[first.as_str(), "/usr/bin"]).unwrap_err().contains("not owned by root"));
    // The real lookup reads only the fixed path, never $PATH.
    let real = super::resolve_program("ls").unwrap();
    assert!(FIXED_PATH.iter().any(|d| std::fs::canonicalize(d).is_ok_and(|_| true)) && real.starts_with("/usr"), "{}", real.display());
    for bad in ["./ls", "bin/ls", "-ls", ".ls", "no-such-program-kagent"] {
        assert!(check_entry(&input(bad, vec![])).is_err(), "{bad}");
    }
}

#[test]
fn the_limits_of_patterns() {
    let dir = tempfile::tempdir().unwrap();
    let under = dir.path().to_string_lossy().to_string();
    assert!(refused("ls", vec![Pattern::Path { under: "/".into() }]).contains("whole disk"));
    assert!(check_entry(&input("ls", vec![Pattern::Path { under: "relative".into() }])).is_err());
    assert!(check_entry(&input("ls", vec![Pattern::Path { under: format!("{under}/missing") }])).is_err());
    // A folder given through a link is stored resolved.
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(dir.path(), &link).unwrap();
    let e = check_entry(&input("ls", vec![Pattern::Path { under: link.to_string_lossy().to_string() }])).unwrap();
    assert_eq!(e.args, vec![Pattern::Path { under: std::fs::canonicalize(dir.path()).unwrap().to_string_lossy().to_string() }]);
    assert!(check_entry(&input("ls", vec![Pattern::Integer { min: 5, max: 4 }])).is_err());
    assert!(check_entry(&input("ls", vec![Pattern::OneOf { values: vec![] }])).is_err());
    assert!(check_entry(&input("ls", vec![Pattern::OneOf { values: (0..17).map(|i| format!("v{i}")).collect() }])).is_err());
    assert!(check_entry(&input("ls", (0..17).map(|_| lit("-l")).collect())).is_err());
    for max in [0, 33] {
        let i = EntryInput { rest: Some(Rest { pattern: Pattern::Name {}, max }), ..input("ls", vec![]) };
        assert!(check_entry(&i).is_err(), "{max}");
    }
    // Unknown fields and kinds fail loudly.
    assert!(serde_json::from_str::<Pattern>(r#"{"kind":"regex","value":".*"}"#).is_err());
    assert!(serde_json::from_str::<Pattern>(r#"{"kind":"literal","value":"x","extra":1}"#).is_err());
}

#[test]
fn the_narrowest_entry_of_a_command() {
    let e = literal_entry("ls -la /tmp").unwrap();
    assert_eq!(e.args, vec![lit("-la"), lit("/tmp")]);
    assert!(e.rest.is_none(), "nothing after the words");
    let e = literal_entry("uptime").unwrap();
    assert!(e.args.is_empty() && e.rest.is_none());
    for bad in ["ls | sh", "ls > f", "ls; id", "sudo ls", "bash -c ls", "rm -rf x", "ls $(id)", "python3 -c 1", "A=1 ls"] {
        assert!(literal_entry(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_stored_entry_is_checked_again_on_load() {
    let dir = tempfile::tempdir().unwrap();
    let e = check_entry(&input("ls", vec![Pattern::Path { under: dir.path().to_string_lossy().to_string() }])).unwrap();
    assert!(recheck(&e).is_ok());
    let mut hand = e.clone();
    hand.program = "/usr/bin/bash".into();
    assert!(recheck(&hand).is_err(), "a shell written into the file by hand");
    let mut moved = e.clone();
    moved.args = vec![Pattern::Path { under: dir.path().join("gone").to_string_lossy().to_string() }];
    assert!(recheck(&moved).is_err(), "a folder that is gone");
}

/// #309: an install (class J) and a search of the whole disk (class K) are never allow-listable, and the card offers no Always.
#[test]
fn classes_j_and_k_installs_and_whole_disk_searches_are_refused() {
    for (p, args) in [
        ("apt-get", vec![lit("install"), lit("-y"), lit("carla")]),
        ("apt", vec![lit("install"), Pattern::Name {}]),
        ("dnf", vec![lit("install"), lit("carla")]),
        ("pacman", vec![lit("-S"), lit("carla")]),
        ("flatpak", vec![lit("install"), lit("flathub"), lit("org.kde.carla")]),
        ("snap", vec![lit("install"), lit("carla")]),
    ] {
        if super::resolve_program(p).is_err() {
            continue;
        }
        let why = refused(p, args);
        assert!(why.contains("class J") && why.contains("installs software"), "{p}: {why}");
    }
    let why = refused("find", vec![lit("/"), lit("-name"), lit("carla")]);
    assert!(why.contains("class K"), "{why}");
    assert!(literal_entry("find / -name carla").is_err());
    assert!(literal_entry("find /usr -name carla").is_ok(), "a named folder may be listed");
}
