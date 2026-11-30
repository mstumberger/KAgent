use super::*;
use crate::markets::measure::tests::{pts, rule};
use crate::markets::rules::Condition;

/// Cycles of 12 days at 100, a crash to 80, a rebound day `r`, then 30 days at 100.
pub fn cycles(rebounds: &[f64]) -> Vec<f64> {
    let mut out = Vec::new();
    for r in rebounds {
        out.extend([100.0; 12]);
        out.extend([80.0, *r]);
        out.extend([100.0; 30]);
    }
    out
}

fn dd() -> Rule {
    rule(Condition::Drawdown, 20.0, 10)
}

#[test]
fn a_known_history_gives_known_counts_and_distributions() {
    let b = run(&pts(&cycles(&[88.0, 88.0, 84.0, 72.0, 80.0, 96.0])), 0, &dd());
    assert_eq!(b.fires.len(), 6, "{:?}", b.fires.iter().map(|f| day_str(f.day)).collect::<Vec<_>>());
    let h1 = &b.horizons[0];
    assert_eq!((h1.days, h1.n, h1.missing, h1.higher, h1.lower, h1.equal, h1.too_few), (1, 6, 0, 4, 1, 1, false));
    let d = h1.dist.as_ref().unwrap();
    assert_eq!((d.min, d.max, d.median), (-10.0, 20.0, 7.5));
    assert!((d.p25 - 1.25).abs() < 1e-9 && (d.p75 - 10.0).abs() < 1e-9, "{d:?}");
    for h in &b.horizons[1..] {
        assert_eq!((h.n, h.higher, h.lower), (6, 6, 0), "100 against 80 is +25 %");
        assert_eq!(h.dist.as_ref().unwrap().median, 25.0);
    }
    assert_eq!(b.worst_drawdown20, Some(-10.0), "the rebound to 72 is the deepest later close");
    assert!(b.notes.is_empty() && b.evaluated > 200);
    assert_eq!(b.series.len(), b.candles.min(400));
}

#[test]
fn fewer_than_five_cases_say_too_few_and_a_recent_fire_has_no_outcome() {
    let b = run(&pts(&cycles(&[88.0, 88.0, 84.0])), 0, &dd());
    assert_eq!(b.fires.len(), 3);
    assert!(b.horizons.iter().all(|h| h.too_few && h.n == 3));
    // A crash on the very last day: it fired, and nothing is known after it.
    let mut s = vec![100.0; 15];
    s.push(70.0);
    let b = run(&pts(&s), 0, &dd());
    assert_eq!(b.fires.len(), 1);
    assert!(b.horizons.iter().all(|h| h.n == 0 && h.missing == 1 && h.dist.is_none()));
    assert_eq!(b.worst_drawdown20, None, "no fire has 20 days after it");
}

#[test]
fn nothing_after_a_day_can_change_what_was_read_on_that_day() {
    // The poison: flat, then a crash on the last day, then (in a second history) a huge rise after it. A walk that peeks ahead (a global high, a
    // global average, the last close) would read the early days differently; the fires of the shorter history are the prefix of the longer one's.
    let mut long = vec![100.0; 40];
    long.extend([60.0, 61.0, 300.0, 400.0, 10.0, 500.0, 500.0, 90.0, 90.0, 90.0, 40.0, 41.0]);
    for condition in [Condition::Drawdown, Condition::Fall, Condition::Rise, Condition::PriceBelow, Condition::PriceAbove, Condition::BelowAverage, Condition::AboveAverage, Condition::VolatilityRatio, Condition::VolumeRatio] {
        let (value, days) = match condition {
            Condition::PriceBelow | Condition::PriceAbove => (95.0, 0),
            Condition::VolatilityRatio | Condition::VolumeRatio => (1.5, 5),
            Condition::BelowAverage | Condition::AboveAverage => (1.0, 10),
            _ => (10.0, 5),
        };
        let r = rule(condition, value, days);
        let full = run(&pts(&long), 0, &r);
        for k in 20..long.len() {
            let prefix = run(&pts(&long[..k]), 0, &r);
            let want: Vec<(i64, String)> = full.fires.iter().filter(|f| f.day < crate::markets::measure::tests::START + k as i64).map(|f| (f.day, f.reading.clone())).collect();
            let got: Vec<(i64, String)> = prefix.fires.iter().map(|f| (f.day, f.reading.clone())).collect();
            assert_eq!(got, want, "{condition:?}: a later day changed an earlier reading (prefix {k})");
        }
    }
    // And the plain case: a crash on the last day is exactly one fire, on that day, and the quiet days before it fired nothing.
    let mut s = vec![100.0; 59];
    s.push(1.0);
    let b = run(&pts(&s), 0, &rule(Condition::BelowAverage, 50.0, 30));
    assert_eq!(b.fires.iter().map(|f| f.day - crate::markets::measure::tests::START).collect::<Vec<_>>(), [59]);
}

#[test]
fn empty_single_constant_and_unusable_histories_have_a_sentence_not_a_crash() {
    let b = run(&[], 0, &dd());
    assert_eq!((b.fires.len(), b.evaluated, b.candles), (0, 0, 0));
    assert!(b.notes[0].contains("could not be evaluated") && b.notes[0].contains("no stored daily history"), "{:?}", b.notes);
    let b = run(&pts(&[5.0]), 0, &dd());
    assert!(b.notes[0].contains("needs 10 days of history; has 1"), "{:?}", b.notes);
    let b = run(&pts(&[5.0; 80]), 0, &rule(Condition::VolatilityRatio, 2.0, 20));
    assert!(b.notes[0].contains("did not move") && b.fires.is_empty());
    let b = run(&pts(&[5.0; 80]), 0, &dd());
    assert_eq!(b.fires.len(), 0);
    assert!(b.notes[0].contains("would not have fired in 80 days"), "{:?}", b.notes);
    // Candles that cannot be used are left out before the walk, and counted.
    let (series, skipped) = crate::markets::measure::clean(&[]);
    assert!(run(&series, skipped + 2, &dd()).notes[0].contains("2 candles with an unusable price were left out"));
    // Every number of a result is finite.
    let b = run(&pts(&cycles(&[88.0, 88.0, 84.0, 72.0, 80.0, 96.0])), 0, &dd());
    let text = b.json().to_string();
    assert!(!text.contains("null,\"fires\"") && !text.contains("NaN") && !text.contains("inf"), "{text}");
}

#[test]
fn a_hole_before_the_outcome_is_no_outcome_and_the_cooldown_counts_whole_days() {
    // The crash, then a 30-day hole: the 5-day outcome has no close within 4 days of its target.
    let mut s = pts(&[100.0; 12]);
    s.push(Pt { day: s[11].day + 1, close: 80.0, volume: None });
    s.push(Pt { day: s[11].day + 40, close: 100.0, volume: None });
    let b = run(&s, 0, &dd());
    assert_eq!(b.fires.len(), 1);
    assert_eq!((b.horizons[1].n, b.horizons[1].missing), (0, 1), "a hole is not a rebound");
    // A rule with a 1 hour cooldown still waits a whole day in the backtest: two crashes a day apart fire twice, the second needs a re-arm.
    let r = Rule { cooldown_hours: 1, ..dd() };
    let mut t = vec![100.0; 12];
    t.extend([80.0, 100.0, 80.0, 100.0]);
    assert_eq!(run(&pts(&t), 0, &r).fires.len(), 2);
}
