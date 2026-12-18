//! The current ticket, the switching question and the tickets of the day (time-tracker.md sections 5 and 6): the part of `Tracker` that
//! knows about tickets.

use kagent_core::protocol::{AgentEvent, NoticeAction};
use serde_json::{json, Value};

use super::attend::Out;
use super::attribution::{attribute, project_of, Decision};
use super::breaks::{Reminder, Reply, Rule};
use super::engine::Tick;
use super::switch::{Answer, Question, OPEN_SECS};
use super::{blocks, day_bounds, Kind, Tracker};
use crate::notify::Urgency;

const CURRENT: &str = "currentTicket";
const SINCE: &str = "currentSince";

/// A ticket key as the owner types it: `ka-31` is `KA-31`; anything else is refused.
pub fn clean_key(text: &str) -> Option<String> {
    let t = text.trim();
    let (word, number) = t.split_once('-')?;
    let ok = (2..=10).contains(&word.len()) && word.chars().next()?.is_ascii_alphabetic() && word.chars().all(|c| c.is_ascii_alphanumeric()) && (1..=6).contains(&number.len()) && number.chars().all(|c| c.is_ascii_digit());
    ok.then(|| format!("{}-{number}", word.to_uppercase()))
}

impl Tracker {
    /// The ticket the owner last confirmed, and since when.
    pub fn current(&self) -> Option<(String, i64)> {
        let key = self.store.meta(CURRENT)?;
        Some((key, self.store.meta(SINCE).and_then(|s| s.parse().ok()).unwrap_or(0)))
    }

    /// The owner sets the current ticket (`None` clears it).
    pub fn set_current(&self, key: Option<&str>) -> Result<(), String> {
        match key {
            Some(k) => {
                let k = clean_key(k).ok_or("a ticket key looks like KA-31 or CYB-1234")?;
                self.store.set_meta(CURRENT, Some(&k)).and_then(|_| self.store.set_meta(SINCE, Some(&chrono::Utc::now().timestamp().to_string()))).map_err(|e| e.to_string())?;
            }
            None => {
                self.store.set_meta(CURRENT, None).and_then(|_| self.store.set_meta(SINCE, None)).map_err(|e| e.to_string())?;
            }
        }
        self.changed();
        Ok(())
    }

    /// The open question, if any.
    pub fn question(&self) -> Option<Question> {
        self.attend.lock().unwrap().asker.pending.clone()
    }

    /// What a tick asks to be delivered: the question is a notice with three buttons and a desktop notification, and spoken only when the owner
    /// turned both of its switches (`notificationOnly` off, `spoken` on) and no call is detected.
    pub async fn deliver(&self, outs: Vec<Out>, tick: &Tick) {
        let cfg = self.config();
        for out in outs {
            let q = match out {
                Out::Ask(q) => q,
                Out::Remind(r) => {
                    self.remind(r, tick, &cfg).await;
                    continue;
                }
                Out::Review(day) => {
                    self.review_notice(day).await;
                    continue;
                }
            };
            let button = |label: &str, answer: &str| NoticeAction { label: label.into(), path: "/api/tracker/answer".into(), body: json!({"id": q.id, "answer": answer}) };
            let event = AgentEvent::keyed_notice("info", q.text.clone(), "tracker:switch").with_buttons(vec![button("Switch", "switch"), button("Stay", "stay"), button("Not work", "notwork")], OPEN_SECS as u64 * 1000);
            let _ = self.events.send(event);
            self.env.notify("KAgent", &format!("{} Answer in the KAgent window.", q.text), Urgency::Normal).await;
            if cfg.switch.spoken && !cfg.switch.notification_only && !tick.call {
                self.env.say(&q.text).await;
            }
            self.changed();
        }
    }

    /// A break reminder: a notice with Done, Snooze 10 min and Not now, a desktop notification, and spoken when the owner turned that on and no
    /// call is detected. Eyes is a quiet notice and a hint in the tray, never spoken. In a call it is quiet: no sound, never spoken.
    async fn remind(&self, r: Reminder, tick: &Tick, cfg: &super::settings::TrackerSection) {
        let key = format!("tracker:break:{}", r.rule.word());
        if r.rule == Rule::Eyes {
            let _ = self.events.send(AgentEvent::keyed_notice("info", r.text.clone(), key));
            *self.hint.lock().unwrap() = Some((r.text, chrono::Utc::now().timestamp() + 120));
            self.changed();
            return;
        }
        let button = |label: &str, reply: &str| NoticeAction { label: label.into(), path: "/api/tracker/reminder".into(), body: json!({"rule": r.rule.word(), "answer": reply}) };
        let event = AgentEvent::keyed_notice("info", r.text.clone(), key).with_buttons(vec![button("Done", "done"), button("Snooze 10 min", "snooze"), button("Not now", "notnow")], 120_000);
        let _ = self.events.send(event);
        self.env.notify("KAgent", &r.text, if tick.call { Urgency::Low } else { Urgency::Normal }).await;
        if cfg.breaks.spoken && !tick.call {
            self.env.say(&r.text).await;
        }
    }

    /// "Shall we go through today's hours?": one button that opens the Time view on the day (its path is a view, not a route: notices.md
    /// section 8), and a desktop notification. It never logs and is never spoken.
    async fn review_notice(&self, day: chrono::NaiveDate) {
        let text = "Shall we go through today's hours?";
        let open = NoticeAction { label: "Review the day".into(), path: "/time".into(), body: json!({"open": day.format("%Y-%m-%d").to_string()}) };
        let _ = self.events.send(AgentEvent::keyed_notice("info", text, "tracker:review").with_buttons(vec![open], 30 * 60 * 1000));
        self.env.notify("KAgent", &format!("{text} The Time view in KAgent has the day."), Urgency::Normal).await;
    }

    /// The owner answered a reminder.
    pub fn reply(&self, rule: &str, answer: &str) -> Result<Value, String> {
        let rule = Rule::parse(rule).ok_or("rule: stretch, lunch, eyes, endofday or overtime")?;
        let reply = Reply::parse(answer).ok_or("answer: done, snooze or notnow")?;
        self.attend.lock().unwrap().breaks.reply(rule, reply, chrono::Utc::now().timestamp(), chrono::Local::now().date_naive());
        Ok(json!({"rule": rule.word(), "answered": answer}))
    }

    /// The text the tray adds for a little while after the eyes reminder.
    pub fn hint(&self) -> Option<String> {
        let (text, until) = self.hint.lock().unwrap().clone()?;
        (chrono::Utc::now().timestamp() < until).then_some(text)
    }

    /// The owner answered the open question `id`.
    pub fn answer(&self, id: &str, answer: &str) -> Result<Value, String> {
        let answer = Answer::parse(answer).ok_or("answer: switch, stay or notwork")?;
        let q = self.attend.lock().unwrap().asker.take(id).ok_or("that question is not open any more")?;
        let current = self.current().map(|(k, _)| k);
        let ticket = match answer {
            Answer::Switch => q.ticket.clone(),
            Answer::Stay => current.clone().unwrap_or_else(|| "-".into()),
            Answer::NotWork => String::new(),
        };
        self.store.add_decision(&Decision { at: q.since, project: q.project.clone(), evidence: q.ticket.clone(), ticket }).map_err(|e| e.to_string())?;
        if answer == Answer::Switch {
            self.set_current(Some(&q.ticket))?;
        }
        self.changed();
        Ok(json!({"answered": id}))
    }

    /// The blocks of a day with their tickets: each as the block serializes, plus `ticket`, `source` and `notWork`.
    pub fn day_blocks(&self, from: i64, to: i64) -> Result<Vec<Value>, String> {
        let cfg = self.config();
        let activities = self.store.between(from, to).map_err(|e| e.to_string())?;
        let decisions = self.store.decisions(from - 86_400);
        let in_progress = |f: &str| self.env.in_progress(f);
        Ok(blocks::blocks(&activities, i64::from(cfg.block_gap_min) * 60, i64::from(cfg.min_block_min) * 60)
            .into_iter()
            .map(|b| {
                let a = if b.kind == Kind::Work { attribute(&b, &in_progress, &decisions) } else { Default::default() };
                let mut v = serde_json::to_value(&b).unwrap_or(Value::Null);
                v["ticket"] = a.ticket.map(Value::String).unwrap_or(Value::Null);
                v["source"] = a.source.map(|s| Value::String(s.word().into())).unwrap_or(Value::Null);
                v["notWork"] = Value::Bool(a.not_work);
                v["projectKey"] = Value::String(project_of(&b.folder, &b.project));
                v
            })
            .collect())
    }

    /// What one ticket got on a day (`YYYY-MM-DD`, none: today): the total and the blocks. No title.
    pub fn ticket_day(&self, key: &str, date: Option<&str>) -> Result<Value, String> {
        let key = clean_key(key).ok_or("a ticket key looks like KA-31")?;
        let (date, from, to) = day_bounds(date)?;
        let mine: Vec<Value> = self.day_blocks(from, to)?.into_iter().filter(|b| b["ticket"] == key.as_str()).map(|b| json!({"start": b["start"], "end": b["end"], "seconds": b["seconds"], "project": b["project"], "source": b["source"]})).collect();
        let seconds: i64 = mine.iter().filter_map(|b| b["seconds"].as_i64()).sum();
        Ok(json!({"key": key, "date": date, "seconds": seconds, "blocks": mine}))
    }
}
