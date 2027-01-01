//! Tests of what the security review of the attack signs found (brief S6f); the rig is that of `tests_signs_run.rs`.

use super::signs_run::*;
use super::tests_signs_run::{failed, missing, watch, Watch};
use kagent_core::testkit::write_program;
use super::server_ssh::signs_input;
use super::signs_cursor::*;
use super::signs_read::{rows, Read, Row};

fn rules(w: &Watch) -> Vec<String> {
    w.raised().into_iter().map(|a| a.rule).collect()
}

/// A watched server after its first look.
async fn watched() -> Watch {
    let w = watch().await;
    w.switch(false, &[]);
    w.tick().await;
    w
}

/// F1: an agent of 9 KiB, as nginx writes non-ASCII bytes, does not hide its sender or anyone else.
#[tokio::test]
async fn long_lines_neither_hide_their_sender_nor_others() {
    let agent = "\\x80".repeat(2300);
    let w = watched().await;
    w.web_log(&(missing(&w, "203.0.113.9", 40, "/a", "x") + &missing(&w, "198.51.100.9", 41, "/b", &agent)));
    w.tick().await;
    let titles: Vec<String> = w.raised().into_iter().map(|a| a.title).collect();
    assert!(titles.iter().any(|t| t.contains("203.0.113.9")), "{titles:?}");
    let w = watched().await;
    w.web_log(&missing(&w, "203.0.113.9", 40, "/a", &agent));
    w.tick().await;
    assert_eq!(rules(&w), ["srv-probe-burst"], "the sender of long lines is judged");
    // A long path and a long user name push the status past 8 KiB: it is read all the same.
    let half = "\\x80".repeat(1100);
    let w = watched().await;
    w.web_log(&missing(&w, "203.0.113.9", 30, &format!("/{half}"), "x").replace("- - [", &format!("- {half} [")));
    w.tick().await;
    assert_eq!(rules(&w), ["srv-probe-burst"]);
}

/// F1: lines that cannot be read, long or short, never clear the events that could.
#[tokio::test]
async fn a_foreign_format_beside_the_log_clears_nothing() {
    for junk in [format!("{}\n", "j".repeat(9000)), "{\"json\":1}\n".to_string()] {
        let w = watched().await;
        w.web_log(&(missing(&w, "203.0.113.9", 40, "/a", "x") + &junk.repeat(41)));
        w.tick().await;
        assert_eq!(rules(&w), ["srv-probe-burst"], "{}", &junk[..5]);
        let expected = if junk.len() > 100 { READ } else { NOT_COMBINED };
        assert_eq!(w.state().unwrap(), expected, "lines over 8 KiB do not say what format the log has");
    }
}

/// F15: a key-only server writes no "Failed" line, only that the connection was closed.
#[tokio::test]
async fn closed_connections_of_a_key_only_server_are_failed_logins() {
    let w = watched().await;
    let at = w.now().format("%Y-%m-%dT%H:%M:%S+0000").to_string();
    let lines: String = (0..8).map(|i| format!("{at} web1 sshd[5]: Connection closed by authenticating user u{i} fe80::1%eth0 port 22 [preauth]\n")).collect();
    w.says("auth", &lines);
    w.tick().await;
    assert_eq!(rules(&w), ["srv-login-spray"]);
    assert!(w.raised()[0].title.contains("fe80::/64 "), "{}", w.raised()[0].title);
    // With "Failed" lines beside them, one try is not counted twice.
    let w = watched().await;
    let lines: String = (0..5).map(|i| failed(&w, "203.0.113.9", "root") + &format!("{at} web1 sshd[{i}]: Connection closed by authenticating user root 203.0.113.9 port 22 [preauth]\n")).collect();
    w.says("auth", &(lines + &format!("{at} web1 sshd[9]: Accepted password for root from 203.0.113.9 port 22 ssh2\n")));
    w.tick().await;
    assert_eq!(rules(&w), Vec::<String>::new());
}

/// `n` missing pages of one source, short lines.
fn gone(w: &Watch, source: &str, n: usize) -> String {
    missing(w, source, n, "/g", "x")
}

/// F2: one /64 is one source, whatever addresses it takes inside.
#[tokio::test]
async fn an_ipv6_source_is_its_64() {
    let w = watched().await;
    let lines: String = (1..=300).map(|i| gone(&w, &format!("2001:db8:1:2::{i:x}"), 1)).collect();
    w.web_log(&lines);
    w.tick().await;
    assert_eq!(rules(&w), ["srv-probe-burst"]);
    assert!(w.raised()[0].title.contains("2001:db8:1:2::/64 "), "{}", w.raised()[0].title);
    // One trusted address of a /64 covers the /64.
    let w = watch().await;
    w.switch(false, &["2001:db8:1:2::5"]);
    w.tick().await;
    w.web_log(&gone(&w, "2001:db8:1:2:aaaa::1", 40));
    w.tick().await;
    assert_eq!(rules(&w), Vec::<String>::new());
}

/// F2: whatever the server answers, a pass raises five alerts and one that counts the rest.
#[tokio::test]
async fn a_pass_raises_at_most_five_alerts_and_one_for_the_rest() {
    let w = watched().await;
    let lines: String = (0..100).map(|i| gone(&w, &format!("198.51.{i}.9"), 30)).collect();
    let spray: String = (0..8).map(|i| failed(&w, "203.0.113.200", &format!("u{i}"))).collect();
    w.web_log(&lines);
    w.says("auth", &spray);
    w.tick().await;
    let raised = w.raised();
    assert_eq!(raised.len(), 6, "{}", raised.len());
    assert!(raised.iter().any(|a| a.rule == "srv-login-spray"), "the highest severity is told first");
    let more = raised.iter().find(|a| a.rule == "srv-signs-more").expect("the rest is counted");
    assert_eq!((more.severity, more.proposal.as_str()), (crate::watch::Severity::Review, ""));
    assert!(more.title.contains(" 96 "), "{}", more.title);
}

/// F10: one account failing from many addresses is everyday noise for `root`: review, and each account is told.
#[tokio::test]
async fn spreads_on_two_accounts_are_both_told() {
    let w = watched().await;
    let spread = |w: &Watch, account: &str| (0..8).map(|i| failed(w, &format!("203.0.113.{i}"), account)).collect::<String>();
    w.says("auth", &spread(&w, "root"));
    w.tick().await;
    w.says("auth", &spread(&w, "admin"));
    w.tick().await;
    let raised = w.raised();
    assert_eq!(raised.len(), 2, "{raised:?}");
    assert!(raised.iter().all(|a| a.rule == "srv-login-spray" && a.severity == crate::watch::Severity::Review), "{raised:?}");
    let said = serde_json::to_string(&raised).unwrap();
    assert!(!said.contains("root") && !said.contains("admin"), "{said}");
}

/// Requests of one source as nginx writes them: `(how many, request, status)`.
fn requests(w: &Watch, source: &str, of: &[(usize, &str, u16)]) -> String {
    let at = w.now().format("%d/%b/%Y:%H:%M:%S +0000");
    let lines = of.iter().flat_map(|(n, request, status)| std::iter::repeat_n((request, status), *n));
    lines.map(|(request, status)| format!("{source} - - [{at}] \"{request} HTTP/1.1\" {status} 10 \"-\" \"x\"\n")).collect()
}

/// F3: pages whose address ends in `/` are no folder listings, and a login that worked is no attempt to break in.
#[tokio::test]
async fn a_visitor_and_an_editor_show_no_stages() {
    let w = watched().await;
    let visitor = requests(&w, "203.0.113.9", &[(3, "GET /blog/post/", 200), (10, "GET /assets/site.css", 200), (3, "POST /login", 200)]);
    let editor = requests(&w, "198.51.100.9", &[(20, "GET /wp-admin/", 200), (6, "GET /wp-admin/post.php", 200), (3, "GET /blog/", 200), (3, "POST /wp-login.php", 302), (2, "POST /wp-login.php", 200)]);
    w.web_log(&(visitor + &editor));
    w.tick().await;
    assert_eq!(rules(&w), Vec::<String>::new());
    // Folders that are refused, or asked for with a listing's sort links, with probes and refused logins: the stages of an attacker.
    for listing in [("GET /backup/", 403), ("GET /old/?C=M;O=A", 200)] {
        let w = watched().await;
        w.web_log(&requests(&w, "203.0.113.9", &[(3, listing.0, listing.1), (5, "GET /.env", 404), (3, "POST /login", 401)]));
        w.tick().await;
        assert_eq!(rules(&w), ["srv-multi-stage"], "{listing:?}");
    }
    // Without probing, three other stages are not one.
    let w = watched().await;
    w.web_log(&requests(&w, "203.0.113.9", &[(5, "GET /a", 200), (3, "GET /backup/", 403), (3, "POST /login", 401)]));
    w.tick().await;
    assert_eq!(rules(&w), Vec::<String>::new());
}

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

/// A folder that stands for the server: its web log folder and the programs the script finds first.
struct Server {
    dir: tempfile::TempDir,
}

impl Server {
    fn new(journalctl: &str) -> Self {
        let dir = tempfile::Builder::new().prefix("kagent-s6-").tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        std::fs::create_dir_all(dir.path().join("nginx")).unwrap();
        write_program(dir.path().join("bin/journalctl"), format!("#!/bin/sh\n{journalctl}\n"));
        write_program(dir.path().join("bin/id"), "#!/bin/sh\necho 0\n");
        Self { dir }
    }

    fn log(&self) -> std::path::PathBuf {
        self.dir.path().join("nginx/access.log")
    }

    /// The real script under `sh`, with the real `stat`, `tail` and `head`, and its answer cut into the rows.
    fn read(&self, from: u64) -> Read {
        let logs = self.dir.path().join("nginx");
        let script = String::from_utf8(signs_input(TOKEN, 77, from).unwrap()).unwrap().replace("/var/log/nginx", logs.to_str().unwrap());
        let mut child = std::process::Command::new("/bin/sh")
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", self.dir.path().join("bin").display()))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), script.as_bytes()).unwrap();
        rows(&child.wait_with_output().unwrap().stdout, TOKEN).unwrap()
    }
}

/// F4: OpenSSH 9.8 and newer log logins as `sshd-session`.
#[test]
fn the_logins_of_a_new_openssh_are_read() {
    let auth = super::server_script::SIGNS_ROWS[0].1;
    assert!(auth.contains(" -t sshd -t sshd-session "), "{auth}");
    let line = b"2027-01-15T08:00:00+0000 web1 sshd-session[1]: Failed password for root from 203.0.113.9 port 22 ssh2\n";
    assert!(matches!(super::signs_lines::login(line, &Default::default()), super::signs_lines::Parsed::Event(_)));
}

/// F5: the pipe's status is that of `head`; the reader's own is said by the script.
#[test]
fn a_reader_that_fails_is_a_failed_row() {
    for journalctl in ["echo half; exit 1", "exit 124", "echo half; kill -9 $$"] {
        assert_eq!(Server::new(journalctl).read(1).logins, Row::Failed, "{journalctl}");
    }
    assert_eq!(Server::new("echo one").read(1).logins, Row::Said(b"one\n".to_vec()));
    assert_eq!(Server::new("printf partial").read(1).logins, Row::Said(b"partial".to_vec()));
    // More than the cap ends the reader with a broken pipe: that is a full read, and nothing of the status line is in it.
    let Row::Said(full) = Server::new("head -c 400000 /dev/zero").read(1).logins else { panic!() };
    assert_eq!(full.len(), AUTH_CAP);
    let Row::Said(edge) = Server::new(&format!("head -c {} /dev/zero", AUTH_CAP - 3)).read(1).logins else { panic!() };
    assert_eq!(edge.len(), AUTH_CAP - 3, "a status line cut by the cap is no line of the log");
}

/// F6: a log behind a link is read by its own inode and size, and nothing but a file is opened.
#[test]
fn a_linked_log_is_followed_and_a_pipe_is_not_read() {
    let server = Server::new("true");
    let real = server.dir.path().join("real.log");
    std::fs::write(&real, "old\n").unwrap();
    std::os::unix::fs::symlink(&real, server.log()).unwrap();
    let (mut cursor, mut notes) = (Cursor::default(), Vec::new());
    for (line, taken) in [("", ""), ("one\n", "one\n"), ("two\n", "two\n")] {
        let held = std::fs::read_to_string(&real).unwrap();
        std::fs::write(&real, held + line).unwrap();
        assert_eq!(cursor.take_web(&server.read(cursor.from()).web, &mut notes), taken.as_bytes(), "{notes:?}");
    }
    let server = Server::new("true");
    assert!(std::process::Command::new("mkfifo").arg(server.log()).status().unwrap().success());
    assert_eq!(server.read(1).web, Row::NotAFile);
}

/// A first pass sends a position past the end of any file, which ext4 refuses past 16 TiB: with a `tail` that refuses it on any file
/// system, the size is taken all the same and the next pass reads on from there.
#[test]
fn a_first_look_does_not_need_a_tail_that_takes_any_position() {
    let server = Server::new("true");
    let tried = server.dir.path().join("tried");
    write_program(
        server.dir.path().join("bin/tail"),
        format!("#!/bin/sh\necho \"$2\" >>'{}'\n[ \"${{2#+}}\" -le 17592186044416 ] || exit 1\nPATH=/usr/bin:/bin\nexec tail \"$@\"\n", tried.display()),
    );
    std::fs::write(server.log(), "old\n").unwrap();
    let inode = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(server.log()).unwrap());
    let (mut cursor, mut notes) = (Cursor::default(), Vec::new());
    assert_eq!(cursor.from(), FAR);
    let first = server.read(cursor.from()).web;
    assert_eq!(first, Row::Said(format!("{inode} 4\n").into_bytes()), "the size line and no data");
    assert!(cursor.take_web(&first, &mut notes).is_empty());
    assert_eq!((cursor.inode, cursor.offset), (Some(inode), 4));
    // Nothing new, then a new line, then a file cut in place: only the new line needs a `tail`.
    assert!(cursor.take_web(&server.read(cursor.from()).web, &mut notes).is_empty());
    std::fs::write(server.log(), "old\nnew\n").unwrap();
    assert_eq!(cursor.take_web(&server.read(cursor.from()).web, &mut notes), b"new\n");
    std::fs::write(server.log(), "").unwrap();
    assert!(cursor.take_web(&server.read(cursor.from()).web, &mut notes).is_empty());
    assert_eq!(notes, [STARTED, ROTATED]);
    assert_eq!(std::fs::read_to_string(&tried).unwrap(), "+5\n");
}

/// F12: numbers from a server are no reason to overflow.
#[test]
fn a_size_past_the_bound_is_a_failed_read() {
    let (mut cursor, mut notes) = (Cursor::default(), Vec::new());
    let row = Row::Said(format!("5 {}\nline\n", u64::MAX).into_bytes());
    for _ in 0..2 {
        assert!(cursor.take_web(&row, &mut notes).is_empty());
    }
    assert_eq!(cursor.from(), FAR);
    assert_eq!(notes, [WEB_FAILED, WEB_FAILED]);
}

/// F5: a read that did not fill the cap and did not reach the file's end is not the whole of the new part.
#[test]
fn a_read_that_stops_short_of_the_end_is_said() {
    let (mut cursor, mut notes) = (Cursor { inode: Some(5), ..Default::default() }, Vec::new());
    assert_eq!(cursor.take_web(&Row::Said(b"5 100\nline\n".to_vec()), &mut notes), b"line\n");
    assert_eq!(notes, ["not everything of the web log could be read"]);
}

/// A moment as the journal and nginx write it, `ahead` seconds after our clock.
fn stamped(w: &Watch, ahead: i64) -> (String, String) {
    let at = w.now() + chrono::TimeDelta::seconds(ahead);
    (at.format("%Y-%m-%dT%H:%M:%S+0000").to_string(), at.format("%d/%b/%Y:%H:%M:%S +0000").to_string())
}

/// F7: a line stamped in the future is no reason to forget the present.
#[tokio::test]
async fn a_line_a_day_ahead_is_dropped_and_said_and_hides_nothing() {
    let w = watched().await;
    let (iso, clf) = stamped(&w, 86_400);
    let ahead_login = format!("{iso} web1 sshd[5]: Failed password for root from 203.0.113.66 port 22 ssh2\n");
    let ahead_web = format!("203.0.113.66 - - [{clf}] \"GET /x HTTP/1.1\" 200 1 \"-\" \"x\"\n");
    w.says("auth", &(ahead_login + &(0..4).map(|i| failed(&w, "203.0.113.9", &format!("u{i}"))).collect::<String>()));
    w.web_log(&ahead_web);
    w.tick().await;
    let notes = w.r.sec.store.signs_record(&w.t.id).unwrap().unwrap().last.unwrap().notes;
    assert!(notes.contains(&"2 lines were stamped ahead of the server's clock and were not judged".to_string()), "{notes:?}");
    w.says("auth", &(4..8).map(|i| failed(&w, "203.0.113.9", &format!("u{i}"))).collect::<String>());
    w.web_log(&gone(&w, "198.51.100.9", 30));
    w.tick().await;
    let mut got = rules(&w);
    got.sort();
    assert_eq!(got, ["srv-login-spray", "srv-probe-burst"]);
}

/// F7: the login lines are asked for by the server's time, whatever ours is.
#[tokio::test]
async fn the_first_look_takes_the_servers_time() {
    for skew in [3600_i64, -3600] {
        let w = watch().await;
        *w.skew.lock().unwrap() = skew;
        w.switch(false, &[]);
        w.tick().await;
        let first = w.r.sec.now() + skew;
        w.tick().await;
        let calls = w.fake.calls();
        let asked = calls.last().unwrap().input.lines().nth(1).unwrap().to_string();
        assert_eq!(asked, format!("S={first}"), "skew {skew}");
    }
}

/// F8: a pass that read nothing is a failed pass, and three of them are one alert.
#[tokio::test]
async fn three_passes_that_read_nothing_are_one_alert() {
    let w = watched().await;
    w.status("auth", 77);
    w.status("access", 77);
    for _ in 0..3 {
        w.tick().await;
    }
    let raised = w.raised();
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!((raised[0].rule.as_str(), raised[0].cause.as_str()), (UNREAD_RULE, NEITHER));
    assert_eq!((w.state().unwrap().as_str(), w.r.sec.store.signs_record(&w.t.id).unwrap().unwrap().failures), (NEITHER, 3));
}

/// F8: a log that was read before and is lost three passes in a row is told once, by its name.
#[tokio::test]
async fn a_log_that_was_read_and_is_lost_is_one_alert() {
    let w = watched().await;
    w.status("access", 77);
    for _ in 0..2 {
        w.tick().await;
    }
    assert_eq!(rules(&w), Vec::<String>::new());
    for _ in 0..4 {
        w.tick().await;
    }
    let raised = w.raised();
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!((raised[0].rule.as_str(), raised[0].count), (UNREAD_RULE, 1));
    assert_eq!(raised[0].title, "My server: the web log could not be read 3 times in a row");
}

/// Runs a pass while `meanwhile` happens a moment after it starts.
async fn during(w: &Watch, meanwhile: impl FnOnce()) {
    tokio::join!(w.tick(), async {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        meanwhile();
    });
}

fn off(w: &Watch) {
    w.r.owner_sets(serde_json::json!({"signs": {"servers": []}}));
    w.r.sec.signs_prune();
}

/// F11: switched off while the proof is read, nothing else is sent.
#[tokio::test]
async fn off_during_the_proof_reads_no_log() {
    let w = watch().await;
    w.switch(false, &[]);
    w.r.pass(2 * super::test_rig::DAY);
    std::fs::write(w.file("slowproof"), "").unwrap();
    during(&w, || off(&w)).await;
    assert_eq!(w.reads(), 0);
    assert_eq!(w.state(), None);
}

/// F11: switched off, or the target removed, while the logs are read: ssh is stopped and nothing is kept.
#[tokio::test]
async fn off_or_removed_during_the_read_stops_the_ssh() {
    for remove in [false, true] {
        let w = watch().await;
        w.switch(false, &[]);
        std::fs::write(w.file("slowread"), "").unwrap();
        during(&w, || if remove { w.r.sec.remove_target(&w.t.id).unwrap() } else { off(&w) }).await;
        assert_eq!((w.reads(), w.state()), (1, None), "remove: {remove}");
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        assert!(!w.file("finished").exists(), "the fake ssh was killed (remove: {remove})");
    }
}

/// The settings change while the server answers, by a way that stops no pass: the answer counts for nothing.
#[tokio::test]
async fn an_answer_that_arrives_after_off_is_not_kept() {
    let w = watched().await;
    let before = w.r.sec.store.signs_record(&w.t.id).unwrap();
    w.web_log(&gone(&w, "203.0.113.9", 40));
    std::fs::write(w.file("slowread"), "").unwrap();
    during(&w, || w.r.owner_sets(serde_json::json!({"enabled": false}))).await;
    assert!(w.file("finished").exists(), "the read ran to its end");
    assert_eq!(rules(&w), Vec::<String>::new());
    assert_eq!(w.r.sec.store.signs_record(&w.t.id).unwrap(), before);
}

/// G1: the kind decides, not the proof: a proven website is never connected to.
#[tokio::test]
async fn a_proven_site_is_never_read() {
    let w = watch().await;
    let (site, _) = w.r.site("example.org");
    w.r.sec.store.proof_result(&site, Ok(("file", w.r.sec.now()))).unwrap();
    assert_eq!(w.r.sec.store.proof(&site).unwrap().state(w.r.sec.now()), super::store::ProofState::Proven);
    w.r.owner_sets(serde_json::json!({"signs": {"servers": [{"target": site.id}]}}));
    let (calls, records) = (w.fake.calls().len(), w.r.records.kept.lock().unwrap().len());
    w.tick().await;
    assert_eq!((w.fake.calls().len(), w.r.records.kept.lock().unwrap().len()), (calls, records));
}

/// A first look starts with an empty window: what was counted before the server was switched off is gone.
#[tokio::test]
async fn a_first_look_empties_the_window() {
    let w = watched().await;
    let four = |w: &Watch, from: u8| (from..from + 4).map(|i| failed(w, "203.0.113.9", &format!("u{i}"))).collect::<String>();
    w.says("auth", &four(&w, 0));
    w.tick().await;
    // Off and on between two looks: the loop never saw it off.
    off(&w);
    w.switch(false, &[]);
    w.says("auth", "");
    w.tick().await;
    let (soon, _) = stamped(&w, -500);
    w.says("auth", &(4..8).map(|i| format!("{soon} web1 sshd[5]: Failed password for u{i} from 203.0.113.9 port 22 ssh2\n")).collect::<String>());
    w.tick().await;
    assert_eq!(rules(&w), Vec::<String>::new(), "eight accounts only with the four from before");
}

/// G8: a window over its caps says that this was no clean look.
#[tokio::test]
async fn dropped_events_are_said() {
    let w = watched().await;
    let at = w.now().format("%d/%b/%Y:%H:%M:%S +0000").to_string();
    let lines: String = (0..super::signs_window::SOURCES_MAX + 3).map(|i| format!("10.{}.{}.1 - - [{at}] \"G / HTTP/1.1\" 200 1 \"\" \"\"\n", i / 256, i % 256)).collect();
    w.web_log(&lines);
    w.tick().await;
    let last = w.r.sec.store.signs_record(&w.t.id).unwrap().unwrap().last.unwrap();
    assert_eq!(last.dropped, 3, "{last:?}");
    assert!(last.notes.contains(&"3 events were dropped for the limits: this is not a clean look".to_string()), "{:?}", last.notes);
}
