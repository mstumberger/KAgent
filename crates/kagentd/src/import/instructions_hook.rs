//! A seam for the finder's tests: runs between the checks on a path and the open, so a test can swap a folder at exactly that moment
//! (no sleep, no race). Thread local: a test's scan runs on its own thread.

use std::cell::RefCell;
use std::path::Path;

type Hook = Box<dyn Fn(&Path)>;

thread_local! {
    static BEFORE_OPEN: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

pub fn set(f: impl Fn(&Path) + 'static) {
    BEFORE_OPEN.with(|h| *h.borrow_mut() = Some(Box::new(f)));
}

pub fn clear() {
    BEFORE_OPEN.with(|h| *h.borrow_mut() = None);
}

pub fn run(path: &Path) {
    BEFORE_OPEN.with(|h| {
        if let Some(f) = &*h.borrow() {
            f(path);
        }
    });
}
