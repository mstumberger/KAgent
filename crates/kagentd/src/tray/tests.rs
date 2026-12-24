//! Tests of the tray view and icon, moved from tray.rs.

use super::*;

fn v(status: &str, muted: bool, speaking: bool) -> View {
    View { voice: status.into(), muted, speaking, volume: 0.4, alerts: 2, ..Default::default() }
}

#[test]
fn looks_and_tooltips() {
    assert_eq!(v("", false, false).look(), Look::Idle);
    assert_eq!(v("live", false, false).look(), Look::Listening);
    assert_eq!(v("live", false, true).look(), Look::Speaking);
    assert_eq!(v("live", true, true).look(), Look::Muted);
    assert_eq!(v("error", false, false).look(), Look::Error);
    assert_eq!(v("live", false, false).tooltip(), "KAgent: listening (40% volume), 2 open alerts");
    assert_eq!(v("live", false, false).volume_index(), 1);
}

#[test]
fn the_tooltip_says_when_the_microphone_is_the_daemons_with_no_window() {
    let d = |mode| View { daemon: true, mode, ..v("live", false, false) };
    assert_eq!(d(Mode::Hidden).tooltip(), "KAgent: microphone on (no window), 2 open alerts");
    assert_eq!(d(Mode::Full).tooltip(), "KAgent: listening (KAgent's own microphone), 2 open alerts");
    assert_eq!(View { daemon: true, ..v("", false, false) }.tooltip(), "KAgent: not listening (right click: Listen), 2 open alerts");
}

#[test]
fn the_tray_says_tracking_time() {
    let tracking = |t| View { tracker: t, ..v("", false, false) }.tooltip();
    assert_eq!(tracking(Tracking::Recording), "KAgent: not listening (right click: Listen), 2 open alerts, tracking time");
    assert_eq!(tracking(Tracking::Paused), "KAgent: not listening (right click: Listen), 2 open alerts, time tracking paused");
    assert_eq!(tracking(Tracking::Off), v("", false, false).tooltip(), "nothing is said while it is off");
    let hinted = View { hint: "Look away from the screen for twenty seconds.".into(), ..v("", false, false) }.tooltip();
    assert!(hinted.ends_with(". Look away from the screen for twenty seconds."), "{hinted}");
    use crate::tracker::engine::State;
    assert_eq!(Tracking::from(&State::Recording), Tracking::Recording);
    assert_eq!(Tracking::from(&State::Paused), Tracking::Paused);
    assert_eq!(Tracking::from(&State::Off), Tracking::Off);
    assert_eq!(Tracking::from(&State::OutsideHours), Tracking::Off, "nothing is recorded outside the work hours");
}

#[test]
fn a_session_started_at_login_is_said_in_the_tooltip_while_it_listens() {
    let login = |status: &str, muted, speaking| View { at_login: true, ..v(status, muted, speaking) };
    assert_eq!(login("live", false, false).tooltip(), "KAgent: listening (started at login), 2 open alerts");
    assert_eq!(login("live", true, false).tooltip(), "KAgent: mic muted, 2 open alerts", "the other looks say what they say");
    assert_eq!(login("", false, false).tooltip(), "KAgent: not listening (right click: Listen), 2 open alerts");
}

#[test]
fn icon_pixels() {
    let i = draw_icon(Look::Listening, false, false, 22);
    assert_eq!(i.data.len(), 22 * 22 * 4);
    let center = ((11 * 22 + 11) * 4) as usize;
    assert_eq!(i.data[center], 255, "opaque core");
    assert_eq!(&i.data[center + 1..center + 4], &[0x3f, 0xb9, 0x50], "green core");
    assert_eq!(i.data[0], 0, "corner transparent");
    let muted = draw_icon(Look::Muted, false, false, 22);
    assert_eq!(&muted.data[center + 1..center + 4], &[255, 255, 255], "white slash through the centre");
    let alert = draw_icon(Look::Idle, false, true, 22);
    let corner = ((3 * 22 + 18) * 4) as usize;
    assert_eq!(&alert.data[corner + 1..corner + 4], &[0xf0, 0x88, 0x3e], "alert dot top-right");
}
