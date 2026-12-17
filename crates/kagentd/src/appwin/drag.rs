//! The widget's drag in the daemon's own process (shell.md section 10.3): the logic, over a small trait so
//! it is tested without a display. `drag_x11.rs` is the X connection behind the trait.
//!
//! Per wake-up: every pending event is drained, the pointer is asked once, and ONE configure request is
//! sent (position, and size in the same request for a resize). No program is started and nothing sleeps
//! per step. The drag ends when the button is up, on the page's stop or when the window is gone; then
//! the rounded shape is put once, for the final geometry.

use super::{resized, DragKind, Geom, Mode};

/// The smallest size and the corner radius a drag of the window ends with (pure, tested): the widget's 240x280 and its rounded
/// corners; the frameless main window's 560x400 (a sane stored size, `layout.rs`) and the same corners (shell.md section 10.10).
pub fn limits(mode: Mode) -> ((u32, u32), u16) {
    match mode {
        Mode::Full => ((560, 400), super::RADIUS),
        _ => (super::COMPACT_MIN, super::RADIUS),
    }
}

/// The pointer in root coordinates, and whether the first button is still held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pointer {
    pub x: i32,
    pub y: i32,
    pub down: bool,
}

/// One event the X connection delivered while a drag runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The pointer moved (an XInput 2 raw motion).
    Motion,
    /// A button was released (an XInput 2 raw button release).
    Release,
    /// The page said stop (a client message to the drag's own window).
    Stop,
    /// An error about the dragged window (it is gone).
    WindowGone,
    /// Anything else.
    Other,
}

/// What a wake-up comes to, once every pending event is read (pure, tested).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Ask the pointer once and follow it.
    Query,
    Stop,
    Gone,
    /// Nothing to do: wait again.
    Wait,
}

/// Many events, one answer: a hundred motions are one query, a stop or a gone window wins.
pub fn settle(events: &[Event]) -> Next {
    if events.contains(&Event::WindowGone) {
        Next::Gone
    } else if events.contains(&Event::Stop) {
        Next::Stop
    } else if events.iter().any(|e| matches!(e, Event::Motion | Event::Release)) {
        Next::Query
    } else {
        Next::Wait
    }
}

/// What the drag loop needs from the X connection.
pub trait DragIo {
    /// Block until at least one event arrived, then read every pending one without blocking.
    /// `None`: the connection is gone.
    fn events(&mut self) -> Option<Vec<Event>>;
    /// The pointer now (one request). `None`: the connection is gone.
    fn pointer(&mut self) -> Option<Pointer>;
    /// One configure request for the window: position, and size when `resize`.
    fn configure(&mut self, g: Geom, resize: bool);
    /// Put the rounded shape once, for this size.
    fn round(&mut self, w: u32, h: u32);
}

/// The geometry a drag asks for, from the pointer's offset to its start (pure, tested).
#[derive(Debug, Clone)]
pub struct Drag {
    kind: DragKind,
    start: (i32, i32),
    g0: Geom,
    min: (u32, u32),
    last: Geom,
}

impl Drag {
    pub fn new(kind: DragKind, start: (i32, i32), g0: Geom, min: (u32, u32)) -> Self {
        Self { kind, start, g0, min, last: g0 }
    }

    /// The new geometry for a pointer position; `None` when it is the one asked for last.
    pub fn step(&mut self, x: i32, y: i32) -> Option<Geom> {
        let (dx, dy) = (x - self.start.0, y - self.start.1);
        let g = match self.kind {
            DragKind::Move => Geom { x: self.g0.x + dx, y: self.g0.y + dy, ..self.g0 },
            DragKind::Resize { .. } => resized(self.g0, dx, dy, self.kind, self.min),
        };
        (g != self.last).then(|| {
            self.last = g;
            g
        })
    }

    pub fn last(&self) -> Geom {
        self.last
    }

    pub fn resizes(&self) -> bool {
        matches!(self.kind, DragKind::Resize { .. })
    }
}

/// How a drag ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    /// The button is up or the page said stop: the window is at this geometry and round again.
    Done(Geom),
    /// The window or the connection is gone: nothing was put.
    Gone,
}

/// Follow the pointer until the drag ends. The first pointer is read at once: a click shorter than
/// the way here has already ended.
pub fn run(io: &mut impl DragIo, mut drag: Drag) -> Outcome {
    let mut next = Next::Query;
    loop {
        match next {
            Next::Gone => return Outcome::Gone,
            Next::Stop => break,
            Next::Query => {
                let Some(p) = io.pointer() else { return Outcome::Gone };
                if let Some(g) = drag.step(p.x, p.y) {
                    io.configure(g, drag.resizes());
                }
                if !p.down {
                    break;
                }
            }
            Next::Wait => {}
        }
        next = match io.events() {
            Some(evs) => settle(&evs),
            None => return Outcome::Gone,
        };
    }
    let g = drag.last();
    io.round(g.w, g.h);
    Outcome::Done(g)
}

#[cfg(test)]
#[path = "drag_tests.rs"]
mod tests;
