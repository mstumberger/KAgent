//! Is a pairing code on the screen? (remote.md section 3.3.) While it is, no tool takes a picture of the screen and none clicks or types
//! where it cannot tell the window. The daemon names one source at its start; a program without one has no pairing code.

use std::sync::{Arc, Mutex, Weak};

/// Says whether a pairing code is in force now.
pub type Source = dyn Fn() -> bool + Send + Sync;

static SOURCE: Mutex<Option<Weak<Source>>> = Mutex::new(None);

/// The answer of every capture that is refused for it.
pub const ON_SCREEN: &str = "not captured: a pairing code is on the screen";

/// Ask `source` from now on, for as long as its owner keeps it.
pub fn follow(source: &Arc<Source>) {
    *SOURCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::downgrade(source));
}

pub fn code_on_screen() -> bool {
    let source = SOURCE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(Weak::upgrade);
    source.is_some_and(|s| s())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::own_window::confirm_open;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// One test: the source belongs to the process.
    #[test]
    fn a_code_counts_as_an_open_confirmation_while_its_source_says_so() {
        assert!(!code_on_screen(), "nobody named a source");
        let shown = Arc::new(AtomicBool::new(true));
        let asked = shown.clone();
        let source: Arc<Source> = Arc::new(move || asked.load(Ordering::SeqCst));
        follow(&source);
        assert!(code_on_screen() && confirm_open());
        shown.store(false, Ordering::SeqCst);
        assert!(!code_on_screen() && !confirm_open());
        shown.store(true, Ordering::SeqCst);
        drop(source);
        assert!(!code_on_screen(), "its owner is gone");
    }
}
