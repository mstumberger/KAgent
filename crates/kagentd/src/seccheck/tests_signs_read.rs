//! The log read of a server and its cursor (security-checks.md section 19.2). Every line is built here; the ssh is the fake of the rig and
//! the real script runs under `sh` over files of a temporary folder.

use kagent_core::testkit::write_program;

use super::server_ssh::{signs_input, Gone, Ssh};
use super::signs_cursor::*;
use super::signs_read::{read, Read, Row, NO_ANSWER};
use super::signs_store::{Record, Report};
use super::test_rig::rig;
use super::tests_server_rig::Fake;

const NOW: u64 = 1_800_000_000;

fn web(inode: u64, size: u64, bytes: &str) -> Row {
    Row::Said(format!("{inode} {size}\n{bytes}").into_bytes())
}

fn login(second: u32, text: &str) -> String {
    format!("2027-01-15T08:00:{second:02}+0000 web1 sshd[7]: {text}\n")
}

/// The second `second` of the lines above.
fn at(second: u32) -> u64 {
    stamp(login(second, "x").as_bytes()).unwrap()
}

#[test]
fn the_first_look_judges_nothing() {
    let (mut cursor, mut notes) = (Cursor::default(), Vec::new());
    assert_eq!((cursor.since(NOW), cursor.from()), (NOW, FAR));
    assert!(cursor.take_web(&web(5, 100, "old line\n"), &mut notes).is_empty());
    assert!(cursor.take_logins(&Row::Said(login(1, "old").into_bytes()), NOW, &mut notes).is_empty());
    assert_eq!((cursor.inode, cursor.offset, cursor.since, cursor.from()), (Some(5), 100, Some(NOW), 101));
    assert_eq!(notes, [STARTED]);
}

#[test]
fn only_whole_lines_are_taken_and_a_cut_one_waits() {
    let (mut cursor, mut notes) = (Cursor { inode: Some(5), offset: 10, ..Default::default() }, Vec::new());
    assert_eq!(cursor.take_web(&web(5, 21, "one\ntwo\nthr"), &mut notes), b"one\ntwo\n");
    assert_eq!((cursor.offset, cursor.from()), (18, 19));
    assert_eq!(cursor.take_web(&web(5, 21, "thr"), &mut notes), b"");
    assert_eq!(cursor.offset, 18);
    assert!(notes.is_empty());
}

#[test]
fn a_rotated_or_shrunk_file_starts_at_its_first_byte() {
    for row in [web(6, 500, "of the new file\n"), web(5, 9, "short\n")] {
        let (mut cursor, mut notes) = (Cursor { inode: Some(5), offset: 100, web_behind: 2, ..Default::default() }, Vec::new());
        assert!(cursor.take_web(&row, &mut notes).is_empty(), "what was read at the old position is not judged");
        assert_eq!((cursor.offset, cursor.from(), cursor.web_behind), (0, 1, 0));
        assert_eq!(notes, [ROTATED]);
    }
}

#[test]
fn behind_three_times_jumps_to_the_end_and_says_how_much_was_skipped() {
    let full = format!("{}\n", "a".repeat(ACCESS_CAP - 1));
    let size = 10 * ACCESS_CAP as u64;
    let mut cursor = Cursor { inode: Some(5), ..Default::default() };
    for pass in 1..=2 {
        let mut notes = Vec::new();
        assert_eq!(cursor.take_web(&web(5, size, &full), &mut notes).len(), ACCESS_CAP);
        assert_eq!((cursor.offset, cursor.web_behind, notes.as_slice()), (pass * ACCESS_CAP as u64, pass as u8, [WEB_BEHIND.to_string()].as_slice()));
    }
    let mut notes = Vec::new();
    cursor.take_web(&web(5, size, &full), &mut notes);
    assert_eq!((cursor.offset, cursor.web_behind), (size, 0));
    assert_eq!(notes, [WEB_BEHIND.to_string(), format!("{} bytes of the web log were skipped", 7 * ACCESS_CAP)]);
    // A full read that reached the end is not behind; one line longer than a read is passed over.
    let mut cursor = Cursor { inode: Some(5), web_behind: 2, ..Default::default() };
    cursor.take_web(&web(5, ACCESS_CAP as u64, &full), &mut Vec::new());
    assert_eq!(cursor.web_behind, 0);
    cursor.offset = 0;
    cursor.take_web(&web(5, size, &"b".repeat(ACCESS_CAP)), &mut Vec::new());
    assert_eq!(cursor.offset, ACCESS_CAP as u64);
}

#[test]
fn the_login_lines_of_the_last_second_are_not_taken_twice() {
    let mut cursor = Cursor { since: Some(at(1)), ..Default::default() };
    let first = [login(2, "a"), login(3, "b"), login(3, "c")].concat() + "2027-01-15T08:00:04+0000 cut";
    let taken = cursor.take_logins(&Row::Said(first.into_bytes()), NOW + 60, &mut Vec::new());
    assert_eq!(String::from_utf8(taken).unwrap(), [login(2, "a"), login(3, "b"), login(3, "c")].concat());
    assert_eq!((cursor.since, cursor.seen), (Some(at(3)), 2));
    let again = [login(3, "b"), login(3, "c"), login(3, "d")].concat();
    let taken = cursor.take_logins(&Row::Said(again.clone().into_bytes()), NOW + 60, &mut Vec::new());
    assert_eq!(String::from_utf8(taken).unwrap(), login(3, "d"));
    assert_eq!((cursor.since, cursor.seen), (Some(at(3)), 3));
    // The colon of a newer journal in the offset is the same time.
    assert_eq!(stamp(b"2027-01-15T08:00:03+00:00 web1"), Some(at(3)));
}

#[test]
fn a_login_log_that_stays_full_is_skipped_and_one_without_rights_is_not_read_later() {
    let full = login(2, &"x".repeat(AUTH_CAP));
    let mut cursor = Cursor { since: Some(at(1)), ..Default::default() };
    for pass in 1..=3 {
        let mut notes = Vec::new();
        cursor.take_logins(&Row::Said(full.clone().into_bytes()), NOW, &mut notes);
        assert_eq!(notes.contains(&LOGINS_SKIPPED.to_string()), pass == 3, "{pass}");
    }
    assert_eq!((cursor.since, cursor.seen), (Some(NOW), 0));
    let mut cursor = Cursor { inode: Some(5), offset: 7, since: Some(at(1)), ..Default::default() };
    let mut notes = Vec::new();
    cursor.take_logins(&Row::NeedsRights, NOW, &mut notes);
    cursor.take_web(&Row::NeedsRights, &mut notes);
    assert_eq!((cursor.since, cursor.inode, cursor.from()), (Some(NOW), None, FAR));
    assert_eq!(notes, [LOGINS_RIGHTS, WEB_RIGHTS]);
}

/// The fake ssh answers with the rows under the run's token.
fn plays(auth: (i32, &str), access: (i32, &str)) -> String {
    let token = "T=$(sed -n '1s/^T=//p' $d/input)";
    let one = |id: &str, (status, text): (i32, &str)| format!("echo \"@$T b {id}\"\ncat <<'KAGENT_ROW'\n{text}KAGENT_ROW\necho\necho \"@$T r {id} 0\"\necho \"@$T e {id} {status}\"\n");
    format!("{token}\n{}{}{}", one("auth", auth), one("access", access), "echo \"@$T b clock\"\necho 1800000000\necho\necho \"@$T e clock 0\"\n")
}

#[tokio::test]
async fn one_connection_sends_the_cursor_and_gives_the_two_rows_back_byte_for_byte() {
    let dir = tempfile::Builder::new().prefix("kagent-s6-").tempdir().unwrap();
    let fake = Fake::new(dir.path(), &plays((0, "a line\n"), (77, "")));
    let cursor = Cursor { inode: Some(5), offset: 40, since: Some(1234), ..Default::default() };
    let got = read(&fake.ssh, "web1", &cursor, NOW).await.unwrap();
    assert_eq!(got, Read { clock: NOW, logins: Row::Said(b"a line\n".to_vec()), web: Row::NeedsRights });
    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    let mut lines = calls[0].input.lines();
    let token = lines.next().unwrap().strip_prefix("T=").unwrap();
    assert_eq!((lines.next(), lines.next()), (Some("S=1234"), Some("O=41")));
    assert_eq!(calls[0].input.as_bytes(), signs_input(token, 1234, 41).unwrap());
    fake.plays("echo nothing");
    assert_eq!(read(&fake.ssh, "web1", &cursor, NOW).await, Err(Gone::Failed(NO_ANSWER)));
    assert!(read(&fake.ssh, "-oProxyCommand=id", &cursor, NOW).await.is_err());
    assert_eq!(read(&Ssh::none(), "web1", &cursor, NOW).await, Err(Gone::NotInstalled));
}

/// The script itself under `sh`, with the real `stat`, `tail` and `head` over a file of a temporary folder: the position counts bytes.
#[test]
fn the_real_script_reads_from_the_position() {
    let dir = tempfile::Builder::new().prefix("kagent-s6-").tempdir().unwrap();
    let (bin, logs) = (dir.path().join("bin"), dir.path().join("nginx"));
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("access.log"), "first\nsecond\n\u{e9}third\n").unwrap();
    write_program(bin.join("journalctl"), "#!/bin/sh\necho \"$@\"\n");
    write_program(bin.join("id"), "#!/bin/sh\ncase $1 in -u) echo 1000;; *) echo \"$KAGENT_GROUPS\";; esac\n");
    let token = "0123456789abcdef0123456789abcdef";
    let script = String::from_utf8(signs_input(token, 77, 7).unwrap()).unwrap().replace("/var/log/nginx", logs.to_str().unwrap());
    let run = |groups: &str| {
        let mut child = std::process::Command::new("/bin/sh")
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("KAGENT_GROUPS", groups)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), script.as_bytes()).unwrap();
        child.wait_with_output().unwrap().stdout
    };
    let out = run("owner adm");
    let text = String::from_utf8_lossy(&out).into_owned();
    assert!(text.contains(&format!("@{token} b auth\n-q --no-pager -o short-iso -t sshd -t sshd-session --since @77\n\n@{token} r auth 0\n\n@{token} e auth 0\n")), "{text}");
    let size = std::fs::metadata(logs.join("access.log")).unwrap().len();
    let inode = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(logs.join("access.log")).unwrap());
    assert!(text.contains(&format!("@{token} b access\n{inode} {size}\nsecond\n\u{e9}third\n\n@{token} r access 0\n\n@{token} e access 0\n")), "{text}");
    assert!(String::from_utf8_lossy(&run("owner")).contains(&format!("@{token} e auth 77\n")), "no journal rights is not an empty log");
}

#[test]
fn a_record_is_kept_per_server_and_goes_with_it() {
    let r = rig();
    let t = r.sec.add_target(super::settings::Kind::Server, "web1", None).unwrap();
    let record = Record { cursor: Cursor { inode: Some(3), offset: 9, ..Default::default() }, failures: 2, last: Some(Report { at: 4, state: "read".into(), ..Default::default() }), ..Default::default() };
    r.sec.store.signs_keep(&t.id, &record).unwrap();
    r.sec.store.signs_keep("t_00000000", &record).unwrap();
    assert_eq!(r.sec.store.signs_record(&t.id).unwrap(), Some(record));
    assert_eq!(r.sec.store.signs_keep_only(&[&t.id]).unwrap(), 1);
    r.sec.remove_target(&t.id).unwrap();
    assert_eq!(r.sec.store.signs_record(&t.id).unwrap(), None);
}
