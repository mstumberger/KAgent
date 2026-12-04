use super::*;
use crate::markets::backtest::tests::cycles;
use crate::markets::guard::forbidden;
use crate::markets::measure::tests::{pts, rule};
use crate::markets::rules::Condition;

fn dd() -> Rule {
    rule(Condition::Drawdown, 20.0, 10)
}

#[test]
fn the_past_lines_have_every_number_defined_and_the_sample_size() {
    let b = run(&pts(&cycles(&[88.0, 88.0, 84.0, 72.0, 80.0, 96.0])), 0, &dd());
    let lines = past_lines(&b);
    assert!(lines[0].starts_with("Stored history: 264 daily closes, ") && lines[0].contains(&format!("{} to {}.", b.first_day, b.last_day)), "{}", lines[0]);
    assert_eq!(lines[1], "Same rule in that history: 6 times.");
    assert_eq!(lines[2], "After 5 days (6 cases): higher 6, lower 0, equal 0; median +25.0 %, worst +25.0 %.");
    assert_eq!(lines[3], "After 20 days (6 cases): higher 6, lower 0, equal 0; median +25.0 %, worst +25.0 %.");
    assert!(lines[4].starts_with("Deepest close below the price of the day it fired within 20 days: -10.0 %"), "{}", lines[4]);
    assert_eq!(lines[5], "Daily closes only, no fees or slippage. Past cases are not a forecast.");
    assert!(forbidden(&lines.join("\n")).is_empty());
}

#[test]
fn under_five_cases_say_so_and_give_no_outcomes() {
    let lines = past_lines(&run(&pts(&cycles(&[88.0, 88.0, 84.0])), 0, &dd()));
    assert_eq!(lines[1], "Same rule in that history: 3 times. Only 3 past cases: too few to say anything.");
    assert!(!lines.iter().any(|l| l.starts_with("After")), "{lines:?}");
    let one = past_lines(&run(&pts(&cycles(&[88.0])), 0, &dd()));
    assert_eq!(one[1], "Same rule in that history: 1 time. Only 1 past case: too few to say anything.");
    let none = past_lines(&run(&pts(&[5.0; 40]), 0, &dd()));
    assert_eq!(none[1], "Same rule in that history: 0 times. Only 0 past cases: too few to say anything.");
    let short = past_lines(&run(&pts(&[5.0; 3]), 0, &dd()));
    assert!(short[1].contains("could not be tried on that history: needs 10 days of history; has 3"), "{short:?}");
}

#[test]
fn the_text_of_a_backtest_is_sealed_clean_and_says_fees_are_not_modelled() {
    let b = run(&pts(&cycles(&[88.0, 88.0, 84.0, 72.0, 80.0, 96.0])), 0, &dd());
    let t = backtest_text(&b, "my \u{201c}dip\u{201d} will rule");
    assert!(t.starts_with("Backtest of \u{201c}my \"dip\" will rule\u{201d} (BTC drawdown 20% 10d): BTC is at least 20 % below"), "{t}");
    assert!(t.contains("The rule fired 6 times in that history.") && t.contains("After 1 day (6 cases): higher 4, lower 1, equal 1; median +7.5 %, worst -10.0 %."), "{t}");
    assert!(t.contains("Fees and slippage are not modelled.") && t.ends_with("Not advice."), "{t}");
    assert!(forbidden(&t).is_empty(), "the owner's quoted name may hold any word: {t}");
    let few = backtest_text(&run(&pts(&cycles(&[88.0, 80.0])), 0, &dd()), "x");
    assert!(few.contains("too few to say anything") && few.contains("+10.0 %"), "{few}");
}
