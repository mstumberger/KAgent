//! The day and the month as the Time view reads them (time-tracker.md section 12.6): the recorded blocks with their evidence, the planned
//! rows of the file, and the totals. Jira is not asked here (it has its own routes), so a Jira that is down never hides the day.

use chrono::{Datelike, NaiveDate};
use serde_json::{json, Value};

use super::{read, save, Loaded, Row};
use crate::tracker::jira::time::round_slots;
use crate::tracker::{day_bounds, Tracker};

fn secs(v: &Value) -> i64 {
    v["seconds"].as_i64().unwrap_or(0)
}

fn date_of(text: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| format!("date: YYYY-MM-DD, not '{text}'"))
}

impl Tracker {
    fn worklog_folder(&self) -> Option<std::path::PathBuf> {
        self.config().worklog.path()
    }

    /// The recorded work of a local day (not work, outside and excluded time left out), in seconds.
    fn recorded(&self, from: i64, to: i64) -> Result<i64, String> {
        Ok(self.day_blocks(from, to)?.iter().filter(|b| b["kind"] == "work" && b["notWork"] != true).map(secs).sum())
    }

    fn day_body(&self, date: NaiveDate, loaded: &Loaded) -> Result<Value, String> {
        let cfg = self.config();
        let text = date.format("%Y-%m-%d").to_string();
        let (_, from, to) = day_bounds(Some(&text))?;
        let mut blocks = self.day_blocks(from, to)?;
        let ev = self.evidence_view(Some(&text))?;
        for b in blocks.iter_mut().filter(|b| b["kind"] == "work") {
            b["roundedSeconds"] = json!(round_slots(secs(b), cfg.worklog.slot_min));
            let items = ev["blocks"].as_array().and_then(|l| l.iter().find(|e| e["start"] == b["start"] && e["end"] == b["end"])).map(|e| e["items"].clone());
            b["items"] = items.unwrap_or(json!([]));
        }
        let planned: i64 = loaded.file.rows.iter().map(Row::seconds).sum();
        let logged: i64 = loaded.file.rows.iter().filter(|r| r.logged()).map(Row::seconds).sum();
        let weekday = date.weekday().number_from_monday() as u8;
        Ok(json!({
            "date": text,
            "folder": {"set": self.worklog_folder().is_some(), "path": cfg.worklog.folder},
            "version": loaded.version,
            "exists": loaded.exists,
            "rows": loaded.file.rows,
            "blocks": blocks,
            "unplaced": ev["unplaced"],
            "recordedSeconds": self.recorded(from, to)?,
            "plannedSeconds": planned,
            "loggedInFileSeconds": logged,
            "targetSeconds": i64::from(cfg.worklog.target_min) * 60,
            "slotMin": cfg.worklog.slot_min,
            "workDay": cfg.work_days.contains(&weekday),
            "trackerOn": cfg.enabled,
            "logging": cfg.jira.logging,
            "dayCapSeconds": i64::from(cfg.jira.day_cap_min) * 60,
        }))
    }

    /// `GET /api/time/day`.
    pub fn time_day(&self, date: Option<&str>) -> Result<Value, String> {
        let (text, ..) = day_bounds(date)?;
        let date = date_of(&text)?;
        let loaded = match self.worklog_folder() {
            Some(folder) => read(&folder, date)?,
            None => Loaded { file: super::DayFile { date: text, rows: Vec::new(), extra: Default::default() }, version: "none".into(), exists: false },
        };
        self.day_body(date, &loaded)
    }

    /// `PUT /api/time/day`: `Err("conflict")` is the 409.
    pub fn time_save_day(&self, date: &str, version: &str, rows: Vec<Row>) -> Result<Value, String> {
        let folder = self.worklog_folder().ok_or("set the work log folder in Settings -> Time tracker -> Jira first")?;
        let date = date_of(date)?;
        let saved = save(&folder, date, version, rows)?;
        self.changed();
        self.day_body(date, &saved)
    }

    /// `GET /api/time/month?month=YYYY-MM`.
    pub fn time_month(&self, month: &str) -> Result<Value, String> {
        let first = NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d").map_err(|_| format!("month: YYYY-MM, not '{month}'"))?;
        let cfg = self.config();
        let folder = self.worklog_folder();
        let (mut days, mut totals) = (Vec::new(), (0i64, 0i64, 0i64, 0usize));
        let mut d = first;
        while d.month() == first.month() {
            let text = d.format("%Y-%m-%d").to_string();
            let (_, from, to) = day_bounds(Some(&text))?;
            let recorded = self.recorded(from, to)?;
            let rows = match &folder {
                Some(f) => read(f, d)?.file.rows,
                None => Vec::new(),
            };
            let planned: i64 = rows.iter().map(Row::seconds).sum();
            let logged: i64 = rows.iter().filter(|r| r.logged()).map(Row::seconds).sum();
            let unlogged = rows.iter().filter(|r| !r.logged()).count();
            days.push(json!({"date": text, "recordedSeconds": recorded, "plannedSeconds": planned, "loggedInFileSeconds": logged, "rows": rows.len(), "unloggedRows": unlogged, "workDay": cfg.work_days.contains(&(d.weekday().number_from_monday() as u8))}));
            totals = (totals.0 + recorded, totals.1 + planned, totals.2 + logged, totals.3 + unlogged);
            d = d.succ_opt().ok_or("no such day")?;
        }
        let work_days = days.iter().filter(|d| d["workDay"] == true).count() as i64;
        Ok(json!({
            "month": first.format("%Y-%m").to_string(),
            "folder": {"set": folder.is_some(), "path": cfg.worklog.folder},
            "days": days,
            "totals": {"recordedSeconds": totals.0, "plannedSeconds": totals.1, "loggedInFileSeconds": totals.2, "unloggedRows": totals.3, "targetSeconds": work_days * i64::from(cfg.worklog.target_min) * 60},
            "slotMin": cfg.worklog.slot_min,
            "targetSeconds": i64::from(cfg.worklog.target_min) * 60,
        }))
    }
}
