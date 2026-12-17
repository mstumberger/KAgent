use super::*;

#[test]
fn nothing_held_nothing_to_do() {
    let mut g = Gate::default();
    let t0 = Instant::now();
    assert_eq!(g.step(t0), Step::Idle);
    assert!(!g.ready(), "a ready with nothing held is harmless");
    assert!(!g.is_held());
}

#[test]
fn the_page_says_ready_and_the_window_is_shown() {
    let mut g = Gate::default();
    let t0 = Instant::now();
    g.hold();
    g.seen(t0);
    assert_eq!(g.step(t0 + Duration::from_millis(100)), Step::Wait(Some(Duration::from_millis(2900))));
    assert!(g.ready());
    assert_eq!(g.step(t0 + Duration::from_millis(100)), Step::Show);
    g.open();
    assert_eq!(g.step(t0), Step::Idle);
}

#[test]
fn three_seconds_after_the_window_was_seen_it_is_shown_anyway() {
    let mut g = Gate::default();
    let t0 = Instant::now();
    g.hold();
    assert_eq!(g.step(t0 + Duration::from_secs(60)), Step::Wait(None), "not seen yet: no timeout, the browser may be slow to map");
    g.seen(t0);
    assert_eq!(g.step(t0 + Duration::from_millis(2999)), Step::Wait(Some(Duration::from_millis(1))));
    assert_eq!(g.step(t0 + Duration::from_secs(3)), Step::Show);
    g.seen(t0 + Duration::from_secs(10));
    assert_eq!(g.step(t0 + Duration::from_secs(3)), Step::Show, "seeing it again does not move the deadline");
}

#[test]
fn a_ready_before_the_window_was_seen_still_shows_it() {
    let mut g = Gate::default();
    let t0 = Instant::now();
    g.hold();
    assert!(g.ready());
    assert_eq!(g.step(t0), Step::Show);
}

#[test]
fn a_new_switch_starts_a_new_hold() {
    let mut g = Gate::default();
    let t0 = Instant::now();
    g.hold();
    g.seen(t0);
    g.ready();
    g.open();
    g.hold();
    g.seen(t0 + Duration::from_secs(5));
    assert_eq!(g.step(t0 + Duration::from_secs(5)), Step::Wait(Some(TIMEOUT)), "the old ready does not release the new hold");
}
