//! The limits the spec names that had no test of their own (mail-watch.md sections 3 and 6): the longest line, the waits between two
//! tries, how long a receipt is kept.

use std::time::Duration;

use tokio::io::AsyncWriteExt;

use super::{at, bench};
use crate::mailwatch::claim::KEEP_DAYS;
use crate::mailwatch::run::wait_after;
use crate::mailwatch::imap::{Client, MAX_ANSWERS, MAX_ANSWER_BYTES};
use crate::mailwatch::wire::{Wire, MAX_LINE};

#[tokio::test]
async fn a_line_over_eight_kib_ends_the_connection_and_a_line_of_that_length_is_read() {
    for (length, fits) in [(MAX_LINE - 1, true), (MAX_LINE + 1, false), (4 * MAX_LINE, false)] {
        let (ours, mut theirs) = tokio::io::duplex(256 * 1024);
        let mut sent = vec![b'a'; length];
        sent.extend_from_slice(b"\r\n* OK next\r\n");
        theirs.write_all(&sent).await.unwrap();
        let mut wire = Wire::new(ours);
        let line = wire.line().await;
        assert_eq!(line.as_ref().map(Vec::len).ok(), fits.then_some(length), "{length}");
        // The caller closes the connection at the error: what follows an overlong line is never read as the next line.
        assert_eq!(fits, wire.line().await.is_ok_and(|next| next == b"* OK next"), "{length}");
    }
}

#[test]
fn the_waits_between_two_tries_grow_to_half_an_hour_and_stay_there() {
    let minutes: Vec<u64> = (1..=8).map(|failures| wait_after(failures).as_secs() / 60).collect();
    assert_eq!(minutes, [1, 2, 5, 15, 30, 30, 30, 30]);
    assert_eq!(wait_after(0), Duration::from_secs(60));
}

#[test]
fn a_receipt_goes_after_ninety_days_and_not_before() {
    let b = bench();
    let (watch, claimed) = ("mw_0000abcd", at(1, 12));
    b.shelf.receipts.claim(watch, 7, 10, b"headers", claimed).unwrap();
    assert_eq!(b.shelf.receipts.trim(claimed + chrono::Duration::days(KEEP_DAYS) - chrono::Duration::hours(1)), 0);
    assert_eq!(b.shelf.receipts.list(watch).len(), 1);
    assert_eq!((KEEP_DAYS, b.shelf.receipts.trim(claimed + chrono::Duration::days(KEEP_DAYS) + chrono::Duration::hours(1))), (90, 1));
    assert!(b.shelf.receipts.list(watch).is_empty());
}

/// A server that answers one command with lines without end is stopped at a count, long before the 60 s of an answer.
#[tokio::test]
async fn a_command_that_is_answered_without_end_is_an_error_at_a_count_of_answers() {
    let (ours, mut theirs) = tokio::io::duplex(1024 * 1024);
    theirs.write_all(b"* OK hello\r\n").await.unwrap();
    let mut client = Client::greet(Wire::new(ours)).await.unwrap();
    let flood = tokio::spawn(async move {
        for n in 0..MAX_ANSWERS + 50 {
            if theirs.write_all(format!("* {n} EXISTS\r\n").as_bytes()).await.is_err() {
                break;
            }
        }
        theirs
    });
    let why = tokio::time::timeout(Duration::from_secs(20), client.noop()).await.expect("it ends by the count, not by the wait").unwrap_err();
    assert!(format!("{why:?}").contains("too much"), "{why:?}");
    drop(flood);
}

/// One answer with block after block, each as large as was asked for: it is stopped by its bytes while it is read, not after
/// the server has sent as many blocks as a line of 8 KiB can announce.
#[tokio::test]
async fn one_answer_with_block_after_block_is_stopped_by_its_bytes() {
    const BLOCK: usize = 64 * 1024;
    let (ours, mut theirs) = tokio::io::duplex(256 * 1024);
    theirs.write_all(b"* OK hello\r\n").await.unwrap();
    let mut client = Client::greet(Wire::new(ours)).await.unwrap();
    let sent = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = sent.clone();
    let flood = tokio::spawn(async move {
        let _ = theirs.write_all(b"* 1 FETCH (UID 7 ").await;
        let block = vec![b'x'; BLOCK];
        // Far more than the limit, were it all read: 2000 blocks are 125 MiB.
        for _ in 0..2000 {
            if theirs.write_all(format!("a {{{BLOCK}}}\r\n").as_bytes()).await.is_err() || theirs.write_all(&block).await.is_err() {
                break;
            }
            count.fetch_add(BLOCK, std::sync::atomic::Ordering::SeqCst);
        }
        theirs
    });
    let why = tokio::time::timeout(Duration::from_secs(30), client.header(7, BLOCK)).await.expect("it ends by the bytes").unwrap_err();
    assert!(format!("{why:?}").contains("more than was asked for"), "{why:?}");
    let sent = sent.load(std::sync::atomic::Ordering::SeqCst);
    assert!(sent <= MAX_ANSWER_BYTES + 8 * BLOCK, "{sent} bytes were taken before it stopped");
    drop(flood);
}
