//! JetBrains IDE logs (time-tracker.md section 11.2): which projects were open and when. Only the two lines that say a project was added to
//! or removed from the list of open projects are read; the rest of the log is skipped line by line, never kept.

use std::collections::HashMap;

use chrono::NaiveDateTime;

use super::sys::{tail, FILE_TAIL};
use super::{local_ts, Ctx, Item, Outcome};

const SOURCE: &str = "ide";

fn stamp(line: &str) -> Option<i64> {
    let t = NaiveDateTime::parse_from_str(line.get(..19)?, "%Y-%m-%d %H:%M:%S").ok()?;
    local_ts(t)
}

/// The spans a project was open inside `[from, to)`, from the lines of one `idea.log`. A project still open at the end of the log is open until
/// the log's last line; one opened before the log's start is open from its first line.
pub fn parse_log(text: &str, ide: &str, from: i64, to: i64) -> Vec<Item> {
    let (mut open, mut spans, mut last) = (HashMap::<String, i64>::new(), Vec::<(String, i64, i64)>::new(), 0);
    for line in text.lines() {
        let Some(t) = stamp(line) else { continue };
        last = t;
        if let Some(name) = line.split_once("Project ").and_then(|(_, r)| r.split_once(" was added to the list of open projects")).map(|(n, _)| n.trim()) {
            open.entry(name.to_string()).or_insert(t);
        } else if let Some(name) = line.split_once("Project ").and_then(|(_, r)| r.split_once(" is removed from the list of initializing and open projects")).map(|(n, _)| n.trim()) {
            if let Some(s) = open.remove(name) {
                spans.push((name.to_string(), s, t));
            }
        }
    }
    spans.extend(open.into_iter().map(|(n, s)| (n, s, last)));
    spans
        .into_iter()
        .filter(|(n, s, e)| !n.is_empty() && *s < to && *e >= from)
        .map(|(n, s, e)| {
            let (s, e) = (s.max(from), e.min(to));
            Item::new(SOURCE, "project", format!("project:{ide}:{n}:{s}"), s, e, n).detail(ide)
        })
        .collect()
}

pub async fn collect(ctx: &Ctx<'_>) -> Outcome {
    let root = ctx.sys.at(".cache/JetBrains");
    let Ok(dirs) = std::fs::read_dir(&root) else { return Outcome::Unavailable("no JetBrains log folder found (~/.cache/JetBrains)".into()) };
    let mut items = Vec::new();
    let mut dirs: Vec<_> = dirs.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    for dir in dirs {
        let ide = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        for log in ["idea.1.log", "idea.log"] {
            let path = dir.join("log").join(log);
            let fresh = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).is_some_and(|d| d.as_secs() as i64 >= ctx.from);
            if !fresh {
                continue;
            }
            if let Ok(text) = tail(&path, FILE_TAIL) {
                items.extend(parse_log(&text, &ide, ctx.from, ctx.to));
            }
        }
    }
    Outcome::Items(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::evidence::sys::Sys;
    use crate::tracker::settings::TrackerSection;
    use chrono::{Local, NaiveDate, TimeZone};

    fn ts(h: u32, m: u32) -> i64 {
        Local.from_local_datetime(&NaiveDate::from_ymd_opt(2026, 11, 28).unwrap().and_hms_opt(h, m, 0).unwrap()).earliest().unwrap().timestamp()
    }

    // Recorded shape: the layout of idea.log lines, with invented project names.
    const LOG: &str = "\
2026-11-28 09:00:01,111 [   100]   INFO - #c.i.o.p.i.ProjectManagerImpl - Project alpha was added to the list of open projects
2026-11-28 09:05:00,000 [   200]   INFO - #c.i.i.p.i.ProjectViewInitNotifier - Project View cached nodes loaded
2026-11-28 10:30:00,000 [   300]   INFO - #c.i.w.i.i.GlobalWorkspaceModel - Project alpha is removed from the list of initializing and open projects. Project is being disposed
2026-11-28 11:00:00,000 [   400]   INFO - #c.i.o.p.i.ProjectManagerImpl - Project beta was added to the list of open projects
2026-11-28 12:00:00,000 [   500]   INFO - #c.i.o.Other - something else
continuation line of a stack trace
";

    #[test]
    fn a_project_is_open_from_its_added_line_to_its_removed_line_or_the_logs_end() {
        let items = parse_log(LOG, "IntelliJIdea2026.3", ts(0, 0), ts(23, 59));
        let got: Vec<_> = items.iter().map(|i| (i.title.as_str(), i.start, i.end)).collect();
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got.contains(&("alpha", ts(9, 0) + 1, ts(10, 30))), "{got:?}");
        assert!(got.iter().any(|g| g.0 == "beta" && g.2 == ts(12, 0)), "still open: until the last line: {got:?}");
        assert!(parse_log(LOG, "x", ts(13, 0), ts(23, 0)).iter().all(|i| i.title != "alpha"), "closed before the window");
    }

    #[tokio::test]
    async fn the_collector_reads_logs_that_were_written_that_day_and_names_a_missing_folder() {
        let dir = tempfile::tempdir().unwrap();
        let sys = Sys { home: dir.path().into(), path: None, timeout: std::time::Duration::from_secs(1) };
        let cfg = TrackerSection::default();
        let ctx = Ctx { sys: &sys, cfg: &cfg, from: ts(0, 0), to: ts(23, 59) };
        assert!(matches!(collect(&ctx).await, Outcome::Unavailable(m) if m.contains("JetBrains")));
        let log = dir.path().join(".cache/JetBrains/IntelliJIdea2026.3/log");
        std::fs::create_dir_all(&log).unwrap();
        std::fs::write(log.join("idea.log"), LOG).unwrap();
        // The file was just written, so it is newer than the day's start only when the day is not in the future: use a window that includes now.
        let now = chrono::Utc::now().timestamp();
        let ctx = Ctx { from: ts(0, 0).min(now - 1), to: now + 100_000_000, ..ctx };
        let Outcome::Items(items) = collect(&ctx).await else { panic!("available") };
        assert!(items.iter().any(|i| i.title == "alpha" && i.detail == "IntelliJIdea2026.3"), "{items:?}");
    }
}
