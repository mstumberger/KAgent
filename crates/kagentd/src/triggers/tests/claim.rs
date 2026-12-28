use super::*;
use crate::triggers::claim::{create, Claim, ReceiptState, Receipts, KEEP_DAYS};

#[test]
fn one_claim_of_an_event_is_ever_made() {
    let rig = Rig::new();
    let receipts = Receipts::new(rig.dir.path().join("r"), key());
    let now = *rig.now.lock().unwrap();
    let Claim::Mine(mut receipt) = receipts.claim("trg_1", &pr('a'), 1, now).unwrap() else { panic!("the first claim") };
    assert_eq!(receipts.claim("trg_1", &pr('a'), 1, now).unwrap(), Claim::Duplicate(None));
    (receipt.state, receipt.run) = (ReceiptState::Started, Some("run_1".into()));
    receipts.save("trg_1", &receipt).unwrap();
    assert_eq!(receipts.claim("trg_1", &pr('a'), 1, now).unwrap(), Claim::Duplicate(Some("run_1".into())));
    assert_eq!(receipts.claim("trg_1", &changed(&pr('a'), "title", "Another".into()), 1, now).unwrap(), Claim::Mismatch);
    assert!(matches!(receipts.claim("trg_1", &pr('b'), 1, now).unwrap(), Claim::Mine(_)), "another commit");
    assert!(matches!(receipts.claim("trg_2", &pr('a'), 1, now).unwrap(), Claim::Mine(_)), "another trigger");
    // A damaged receipt is one that exists.
    let file = rig.dir.path().join("r/trg_1").join(format!("{}.json", receipt.hash()));
    std::fs::write(&file, "{").unwrap();
    assert_eq!(receipts.claim("trg_1", &pr('a'), 1, now).unwrap(), Claim::Duplicate(None));
    // Only the name of a receipt names one.
    assert!(receipts.get("trg_1", &receipt.hash()).is_none() && receipts.get("trg_1", "../../config/triggers").is_none());
}

#[test]
fn receipts_are_kept_ninety_days() {
    let rig = Rig::new();
    let receipts = Receipts::new(rig.dir.path().join("r"), key());
    let now = *rig.now.lock().unwrap();
    receipts.claim("trg_1", &pr('a'), 1, now - Duration::days(KEEP_DAYS + 1)).unwrap();
    receipts.claim("trg_1", &pr('b'), 1, now - Duration::days(KEEP_DAYS - 1)).unwrap();
    assert_eq!((KEEP_DAYS, receipts.trim(now)), (90, 1));
    let left: Vec<String> = receipts.list("trg_1").into_iter().map(|r| r.key).collect();
    assert_eq!(left, [pr('b').key()]);
}

/// A full disk: the file was made and could not be filled.
#[test]
fn a_receipt_that_could_not_be_filled_is_taken_away() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.json");
    let full = || std::io::Error::from(std::io::ErrorKind::StorageFull);
    let e = create(&path, |f| std::io::Write::write_all(f, b"{").and(Err(full()))).unwrap_err();
    assert!(e.kind() == std::io::ErrorKind::StorageFull && !path.exists(), "the event can come again");
    create(&path, |f| std::io::Write::write_all(f, b"{}")).unwrap();
    let e = create(&path, |_| panic!("one that exists is not opened")).unwrap_err();
    assert!(e.kind() == std::io::ErrorKind::AlreadyExists && std::fs::read(&path).unwrap() == b"{}", "and it stands");
}

/// The receipts are trimmed when the daemon starts, and with the first event of a later day.
#[tokio::test]
async fn old_receipts_go_at_the_start_and_with_an_event() {
    let rig = Rig::new();
    let t = rig.boot();
    let id = rig.on(&t, trigger(github()));
    let keys = |t: &Triggers| t.receipts.list(&id).into_iter().map(|r| r.key).collect::<Vec<_>>();
    let old = |c: char| {
        let at = *rig.now.lock().unwrap() - Duration::days(KEEP_DAYS + 1);
        t.receipts.claim(&id, &pr(c), 1, at).unwrap();
    };
    old('a');
    let again = rig.boot();
    assert!(keys(&again).is_empty(), "at the start");
    old('b');
    again.handle(&id, &pr('c'), 0).await;
    assert_eq!(keys(&again), [pr('c').key(), pr('b').key()], "once a day is enough");
    rig.pass(Duration::days(1));
    again.handle(&id, &pr('d'), 0).await;
    assert_eq!(keys(&again), [pr('d').key(), pr('c').key()], "with an event");
}
