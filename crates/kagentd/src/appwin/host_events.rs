//! What the Tauri host writes on its standard output (shell.md section 10.13), read by the daemon. The host is a program of its
//! own and what it writes is checked like any input: a line is bounded, an unknown line is ignored, the numbers of a place are in
//! range and for the mode the daemon is in, and the rate is bounded. Nothing of a line is logged: the host's lines never hold an
//! address or a ticket, and a daemon that never quotes them cannot leak one.

use std::sync::Arc;
use std::time::Instant;

use serde::Deserialize;
use tokio::io::{AsyncBufRead, AsyncBufReadExt};

use super::{sane_compact, sane_full, AppWindows, Geom, Mode};

/// The longest line that is read; a longer one is dropped to its end.
pub const MAX_LINE: usize = 4096;
/// Coordinates beyond this are not a place (a screen wall of many monitors is a few tens of thousands of pixels).
const COORD: i64 = 100_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HostEvent {
    Opened,
    /// The window manager's close (Alt+F4): the host hid the window.
    CloseRequested,
    Place { mode: Mode, geom: Geom, maximized: bool },
    /// An unknown, malformed or out of range line (and `permission` and `error`, which the daemon does not act on).
    Ignored,
}

#[derive(Deserialize)]
struct Raw {
    ev: String,
    mode: Option<String>,
    x: Option<i64>,
    y: Option<i64>,
    w: Option<i64>,
    h: Option<i64>,
    #[serde(default)]
    maximized: bool,
}

/// One line of the host's output as an event (pure, tested). Never fails: what is not understood is `Ignored`.
pub fn parse(line: &[u8]) -> HostEvent {
    let Ok(raw) = serde_json::from_slice::<Raw>(line) else { return HostEvent::Ignored };
    match raw.ev.as_str() {
        "opened" => HostEvent::Opened,
        "closeRequested" => HostEvent::CloseRequested,
        "place" => place(&raw).unwrap_or(HostEvent::Ignored),
        _ => HostEvent::Ignored,
    }
}

fn place(raw: &Raw) -> Option<HostEvent> {
    let mode = match raw.mode.as_deref()? {
        "compact" => Mode::Compact,
        "full" => Mode::Full,
        _ => return None,
    };
    let (x, y, w, h) = (raw.x?, raw.y?, raw.w?, raw.h?);
    if !(-COORD..=COORD).contains(&x) || !(-COORD..=COORD).contains(&y) || !(1..=16_000).contains(&w) || !(1..=16_000).contains(&h) {
        return None;
    }
    let geom = Geom { x: x as i32, y: y as i32, w: w as u32, h: h as u32 };
    let sane = if mode == Mode::Compact { sane_compact(&geom) } else { sane_full(&geom) };
    // A maximized window's size is the screen's: it is told (the daemon keeps the flag) but never kept as the place.
    (sane || raw.maximized).then_some(HostEvent::Place { mode, geom, maximized: raw.maximized })
}

/// A bucket that holds `cap` events and gets `per_sec` more every second (the injected clock makes it testable).
pub struct Limiter {
    tokens: f64,
    last: Instant,
    cap: f64,
    per_sec: f64,
}

impl Limiter {
    pub fn new(cap: u32, per_sec: u32, now: Instant) -> Self {
        Self { tokens: cap as f64, last: now, cap: cap as f64, per_sec: per_sec as f64 }
    }

    pub fn allow(&mut self, now: Instant) -> bool {
        let dt = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + dt * self.per_sec).min(self.cap);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// What a line read gave.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    /// A whole line, in the buffer.
    Got,
    /// A line over `MAX_LINE`: dropped to its end, the buffer is empty.
    TooLong,
    End,
}

/// The next line of `r` into `buf`, never holding more than `max` bytes of it (a host that writes without a newline cannot grow the
/// daemon). Tested with a reader that has no end of line.
pub async fn read_line<R: AsyncBufRead + Unpin>(r: &mut R, buf: &mut Vec<u8>, max: usize) -> std::io::Result<Line> {
    buf.clear();
    let mut over = false;
    let mut any = false;
    loop {
        let chunk = r.fill_buf().await?;
        if chunk.is_empty() {
            return Ok(if !any { Line::End } else if over { Line::TooLong } else { Line::Got });
        }
        any = true;
        let (take, done) = match chunk.iter().position(|b| *b == b'\n') {
            Some(i) => (i, true),
            None => (chunk.len(), false),
        };
        if !over {
            if buf.len() + take > max {
                over = true;
                buf.clear();
            } else {
                buf.extend_from_slice(&chunk[..take]);
            }
        }
        r.consume(take + usize::from(done));
        if done {
            return Ok(if over { Line::TooLong } else { Line::Got });
        }
    }
}

impl AppWindows {
    /// Hand the host's output to this window's reader: called once at the start of the daemon (`Arc` because the reader outlives
    /// the call that starts a host).
    pub fn watch_host(self: &Arc<Self>) {
        let _ = self.me.set(Arc::downgrade(self));
    }

    /// Read the host's standard output until it ends. `gen` names this host: a reader of a host that was replaced does nothing.
    pub(super) fn pump(self: &Arc<Self>, gen: u64, out: tokio::process::ChildStdout) {
        let this = self.clone();
        tokio::spawn(async move {
            let mut r = tokio::io::BufReader::with_capacity(MAX_LINE, out);
            let mut buf = Vec::with_capacity(512);
            let mut limit = Limiter::new(20, 10, Instant::now());
            loop {
                match read_line(&mut r, &mut buf, MAX_LINE).await {
                    Ok(Line::Got) => {
                        if limit.allow(Instant::now()) {
                            this.on_event(gen, parse(&buf)).await;
                        }
                    }
                    Ok(Line::TooLong) => {}
                    Ok(Line::End) | Err(_) => break,
                }
            }
            this.host_ended(gen).await;
        });
    }

    async fn on_event(self: &Arc<Self>, gen: u64, ev: HostEvent) {
        if self.host_gen.load(std::sync::atomic::Ordering::SeqCst) != gen {
            return;
        }
        match ev {
            HostEvent::Place { mode, geom, maximized } => self.keep_place(mode, geom, maximized),
            HostEvent::CloseRequested => {
                // The host hid the window itself: the daemon's mode follows (the count to the end of the host starts).
                if self.current_mode() != Mode::Hidden {
                    let _ = self.set_mode(Mode::Hidden).await;
                }
            }
            HostEvent::Opened | HostEvent::Ignored => {}
        }
    }

    /// The owner moved or resized the window: it is the place of the mode it is in (shell.md section 10.13). A report for another
    /// mode than the daemon's is late (a switch is on its way) and is dropped.
    pub(super) fn keep_place(&self, mode: Mode, geom: Geom, maximized: bool) {
        if mode != self.current_mode() {
            return;
        }
        if mode == Mode::Full {
            self.set_maximized(maximized);
        }
        if maximized {
            return;
        }
        let saved = self.saved();
        let slot = if mode == Mode::Compact { saved.compact } else { saved.full };
        if slot == Some(geom) {
            return;
        }
        self.save(|s| if mode == Mode::Compact { s.compact = Some(geom) } else { s.full = Some(geom) });
    }
}

#[cfg(test)]
#[path = "host_events_tests.rs"]
mod tests;
