//! What KAgent said, and when it was heard.

use std::time::Instant;

/// The first end of playback the page reported for piece `s`: one that came with its last audio message or later. A report earlier than
/// the piece's start is an older piece's (or a wrong clock) and is ignored.
pub(super) fn heard_end(ends: &[(u64, Instant)], s: &Spoken) -> Option<Instant> {
    ends.iter().filter(|(n, at)| *n >= s.last_chunk && *at >= s.from).map(|(_, at)| *at).min()
}

/// A piece KAgent said, and when its audio played.
#[derive(Debug, Clone)]
pub struct Spoken {
    pub text: String,
    pub from: Instant,
    /// The daemon's reckoning of the end of its playback.
    pub until: Instant,
    /// The number of its last audio message.
    pub last_chunk: u64,
    /// When the page reported its playback over (with this piece played), if it did.
    pub heard_end: Option<Instant>,
}
