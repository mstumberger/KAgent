//! Calls by microphone (time-tracker.md section 11.2): which program held a capture stream open, and for how long, from the audio server's
//! state (`pactl list source-outputs`, PipeWire's pulse layer). Never any audio. The server keeps no history, so this is sampled live,
//! once a minute while the tracker records, and the calls are stored as they are seen.

use std::collections::HashMap;

use super::{Ctx, Item, Outcome};
use crate::tracker::Tracker;

const SOURCE: &str = "microphone";
/// Seconds between two looks at the audio server.
pub const EVERY: i64 = 60;
/// Programs that look at a stream without being a call.
const SKIP: [&str; 3] = ["kagent", "peak detect", "pavucontrol"];

/// The programs with an open, running capture stream. `pactl list source-outputs` blocks: `Corked: no`, `application.name = "..."`,
/// `application.process.binary = "..."`, and `stream.monitor = "true"` for a level meter. From documentation, not recorded.
pub fn parse_holders(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for block in text.split("Source Output #").skip(1) {
        let value = |key: &str| block.lines().find_map(|l| l.trim().strip_prefix(key).and_then(|r| r.trim().strip_prefix('=')).map(|v| v.trim().trim_matches('"').to_string()));
        let corked = block.lines().any(|l| l.trim() == "Corked: yes");
        let monitor = value("stream.monitor").is_some_and(|v| v == "true");
        let name = value("application.name").or_else(|| value("application.process.binary")).unwrap_or_default();
        let lower = name.to_lowercase();
        if corked || monitor || name.is_empty() || SKIP.iter().any(|s| lower.contains(s)) || out.contains(&name) {
            continue;
        }
        out.push(name);
    }
    out
}

/// The calls that are open now: when each began.
#[derive(Debug, Default)]
pub struct MicState {
    open: HashMap<String, i64>,
    pub last_poll: i64,
}

impl MicState {
    /// The programs holding the microphone at `now`: the items to store (a call's end moves on at every look).
    pub fn observe(&mut self, now: i64, holders: &[String]) -> Vec<Item> {
        self.open.retain(|app, _| holders.contains(app));
        for h in holders {
            self.open.entry(h.clone()).or_insert(now);
        }
        let mut v: Vec<_> = self.open.iter().map(|(app, start)| Item::new(SOURCE, "call", format!("call:{app}:{start}"), *start, now, app.clone())).collect();
        v.sort_by_key(|i| i.start);
        v
    }

    /// The tracker stopped recording: no call is carried across the gap.
    pub fn close_all(&mut self) {
        self.open.clear();
    }
}

/// Whether the microphone can be read at all.
pub async fn collect(ctx: &Ctx<'_>) -> Outcome {
    if ctx.sys.which("pactl").is_none() {
        return Outcome::Unavailable("pactl is not installed (the PulseAudio or PipeWire command line tools)".into());
    }
    Outcome::Items(Vec::new())
}

impl Tracker {
    /// One look at the audio server, at most once a minute, while the tracker records. The calls it sees are stored after the pipeline.
    pub async fn poll_microphone(&self, now: i64, recording: bool) {
        let cfg = self.config();
        if !cfg.evidence.microphone {
            return;
        }
        if !recording {
            self.mic.lock().unwrap().close_all();
            return;
        }
        {
            let mut m = self.mic.lock().unwrap();
            if now - m.last_poll < EVERY {
                return;
            }
            m.last_poll = now;
        }
        let sys = self.sys.read().unwrap().with_timeout(cfg.evidence.timeout_sec);
        let Ok(text) = sys.run("pactl", &["list", "source-outputs"], None).await else { return };
        let items = self.mic.lock().unwrap().observe(now, &parse_holders(&text));
        let acts = self.store.between(now - 86_400, now + 1).unwrap_or_default();
        let (kept, _) = super::run::admit(items, &cfg, &acts, self.redact.as_ref());
        for i in kept {
            let day = chrono::Local.timestamp_opt(i.start, 0).single().map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
            let _ = self.store.upsert_evidence(&day, &i);
        }
    }
}

use chrono::TimeZone;

#[cfg(test)]
mod tests {
    use super::*;

    // From documentation, not recorded: the layout of `pactl list source-outputs`, invented programs.
    const OUT: &str = "Source Output #51\n\tDriver: PipeWire\n\tCorked: no\n\tProperties:\n\t\tapplication.name = \"Zoom\"\n\t\tapplication.process.binary = \"zoom\"\n\nSource Output #52\n\tCorked: yes\n\tProperties:\n\t\tapplication.name = \"Teams\"\n\nSource Output #53\n\tCorked: no\n\tProperties:\n\t\tapplication.name = \"Peak detect\"\n\t\tstream.monitor = \"true\"\n\nSource Output #54\n\tCorked: no\n\tProperties:\n\t\tapplication.process.binary = \"slack\"\n";

    #[test]
    fn running_capture_streams_of_real_programs() {
        assert_eq!(parse_holders(OUT), ["Zoom", "slack"], "a corked stream and a level meter are not a call");
        assert!(parse_holders("").is_empty());
    }

    #[test]
    fn a_call_begins_when_first_seen_grows_while_held_and_ends_when_gone() {
        let mut s = MicState::default();
        let z = vec!["Zoom".to_string()];
        assert_eq!(s.observe(1000, &z).iter().map(|i| (i.start, i.end)).collect::<Vec<_>>(), [(1000, 1000)]);
        let two = s.observe(1060, &z);
        assert_eq!((two[0].start, two[0].end, two[0].key.as_str()), (1000, 1060, "call:Zoom:1000"));
        assert!(s.observe(1120, &[]).is_empty());
        assert_eq!(s.observe(1180, &z)[0].start, 1180, "a new call is a new item");
        s.close_all();
        assert_eq!(s.observe(1240, &z)[0].start, 1240, "a gap in recording ends the call");
    }
}
