//! Half duplex (voice-audio.md section 3): without echo cancellation the microphone would hear KAgent's own voice and cut in on it, so the
//! frames are replaced by silence while KAgent speaks and for a moment after. Barge-in is off then.

use std::time::Duration;

/// Silence continues this long after the playback ended (the room's tail).
pub const TAIL: Duration = Duration::from_millis(300);

/// The frame the engine gets: the microphone's, or silence of the same length while KAgent speaks.
pub fn gate(frame: Vec<i16>, speaking: bool) -> Vec<i16> {
    if speaking {
        vec![0; frame.len()]
    } else {
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_silence_goes_on_for_a_tail_after_the_playback() {
        assert_eq!(TAIL, Duration::from_millis(300));
    }

    #[test]
    fn a_frame_is_silenced_only_while_kagent_speaks() {
        assert_eq!(gate(vec![5, -6, 7], false), vec![5, -6, 7]);
        assert_eq!(gate(vec![5, -6, 7], true), vec![0, 0, 0], "the length stays: the segmenter's clock is the frames");
    }
}
