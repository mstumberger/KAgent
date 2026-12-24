//! The cost of the sentence scan is COUNTED, not timed (import.md section 10.4.1, S6 of the review): the hand loops of `prose` add
//! the bytes they look at to a per-thread counter, and a hostile input of 64 KiB (the cap of an instruction file) may make them look
//! at no more than `PER_BYTE` bytes per byte of input. A quadratic loop fails this at once, on any machine. One end-to-end call per
//! shape has a generous bound of 5 s as well.

use std::time::{Duration, Instant};

use super::prose::{looked, mask};
use super::redact::secrets;
use crate::memory::find_secret;

/// Bytes looked at per byte of input. From the code: a cue of 9 bytes followed by four plain words looks at about 62 bytes (the
/// marks, then per step the spaces, a connector of at most 3 bytes and a word with its stop character), about 7 per byte; every
/// other shape below is under 2.
const PER_BYTE: usize = 8;

fn hostile() -> Vec<String> {
    let kib = 64 * 1024;
    vec![
        "a".repeat(kib),
        "password ".repeat(kib / 9),
        "token is ".repeat(kib / 9),
        format!("password: {}", "x1".repeat(kib / 2)),
        format!("password: \"{}", "y2".repeat(kib / 2)),
        "password: password: ".repeat(kib / 20),
        "geslo žeton ključ İs ".repeat(kib / 24),
        format!("{}token", "ž".repeat(kib / 2)),
    ]
}

#[test]
fn the_scan_looks_at_a_bounded_number_of_bytes_per_byte() {
    for (k, text) in hostile().iter().enumerate() {
        let before = looked();
        let _ = mask(text);
        let cost = looked() - before;
        assert!(cost <= PER_BYTE * text.len(), "shape {k}: {cost} bytes looked at for {} bytes", text.len());
    }
}

#[test]
fn each_hostile_shape_is_masked_and_judged_within_a_generous_bound() {
    for (k, text) in hostile().iter().enumerate() {
        let start = Instant::now();
        let out = secrets(text);
        let _ = find_secret(&out);
        let _ = find_secret(text);
        assert!(start.elapsed() < Duration::from_secs(5), "shape {k} took {:?}", start.elapsed());
    }
}
