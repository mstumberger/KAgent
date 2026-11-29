use super::*;

const MIN: i64 = 60;

fn cfg() -> SwitchSection {
    SwitchSection { after_min: 5, every_min: 15, ..Default::default() }
}

fn ev(ticket: &str) -> Option<(Option<String>, String)> {
    Some((Some(ticket.into()), "/w/kagent".into()))
}

fn never(_: &str, _: &str, _: i64) -> bool {
    false
}

/// Ticks of a minute with the same evidence from `from` for `minutes`; the first question that came, with the minute it came in.
fn run(a: &mut Asker, from: i64, minutes: i64, latest: Option<(Option<String>, String)>, current: Option<&str>, blocked: bool) -> Option<(i64, Question)> {
    (0..minutes).find_map(|m| a.observe((from + m) * MIN, latest.clone(), current, &cfg(), blocked, &never).map(|q| (from + m, q)))
}

#[test]
fn it_asks_once_when_the_evidence_points_elsewhere_for_longer_than_the_set_time() {
    let mut a = Asker::default();
    let (at, q) = run(&mut a, 0, 30, ev("KA-31"), Some("KA-30"), false).expect("a question");
    assert_eq!(at, 5, "after five minutes of the evidence, not before");
    assert_eq!(q.text, "You seem to be on KA-31 now. Switch the timer?");
    assert_eq!((q.ticket.as_str(), q.project.as_str(), q.since), ("KA-31", "/w/kagent", 0));
}

#[test]
fn not_more_often_than_the_interval_and_never_while_one_is_open() {
    let mut a = Asker::default();
    let (first, q) = run(&mut a, 0, 10, ev("KA-31"), Some("KA-30"), false).unwrap();
    assert_eq!(first, 5);
    // Nobody answers; it is let go after ten minutes. The interval is 15 minutes from the question.
    assert!(a.observe(12 * MIN, ev("KA-31"), Some("KA-30"), &cfg(), false, &never).is_none(), "still open");
    assert!(a.pending.as_ref().is_some_and(|p| p.id == q.id));
    assert!(a.observe(16 * MIN, ev("KA-31"), Some("KA-30"), &cfg(), false, &never).is_none(), "let go, but the 15 minutes are not over (asked at 5)");
    assert!(a.pending.is_none(), "no answer is no change: the open question went");
    let again = a.observe(20 * MIN, ev("KA-31"), Some("KA-30"), &cfg(), false, &never).expect("asked again after the interval");
    assert_ne!(again.id, q.id);
}

#[test]
fn nothing_is_asked_for_the_ticket_it_is_on_a_short_visit_or_a_call() {
    let mut a = Asker::default();
    assert!(run(&mut a, 0, 30, ev("KA-30"), Some("KA-30"), false).is_none(), "the current ticket is no news");
    // A visit that ends before the time is up starts over.
    let mut a = Asker::default();
    assert!(run(&mut a, 0, 4, ev("KA-31"), Some("KA-30"), false).is_none());
    assert!(run(&mut a, 4, 4, ev("KA-32"), Some("KA-30"), false).is_none(), "another ticket starts the count again");
    // Never while a call is detected; asked when it is over (the evidence has been there all along).
    let mut a = Asker::default();
    assert!(run(&mut a, 0, 30, ev("KA-31"), Some("KA-30"), true).is_none());
    assert!(a.observe(31 * MIN, ev("KA-31"), Some("KA-30"), &cfg(), false, &never).is_some());
    // The switch is off.
    let mut off = Asker::default();
    let c = SwitchSection { ask: false, ..cfg() };
    assert!((0..30).all(|m| off.observe(m * MIN, ev("KA-31"), None, &c, false, &never).is_none()));
}

#[test]
fn a_sample_that_says_nothing_does_not_lose_the_evidence() {
    let mut a = Asker::default();
    a.observe(0, ev("KA-31"), Some("KA-30"), &cfg(), false, &never);
    // The owner reads a browser for a while: no evidence in those samples.
    let q = (1..8).find_map(|m| a.observe(m * MIN, None, Some("KA-30"), &cfg(), false, &never));
    assert_eq!(q.map(|q| q.ticket), Some("KA-31".into()));
}

#[test]
fn with_no_current_ticket_it_offers_to_start_and_an_answer_already_given_is_not_asked_again() {
    let mut a = Asker::default();
    let (_, q) = run(&mut a, 0, 10, ev("KA-31"), None, false).unwrap();
    assert_eq!(q.text, "You seem to be on KA-31 now. Start the timer on it?");
    assert!(a.take("nope").is_none(), "only the open question can be answered");
    assert_eq!(a.take(&q.id).map(|t| t.ticket), Some("KA-31".into()));
    assert!(a.take(&q.id).is_none(), "once");
    // The owner said Stay for this evidence: it is not asked about again.
    let decided = |p: &str, t: &str, since: i64| p == "/w/kagent" && t == "KA-31" && since == 0;
    assert!((20..60).all(|m| a.observe(m * MIN, ev("KA-31"), Some("KA-30"), &cfg(), false, &decided).is_none()));
}

#[test]
fn the_answers_are_known_by_their_words() {
    assert_eq!(Answer::parse("switch"), Some(Answer::Switch));
    assert_eq!(Answer::parse("stay"), Some(Answer::Stay));
    assert_eq!(Answer::parse("notwork"), Some(Answer::NotWork));
    assert_eq!(Answer::parse("yes"), None);
}

#[test]
fn work_in_another_project_with_no_evidence_ends_the_evidence_of_the_old_one() {
    let mut a = Asker::default();
    a.observe(0, ev("KA-31"), Some("KA-30"), &cfg(), false, &never);
    a.observe(2 * MIN, Some((None, "/w/web".into())), Some("KA-30"), &cfg(), false, &never);
    assert!((3..30).all(|m| a.observe(m * MIN, None, Some("KA-30"), &cfg(), false, &never).is_none()), "he left that project");
    // Work in the same project with no evidence in this sample changes nothing.
    let mut b = Asker::default();
    b.observe(0, ev("KA-31"), Some("KA-30"), &cfg(), false, &never);
    assert!(b.observe(6 * MIN, Some((None, "/w/kagent".into())), Some("KA-30"), &cfg(), false, &never).is_some());
}
