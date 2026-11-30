//! Slack huddles (time-tracker.md section 11.2): when one ran, from Slack's own log. Only the time of the lines that mention a huddle is
//! used; nothing else of a line is kept and no message is read.

use chrono::NaiveDateTime;

use super::sys::{tail, FILE_TAIL};
use super::{local_ts, Ctx, Item, Outcome};

const SOURCE: &str = "huddles";
/// Lines further apart than this are two huddles.
const GAP: i64 = 300;
/// A huddle has at least this many lines and runs at least this long (a line at the start of the app is not a huddle).
const MIN_LINES: usize = 3;
const MIN_SECS: i64 = 60;

/// `[11/27/26, 15:31:49:561] info: ...` as unix seconds.
fn stamp(line: &str) -> Option<i64> {
    let inner = line.strip_prefix('[')?.get(..18)?;
    local_ts(NaiveDateTime::parse_from_str(inner, "%m/%d/%y, %H:%M:%S").ok()?)
}

pub fn parse_log(text: &str, from: i64, to: i64) -> Vec<Item> {
    let mut stamps: Vec<i64> = text.lines().filter(|l| l.to_ascii_lowercase().contains("huddle")).filter_map(stamp).filter(|t| (from..to).contains(t)).collect();
    stamps.sort_unstable();
    let mut runs: Vec<Vec<i64>> = Vec::new();
    for t in stamps {
        match runs.last_mut() {
            Some(r) if t - r[r.len() - 1] <= GAP => r.push(t),
            _ => runs.push(vec![t]),
        }
    }
    runs.into_iter()
        .filter(|r| r.len() >= MIN_LINES && r[r.len() - 1] - r[0] >= MIN_SECS)
        .map(|r| Item::new(SOURCE, "huddle", format!("huddle:{}", r[0]), r[0], r[r.len() - 1], "Slack huddle"))
        .collect()
}

pub async fn collect(ctx: &Ctx<'_>) -> Outcome {
    let dir = ctx.sys.at(".config/Slack/logs/default");
    let Ok(rd) = std::fs::read_dir(&dir) else { return Outcome::Unavailable("Slack's log folder was not found (~/.config/Slack/logs)".into()) };
    let mut items = Vec::new();
    for path in rd.flatten().map(|e| e.path()) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let fresh = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).is_some_and(|d| d.as_secs() as i64 >= ctx.from);
        if name.starts_with("webapp-console") && name.ends_with(".log") && fresh {
            if let Ok(text) = tail(&path, FILE_TAIL) {
                items.extend(parse_log(&text, ctx.from, ctx.to));
            }
        }
    }
    items.sort_by_key(|i| i.start);
    items.dedup_by_key(|i| i.start);
    Outcome::Items(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, NaiveDate, TimeZone};

    fn ts(h: u32, m: u32, s: u32) -> i64 {
        Local.from_local_datetime(&NaiveDate::from_ymd_opt(2026, 11, 27).unwrap().and_hms_opt(h, m, s).unwrap()).earliest().unwrap().timestamp()
    }

    #[test]
    fn lines_that_mention_a_huddle_close_together_are_one_huddle() {
        // Recorded shape: the layout of a Slack webapp log line, invented content.
        let log = "\
[11/27/26, 15:31:49:561] info: [T1] huddle metric reports took 0ms for reports 10
[11/27/26, 15:31:50:000] info: unrelated line
[11/27/26, 15:33:00:010] info: [T1] huddle metric reports took 0ms
[11/27/26, 15:35:40:010] info: [T1] Huddle ended
[11/27/26, 18:00:00:000] info: huddle flag read at start
";
        let items = parse_log(log, ts(0, 0, 0), ts(23, 59, 0));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!((items[0].start, items[0].end, items[0].title.as_str()), (ts(15, 31, 49), ts(15, 35, 40), "Slack huddle"));
        assert!(parse_log(log, ts(16, 0, 0), ts(23, 0, 0)).is_empty());
    }
}
