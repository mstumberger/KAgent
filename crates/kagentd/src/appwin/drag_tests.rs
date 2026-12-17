use std::collections::VecDeque;

use super::*;

/// A scripted X connection: each wake-up delivers a batch of events and the pointer after it.
struct Fake {
    pointer: Pointer,
    batches: VecDeque<(Vec<Event>, Pointer)>,
    pointer_reads: usize,
    configures: Vec<(Geom, bool)>,
    rounds: Vec<(u32, u32)>,
    waits: usize,
}

impl Fake {
    fn new(start: Pointer, batches: Vec<(Vec<Event>, Pointer)>) -> Self {
        Self { pointer: start, batches: batches.into(), pointer_reads: 0, configures: vec![], rounds: vec![], waits: 0 }
    }
}

impl DragIo for Fake {
    fn events(&mut self) -> Option<Vec<Event>> {
        self.waits += 1;
        let (evs, p) = self.batches.pop_front()?;
        self.pointer = p;
        Some(evs)
    }
    fn pointer(&mut self) -> Option<Pointer> {
        self.pointer_reads += 1;
        Some(self.pointer)
    }
    fn configure(&mut self, g: Geom, resize: bool) {
        self.configures.push((g, resize));
    }
    fn round(&mut self, w: u32, h: u32) {
        self.rounds.push((w, h));
    }
}

const G0: Geom = Geom { x: 1000, y: 600, w: 340, h: 460 };
const fn at(x: i32, y: i32, down: bool) -> Pointer {
    Pointer { x, y, down }
}

#[test]
fn many_motions_are_one_request() {
    assert_eq!(settle(&[Event::Motion; 100]), Next::Query);
    assert_eq!(settle(&[Event::Motion, Event::Stop, Event::Motion]), Next::Stop, "a stop wins");
    assert_eq!(settle(&[Event::Motion, Event::WindowGone]), Next::Gone);
    assert_eq!(settle(&[Event::Other]), Next::Wait);
    let mut io = Fake::new(at(10, 10, true), vec![(vec![Event::Motion; 40], at(30, 25, true)), (vec![Event::Motion; 7], at(31, 25, true)), (vec![Event::Release], at(31, 25, false))]);
    let out = run(&mut io, Drag::new(DragKind::Move, (10, 10), G0, (240, 280)));
    assert_eq!(io.configures, vec![(Geom { x: 1020, y: 615, ..G0 }, false), (Geom { x: 1021, y: 615, ..G0 }, false)], "47 motions, two requests");
    assert_eq!(io.pointer_reads, 4, "one pointer read at the start and one per wake-up");
    assert_eq!(out, Outcome::Done(Geom { x: 1021, y: 615, ..G0 }));
}

#[test]
fn the_shape_is_put_once_for_the_final_geometry() {
    let mut io = Fake::new(at(0, 0, true), vec![(vec![Event::Motion], at(5, 5, true)), (vec![Event::Motion], at(9, 2, true)), (vec![Event::Release], at(9, 2, false))]);
    run(&mut io, Drag::new(DragKind::Move, (0, 0), G0, (240, 280)));
    assert_eq!(io.rounds, vec![(340, 460)], "nothing while it moves, once at rest");
    // A resize: the final size, not the first one.
    let mut io = Fake::new(at(0, 0, true), vec![(vec![Event::Motion], at(20, 30, true)), (vec![Event::Motion], at(60, 40, true)), (vec![Event::Release], at(60, 40, false))]);
    let out = run(&mut io, Drag::new(DragKind::resize_from("se"), (0, 0), G0, (240, 280)));
    assert_eq!(io.rounds, vec![(400, 500)]);
    assert_eq!(out, Outcome::Done(Geom { w: 400, h: 500, ..G0 }));
}

#[test]
fn a_resize_from_the_top_left_is_one_request() {
    let mut io = Fake::new(at(0, 0, true), vec![(vec![Event::Motion; 3], at(-30, -20, true)), (vec![Event::Release], at(-30, -20, false))]);
    run(&mut io, Drag::new(DragKind::resize_from("nw"), (0, 0), G0, (240, 280)));
    assert_eq!(io.configures, vec![(Geom { x: 970, y: 580, w: 370, h: 480 }, true)], "position and size together");
    // Clamped at the widget's minimum.
    let mut io = Fake::new(at(0, 0, true), vec![(vec![Event::Motion], at(-500, -500, true)), (vec![Event::Release], at(-500, -500, false))]);
    run(&mut io, Drag::new(DragKind::resize_from("se"), (0, 0), G0, (240, 280)));
    assert_eq!(io.configures[0].0, Geom { w: 240, h: 280, ..G0 });
}

#[test]
fn the_drag_ends_when_the_button_is_up_or_on_stop() {
    // The page's pointer-up was lost: the pointer says the button is up, the drag ends anyway.
    let mut io = Fake::new(at(0, 0, true), vec![(vec![Event::Motion], at(4, 4, false)), (vec![Event::Motion], at(50, 50, false))]);
    assert_eq!(run(&mut io, Drag::new(DragKind::Move, (0, 0), G0, (240, 280))), Outcome::Done(Geom { x: 1004, y: 604, ..G0 }));
    assert_eq!(io.waits, 1, "no wait after the release");
    // A click shorter than the way to the daemon: the button is already up at the start.
    let mut io = Fake::new(at(0, 0, false), vec![]);
    assert_eq!(run(&mut io, Drag::new(DragKind::Move, (0, 0), G0, (240, 280))), Outcome::Done(G0));
    assert!(io.configures.is_empty() && io.waits == 0 && io.rounds == vec![(340, 460)]);
    // The page says stop.
    let mut io = Fake::new(at(0, 0, true), vec![(vec![Event::Motion], at(3, 0, true)), (vec![Event::Stop], at(3, 0, true))]);
    assert_eq!(run(&mut io, Drag::new(DragKind::Move, (0, 0), G0, (240, 280))), Outcome::Done(Geom { x: 1003, ..G0 }));
    // The window is gone: nothing is put.
    let mut io = Fake::new(at(0, 0, true), vec![(vec![Event::Motion, Event::WindowGone], at(3, 0, true))]);
    assert_eq!(run(&mut io, Drag::new(DragKind::Move, (0, 0), G0, (240, 280))), Outcome::Gone);
    assert!(io.rounds.is_empty());
    // The connection is gone.
    let mut io = Fake::new(at(0, 0, true), vec![]);
    assert_eq!(run(&mut io, Drag::new(DragKind::Move, (0, 0), G0, (240, 280))), Outcome::Gone);
}

#[test]
fn a_pointer_that_did_not_move_asks_for_nothing() {
    let mut io = Fake::new(at(0, 0, true), vec![(vec![Event::Motion], at(0, 0, true)), (vec![Event::Other], at(0, 0, true)), (vec![Event::Release], at(0, 0, false))]);
    run(&mut io, Drag::new(DragKind::Move, (0, 0), G0, (240, 280)));
    assert!(io.configures.is_empty());
}

#[test]
fn a_drag_starts_no_program() {
    let count = || {
        let r = kagent_core::footprint::spawn_report();
        ["xdotool", "xwininfo", "xprop", "wmctrl"].iter().map(|p| r.total.get(*p).copied().unwrap_or(0)).sum::<u64>()
    };
    let before = count();
    let batches = (1..=500).map(|i| (vec![Event::Motion; 3], at(i, i / 2, true))).chain([(vec![Event::Release], at(500, 250, false))]).collect();
    let mut io = Fake::new(at(0, 0, true), batches);
    run(&mut io, Drag::new(DragKind::Move, (0, 0), G0, (240, 280)));
    assert_eq!(io.configures.len(), 500);
    assert_eq!(count(), before, "a drag of 500 steps started no program");
}
