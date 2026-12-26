//! The test seams that stand in for the owner's screen (`KAGENT_FAKE_SCREENSHOT`,
//! `KAGENT_FAKE_LOCKED`, `KAGENT_FAKE_WINDOW`, `KAGENT_FAKE_WINDOW_AT`, `KAGENT_FAKE_DESKTOP`, `KAGENT_FAKE_OCR`, `KAGENT_FAKE_OLLAMA`, `KAGENT_FAKE_CODER_BIN`, `KAGENT_FAKE_SPEECH_HOST`, `KAGENT_TEST_TEMP_MODELS`). They are honoured only in a debug build: in a
//! release build the variable is ignored, with one warning, so an environment that leaks one
//! can never make the daemon show a fake picture or skip the lock check.

use std::sync::Mutex;

/// Names already warned about (one line each).
static WARNED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The value of the seam `name` in a debug build; in a release build always `None`.
pub fn seam(name: &str) -> Option<String> {
    let value = std::env::var(name).ok();
    if value.is_some() && !cfg!(debug_assertions) {
        warn_once(name);
        return None;
    }
    value
}

fn warn_once(name: &str) {
    let mut warned = WARNED.lock().unwrap();
    if !warned.iter().any(|w| w == name) {
        warned.push(name.to_string());
        tracing::warn!("{name} is a test seam and is ignored in a release build");
    }
}

/// Tests that set a seam variable hold this for the whole test: the variables are the process's, the tests run side by side,
/// and a variable another test removed would send a capture to the owner's real screen.
#[cfg(test)]
pub fn test_guard() -> SeamGuard {
    static LOCK: Mutex<()> = Mutex::new(());
    SeamGuard { _held: LOCK.lock().unwrap_or_else(|e| e.into_inner()) }
}

/// The hold of `test_guard`. It is a type of its own because an async test holds it across its awaits on purpose: every test runs on a
/// runtime and thread of its own, so the tests wait for each other and a test never waits for itself.
#[cfg(test)]
pub struct SeamGuard {
    _held: std::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seam_is_read_in_a_debug_build_only() {
        std::env::set_var("KAGENT_FAKE_SEAM_TEST", "x");
        assert_eq!(seam("KAGENT_FAKE_SEAM_TEST"), if cfg!(debug_assertions) { Some("x".to_string()) } else { None });
        std::env::remove_var("KAGENT_FAKE_SEAM_TEST");
        assert_eq!(seam("KAGENT_FAKE_SEAM_TEST"), None);
    }
}
