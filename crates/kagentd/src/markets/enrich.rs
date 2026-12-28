//! After the events are made: the tape, and a model's label for those that matter (markets.md section 6), then the urgency again.
//! A model is asked only for an event that touches the watchlist or has a severe type, at most 10 a pass, and never for a price event.

use super::classify::{parse, prompt};
use super::decision::label;
use super::pipeline::rate;
use super::tape::{measure, note};
use super::types::{is_severe, Event, Opinion};
use super::Markets;

/// Events a pass asks a model about, at most.
const MAX_ASKED: usize = 10;

impl Markets {
    /// The `Tape:` lines of an event: one per matched asset that has quotes.
    pub fn tape_lines(&self, e: &Event, now: i64) -> Vec<String> {
        let severe = e.kinds().iter().any(|k| is_severe(k));
        e.assets
            .iter()
            .map(|t| {
                let quotes: Vec<(i64, f64)> = self.store.quotes_since(t, now - 48 * 3600).iter().map(|q| (q.ts, q.price)).collect();
                note(&measure(t, &quotes, now), severe)
            })
            .collect()
    }

    /// Tape and label for the events `ids`; each is rated again and saved.
    pub async fn enrich(&self, ids: &[String]) {
        let cfg = self.config();
        let now = self.clock.now();
        let tickers: Vec<String> = self.watchlist().assets.iter().map(|a| a.ticker.clone()).collect();
        let mut asked = 0;
        // After the first failure of a model in this pass it is not asked again: one stall costs one limit, not ten.
        let mut failed = false;
        // The same for the decision model: after its first failure the pass goes on with the chat path only.
        let mut decision_failed = false;
        for id in ids {
            let Some(mut e) = self.store.event(id) else { continue };
            if e.kind != "news" {
                continue;
            }
            e.numbers.retain(|n| !n.starts_with("Tape: "));
            let lines = self.tape_lines(&e, now);
            e.numbers.extend(lines);
            let matters = !e.assets.is_empty() || !e.classes.is_empty() || e.kinds().iter().any(|k| is_severe(k));
            if e.opinion.is_none() && matters && asked < MAX_ASKED && !failed {
                let mut decided = None;
                if let Some(port) = self.decision.get().filter(|_| !decision_failed) {
                    match label(port.as_ref(), &e.title, &tickers, &cfg).await {
                        Ok(o) => decided = o,
                        Err(why) => {
                            decision_failed = true;
                            self.decision_log.warn(now, &why);
                        }
                    }
                }
                if let Some(o) = decided {
                    asked += 1;
                    keep(&mut e, o);
                } else if let Some(model) = self.model.get() {
                    asked += 1;
                    match model.ask(&prompt(&e.title), &cfg).await {
                        Ok(Some((text, by))) => {
                            if let Some(o) = parse(&text, &tickers, &by) {
                                keep(&mut e, o);
                            } else {
                                e.numbers.push("Not classified: the model's answer could not be read; the rules of the table used what the words show.".into());
                            }
                        }
                        Ok(None) => {}
                        Err(why) => {
                            failed = true;
                            tracing::info!("markets: a headline was not classified, no more are asked in this pass: {why}");
                        }
                    }
                }
            }
            rate(&mut e, &cfg.rules, now);
            let _ = self.store.save_event(&e);
        }
    }
}

/// The label on the event, with the assets the model named.
fn keep(e: &mut Event, o: Opinion) {
    for a in &o.assets {
        if !e.assets.contains(a) {
            e.assets.push(a.clone());
        }
    }
    e.opinion = Some(o);
}
