//! Where a window goes (shell.md section 10.13): a stored place is used only when the window would be seen there. A place on a
//! monitor that is gone, or a size larger than the screen, comes back visible. Pure, tested; the monitors come from the caller.

use crate::protocol::{traits, Geom, Mode};

/// A monitor's usable area, in physical pixels.
pub type Rect = Geom;

/// At least this much of the window must lie on a monitor for the place to count as seen (the bar is at the top).
const SEEN: (u32, u32) = (100, 48);
/// The distance of the widget from the corner of the screen it starts in (the daemon's default, `layout.rs`).
const MARGIN: (i32, i32) = (24, 64);

fn overlap(a: Geom, b: Rect) -> (u32, u32) {
    let w = (a.x as i64 + a.w as i64).min(b.x as i64 + b.w as i64) - (a.x as i64).max(b.x as i64);
    let h = (a.y as i64 + a.h as i64).min(b.y as i64 + b.h as i64) - (a.y as i64).max(b.y as i64);
    (w.max(0) as u32, h.max(0) as u32)
}

/// `place` made visible: when it is on no monitor it goes to the middle of the first one (the primary), a size over its monitor
/// is cut to it and the window is moved in; a place that is seen and fits is returned as it is. `min` is the mode's least size.
pub fn fit(place: Geom, monitors: &[Rect], min: (u32, u32)) -> Geom {
    let Some(first) = monitors.first().copied() else { return place };
    let (best, (ow, oh)) = monitors.iter().map(|m| (*m, overlap(place, *m))).max_by_key(|(_, (w, h))| *w as u64 * *h as u64).unwrap_or((first, (0, 0)));
    let seen = ow >= SEEN.0.min(place.w) && oh >= SEEN.1.min(place.h);
    let mon = if seen { best } else { first };
    let w = place.w.min(mon.w).max(min.0.min(mon.w));
    let h = place.h.min(mon.h).max(min.1.min(mon.h));
    let into = |v: i64, lo: i64, hi: i64| v.min(hi).max(lo) as i32;
    if !seen {
        return Geom { x: mon.x + (mon.w as i32 - w as i32) / 2, y: mon.y + (mon.h as i32 - h as i32) / 2, w, h };
    }
    if (w, h) == (place.w, place.h) {
        return place;
    }
    Geom { x: into(place.x as i64, mon.x as i64, mon.x as i64 + mon.w as i64 - w as i64), y: into(place.y as i64, mon.y as i64, mon.y as i64 + mon.h as i64 - h as i64), w, h }
}

/// Where a mode starts when no place is stored: the widget at the bottom right of the area, the main window in its middle.
pub fn default_place(mode: Mode, area: Rect) -> Geom {
    let t = traits(mode);
    let w = t.size.0.min(area.w.saturating_sub(80).max(t.min.0.min(area.w)));
    let h = t.size.1.min(area.h.saturating_sub(80).max(t.min.1.min(area.h)));
    let (w, h) = if mode == Mode::Compact { t.size } else { (w, h) };
    let (w, h) = (w.min(area.w), h.min(area.h));
    match mode {
        Mode::Compact => Geom { x: (area.x + area.w as i32 - w as i32 - MARGIN.0).max(area.x), y: (area.y + area.h as i32 - h as i32 - MARGIN.1).max(area.y), w, h },
        Mode::Full => Geom { x: area.x + (area.w as i32 - w as i32) / 2, y: area.y + (area.h as i32 - h as i32) / 2, w, h },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Rect = Geom { x: 0, y: 0, w: 1920, h: 1080 };
    const B: Rect = Geom { x: 1920, y: 0, w: 2560, h: 1440 };
    const MIN: (u32, u32) = (560, 400);

    #[test]
    fn a_place_that_is_seen_is_kept() {
        let g = Geom { x: 100, y: 80, w: 1200, h: 820 };
        assert_eq!(fit(g, &[A, B], MIN), g);
        let on_b = Geom { x: 2500, y: 200, w: 1200, h: 820 };
        assert_eq!(fit(on_b, &[A, B], MIN), on_b, "the second monitor");
        let edge = Geom { x: -300, y: 10, w: 1200, h: 820 };
        assert_eq!(fit(edge, &[A], MIN), edge, "partly off the screen, but its bar is seen: the owner put it there");
    }

    #[test]
    fn a_place_on_a_monitor_that_is_gone_comes_back_to_the_first() {
        let g = Geom { x: 2500, y: 200, w: 1200, h: 820 };
        assert_eq!(fit(g, &[A], MIN), Geom { x: 360, y: 130, w: 1200, h: 820 }, "centred on the monitor that is there");
        let far = Geom { x: 30000, y: -9000, w: 340, h: 460 };
        let f = fit(far, &[A], (240, 280));
        assert_eq!(overlap(f, A), (340, 460), "{f:?}");
        let under = Geom { x: 100, y: 1070, w: 1200, h: 820 };
        assert!(overlap(fit(under, &[A], MIN), A).1 >= 800, "only its top edge was on the screen");
    }

    #[test]
    fn a_size_larger_than_the_screen_is_cut_and_moved_in() {
        let g = Geom { x: 500, y: 300, w: 4000, h: 3000 };
        assert_eq!(fit(g, &[A], MIN), Geom { x: 0, y: 0, w: 1920, h: 1080 });
        let wide = Geom { x: 1200, y: 100, w: 3000, h: 700 };
        assert_eq!(fit(wide, &[A], MIN), Geom { x: 0, y: 100, w: 1920, h: 700 }, "only the width was too large: cut, and moved in");
        assert_eq!(fit(Geom { x: 5, y: 5, w: 100, h: 100 }, &[A], MIN), Geom { x: 5, y: 5, w: 560, h: 400 }, "never under the least size");
    }

    #[test]
    fn no_monitor_known_leaves_the_place() {
        let g = Geom { x: 9, y: 9, w: 9, h: 9 };
        assert_eq!(fit(g, &[], MIN), g);
    }

    #[test]
    fn the_defaults_are_the_corner_for_the_widget_and_the_middle_for_the_window() {
        assert_eq!(default_place(Mode::Compact, A), Geom { x: 1556, y: 556, w: 340, h: 460 });
        assert_eq!(default_place(Mode::Full, A), Geom { x: 360, y: 130, w: 1200, h: 820 });
        let small = Geom { x: 0, y: 0, w: 1024, h: 768 };
        assert_eq!(default_place(Mode::Full, small), Geom { x: 40, y: 40, w: 944, h: 688 }, "a small screen: the window leaves a border");
        assert_eq!(default_place(Mode::Compact, B), Geom { x: 4116, y: 916, w: 340, h: 460 });
    }
}
