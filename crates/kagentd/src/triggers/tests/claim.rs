use super::*;
use crate::triggers::claim::{Claim, ReceiptState, Receipts, KEEP_DAYS};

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
