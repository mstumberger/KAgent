//! The media ledger (media.md section 8.3): windows of the local day and month, reservations, and the one thing that matters: two calls at
//! once cannot both pass a limit that fits one.

use std::sync::Arc;

use super::media_spend::{SpendMeta, Which};
use super::store::Counters;
use super::tests::at;

fn meta() -> SpendMeta {
    SpendMeta { kind: "create_image".into(), provider: "p".into(), model: "m".into(), source: "chat".into(), session: "s".into() }
}

#[test]
fn a_hold_counts_as_spent_until_it_is_settled_or_released() {
    let c = Counters::memory().unwrap();
    let t = at(2026, 12, 3, 10, 0);
    let a = c.spend_reserve(t, "USD", 800_000, Some(2_000_000), Some(20_000_000), None, &meta()).unwrap();
    assert_eq!(c.spend_totals(t, "USD").0.micro, 800_000);
    assert_eq!(c.spend_totals(t, "USD").0.estimated, 800_000, "a hold is an estimate");
    c.spend_settle(a, 770_000, false);
    let (day, month) = c.spend_totals(t, "USD");
    assert_eq!((day.micro, day.estimated, month.micro), (770_000, 0, 770_000), "what was charged, not marked estimated");
    let b = c.spend_reserve(t, "USD", 500_000, Some(2_000_000), None, None, &meta()).unwrap();
    c.spend_release(b);
    assert_eq!(c.spend_totals(t, "USD").0.micro, 770_000, "a released hold is gone");
    let d = c.spend_reserve(t, "USD", 100_000, None, None, None, &meta()).unwrap();
    c.spend_settle(d, 100_000, true);
    assert_eq!(c.spend_totals(t, "USD").0.estimated, 100_000, "a settled estimate stays marked");
    assert_eq!(c.spend_totals(t, "EUR").0.micro, 0, "each currency has its own total");
    assert_eq!(c.spend_currencies(t), vec!["USD".to_string()]);
}

#[test]
fn a_limit_is_passed_by_the_call_that_would_pass_it_and_the_day_is_checked_first() {
    let c = Counters::memory().unwrap();
    let t = at(2026, 12, 3, 10, 0);
    c.spend_reserve(t, "USD", 1_900_000, Some(2_000_000), Some(3_000_000), None, &meta()).unwrap();
    let over = c.spend_reserve(t, "USD", 200_000, Some(2_000_000), Some(3_000_000), None, &meta()).unwrap_err();
    assert_eq!((over.which, over.limit, over.spent), (Which::Day, 2_000_000, 1_900_000));
    c.spend_reserve(t, "USD", 100_000, Some(2_000_000), Some(3_000_000), None, &meta()).expect("exactly the limit fits");
    // Tomorrow the day is empty but the month is not: 2.0 spent of 3.0.
    let next = at(2026, 12, 4, 0, 0);
    let over = c.spend_reserve(next, "USD", 1_500_000, Some(2_000_000), Some(3_000_000), None, &meta()).unwrap_err();
    assert_eq!((over.which, over.limit, over.spent), (Which::Month, 3_000_000, 2_000_000));
    c.spend_reserve(next, "USD", 1_000_000, Some(2_000_000), Some(3_000_000), None, &meta()).unwrap();
}

#[test]
fn the_day_rolls_over_at_local_midnight_and_the_month_at_the_end_of_the_month() {
    let c = Counters::memory().unwrap();
    let before = at(2026, 11, 30, 23, 59);
    c.spend_reserve(before, "USD", 2_000_000, Some(2_000_000), Some(5_000_000), None, &meta()).unwrap();
    assert!(c.spend_reserve(before, "USD", 1, Some(2_000_000), None, None, &meta()).is_err(), "the day is full at 23:59");
    let after = at(2026, 12, 1, 0, 0);
    assert_eq!(c.spend_totals(after, "USD").0.micro, 0, "a new day starts empty");
    assert_eq!(c.spend_totals(after, "USD").1.micro, 0, "and a new month too");
    c.spend_reserve(after, "USD", 2_000_000, Some(2_000_000), Some(5_000_000), None, &meta()).expect("room again after midnight");
    assert_eq!(c.spend_totals(before, "USD").1.micro, 2_000_000, "November keeps its own spend");
    // A month that is not full of days: the 31st of January and the 1st of February.
    let jan = at(2027, 1, 31, 23, 59);
    c.spend_reserve(jan, "EUR", 5_000_000, None, Some(5_000_000), None, &meta()).unwrap();
    assert!(c.spend_reserve(jan, "EUR", 1, None, Some(5_000_000), None, &meta()).is_err());
    c.spend_reserve(at(2027, 2, 1, 0, 0), "EUR", 5_000_000, None, Some(5_000_000), None, &meta()).expect("February starts empty");
}

#[test]
fn two_calls_at_once_cannot_both_pass_a_limit_that_fits_one() {
    for _ in 0..20 {
        let c = Arc::new(Counters::memory().unwrap());
        let t = at(2026, 12, 3, 10, 0);
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let c = c.clone();
                std::thread::spawn(move || c.spend_reserve(t, "USD", 600_000, Some(1_000_000), Some(1_000_000), None, &meta()).is_ok())
            })
            .collect();
        let passed = threads.into_iter().map(|h| h.join().unwrap()).filter(|ok| *ok).count();
        assert_eq!(passed, 1, "room for one 0.60 in 1.00");
        assert_eq!(c.spend_totals(t, "USD").0.micro, 600_000);
    }
}

#[test]
fn a_hold_left_by_a_crash_is_an_estimated_spend_at_the_next_start_and_unpriced_calls_are_counted() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("usage.sqlite");
    let t = at(2026, 12, 3, 10, 0);
    {
        let c = Counters::open(&file).unwrap();
        c.spend_reserve(t, "USD", 300_000, Some(1_000_000), None, None, &meta()).unwrap();
        c.spend_unpriced(t, &meta());
    }
    let c = Counters::open(&file).unwrap();
    let (day, _) = c.spend_totals(t, "USD");
    assert_eq!((day.micro, day.estimated), (300_000, 300_000), "it may have been sent, so it counts");
    assert!(c.spend_reserve(t, "USD", 800_000, Some(1_000_000), None, None, &meta()).is_err());
    assert_eq!(c.spend_unpriced_counts(t), (1, 1));
    assert_eq!(c.spend_currencies(t), vec!["USD".to_string()], "the unpriced row has no currency");
}

#[test]
fn rows_older_than_thirteen_months_are_pruned_with_the_counters() {
    let c = Counters::memory().unwrap();
    c.spend_unpriced(at(2025, 9, 1, 10, 0), &meta());
    c.spend_unpriced(at(2026, 12, 1, 10, 0), &meta());
    c.prune(at(2026, 12, 3, 10, 0));
    assert_eq!(c.spend_unpriced_counts(at(2025, 9, 1, 10, 0)).1, 0);
    assert_eq!(c.spend_unpriced_counts(at(2026, 12, 1, 10, 0)).1, 1);
}
