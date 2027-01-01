//! Published port ranges, keyboard-interactive logins, Match blocks, includes and kernel versions (security-checks.md section 18.3).
//! The samples are written from the programs' documentation, not recorded.

use super::server_net;
use super::server_script::ROWS;
use super::server_state;
use super::tests_server_rig::rows;

fn containers(text: &str) -> (Vec<String>, String) {
    let report = server_state::services(&rows(&[("docker", 0, text)])).report("web1");
    (report.found.iter().map(|f| f.place.clone()).collect(), report.note.unwrap_or_default())
}

#[test]
fn docker_port_range() {
    // From documentation, not recorded.
    let (found, note) = containers("mq\t0.0.0.0:5671-5672->5671-5672/tcp, :::5671-5672->5671-5672/tcp\nshift\t0.0.0.0:7000-7002->6378-6380/tcp\nweb\t0.0.0.0:8000-8001->80-81/tcp\nbare\t\nquiet\t5671-5672/tcp");
    assert_eq!(found, ["container mq publishes port 5672 on every address", "container shift publishes port 7001 on every address"]);
    assert!(!note.contains("not checked (not every line was understood)"), "{note}");
    for bad in ["no tab here", "db\t0.0.0.0:http->5432/tcp", "db\t0.0.0.0:5432-5431->5432-5431/tcp", "db\t0.0.0.0:1-3->5432/tcp", "db\t0.0.0.0->5432/tcp", "db\tsomething"] {
        let (_, note) = containers(bad);
        assert!(note.contains("not checked (not every line was understood): containers"), "{bad}: {note}");
    }
}

fn sshd(row: &str, text: &str) -> super::checks::Report {
    server_net::sshd(&rows(&[(row, 0, text)])).report("web1")
}

#[test]
fn kbdinteractive_with_pam() {
    let title = "passwords are still accepted through keyboard-interactive";
    for found in ["passwordauthentication no\nusepam yes", "passwordauthentication no\nkbdinteractiveauthentication yes\nusepam yes", "passwordauthentication no\nchallengeresponseauthentication yes\nusepam yes"] {
        let report = sshd("sshd-t", found);
        assert_eq!(report.found.len(), 1, "{found}");
        assert_eq!((report.found[0].title, report.found[0].severity), (title, "medium"));
        assert!(report.found[0].caveat.contains("depends on the PAM setup"));
    }
    for fine in ["passwordauthentication no\nusepam no", "passwordauthentication no", "passwordauthentication no\nusepam yes\nkbdinteractiveauthentication no", "passwordauthentication no\nusepam yes\nchallengeresponseauthentication no"] {
        assert!(sshd("sshd-t", fine).found.is_empty(), "{fine}");
    }
    let files = sshd("sshd-files", "/etc/ssh/sshd_config:PasswordAuthentication no\n/etc/ssh/sshd_config:UsePAM yes");
    assert!(files.found.len() == 1 && files.found[0].caveat.contains("config files") && files.found[0].caveat.contains("depends on the PAM setup"));
    for (id, command) in ROWS.iter().filter(|r| r.0.starts_with("sshd")) {
        for name in ["kbdinteractiveauthentication", "challengeresponseauthentication", "usepam"] {
            assert!(command.to_lowercase().contains(name), "{id}: {name}");
        }
    }
}

#[test]
fn match_blocks_are_named_when_sshd_answers() {
    let files = "/etc/ssh/sshd_config:Match User a\n/etc/ssh/sshd_config.d/x.conf:Match Group b";
    let report = server_net::sshd(&rows(&[("sshd-t", 0, "passwordauthentication no"), ("sshd-files", 0, files)])).report("web1");
    assert!(report.note.unwrap().contains("Match blocks not judged (2)"));
    let report = server_net::sshd(&rows(&[("sshd-t", 0, "passwordauthentication no"), ("sshd-files", 77, "")])).report("web1");
    assert!(report.note.unwrap().contains("Match blocks not judged (their number is not known)"));
    let report = server_net::sshd(&rows(&[("sshd-t", 0, "passwordauthentication no"), ("sshd-files", 0, "")])).report("web1");
    assert!(!report.note.unwrap().contains("Match"));
}

#[test]
fn every_include_but_the_drop_in_folder_is_named() {
    let other = |text: &str| server_net::configured(text).other_include;
    for fine in ["/etc/ssh/sshd_config:Include /etc/ssh/sshd_config.d/*.conf", "/etc/ssh/sshd_config:Include sshd_config.d/*.conf"] {
        assert!(!other(fine), "{fine}");
    }
    for more in [
        "/etc/ssh/sshd_config:Include /etc/ssh/sshd_config.d/*.conf /etc/extra/*.conf",
        "/etc/ssh/sshd_config:Include /etc/ssh/sshd_config.d/local",
        "/etc/ssh/sshd_config:Include /etc/ssh/sshd_config.d/*.conf\n/etc/ssh/sshd_config.d/a.conf:Include /etc/extra.conf",
    ] {
        assert!(other(more), "{more}");
    }
}

#[test]
fn a_newer_kernel_only() {
    let restart = |running: &str, newest: &str| server_state::restart(&format!("running {running}\nnewest {newest}")).is_some();
    assert!(restart("6.8.0-9-generic", "6.8.0-45-generic") && restart("5.14.0-427.el9.x86_64", "5.14.0-427.13.1.el9_4.x86_64"));
    assert!(!restart("6.8.0-45-generic", "6.8.0-9-generic") && !restart("6.10.2-arch1-1", "6.9.1-arch1-1") && !restart("6.8.0-45-generic", "6.8.0-45-lowlatency"));
    // What cannot be compared is not a server that is up to date.
    for told in ["running 6.8.0\nnewest ", "running 6.8.0\nnewest extramodules", "newest 6.8.0"] {
        let report = server_state::updates(&rows(&[("reboot", 0, told)]), 0).report("web1");
        assert!(report.note.unwrap().contains("not checked (the kernel versions were not told): whether a restart waits"), "{told}");
    }
}
