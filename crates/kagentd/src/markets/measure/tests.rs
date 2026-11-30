use super::*;

pub const START: i64 = 739_000;

/// Closes on consecutive days from `START`.
pub fn pts(closes: &[f64]) -> Vec<Pt> {
    closes.iter().enumerate().map(|(i, c)| Pt { day: START + i as i64, close: *c, volume: Some(100.0) }).collect()
}

pub fn rule(condition: Condition, value: f64, days: u32) -> Rule {
    Rule { id: "r1".into(), name: "t".into(), ticker: "BTC".into(), condition, value, days, cooldown_hours: 24, enabled: true }
}

fn candle(day: &str, close: f64) -> Candle {
    Candle { day: day.into(), open: 1.0, high: 1.0, low: 1.0, close, volume: 1.0 }
}

#[test]
fn drawdown_is_measured_from_the_highest_close_of_the_window() {
    let mut s = vec![100.0, 120.0, 110.0, 100.0, 96.0];
    let r = measure(&pts(&s), &rule(Condition::Drawdown, 20.0, 5)).unwrap();
    assert!(r.fired && (r.value - 20.0).abs() < 1e-9, "{r:?}");
    assert!(r.text.contains("BTC 96.00 is 20.0 % below its highest close of the last 5 days (120.00 on "), "{}", r.text);
    s[4] = 97.0;
    assert!(!measure(&pts(&s), &rule(Condition::Drawdown, 20.0, 5)).unwrap().fired, "19.2 % is not 20 %");
    // The high of a day outside the window does not count.
    let r = measure(&pts(&[200.0, 100.0, 100.0, 100.0, 100.0, 90.0]), &rule(Condition::Drawdown, 5.0, 5)).unwrap();
    assert!((r.value - 10.0).abs() < 1e-9, "{r:?}");
}

#[test]
fn fall_and_rise_compare_with_the_close_a_number_of_days_ago() {
    let s = pts(&[100.0, 100.0, 100.0, 85.0]);
    let r = measure(&s, &rule(Condition::Fall, 15.0, 3)).unwrap();
    assert!(r.fired && (r.value + 15.0).abs() < 1e-9 && r.text.contains("15.0 % lower than its close 3 days ago (100.00 on "), "{r:?}");
    assert!(!measure(&s, &rule(Condition::Rise, 15.0, 3)).unwrap().fired);
    let up = measure(&pts(&[100.0, 100.0, 150.0]), &rule(Condition::Rise, 50.0, 2)).unwrap();
    assert!(up.fired && up.text.contains("50.0 % higher"), "{up:?}");
}

#[test]
fn price_lines_averages_volatility_and_volume_have_known_answers() {
    let s = pts(&[10.0, 12.0, 14.0, 9.0]);
    assert!(measure(&s, &rule(Condition::PriceBelow, 9.0, 0)).unwrap().fired);
    assert!(!measure(&s, &rule(Condition::PriceAbove, 9.5, 0)).unwrap().fired);
    assert!(measure(&s, &rule(Condition::PriceAbove, 9.0, 0)).unwrap().text.contains("your line is 9.00"));
    // The average of 10, 12, 14, 9 is 11.25; 9 is 20 % under it.
    let r = measure(&s, &rule(Condition::BelowAverage, 20.0, 4)).unwrap();
    assert!(r.fired && (r.value + 20.0).abs() < 1e-9 && r.text.contains("(11.25)"), "{r:?}");
    assert!(measure(&s, &rule(Condition::BelowAverage, 0.0, 4)).unwrap().fired, "0 means just under");
    assert!(!measure(&s, &rule(Condition::AboveAverage, 0.0, 4)).unwrap().fired);
    // Calm 30 days, then 30 days that move 3 times as much: the ratio is 3.
    let mut closes = vec![100.0];
    for i in 0..30 {
        closes.push(closes[i] * if i % 2 == 0 { 1.01 } else { 1.0 / 1.01 });
    }
    for i in 0..30 {
        let last = *closes.last().unwrap();
        closes.push(last * if i % 2 == 0 { 1.03 } else { 1.0 / 1.03 });
    }
    let r = measure(&pts(&closes), &rule(Condition::VolatilityRatio, 2.0, 30)).unwrap();
    assert!(r.fired && (r.value - 3.0).abs() < 0.2, "{r:?}");
    // Volume: the last day has 5 times the average of the 4 before it.
    let mut v = pts(&[1.0, 1.0, 1.0, 1.0, 1.0]);
    v[4].volume = Some(500.0);
    let r = measure(&v, &rule(Condition::VolumeRatio, 3.0, 4)).unwrap();
    assert!(r.fired && (r.value - 5.0).abs() < 1e-9, "{r:?}");
    // A live point has no volume: the last closed day is read.
    v.push(Pt { day: START + 5, close: 1.0, volume: None });
    assert!((measure(&v, &rule(Condition::VolumeRatio, 3.0, 4)).unwrap().value - 5.0).abs() < 1e-9);
}

#[test]
fn empty_single_point_and_short_history_say_what_is_missing() {
    let r = rule(Condition::Drawdown, 10.0, 90);
    assert!(measure(&[], &r).unwrap_err().contains("no stored daily history"));
    assert!(measure(&pts(&[5.0]), &r).unwrap_err().contains("needs 90 days of history; has 1"));
    assert!(measure(&pts(&[5.0; 10]), &rule(Condition::BelowAverage, 0.0, 200)).unwrap_err().contains("needs 200 days of history; has 10"));
    assert!(measure(&pts(&[5.0]), &rule(Condition::Fall, 5.0, 3)).unwrap_err().contains("no close near"));
    // The price line needs no history at all.
    assert!(measure(&pts(&[5.0]), &rule(Condition::PriceBelow, 6.0, 0)).unwrap().fired);
}

#[test]
fn a_constant_price_is_no_move_and_a_ratio_without_movement_is_no_reading() {
    let flat = pts(&[7.0; 70]);
    let r = measure(&flat, &rule(Condition::Drawdown, 1.0, 30)).unwrap();
    assert!(!r.fired && r.value == 0.0, "{r:?}");
    assert!(!measure(&flat, &rule(Condition::Fall, 1.0, 30)).unwrap().fired);
    let e = measure(&flat, &rule(Condition::VolatilityRatio, 2.0, 30)).unwrap_err();
    assert!(e.contains("did not move") && !e.contains("inf") && !e.contains("NaN"), "{e}");
    let mut zero = pts(&[3.0; 10]);
    zero.iter_mut().for_each(|p| p.volume = Some(0.0));
    assert!(measure(&zero, &rule(Condition::VolumeRatio, 2.0, 5)).unwrap_err().contains("zero"));
}

#[test]
fn a_hole_in_the_data_is_never_a_price_move() {
    // 60 days at 100, then a 25-day hole, then 100 again: nothing moved, and nothing is read as moving.
    let mut s = pts(&[100.0; 60]);
    s.push(Pt { day: START + 85, close: 100.0, volume: None });
    assert!(!measure(&s, &rule(Condition::Fall, 5.0, 7)).is_ok_and(|r| r.fired));
    assert!(measure(&s, &rule(Condition::Fall, 5.0, 7)).unwrap_err().contains("no close near"));
    assert!(measure(&s, &rule(Condition::Drawdown, 5.0, 30)).unwrap_err().contains("only"), "a window with a hole is not covered");
    // A high before the hole and a low after it: the walk across it is not a daily change.
    let mut t = pts(&[100.0, 101.0, 100.0, 101.0, 100.0, 101.0, 100.0, 101.0, 100.0, 101.0, 100.0, 101.0]);
    t.push(Pt { day: START + 40, close: 50.0, volume: None });
    let r = measure(&t, &rule(Condition::VolatilityRatio, 2.0, 5));
    assert!(r.is_err(), "{r:?}");
    // A weekend is not a hole.
    let w = vec![Pt { day: START, close: 100.0, volume: None }, Pt { day: START + 3, close: 90.0, volume: None }];
    assert!(measure(&w, &rule(Condition::Fall, 5.0, 3)).unwrap().fired);
}

#[test]
fn bad_candles_are_left_out_and_counted() {
    let c = vec![candle("2026-11-01", 5.0), candle("2026-11-02", f64::NAN), candle("2026-11-03", 0.0), candle("2026-11-04", -2.0), candle("2026-11-05", f64::INFINITY), candle("not a day", 3.0), candle("2026-11-01", 6.0), candle("2026-11-06", 7.0)];
    let (s, skipped) = clean(&c);
    assert_eq!((s.len(), skipped), (2, 5), "a repeated day is one day, not a skip");
    assert_eq!(day_str(s[0].day), "2026-11-01");
    assert!(s.iter().all(|p| p.close.is_finite() && p.close > 0.0));
}
