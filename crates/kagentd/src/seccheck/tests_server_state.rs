//! `server-updates` and `server-services`: each rule with a sample it must find and one it must not. The samples are written from the
//! programs' documentation, not recorded.

use super::checks::{self, Outcome};
use super::server_state::{self, apt_security, dnf_security, failed_units, no_firewall, old_lists, published, restart, waiting};
use super::tests_server_rig::{proven, ran, rows};

// Ubuntu and Debian, from documentation, not recorded.
const APT: &str = "Inst libssl3 [3.0.2-0ubuntu1.10] (3.0.2-0ubuntu1.12 Ubuntu:22.04/jammy-security [amd64])
Inst curl [7.88.1-10] (7.88.1-10+deb12u5 Debian-Security:12/stable-security [amd64])
Inst vim [2:8.2] (2:8.3 Ubuntu:22.04/jammy-updates [amd64])";
// Fedora, dnf 4 and dnf 5, from documentation, not recorded.
const DNF4: &str = "FEDORA-2026-1a2b Important/Sec. openssl-1:3.0.9-2.fc40.x86_64\nFEDORA-2026-3c4d Moderate/Sec.  vim-data-2:9.1-1.fc40.noarch";
const DNF5: &str = "Name            Type     Severity Package                        Issued\nFEDORA-2026-1a2b security Important openssl-1:3.2.1-2.fc41.x86_64 2026-11-02";

#[test]
fn only_updates_of_a_security_source_are_counted() {
    assert_eq!((apt_security(APT), dnf_security(DNF4), dnf_security(DNF5)), (2, 2, 1));
    assert_eq!(apt_security("Inst vim [2:8.2] (2:8.3 Ubuntu:22.04/jammy-updates [amd64])"), 0);
    assert_eq!(dnf_security("Name Type Severity Package Issued"), 0);
    assert!(waiting(2).is_some() && waiting(0).is_none());
}

#[test]
fn a_restart_and_old_lists() {
    assert!(restart("required\nrunning 6.8.0-40-generic\nnewest 6.8.0-40-generic").is_some());
    // Arch, from documentation, not recorded.
    let arch = restart("running 6.9.1-arch1-1\nnewest 6.10.2-arch1-1").unwrap();
    assert_eq!(arch.place, "kernel 6.9.1-arch1-1 runs, 6.10.2-arch1-1 is installed");
    for fine in ["running 6.8.0\nnewest 6.8.0", "running 6.8.0\nnewest ", "running 6.8.0\nnewest extramodules"] {
        assert_eq!(restart(fine), None, "{fine}");
    }
    let now = 1_800_000_000;
    assert!(old_lists(&format!("{}\n{}", now - 90 * 86_400, now - 20 * 86_400), now).unwrap().place.contains("20 days"));
    assert_eq!(old_lists(&format!("{}\n{}", now - 90 * 86_400, now - 86_400), now), None);
}

#[test]
fn a_failed_unit_is_named_by_its_first_word_only() {
    // From documentation, not recorded.
    let text = "nginx.service loaded failed failed A web server --password=planted\nbackup@db.timer loaded failed failed x\nnot-a-unit loaded\n";
    assert_eq!(failed_units(text), ["nginx.service", "backup@db.timer"]);
}

#[test]
fn a_firewall_is_seen_by_its_service_or_its_rules() {
    let off = "inactive\ninactive\ninactive";
    assert!(no_firewall(off, None, None).is_some());
    assert!(no_firewall("active\ninactive\ninactive", Some("Status: inactive"), Some("0")).is_some());
    for (units, ufw, nft) in [("active\ninactive\ninactive", None, None), ("inactive\nactive\ninactive", None, None), ("inactive\ninactive\nactive", None, None), (off, Some("Status: active"), None), (off, None, Some("2"))] {
        assert_eq!(no_firewall(units, ufw, nft), None, "{units} {ufw:?} {nft:?}");
    }
}

#[test]
fn a_private_port_a_container_publishes_to_everyone_is_high() {
    // From documentation, not recorded.
    let text = "db\t0.0.0.0:5432->5432/tcp, :::5432->5432/tcp\ncache\t[::]:16379->6379/tcp\nweb\t0.0.0.0:80->80/tcp\nlocal\t127.0.0.1:3306->3306/tcp\nquiet\t9200/tcp";
    let found: Vec<(&str, String)> = published(text).0.into_iter().map(|h| (h.severity, h.key)).collect();
    assert_eq!(found, [("high", "db/5432".to_string()), ("high", "cache/16379".to_string())]);
}

#[test]
fn what_cannot_be_read_is_said_with_its_command() {
    let answer = [("units", 0, ""), ("firewall-units", 0, "inactive\nactive\ninactive"), ("ufw", 77, ""), ("nft", 77, ""), ("docker", 77, "")];
    let report = server_state::services(&rows(&answer)).report("web1");
    let note = report.note.unwrap();
    for command in ["sudo ufw status", "sudo nft list ruleset", "sudo docker ps"] {
        assert!(note.contains("not checked (") && note.contains(command), "{note}");
    }
    for part in ["(needs root): the ufw rules", "(needs root): the nftables rules", "(docker is not running): containers"] {
        assert!(note.contains(part), "{note}");
    }
    assert!(report.found.is_empty() && report.unread.len() == 3);
    let pacman = server_state::updates(&rows(&[("apt", 78, ""), ("dnf", 78, ""), ("pacman", 0, ""), ("reboot", 0, "running 1\nnewest 1"), ("lists", 0, "")]), 0).report("web1");
    assert!(pacman.outcome == Outcome::Ran && pacman.note.unwrap().contains("pacman has no list"));
}

#[tokio::test]
async fn updates_and_services_run_over_the_fake_ssh() {
    let (r, _f, t) = proven(&[("apt", 0, APT), ("units", 0, "nginx.service loaded failed failed web"), ("firewall-units", 0, "inactive\ninactive\ninactive"), ("ufw", 78, ""), ("nft", 78, "")]).await;
    assert_eq!(ran(&r, &t, checks::SERVER_UPDATES).await, Outcome::Ran);
    assert_eq!(ran(&r, &t, checks::SERVER_SERVICES).await, Outcome::Ran);
    let mut titles: Vec<String> = r.sec.store.findings(Some(&t.id), None, r.sec.now()).unwrap().into_iter().map(|f| f.title).collect();
    titles.sort();
    assert_eq!(titles, ["A service has failed", "No firewall is seen to be active", "Security updates are waiting"]);
}
