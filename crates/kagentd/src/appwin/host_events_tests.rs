use super::*;
use std::time::Duration;

fn p(json: &str) -> HostEvent {
    parse(json.as_bytes())
}

#[test]
fn the_events_the_daemon_acts_on() {
    assert_eq!(p(r#"{"ev":"opened"}"#), HostEvent::Opened);
    assert_eq!(p(r#"{"ev":"closeRequested"}"#), HostEvent::CloseRequested);
    assert_eq!(
        p(r#"{"ev":"place","mode":"full","x":-20,"y":30,"w":1200,"h":820,"maximized":false}"#),
        HostEvent::Place { mode: Mode::Full, geom: Geom { x: -20, y: 30, w: 1200, h: 820 }, maximized: false }
    );
    assert_eq!(
        p(r#"{"ev":"place","mode":"compact","x":5,"y":6,"w":340,"h":460}"#),
        HostEvent::Place { mode: Mode::Compact, geom: Geom { x: 5, y: 6, w: 340, h: 460 }, maximized: false },
        "no maximized flag: not maximized"
    );
}

#[test]
fn an_unknown_malformed_or_out_of_range_line_is_ignored() {
    for line in [
        "",
        "not json",
        r#"{"ev":"permission","asked":"Microphone","allowed":true}"#,
        r#"{"ev":"error","error":"x"}"#,
        r#"{"ev":"something new","a":1}"#,
        r#"{"cmd":"open"}"#,
        r#"[1,2]"#,
        r#"{"ev":"place","mode":"hidden","x":1,"y":2,"w":340,"h":460}"#,
        r#"{"ev":"place","mode":"full","x":1,"y":2,"w":1200}"#,
        r#"{"ev":"place","mode":"full","x":"1","y":2,"w":1200,"h":820}"#,
        r#"{"ev":"place","mode":"full","x":1000000,"y":2,"w":1200,"h":820}"#,
        r#"{"ev":"place","mode":"full","x":1,"y":-1000000,"w":1200,"h":820}"#,
        r#"{"ev":"place","mode":"full","x":1,"y":2,"w":0,"h":820}"#,
        r#"{"ev":"place","mode":"full","x":1,"y":2,"w":99999999999,"h":820}"#,
        r#"{"ev":"place","mode":"full","x":1,"y":2,"w":20000,"h":820}"#,
        r#"{"ev":"place","mode":"compact","x":1,"y":2,"w":1200,"h":820}"#,
        r#"{"ev":"place","mode":"compact","x":1,"y":2,"w":390,"h":124}"#,
        r#"{"ev":"place","mode":"full","x":1,"y":2,"w":200,"h":100}"#,
    ] {
        assert_eq!(p(line), HostEvent::Ignored, "{line}");
    }
}

#[test]
fn a_maximized_window_is_told_whatever_its_size() {
    let e = p(r#"{"ev":"place","mode":"full","x":0,"y":0,"w":2200,"h":1400,"maximized":true}"#);
    assert_eq!(e, HostEvent::Place { mode: Mode::Full, geom: Geom { x: 0, y: 0, w: 2200, h: 1400 }, maximized: true });
}

#[test]
fn the_rate_is_bounded_and_comes_back_with_time() {
    let t0 = Instant::now();
    let mut l = Limiter::new(5, 2, t0);
    assert_eq!((0..8).filter(|_| l.allow(t0)).count(), 5, "a burst of the bucket's size");
    assert!(!l.allow(t0 + Duration::from_millis(400)), "0.8 of an event is not one");
    assert!(l.allow(t0 + Duration::from_millis(600)), "one after half a second");
    assert!(!l.allow(t0 + Duration::from_millis(700)));
    let later = t0 + Duration::from_secs(60);
    assert_eq!((0..10).filter(|_| l.allow(later)).count(), 5, "never more than the bucket holds");
}

#[tokio::test]
async fn a_line_is_read_whole_a_long_one_is_dropped_and_the_end_is_the_end() {
    let long = "x".repeat(10_000);
    let data = format!("{{\"ev\":\"opened\"}}\n{long}\nlast\nno newline at the end");
    let mut r = tokio::io::BufReader::with_capacity(64, data.as_bytes());
    let mut buf = Vec::new();
    assert_eq!(read_line(&mut r, &mut buf, 100).await.unwrap(), Line::Got);
    assert_eq!(buf, b"{\"ev\":\"opened\"}");
    assert_eq!(read_line(&mut r, &mut buf, 100).await.unwrap(), Line::TooLong);
    assert!(buf.is_empty(), "nothing of the long line is kept");
    assert_eq!(read_line(&mut r, &mut buf, 100).await.unwrap(), Line::Got);
    assert_eq!(buf, b"last", "the line after a long one is whole");
    assert_eq!(read_line(&mut r, &mut buf, 100).await.unwrap(), Line::Got);
    assert_eq!(buf, b"no newline at the end");
    assert_eq!(read_line(&mut r, &mut buf, 100).await.unwrap(), Line::End);
}

#[tokio::test]
async fn a_host_that_never_ends_its_line_does_not_grow_the_daemon() {
    // 10 MB with no newline: the buffer never holds more than the bound.
    let data = vec![b'a'; 10_000_000];
    let mut r = tokio::io::BufReader::with_capacity(4096, &data[..]);
    let mut buf = Vec::new();
    assert_eq!(read_line(&mut r, &mut buf, MAX_LINE).await.unwrap(), Line::TooLong);
    assert!(buf.capacity() < 3 * MAX_LINE, "{}", buf.capacity());
}

#[test]
fn a_place_is_kept_for_the_mode_the_window_is_in_and_a_maximized_one_is_not_kept() {
    let d = tempfile::tempdir().unwrap();
    let w = AppWindows::new(d.path(), 7878);
    *w.mode.lock().unwrap() = Mode::Full;
    let g = Geom { x: 10, y: 20, w: 1300, h: 900 };
    w.keep_place(Mode::Compact, Geom { x: 1, y: 2, w: 340, h: 460 }, false);
    assert!(w.saved().compact.is_none(), "a report for the other mode is late: dropped");
    w.keep_place(Mode::Full, g, false);
    assert_eq!(w.saved().full, Some(g));
    w.keep_place(Mode::Full, Geom { x: 0, y: 0, w: 2200, h: 1400 }, true);
    assert_eq!(w.saved().full, Some(g), "the size before the maximize stays");
    assert!(w.is_maximized());
    w.keep_place(Mode::Full, g, false);
    assert!(!w.is_maximized(), "restored");
    *w.mode.lock().unwrap() = Mode::Compact;
    w.keep_place(Mode::Compact, Geom { x: 5, y: 6, w: 340, h: 460 }, false);
    assert_eq!((w.saved().compact, w.saved().full), (Some(Geom { x: 5, y: 6, w: 340, h: 460 }), Some(g)), "one place per mode");
}
