//! Price thresholds per class (markets.md section 5): a move beyond `pct` within `hours` on a watched asset. Pure.

use super::settings::Threshold;

#[derive(Debug, Clone, PartialEq)]
pub struct Move {
    /// Signed percent.
    pub pct: f64,
    pub hours: u32,
    pub from: f64,
    pub to: f64,
}

/// The move of the latest price against the oldest price inside the window (`series` is `(ts, price)`, oldest first). A window of a day or more
/// may use the previous close when the series does not reach back that far. `None` when the move is under the threshold or there is nothing to compare.
pub fn check(cfg: &Threshold, series: &[(i64, f64)], latest: (i64, f64), prev_close: Option<f64>) -> Option<Move> {
    let window = i64::from(cfg.hours) * 3600;
    let reference = series
        .iter()
        .filter(|(ts, _)| *ts >= latest.0 - window && *ts < latest.0)
        .map(|(_, p)| *p)
        .next()
        .or_else(|| if cfg.hours >= 24 { prev_close } else { None })
        .filter(|p| *p > 0.0)?;
    let pct = (latest.1 - reference) / reference * 100.0;
    (pct.abs() >= cfg.pct).then_some(Move { pct, hours: cfg.hours, from: reference, to: latest.1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(pct: f64, hours: u32) -> Threshold {
        Threshold { pct, hours }
    }

    #[test]
    fn a_move_beyond_the_threshold_inside_the_window_is_found() {
        let h = 3600;
        let series = [(0, 100.0), (h / 2, 97.0), (h, 94.0)];
        let m = check(&cfg(5.0, 1), &series, (h + 60, 92.0), None).unwrap();
        assert_eq!((m.from, m.to), (97.0, 92.0), "the oldest quote inside the last hour is the reference");
        let m = check(&cfg(7.0, 1), &[(0, 100.0)], (3000, 92.5), None).unwrap();
        assert!((m.pct + 7.5).abs() < 1e-9);
        assert_eq!(check(&cfg(7.0, 1), &[(0, 100.0)], (3000, 94.0), None), None, "6 % is under 7 %");
        assert!(check(&cfg(7.0, 1), &[(0, 100.0)], (3000, 108.0), None).unwrap().pct > 0.0, "a rise counts the same");
    }

    #[test]
    fn nothing_to_compare_is_no_move_and_a_day_may_use_the_previous_close() {
        assert_eq!(check(&cfg(1.0, 1), &[], (100, 5.0), Some(1.0)), None, "an hour window never uses the previous close");
        assert_eq!(check(&cfg(1.0, 1), &[(100, 5.0)], (100, 9.0), None), None, "the latest quote is not its own reference");
        let m = check(&cfg(4.0, 24), &[], (100, 104.5), Some(100.0)).unwrap();
        assert!((m.pct - 4.5).abs() < 1e-9);
        assert_eq!(check(&cfg(4.0, 24), &[], (100, 120.0), Some(0.0)), None);
        assert_eq!(check(&cfg(4.0, 24), &[(0, 100.0)], (30 * 3600, 150.0), None), None, "a quote older than the window is no reference");
    }
}
