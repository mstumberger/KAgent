//! Unit tests of the budget (moved from budget.rs).

use super::*;

fn totals(requests: u64, tokens: u64, seconds: u64) -> Totals {
    Totals { requests: Some(requests), input_tokens: Some(tokens), output_tokens: Some(0), seconds, ..Default::default() }
}

#[test]
fn a_unit_is_reached_exactly_at_its_limit_and_minutes_are_seconds_over_sixty() {
    let l = Limits { requests: Some(3), tokens: Some(100), minutes: Some(2) };
    assert_eq!(first_reached(&l, &Used::of(&totals(2, 99, 119), 0), 0), None);
    assert_eq!(first_reached(&l, &Used::of(&totals(3, 0, 0), 0), 0), Some((Unit::Requests, 3, 3)));
    assert_eq!(first_reached(&l, &Used::of(&totals(0, 100, 0), 0), 0), Some((Unit::Tokens, 100, 100)));
    assert_eq!(first_reached(&l, &Used::of(&totals(0, 0, 100), 20), 0), Some((Unit::Minutes, 2, 2)), "the workers running now count");
    assert_eq!(first_reached(&l, &Used::of(&totals(2, 0, 0), 0), 1), Some((Unit::Requests, 3, 3)), "a request in flight takes the last one");
    assert_eq!(first_reached(&Limits::default(), &Used::of(&totals(9, 9, 9), 0), 5), None, "no limit is no limit");
}

#[test]
fn the_ranges_name_the_field_and_a_step_budget_is_checked_too() {
    let b = Budget { task: Limits { requests: Some(0), ..Default::default() }, ..Default::default() };
    assert_eq!(b.check().unwrap_err(), "budget.task.requests: 1 to 1000000, not 0");
    assert_eq!(Budget { stall: Stall { repeats: Some(1), ..Default::default() }, ..Default::default() }.check().unwrap_err(), "budget.stall.repeats: 2 to 100, not 1");
    assert!(Budget { run: Limits { minutes: Some(MAX_MINUTES + 1), ..Default::default() }, ..Default::default() }.check().unwrap_err().starts_with("budget.run.minutes: 1 to 100000"));
    assert!(Budget::default().check().is_ok() && Budget::default().is_empty());
}

#[test]
fn limits_combine_unit_by_unit() {
    let raised = Limits { requests: Some(90), ..Default::default() };
    let step = Limits { requests: Some(20), tokens: Some(5), ..Default::default() };
    let task = Limits { requests: Some(60), tokens: Some(9), minutes: Some(30) };
    assert_eq!(raised.or(step).or(task), Limits { requests: Some(90), tokens: Some(5), minutes: Some(30) });
}

#[test]
fn a_hold_says_it_in_the_words_of_the_spec() {
    let h = Hold { kind: HoldKind::Budget, scope: Scope::Task, unit: "requests".into(), used: 40, limit: 40, over: 0 };
    assert_eq!((h.reason().as_str(), h.stopped_line().as_str()), ("budget: requests, used 40 of 40", "stopped at its budget: 40 of 40 requests"));
    let run = Hold { scope: Scope::Run, unit: "tokens".into(), used: 12400, limit: 12000, over: 400, ..h.clone() };
    assert_eq!(run.reason(), "budget: tokens of the whole run, used 12400 of 12000 (400 over the limit)");
    let s = Hold { kind: HoldKind::Stall, unit: "minutes".into(), used: 15, limit: 15, ..h };
    assert_eq!(s.reason(), "stalled: no progress for 15 minutes");
}
