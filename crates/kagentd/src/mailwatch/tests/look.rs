use super::rig::{commands, connected, deliver, friend, mail, proven, rig, Shared};
use super::{all_text, at, bench, bench_with, signed, watch, Bench, FakeReader, FRIEND, SERVER};
use crate::mailwatch::claim::ReceiptState;
use crate::mailwatch::look::{look, AGAIN, DAY, LARGE, MANY, OLD, PAUSE};
use crate::mailwatch::{Watch, WatchPolicy};
use crate::tasks::store::policy::{Decision, Word};

const ID: &str = "mw_0000abcd";

/// One look over a new connection, as after a restart.
async fn once(rig: &Shared, bench: &Bench, watch: &Watch) -> Result<(), crate::mailwatch::imap::Error> {
    let mut client = connected(rig).await;
    let mailbox = client.examine("INBOX").await.unwrap();
    look(&mut client, watch, mailbox, &bench.shelf).await
}

fn decisions(bench: &Bench) -> Vec<(Word, String, Option<u32>)> {
    bench.shelf.log.list(ID).into_iter().map(|d: Decision| (d.decision, d.reason, d.count)).collect()
}

fn asked(bench: &Bench) -> Vec<(String, String)> {
    bench.reader.asked.lock().unwrap().clone()
}

/// A mailbox that was looked at once, so the next look reads what came since.
async fn started(bench: &Bench) -> Shared {
    let rig = rig();
    once(&rig, bench, &watch()).await.unwrap();
    rig
}

#[tokio::test]
async fn the_first_look_reads_nothing_and_the_next_reads_what_came_since() {
    let b = bench();
    let rig = rig();
    deliver(&rig, friend);
    once(&rig, &b, &watch()).await.unwrap();
    assert!(asked(&b).is_empty() && decisions(&b).is_empty());
    let uid = deliver(&rig, friend);
    once(&rig, &b, &watch()).await.unwrap();
    assert_eq!(asked(&b), vec![(FRIEND.to_string(), format!("mail:{ID}:7:{uid}"))]);
    let receipt = &b.shelf.receipts.list(ID)[0];
    assert_eq!((receipt.state, receipt.session.as_deref(), receipt.uid), (ReceiptState::Read, Some("sess_1"), uid));
    // Nothing came since: nothing is read again, though the server names its last message again.
    once(&rig, &b, &watch()).await.unwrap();
    assert_eq!(asked(&b).len(), 1);
}

#[tokio::test]
async fn the_body_is_fetched_only_for_a_claimed_message_and_the_reader_gets_all_of_it() {
    let b = bench();
    let rig = started(&b).await;
    // A stranger's message: its headers are read, nothing more of it.
    deliver(&rig, |uid| mail(uid, proven("stranger@example.net")));
    once(&rig, &b, &watch()).await.unwrap();
    assert!(!commands(&rig).iter().any(|c| c.contains("BODY.PEEK[]")) && b.reader.given.lock().unwrap().is_empty());
    deliver(&rig, friend);
    once(&rig, &b, &watch()).await.unwrap();
    let given = b.reader.given.lock().unwrap().clone();
    assert_eq!(given.len(), 1);
    let whole = String::from_utf8_lossy(&given[0]).to_string();
    assert!(whole.contains("From: Billing <billing@example.org>") && whole.ends_with("Please pay invoice 12 by Friday.\r\n"), "{whole}");
    // The whole message is asked for without marking it read.
    assert_eq!(commands(&rig).iter().filter(|c| c.contains("BODY.PEEK[]")).count(), 1);
    assert!(!commands(&rig).iter().any(|c| c.contains("BODY[") || c.contains("STORE")));
}

#[tokio::test]
async fn only_the_commands_that_change_nothing_are_sent() {
    let b = bench();
    let rig = started(&b).await;
    deliver(&rig, friend);
    deliver(&rig, |uid| mail(uid, proven("mallory@evil.example")));
    let mut client = connected(&rig).await;
    let mailbox = client.examine("INBOX").await.unwrap();
    look(&mut client, &watch(), mailbox, &b.shelf).await.unwrap();
    assert!(client.idle(std::time::Duration::from_secs(5)).await.unwrap());
    client.noop().await.unwrap();
    assert!(client.can_idle().await.unwrap());
    let all = commands(&rig);
    for command in &all {
        let known = ["EXAMINE \"INBOX\"", "UID SEARCH UID ", "UID FETCH ", "IDLE", "DONE", "NOOP", "CAPABILITY"].iter().any(|k| command.starts_with(k));
        assert!(known, "a command outside the closed list: {command}");
        assert!(!command.contains("BODY") || command.contains("BODY.PEEK["), "a fetch that marks the message as read: {command}");
        for never in ["STORE", "SELECT", "APPEND", "EXPUNGE", "COPY", "MOVE", "DELETE", "CREATE", "RENAME"] {
            assert!(!command.contains(never), "{command}");
        }
    }
    assert!(all.iter().any(|c| c.contains("BODY.PEEK[HEADER]<0.65537>")));
}

#[tokio::test]
async fn a_stranger_and_a_message_with_a_second_sender_are_not_read() {
    let b = bench();
    let rig = started(&b).await;
    deliver(&rig, |uid| mail(uid, proven("mallory@evil.example")));
    deliver(&rig, |uid| mail(uid, format!("From: {FRIEND}\r\nFrom: mallory@evil.example\r\n\r\n").into_bytes()));
    deliver(&rig, |uid| mail(uid, proven("mallory@evil.example")));
    once(&rig, &b, &watch()).await.unwrap();
    assert!(asked(&b).is_empty() && b.shelf.receipts.list(ID).is_empty());
    assert_eq!(decisions(&b), vec![(Word::InvalidMessage, "not exactly one From address".into(), None), (Word::Filtered, "not an allowed sender".into(), Some(2))]);
    // No decision, state or receipt holds a word of a message that was refused.
    let kept = all_text(b.dir.path());
    assert!(!kept.contains("mallory") && !kept.contains("SECRET SUBJECT") && !kept.contains("evil.example"), "{kept}");
}

#[tokio::test]
async fn a_forged_header_under_the_real_one_does_not_prove() {
    let b = bench();
    let rig = started(&b).await;
    deliver(&rig, |uid| mail(uid, format!("Authentication-Results: {SERVER}; dmarc=fail header.from=example.org\r\nAuthentication-Results: {SERVER}; dmarc=pass header.from=example.org\r\nFrom: {FRIEND}\r\n\r\n").into_bytes()));
    once(&rig, &b, &watch()).await.unwrap();
    assert!(asked(&b).is_empty());
    assert_eq!(decisions(&b), vec![(Word::Filtered, "sender not proven".into(), None)]);
}

#[tokio::test]
async fn a_large_or_an_old_message_is_not_fetched() {
    let b = bench();
    let rig = started(&b).await;
    let large = deliver(&rig, |uid| crate::mailwatch::tests::rig::Mail { size: 2 * 1024 * 1024, ..friend(uid) });
    let old = deliver(&rig, |uid| crate::mailwatch::tests::rig::Mail { arrived: "30-Dec-2026 11:59:00 +0100".into(), ..friend(uid) });
    // Exactly 48 hours old by the server's clock, whatever the sender wrote as the date: still read.
    let edge = deliver(&rig, |uid| crate::mailwatch::tests::rig::Mail { arrived: "30-Dec-2026 12:00:00 +0100".into(), ..friend(uid) });
    *b.clock.lock().unwrap() = chrono::DateTime::parse_from_rfc3339("2027-01-01T12:00:00+01:00").unwrap().with_timezone(&chrono::Local);
    once(&rig, &b, &watch()).await.unwrap();
    assert_eq!(decisions(&b), vec![(Word::TooLarge, LARGE.into(), None), (Word::TooOld, OLD.into(), None)]);
    assert_eq!(asked(&b).len(), 1);
    let all = commands(&rig);
    for uid in [large, old] {
        assert!(!all.iter().any(|c| c.starts_with(&format!("UID FETCH {uid} ")) && c.contains("BODY")), "headers of {uid} were fetched");
    }
    assert!(all.iter().any(|c| c.starts_with(&format!("UID FETCH {edge} (UID BODY.PEEK"))));
}

#[tokio::test]
async fn a_message_is_never_read_twice() {
    let b = bench();
    let rig = started(&b).await;
    let uid = deliver(&rig, friend);
    once(&rig, &b, &watch()).await.unwrap();
    // What was seen is lost, as after a crash before it was stored: the look comes again.
    let mut seen = b.shelf.states.get(ID).unwrap();
    seen.next = uid;
    b.shelf.states.save(ID, &seen).unwrap();
    once(&rig, &b, &watch()).await.unwrap();
    assert_eq!(asked(&b).len(), 1);
    assert_eq!(decisions(&b), vec![(Word::Duplicate, AGAIN.into(), None)]);
    // The same number with other headers is not the message that was claimed.
    rig.lock().unwrap().mails.last_mut().unwrap().headers = proven(FRIEND).into_iter().chain(*b"X: y\r\n").collect();
    b.shelf.states.save(ID, &seen).unwrap();
    once(&rig, &b, &watch()).await.unwrap();
    assert_eq!(asked(&b).len(), 1);
    assert_eq!(decisions(&b).last().unwrap().0, Word::PayloadMismatch);
    // A receipt that was changed by another program still counts as a claim.
    let file = std::fs::read_dir(b.dir.path().join("mail-watch/receipts").join(ID)).unwrap().next().unwrap().unwrap().path();
    std::fs::write(&file, std::fs::read_to_string(&file).unwrap().replace("\"read\"", "\"claimed\"")).unwrap();
    b.shelf.states.save(ID, &seen).unwrap();
    once(&rig, &b, &watch()).await.unwrap();
    assert_eq!(asked(&b).len(), 1);
}

#[tokio::test]
async fn a_reading_that_failed_is_kept_as_failed_and_not_tried_again() {
    let b = bench_with(FakeReader { fails: true, ..FakeReader::default() });
    let rig = started(&b).await;
    let uid = deliver(&rig, friend);
    once(&rig, &b, &watch()).await.unwrap();
    let receipt = &b.shelf.receipts.list(ID)[0];
    assert_eq!((receipt.state, receipt.reason.as_deref()), (ReceiptState::Failed, Some("the model gave no answer")));
    assert_eq!(decisions(&b), vec![(Word::Failed, "the model gave no answer".into(), None)]);
    once(&rig, &b, &watch()).await.unwrap();
    assert_eq!(asked(&b).len(), 1);
    assert_eq!(b.shelf.states.get(ID).unwrap().next, uid + 1);
}

#[tokio::test]
async fn a_mailbox_the_server_reset_starts_from_a_new_baseline() {
    let b = bench();
    let rig = started(&b).await;
    {
        let mut r = rig.lock().unwrap();
        (r.uidvalidity, r.uidnext) = (8, 3);
    }
    deliver(&rig, friend);
    once(&rig, &b, &watch()).await.unwrap();
    assert!(asked(&b).is_empty());
    let seen = b.shelf.states.get(ID).unwrap();
    assert_eq!((seen.uidvalidity, seen.next), (8, 4));
    // Another account under the same watch starts anew as well.
    let mut other = watch();
    other.account.user = "other@example.com".into();
    deliver(&rig, friend);
    once(&rig, &b, &signed(other)).await.unwrap();
    assert!(asked(&b).is_empty());
}

#[tokio::test]
async fn more_than_twenty_new_messages_are_not_all_read() {
    let b = bench();
    let rig = started(&b).await;
    let mut last = 0;
    for _ in 0..23 {
        last = deliver(&rig, friend);
    }
    let w = signed(Watch { policy: WatchPolicy { cooldown_sec: 0, max_per_day: 200 }, ..watch() });
    once(&rig, &b, &w).await.unwrap();
    assert_eq!(asked(&b).len(), 20);
    assert_eq!(decisions(&b), vec![(Word::TooMany, MANY.into(), None)]);
    assert_eq!(b.shelf.states.get(ID).unwrap().next, last + 1);
    once(&rig, &b, &w).await.unwrap();
    assert_eq!(asked(&b).len(), 20);
}

#[tokio::test]
async fn the_pause_and_the_days_limit_hold() {
    let b = bench();
    let rig = started(&b).await;
    let w = signed(Watch { policy: WatchPolicy { cooldown_sec: 3600, max_per_day: 2 }, ..watch() });
    deliver(&rig, friend);
    deliver(&rig, friend);
    once(&rig, &b, &w).await.unwrap();
    assert_eq!(asked(&b).len(), 1);
    assert_eq!(decisions(&b), vec![(Word::Cooldown, PAUSE.into(), None)]);
    *b.clock.lock().unwrap() = at(1, 14);
    deliver(&rig, friend);
    once(&rig, &b, &w).await.unwrap();
    assert_eq!(asked(&b).len(), 2);
    *b.clock.lock().unwrap() = at(1, 16);
    deliver(&rig, friend);
    once(&rig, &b, &w).await.unwrap();
    assert_eq!(asked(&b).len(), 2);
    assert_eq!(decisions(&b).last().unwrap(), &(Word::DailyLimit, DAY.into(), None));
    // The next day has its own count.
    *b.clock.lock().unwrap() = at(2, 9);
    deliver(&rig, friend);
    once(&rig, &b, &w).await.unwrap();
    assert_eq!(asked(&b).len(), 3);
}

#[tokio::test]
async fn the_server_may_not_send_more_than_was_asked_for() {
    let b = bench();
    let rig = started(&b).await;
    rig.lock().unwrap().oversend = true;
    deliver(&rig, |uid| mail(uid, vec![b'a'; 70_000]));
    assert!(once(&rig, &b, &watch()).await.is_err());
    assert!(asked(&b).is_empty());
    // A header block that is honestly too long is a decision, not a failure.
    rig.lock().unwrap().oversend = false;
    once(&rig, &b, &watch()).await.unwrap();
    assert_eq!(decisions(&b), vec![(Word::InvalidMessage, "the headers cannot be read".into(), None)]);
}

/// After a long time off: more new messages than one line of a search answer holds (about 1100). The look does not fail on it
/// for ever: it is one flood, passed over to the newest.
#[tokio::test]
async fn far_more_new_messages_than_one_answer_line_holds_do_not_stop_the_watch() {
    let b = bench();
    // Numbers of seven digits, as an old mailbox has: 1500 of them are 12 KB in one line, over the 8 KiB a line may have.
    let rig = started(&b).await;
    rig.lock().unwrap().uidnext = 1_000_000;
    let w = signed(Watch { policy: WatchPolicy { cooldown_sec: 0, max_per_day: 200 }, ..watch() });
    let mut seen = b.shelf.states.get(ID).unwrap();
    seen.next = 1_000_000;
    b.shelf.states.save(ID, &seen).unwrap();
    let mut last = 0;
    for _ in 0..1500 {
        last = deliver(&rig, friend);
    }
    once(&rig, &b, &w).await.unwrap();
    assert_eq!(b.shelf.states.get(ID).unwrap().next, last + 1);
    let searches: Vec<String> = commands(&rig).into_iter().filter(|c| c.starts_with("UID SEARCH UID 1")).collect();
    assert!(!searches.is_empty() && searches.iter().all(|c| !c.ends_with(":*")), "asked in ranges: {searches:?}");
    assert_eq!(decisions(&b).iter().filter(|d| d.0 == Word::TooMany).count(), 1);
}

/// Numbers of messages that were moved away lie between what was seen and the newest: the ranges that hold nothing are behind the
/// watch after the look, and the message after them is read.
#[tokio::test]
async fn a_long_run_of_numbers_without_a_message_is_passed() {
    let b = bench();
    let rig = started(&b).await;
    rig.lock().unwrap().uidnext += 20_000;
    let last = deliver(&rig, friend);
    let w = signed(Watch { policy: WatchPolicy { cooldown_sec: 0, max_per_day: 200 }, ..watch() });
    once(&rig, &b, &w).await.unwrap();
    assert_eq!((asked(&b).len(), b.shelf.states.get(ID).unwrap().next), (1, last + 1));
}
