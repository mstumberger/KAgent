//! Show only what is ready (shell.md section 10.8, W2). The window is mapped invisible (opacity 0); the page says `ready`
//! after its first real paint, or after the paint of a new layout, and the window is made visible. A timeout shows it anyway,
//! so a page that never says it cannot leave an invisible window. This file is the pure state machine; the clock is passed in.

use std::time::{Duration, Instant};

/// How long the window may stay invisible after it was seen.
pub const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Default)]
pub struct Gate {
    held: Option<Held>,
}

#[derive(Debug)]
struct Held {
    ready: bool,
    /// The layout this hold waits for (a switch of a running window); `None`: a ready of any layout opens it.
    want: Option<super::Mode>,
    /// Starts when the window is seen (a browser that takes seconds to map is not timed out before it exists).
    deadline: Option<Instant>,
}

/// What the waiting task does next.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing is held.
    Idle,
    /// Make the window visible now.
    Show,
    /// Wait this long (or for the page's ready); `None`: the window is not seen yet.
    Wait(Option<Duration>),
}

impl Gate {
    /// The window is about to be (or is) invisible until the page is ready.
    pub fn hold(&mut self) {
        self.held = Some(Held { ready: false, want: None, deadline: None });
    }

    /// `hold`, for a switch to `mode`: only a ready that names that layout (or none) opens it. A ready of the switch before, late,
    /// painted the other layout and says nothing of this one (shell.md section 10.14).
    pub fn hold_for(&mut self, mode: super::Mode) {
        self.held = Some(Held { ready: false, want: Some(mode), deadline: None });
    }

    /// The window exists: the timeout counts from now (once).
    pub fn seen(&mut self, now: Instant) {
        if let Some(h) = self.held.as_mut() {
            h.deadline.get_or_insert(now + TIMEOUT);
        }
    }

    /// The page says it painted `layout` (`None`: an older page, or the browser's window: any hold is opened, as before). A ready of
    /// another layout than the one waited for is dropped and answers false.
    pub fn ready_layout(&mut self, layout: Option<super::Mode>) -> bool {
        match self.held.as_mut() {
            Some(h) if layout.is_some() && h.want.is_some() && h.want != layout => false,
            Some(h) => {
                h.ready = true;
                true
            }
            None => false,
        }
    }

    /// Nothing is held any more (the window was shown, hidden or closed).
    pub fn open(&mut self) {
        self.held = None;
    }

    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    pub fn step(&self, now: Instant) -> Step {
        match &self.held {
            None => Step::Idle,
            Some(h) if h.ready => Step::Show,
            Some(Held { deadline: Some(d), .. }) if *d <= now => Step::Show,
            Some(Held { deadline: Some(d), .. }) => Step::Wait(Some(*d - now)),
            Some(_) => Step::Wait(None),
        }
    }
}

#[cfg(test)]
#[path = "ready_tests.rs"]
mod tests;
