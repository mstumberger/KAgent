//! `server-listen` and `server-ssh`: each rule with a sample it must find and one it must not. The samples are written from the programs'
//! documentation, not recorded.

use super::server_net::{self, configured, effective, exposed, socket, Sshd};
use super::checks::{self, Outcome};
use super::tests_server_rig::{proven, ran, rows, server_play};

// Debian and Ubuntu, from documentation, not recorded.
const SS_UBUNTU: &str = "udp UNCONN 0      0      127.0.0.53%lo:53    0.0.0.0:*    users:((\"systemd-resolve\",pid=501,fd=13))
tcp LISTEN 0      128          0.0.0.0:22          0.0.0.0:*    users:((\"sshd\",pid=812,fd=3))
tcp LISTEN 0      128             [::]:22             [::]:*    users:((\"sshd\",pid=812,fd=4))
tcp LISTEN 0      244          0.0.0.0:5432        0.0.0.0:*    users:((\"postgres\",pid=900,fd=5))
tcp LISTEN 0      511        127.0.0.1:6379        0.0.0.0:*";
// Fedora, from documentation, not recorded.
const SS_FEDORA: &str = "tcp LISTEN 0 4096 *:9200 *:*\ntcp LISTEN 0 4096 10.0.0.5:3306 0.0.0.0:*\ntcp LISTEN 0 128 [fe80::1%eth0]:546 [::]:*";
// Arch, from documentation, not recorded.
const SS_ARCH: &str = "tcp   LISTEN 0      4096   203.0.113.9:27017      0.0.0.0:*\nudp   UNCONN 0      0            [::1]:11211         [::]:*";

fn found(text: &str) -> Vec<(&'static str, String)> {
    exposed(&text.lines().filter_map(socket).collect::<Vec<_>>()).into_iter().map(|h| (h.severity, h.key)).collect()
}

#[test]
fn a_private_port_for_everyone_is_high_and_one_for_this_machine_is_nothing() {
    let of = |list: &[(&'static str, &str)]| list.iter().map(|(s, k)| (*s, k.to_string())).collect::<Vec<_>>();
    assert_eq!(found(SS_UBUNTU), of(&[("info", "tcp/22"), ("high", "tcp/5432")]));
    assert_eq!(found(SS_FEDORA), of(&[("high", "tcp/9200")]));
    // A documentation address is not public for the guard: an address anyone can name is.
    assert_eq!(found(&SS_ARCH.replace("203.0.113.9", "93.184.216.34")), of(&[("high", "tcp/27017")]));
    assert!(found("tcp LISTEN 0 1 127.0.0.1:5432 0.0.0.0:*\ntcp LISTEN 0 1 192.168.1.4:5432 0.0.0.0:*").is_empty());
}

#[test]
fn of_a_program_only_the_first_plain_word_is_kept() {
    let planted = ["hunter", "2"].concat();
    let s = socket(&format!("tcp LISTEN 0 1 0.0.0.0:80 0.0.0.0:* users:((\"python3 app.py --password={planted}\",pid=1,fd=2))")).unwrap();
    assert_eq!(s.program.as_deref(), Some("python3"));
    let s = socket(&format!("tcp LISTEN 0 1 0.0.0.0:80 0.0.0.0:* users:((\"--password={planted}\",pid=1,fd=2))")).unwrap();
    assert_eq!(s.program, None);
    for line in ["", "tcp", "nl LISTEN 0 1 a:1 b:2", "tcp LISTEN 0 1 0.0.0.0:http 0.0.0.0:*", "tcp LISTEN 0 1 evil:22 0.0.0.0:*"] {
        assert_eq!(socket(line), None, "{line}");
    }
}

#[test]
fn lines_that_are_not_understood_are_not_a_clean_server() {
    let good = server_net::listen(&rows(&[("listen", 0, "")])).report("web1");
    assert!(good.unread.is_empty() && good.found.is_empty());
    for answer in [&[("listen", 0, "something else")][..], &[("listen", 78, "")], &[("listen", 1, "")], &[]] {
        let r = server_net::listen(&rows(answer)).report("web1");
        assert!(!r.unread.is_empty() && r.note.unwrap().contains("not checked"), "{answer:?}");
    }
}

fn titles(s: &Sshd) -> Vec<String> {
    let rules = [server_net::root_login, server_net::password_login, server_net::empty_passwords, server_net::x11, server_net::old_protocol, server_net::weak_kex, server_net::weak_ciphers];
    rules.iter().filter_map(|r| r(s)).map(|h| h.key).collect()
}

#[test]
fn each_sshd_rule_has_a_value_it_finds_and_one_it_does_not() {
    let bad = effective("permitrootlogin yes\npasswordauthentication yes\npermitemptypasswords yes\nx11forwarding yes\nprotocol 2,1\nkexalgorithms curve25519-sha256,diffie-hellman-group1-sha1\nciphers aes256-ctr,3des-cbc");
    assert_eq!(titles(&bad), ["permitrootlogin", "passwordauthentication", "permitemptypasswords", "x11forwarding", "protocol", "kexalgorithms", "ciphers"]);
    let good = effective("permitrootlogin prohibit-password\npasswordauthentication no\npermitemptypasswords no\nx11forwarding no\nprotocol 2\nkexalgorithms -diffie-hellman-group1-sha1\nciphers chacha20-poly1305@openssh.com,aes256-ctr");
    assert!(titles(&good).is_empty(), "{:?}", titles(&good));
    assert_eq!(titles(&effective("")), ["passwordauthentication"], "not set is yes");
}

// Ubuntu 22.04 and Fedora include the folder first; from documentation, not recorded.
const CONFIG: &str = "/etc/ssh/sshd_config:Include /etc/ssh/sshd_config.d/*.conf
/etc/ssh/sshd_config:PermitRootLogin yes
/etc/ssh/sshd_config:X11Forwarding=yes # for the desk
/etc/ssh/sshd_config:Match User backup
/etc/ssh/sshd_config:PermitEmptyPasswords yes
/etc/ssh/sshd_config.d/50-cloud-init.conf:PasswordAuthentication no
/etc/ssh/sshd_config.d/60-more.conf:PermitRootLogin no
/etc/ssh/sshd_config.d/60-more.conf:PasswordAuthentication yes";

#[test]
fn the_first_value_wins_across_the_files_and_a_match_block_is_not_judged() {
    let read = configured(CONFIG);
    assert_eq!(titles(&read), ["x11forwarding"]);
    assert!(read.match_skipped && !read.other_include);
    // Arch's file includes the folder too; without the line the folder is not read. From documentation, not recorded.
    let bare = configured("/etc/ssh/sshd_config:PasswordAuthentication yes\n/etc/ssh/sshd_config.d/a.conf:PasswordAuthentication no");
    assert_eq!(titles(&bare), ["passwordauthentication"]);
}

#[test]
fn sshd_t_is_used_when_it_answers_and_the_files_when_it_does_not() {
    let files = ("sshd-files", 0, "/etc/ssh/sshd_config:PasswordAuthentication no");
    let by_command = server_net::sshd(&rows(&[("sshd-t", 0, "passwordauthentication yes"), files])).report("web1");
    assert_eq!(by_command.found.len(), 1);
    let by_files = server_net::sshd(&rows(&[("sshd-t", 77, ""), files])).report("web1");
    assert!(by_files.found.is_empty() && by_files.unread.is_empty() && by_files.note.unwrap().contains("config files"));
    let neither = server_net::sshd(&rows(&[("sshd-t", 77, ""), ("sshd-files", 77, "")])).report("web1");
    assert!(!neither.unread.is_empty() && neither.note.unwrap().contains("not checked (needs root): the ssh settings, run `sudo sshd -T`"));
}

/// Through the fake ssh: findings are kept when their part does not answer, fixed when it answers without them, and the owner gets
/// the command for what needed root.
#[tokio::test]
async fn a_part_that_does_not_answer_fixes_nothing_and_is_listed_as_not_checked() {
    let open = [("listen", 0, "tcp LISTEN 0 1 0.0.0.0:6379 0.0.0.0:*")];
    let (r, f, t) = proven(&open).await;
    let token = r.sec.store.proof(&t).unwrap().token;
    assert_eq!(ran(&r, &t, checks::SERVER_LISTEN).await, Outcome::Ran);
    let findings = || r.sec.store.findings(Some(&t.id), None, r.sec.now()).unwrap();
    assert_eq!((findings().len(), findings()[0].severity.as_str(), findings()[0].state.as_str()), (1, "high", "open"));
    f.plays(&server_play(&token, &[("listen", 1, "")]));
    assert!(matches!(ran(&r, &t, checks::SERVER_LISTEN).await, Outcome::Failed(_)));
    assert_eq!(findings()[0].state, "open");
    let lines = r.sec.not_checked(|_| true).unwrap().join("\n");
    assert!(lines.contains("not checked (the read failed): what listens on the server, run `sudo ss -tlnup`"), "{lines}");
    f.plays(&server_play(&token, &[("listen", 0, "tcp LISTEN 0 1 127.0.0.1:6379 0.0.0.0:*")]));
    assert_eq!(ran(&r, &t, checks::SERVER_LISTEN).await, Outcome::Ran);
    assert_eq!(findings()[0].state, "fixed");
    // An answer that is cut after other rows never reads as clean.
    f.plays(&server_play(&token, &[("sshd-t", 0, "passwordauthentication yes")]));
    assert!(matches!(ran(&r, &t, checks::SERVER_LISTEN).await, Outcome::Failed(_)));
    assert!(r.sec.not_checked(|_| true).unwrap().join("\n").contains("not checked (no answer)"));
}
