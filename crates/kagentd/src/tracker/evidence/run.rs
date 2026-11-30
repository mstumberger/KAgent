//! The pipeline of evidence (time-tracker.md section 11.1) and the `Tracker` calls that run it and read it back.

use chrono::{Local, TimeZone};
use serde_json::{json, Value};

use super::clean::{clean, clean_url};
use super::join::{place, Span};
use super::settings::EvidenceSection;
use super::store::RunRow;
use super::{collect, Ctx, Item, Outcome, COLLECTORS};
use crate::tracker::engine::State;
use crate::tracker::scope::{in_hours, matches_any, under_a_root, work_roots};
use crate::tracker::settings::TrackerSection;
use crate::tracker::{day_bounds, Activity, Kind, Tracker};

/// Why a run did not start.
#[derive(Debug)]
pub enum RunError {
    Bad(String),
    Refused(String),
}

/// What of `items` may be stored, cleaned, and whether the limit cut some. Everything a collector found passes here: the hours (a time
/// inside the work hours or covered by a work activity), an excluded activity's time, the work folders, the exclusion lists, the
/// redaction and the size limits.
pub fn admit(items: Vec<Item>, cfg: &TrackerSection, acts: &[Activity], redact: &(dyn Fn(&str) -> String + Sync)) -> (Vec<Item>, bool) {
    let roots = work_roots(cfg);
    let covered = |t: i64, kind: Kind| acts.iter().any(|a| a.kind == kind && a.start <= t && t <= a.end);
    let mut kept: Vec<Item> = items
        .into_iter()
        .filter(|i| {
            let local = Local.timestamp_opt(i.start, 0).single().map(|d| d.naive_local());
            let hours = local.is_some_and(|l| in_hours(cfg, l)) || covered(i.start, Kind::Work);
            let in_scope = i.folder.is_empty() || roots.is_empty() || under_a_root(&i.folder, &roots);
            let text = format!("{}\n{}\n{}", i.title, i.detail, i.folder);
            let private = !matches!(i.source.as_str(), "git" | "gh") && (matches_any(&cfg.exclude_titles, &text) || matches_any(&cfg.exclude_apps, &text));
            hours && in_scope && !private && !covered(i.start, Kind::Excluded)
        })
        .map(|mut i| {
            i.title = clean(&i.title, 160, redact);
            i.detail = if i.kind == "page" { clean_url(&i.detail, 300, redact) } else { clean(&i.detail, 300, redact) };
            i.folder = clean(&i.folder, 300, redact);
            i
        })
        .collect();
    kept.sort_by_key(|i| (i.start, i.key.clone()));
    let cut = kept.len() > cfg.evidence.max_items as usize;
    kept.truncate(cfg.evidence.max_items as usize);
    (kept, cut)
}

fn row(source: &str, status: &str, note: &str, count: usize, truncated: bool) -> RunRow {
    RunRow { source: source.into(), at: chrono::Utc::now().timestamp(), status: status.into(), note: note.into(), count, truncated }
}

impl Tracker {
    /// Replaces the machine the collectors read (the tests give a temporary home and `PATH`).
    pub fn set_sys(&self, sys: super::sys::Sys) {
        *self.sys.write().unwrap() = sys;
    }

    /// Runs the collectors that are on for a day (none: today) and returns the day's evidence as `evidence_view` does.
    pub async fn collect_evidence(&self, date: Option<&str>) -> Result<Value, RunError> {
        let cfg = self.config();
        let (day, from, to) = day_bounds(date).map_err(RunError::Bad)?;
        if !cfg.enabled {
            return Err(RunError::Refused("the time tracker is off: switch it on in Settings -> Time tracker".into()));
        }
        if self.state() == State::Paused {
            return Err(RunError::Refused("the time tracker is paused: resume it first".into()));
        }
        let sys = self.sys.read().unwrap().with_timeout(cfg.evidence.timeout_sec);
        let acts = self.store.between(from, to).unwrap_or_default();
        let ctx = Ctx { sys: &sys, cfg: &cfg, from, to };
        for (name, _) in COLLECTORS {
            if !cfg.evidence.on(name) {
                continue;
            }
            let outcome = collect(name, &ctx).await;
            let saved = match outcome {
                Outcome::Unavailable(why) => self.store.replace_evidence(&day, &row(name, "notAvailable", &why, 0, false), &self.live_or_none(name, &day)),
                Outcome::Items(_) if name == "microphone" => {
                    let n = self.store.evidence(&day).iter().filter(|i| i.source == name).count();
                    self.store.record_run(&day, &row(name, "ok", "collected live while the tracker records", n, false))
                }
                Outcome::Items(items) => {
                    let (kept, cut) = admit(items, &cfg, &acts, self.redact.as_ref());
                    let note = if cut { format!("cut at {}", cfg.evidence.max_items) } else { String::new() };
                    self.store.replace_evidence(&day, &row(name, "ok", &note, kept.len(), cut), &kept)
                }
            };
            if let Err(e) = saved {
                tracing::warn!("evidence {name}: {e:#}");
            }
        }
        self.changed();
        self.evidence_view(Some(&day)).map_err(RunError::Bad)
    }

    /// The items already kept for a collector that is filled live: not replaced by a run that found its source missing.
    fn live_or_none(&self, name: &str, day: &str) -> Vec<Item> {
        if name == "microphone" {
            self.store.evidence(day).into_iter().filter(|i| i.source == name).collect()
        } else {
            Vec::new()
        }
    }

    /// The day's evidence for the owner's screen: the state of each collector, the items joined to the day's blocks, and the rest.
    pub fn evidence_view(&self, date: Option<&str>) -> Result<Value, String> {
        let cfg = self.config();
        let (day, from, to) = day_bounds(date)?;
        let runs = self.store.evidence_runs(&day);
        let items = self.store.evidence(&day);
        let collectors: Vec<Value> = COLLECTORS
            .iter()
            .map(|(name, what)| {
                let on = cfg.evidence.on(name);
                let r = runs.iter().find(|r| r.source == *name);
                let status = if !on { "off" } else { r.map_or("notRun", |r| r.status.as_str()) };
                json!({"name": name, "reads": what, "on": on, "status": status, "note": r.map_or("", |r| r.note.as_str()), "at": r.map(|r| r.at), "count": r.filter(|r| r.status == "ok").map(|r| r.count), "truncated": r.is_some_and(|r| r.truncated)})
            })
            .collect();
        let blocks: Vec<Value> = self.day_blocks(from, to)?.into_iter().filter(|b| b["kind"] == "work").collect();
        let spans: Vec<Span> = blocks.iter().map(|b| Span { start: b["start"].as_i64().unwrap_or(0), end: b["end"].as_i64().unwrap_or(0), folder: b["folder"].as_str().unwrap_or("").to_string() }).collect();
        let at = place(&items, &spans, i64::from(cfg.block_gap_min) * 60);
        let mut per: Vec<Vec<&Item>> = vec![Vec::new(); blocks.len()];
        let mut unplaced: Vec<&Item> = Vec::new();
        for (item, p) in items.iter().zip(at) {
            match p {
                Some(n) => per[n].push(item),
                None => unplaced.push(item),
            }
        }
        let shown: Vec<Value> = blocks
            .iter()
            .zip(per)
            .map(|(b, its)| json!({"start": b["start"], "end": b["end"], "project": b["project"], "folder": b["folder"], "ticket": b["ticket"], "items": its}))
            .collect();
        Ok(json!({"date": day, "collectors": collectors, "blocks": shown, "unplaced": unplaced}))
    }

    /// Deletes a day's evidence (none: today).
    pub fn delete_evidence(&self, date: Option<&str>) -> Result<Value, String> {
        let (day, ..) = day_bounds(date)?;
        let n = self.store.delete_evidence_day(&day).map_err(|e| e.to_string())?;
        self.changed();
        Ok(json!({"date": day, "deleted": n}))
    }
}

impl EvidenceSection {
    /// The names of the collectors that are on.
    pub fn names_on(&self) -> Vec<&'static str> {
        COLLECTORS.iter().map(|(n, _)| *n).filter(|n| self.on(n)).collect()
    }
}
