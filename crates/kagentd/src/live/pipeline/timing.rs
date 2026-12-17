//! The three waits of one answer (voice.md section 15.4): speech to text, the Brain's first text, text to speech's first audio, and the
//! whole from the end of the utterance to the first sound. Pure over the instants it is given.

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub stt_ms: u64,
    pub brain_ms: u64,
    pub tts_ms: u64,
    pub total_ms: u64,
}

#[derive(Default)]
pub struct Timing {
    utterance_end: Option<Instant>,
    stt_done: Option<Instant>,
    stt_ms: u64,
    first_token: Option<Instant>,
    tts_request: Option<Instant>,
    reported: bool,
}

fn ms(d: Duration) -> u64 {
    d.as_millis() as u64
}

impl Timing {
    /// The owner stopped speaking at `now`; the answer to come is timed from here.
    pub fn utterance_ended(&mut self, now: Instant) {
        *self = Self { utterance_end: Some(now), ..Self::default() };
    }

    pub fn stt_done(&mut self, now: Instant) {
        if let Some(start) = self.utterance_end {
            self.stt_done = Some(now);
            self.stt_ms = ms(now.saturating_duration_since(start));
        }
    }

    pub fn first_token(&mut self, now: Instant) {
        if self.first_token.is_none() {
            self.first_token = Some(now);
        }
    }

    /// The first piece goes to text to speech.
    pub fn tts_requested(&mut self, now: Instant) {
        if self.tts_request.is_none() {
            self.tts_request = Some(now);
        }
    }

    /// The first audio is sent: the report of this answer, once.
    pub fn first_audio(&mut self, now: Instant) -> Option<Report> {
        if self.reported {
            return None;
        }
        let (end, done) = (self.utterance_end?, self.stt_done?);
        self.reported = true;
        let token = self.first_token.unwrap_or(now);
        let request = self.tts_request.unwrap_or(now);
        Some(Report { stt_ms: self.stt_ms, brain_ms: ms(token.saturating_duration_since(done)), tts_ms: ms(now.saturating_duration_since(request)), total_ms: ms(now.saturating_duration_since(end)) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_waits_and_the_whole_are_measured_once_per_answer() {
        let t0 = Instant::now();
        let at = |n: u64| t0 + Duration::from_millis(n);
        let mut t = Timing::default();
        t.utterance_ended(at(0));
        t.stt_done(at(640));
        t.first_token(at(1940));
        t.first_token(at(2500));
        t.tts_requested(at(2000));
        t.tts_requested(at(2300));
        let r = t.first_audio(at(2520)).unwrap();
        assert_eq!(r, Report { stt_ms: 640, brain_ms: 1300, tts_ms: 520, total_ms: 2520 });
        assert_eq!(t.first_audio(at(3000)), None, "once per answer");
        // The next answer starts again; a sound with no utterance (a greeting) has nothing to report.
        t.utterance_ended(at(5000));
        assert_eq!(t.first_audio(at(5100)), None, "no speech-to-text time yet");
        assert_eq!(Timing::default().first_audio(at(1)), None);
    }
}
