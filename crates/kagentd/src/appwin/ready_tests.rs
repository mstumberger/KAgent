use super::*;

#[test]
fn nothing_held_nothing_to_do() {
    let mut g = Gate::default();
    let t0 = Instant::now();
    assert_eq!(g.step(t0), Step::Idle);
    assert!(!g.ready_layout(None), "a ready with nothing held is harmless");
    assert!(!g.is_held());
}

#[test]
fn the_page_says_ready_and_the_window_is_shown() {
    let mut g = Gate::default();
    let t0 = Instant::now();
    g.hold();
    g.seen(t0);
    assert_eq!(g.step(t0 + Duration::from_millis(100)), Step::Wait(Some(Duration::from_millis(2900))));
    assert!(g.ready_layout(None));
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
    assert!(g.ready_layout(None));
    assert_eq!(g.step(t0), Step::Show);
}

#[test]
fn a_new_switch_starts_a_new_hold() {
    let mut g = Gate::default();
    let t0 = Instant::now();
    g.hold();
    g.seen(t0);
    g.ready_layout(None);
    g.open();
    g.hold();
    g.seen(t0 + Duration::from_secs(5));
    assert_eq!(g.step(t0 + Duration::from_secs(5)), Step::Wait(Some(TIMEOUT)), "the old ready does not release the new hold");
}

/// A switch to the main window waits for a ready of the main window's layout: the late ready of the switch before (the widget's layout)
/// opens nothing (shell.md section 10.14).
#[test]
fn a_stale_ready_of_the_other_layout_does_not_open_the_gate() {
    use crate::appwin::Mode;
    let mut g = Gate::default();
    let t0 = Instant::now();
    g.hold_for(Mode::Full);
    g.seen(t0);
    assert!(!g.ready_layout(Some(Mode::Compact)), "the widget's late ready is dropped");
    assert_eq!(g.step(t0 + Duration::from_millis(50)), Step::Wait(Some(Duration::from_millis(2950))), "still held");
    assert!(g.ready_layout(Some(Mode::Full)));
    assert_eq!(g.step(t0 + Duration::from_millis(60)), Step::Show);
    // A ready that names nothing (an older page, the browser's window) opens it as before; a hold with no layout takes any.
    g.hold_for(Mode::Compact);
    assert!(g.ready_layout(None));
    assert_eq!(g.step(t0), Step::Show);
    g.hold();
    assert!(g.ready_layout(Some(Mode::Full)), "a launch waits for the first paint of any layout");
    // The timeout still shows a window whose ready never comes.
    g.hold_for(Mode::Full);
    g.seen(t0);
    assert!(!g.ready_layout(Some(Mode::Compact)));
    assert_eq!(g.step(t0 + TIMEOUT), Step::Show);
}
