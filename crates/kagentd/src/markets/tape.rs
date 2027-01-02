//! Check against the tape (markets.md section 6): has the price already moved, against its normal hourly range? Pure. A scary headline with no
//! move and a move with no headline are both reported as what they are; the tape is evidence and never raises an urgency by itself.

#[derive(Debug, Clone, PartialEq)]
pub struct Tape {
    pub ticker: String,
    /// Change over the last hour, percent.
    pub hour_pct: Option<f64>,
    /// The usual size of an hour's change (median of absolute changes), percent.
    pub normal_pct: Option<f64>,
}

const HOUR: i64 = 3600;

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Some(v[v.len() / 2])
}

/// `quotes` is `(ts, price)`, oldest first, up to `now`. The hour change needs a quote at least 40 minutes old; the normal range needs 6 hours of quotes.
pub fn measure(ticker: &str, quotes: &[(i64, f64)], now: i64) -> Tape {
    let latest = quotes.last().copied();
    let hour_pct = latest.and_then(|(ts, p)| {
        let reference = quotes.iter().find(|(t, _)| *t >= ts - HOUR - 300 && *t <= ts - 40 * 60)?.1;
        (reference > 0.0).then_some((p - reference) / reference * 100.0)
    });
    // The last price of each hour, then the change from one hour to the next.
    let mut buckets: Vec<(i64, f64)> = Vec::new();
    for (ts, p) in quotes.iter().filter(|(t, _)| *t <= now) {
        match buckets.last_mut() {
            Some((b, last)) if *b == ts / HOUR => *last = *p,
            _ => buckets.push((ts / HOUR, *p)),
        }
    }
    let changes: Vec<f64> = buckets.windows(2).filter(|w| w[1].0 == w[0].0 + 1 && w[0].1 > 0.0).map(|w| ((w[1].1 - w[0].1) / w[0].1 * 100.0).abs()).collect();
    let normal_pct = if changes.len() >= 5 { median(changes) } else { None };
    Tape { ticker: ticker.into(), hour_pct, normal_pct }
}

/// The line for an event: what the tape shows, said as it is. `severe`: the event's type is a severe one.
pub fn note(t: &Tape, severe: bool) -> String {
    let Some(h) = t.hour_pct else {
        return format!("Tape: {} has no recent quotes to compare with.", t.ticker);
    };
    let Some(n) = t.normal_pct else {
        return format!("Tape: {} {h:+.1} % in the last hour; there is not enough history to say what is normal for it.", t.ticker);
    };
    let moved = h.abs() > (2.0 * n).max(0.5);
    let verdict = if moved { "an unusual move" } else if severe { "no unusual move yet, although the headline is severe" } else { "no unusual move" };
    format!("Tape: {} {h:+.1} % in the last hour; its normal hourly move is {n:.1} %: {verdict}.", t.ticker)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(step_pct: f64, hours: i64, last_jump: f64) -> Vec<(i64, f64)> {
        let mut p = 100.0;
        let mut v = Vec::new();
        for h in 0..hours {
            for m in [0, 20, 40] {
                v.push((h * HOUR + m * 60, p));
            }
            p *= 1.0 + if h % 2 == 0 { step_pct } else { -step_pct } / 100.0;
        }
        let end = hours * HOUR;
        v.push((end, p * (1.0 + last_jump / 100.0)));
        v
    }

    #[test]
    fn a_quiet_hour_an_unusual_move_and_no_data_are_each_said_as_they_are() {
        let quiet = series(0.5, 12, 0.2);
        let now = quiet.last().unwrap().0;
        let t = measure("BTC", &quiet, now);
        assert!(t.normal_pct.unwrap() > 0.4 && t.normal_pct.unwrap() < 0.7, "{t:?}");
        assert!(note(&t, false).ends_with("no unusual move."), "{}", note(&t, false));
        assert!(note(&t, true).contains("although the headline is severe"));
        let wild = series(0.5, 12, -6.0);
        let t = measure("BTC", &wild, wild.last().unwrap().0);
        assert!(t.hour_pct.unwrap() < -5.0);
        assert!(note(&t, false).ends_with("an unusual move."), "{}", note(&t, false));
        assert_eq!(note(&measure("ETH", &[], 0), false), "Tape: ETH has no recent quotes to compare with.");
        let short = measure("SOL", &[(0, 10.0), (3000, 10.5)], 3000);
        assert!(note(&short, false).contains("not enough history"));
    }
}
