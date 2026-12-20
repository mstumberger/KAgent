//! The playback side of a daemon session: the pacing (at most 200 ms queued in the player's pipe), the flush on a barge-in, and the
//! report of when the playback began and ended, counted the way the page counts (`web/src/voice/live.ts`): `chunk` is the number of
//! `audio` messages the engine had sent by then.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::{sleep, Instant};

use super::Sink;
use crate::live::peer::PeerMsg;

/// At most this much audio is queued in the player's pipe after a write.
pub const AHEAD: Duration = Duration::from_millis(200);

/// The length of `samples` at `rate`.
pub fn length(samples: usize, rate: u32) -> Duration {
    Duration::from_micros(samples as u64 * 1_000_000 / u64::from(rate.max(1)))
}

/// When the audio handed to the player ends, and how long to wait before the next slice may be written.
#[derive(Debug, Default)]
pub struct Pacer {
    until: Option<Instant>,
}

impl Pacer {
    /// How long to wait before writing a slice of `slice` so that no more than `AHEAD` is queued after it.
    pub fn delay(&self, now: Instant, slice: Duration) -> Duration {
        let ahead = self.until.map(|u| u.saturating_duration_since(now)).unwrap_or_default();
        (ahead + slice).saturating_sub(AHEAD)
    }
    /// A slice of `slice` was written at `now`.
    pub fn wrote(&mut self, now: Instant, slice: Duration) {
        let from = self.until.filter(|u| *u > now).unwrap_or(now);
        self.until = Some(from + slice);
    }
    pub fn playing(&self, now: Instant) -> bool {
        self.until.is_some_and(|u| u > now)
    }
    pub fn until(&self) -> Option<Instant> {
        self.until
    }
    pub fn reset(&mut self) {
        self.until = None;
    }
}

/// What the player is told.
#[derive(Debug)]
pub enum Cmd {
    Play { pcm: Vec<i16>, rate: u32 },
    /// A barge-in or a stop: what is queued and what plays is dropped.
    Flush,
}

/// What the capture side reads to know KAgent speaks (the half-duplex gate): when the audio handed over so far ends.
#[derive(Debug, Default)]
pub struct Speaking(Mutex<Option<Instant>>);

impl Speaking {
    pub fn set(&self, until: Option<Instant>) {
        *self.0.lock().unwrap() = until;
    }
    /// Audio plays, or played within `tail` of `now`.
    pub fn at(&self, now: Instant, tail: Duration) -> bool {
        self.0.lock().unwrap().is_some_and(|u| now < u + tail)
    }
}

/// Run the player until `rx` closes: writes slices to `sink` in time, tells `events` when the playback started and ended, and says
/// the sink's failure once in `faults` (the session ends with it).
pub async fn run(mut sink: Box<dyn Sink>, mut rx: mpsc::UnboundedReceiver<Cmd>, events: mpsc::UnboundedSender<PeerMsg>, faults: mpsc::UnboundedSender<String>, speaking: Arc<Speaking>) {
    let mut pending: VecDeque<(Vec<i16>, u32)> = VecDeque::new();
    let mut pacer = Pacer::default();
    let mut chunks = 0u64;
    let mut announced = false;
    loop {
        let now = Instant::now();
        let write_in = pending.front().map(|(s, r)| pacer.delay(now, length(s.len(), *r)));
        let end_at = if announced && pending.is_empty() { pacer.until() } else { None };
        tokio::select! {
            cmd = rx.recv() => match cmd {
                None => break,
                Some(Cmd::Play { pcm, rate }) => {
                    chunks += 1;
                    if !announced && !pacer.playing(Instant::now()) {
                        announced = true;
                        let _ = events.send(PeerMsg::Playback { started: true, chunk: Some(chunks) });
                    }
                    // Slices of 100 ms: a flush loses little and the queue stays short.
                    let slice = (rate.max(10) / 10) as usize;
                    let queued = pacer.until().map(|u| u.max(Instant::now())).unwrap_or_else(Instant::now) + pending.iter().map(|(s, r)| length(s.len(), *r)).sum::<Duration>() + length(pcm.len(), rate);
                    speaking.set(Some(queued));
                    pending.extend(pcm.chunks(slice).map(|c| (c.to_vec(), rate)));
                }
                Some(Cmd::Flush) => {
                    pending.clear();
                    pacer.reset();
                    announced = false;
                    speaking.set(Some(Instant::now()));
                    sink.flush().await;
                }
            },
            _ = sleep(write_in.unwrap_or_default()), if write_in.is_some() => {
                let Some((pcm, rate)) = pending.pop_front() else { continue };
                if let Err(e) = sink.write(&pcm, rate).await {
                    let _ = faults.send(e);
                    break;
                }
                pacer.wrote(Instant::now(), length(pcm.len(), rate));
            }
            _ = tokio::time::sleep_until(end_at.unwrap_or_else(Instant::now)), if end_at.is_some() => {
                announced = false;
                let _ = events.send(PeerMsg::Playback { started: false, chunk: Some(chunks) });
            }
        }
    }
    sink.close().await;
}
