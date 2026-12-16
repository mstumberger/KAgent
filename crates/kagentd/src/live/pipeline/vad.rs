//! Where an utterance starts and ends (voice.md section 15.2): an energy-based segmenter over the 16 kHz PCM16 the page streams. Pure: it
//! gets samples and says what happened, so it is tested on synthetic audio. Frames are 40 ms (640 samples).

use std::collections::VecDeque;

/// Samples in one frame (40 ms at 16 kHz).
pub const FRAME: usize = 640;
/// The quietest a voiced frame can be, as RMS of a 16-bit sample (about -36 dBFS).
pub const MIN_RMS: f32 = 500.0;
/// A voiced frame must beat the noise floor by this factor.
pub const FLOOR_FACTOR: f32 = 3.0;
/// Voiced frames in a row that start speech (120 ms).
pub const START_FRAMES: u32 = 3;
/// Frames without voice that end an utterance (720 ms: "700 ms of silence").
pub const END_FRAMES: u32 = 18;
/// An utterance with fewer voiced frames than this is a click, not speech (240 ms).
pub const MIN_VOICED: u32 = 6;
/// Frames kept from before the start (200 ms), so the first syllable is not cut.
const PREROLL: usize = 5;
/// The longest utterance, in samples (30 s); a longer one is cut there and sent.
pub const MAX_SAMPLES: usize = 30 * 16_000;
/// While KAgent speaks the threshold is this many times higher.
pub const SPEAKING_SCALE: f32 = 2.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Speech began (after `START_FRAMES` voiced frames): the moment of a barge-in.
    SpeechStart,
    /// An utterance ended (or reached 30 s): its samples.
    Utterance(Vec<i16>),
    /// Speech that was too short to be words.
    Dropped,
}

pub fn rms(frame: &[i16]) -> f32 {
    if frame.is_empty() {
        return 0.0;
    }
    (frame.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>() / frame.len() as f64).sqrt() as f32
}

pub struct Segmenter {
    pending: Vec<i16>,
    floor: f32,
    scale: f32,
    speaking: bool,
    voiced_run: u32,
    silent_run: u32,
    voiced_total: u32,
    preroll: VecDeque<Vec<i16>>,
    utterance: Vec<i16>,
}

impl Default for Segmenter {
    fn default() -> Self {
        Self { pending: Vec::new(), floor: 100.0, scale: 1.0, speaking: false, voiced_run: 0, silent_run: 0, voiced_total: 0, preroll: VecDeque::new(), utterance: Vec::new() }
    }
}

impl Segmenter {
    /// The threshold is `SPEAKING_SCALE` times higher while KAgent speaks (an echo that got through is not a barge-in).
    pub fn set_agent_speaking(&mut self, speaking: bool) {
        self.scale = if speaking { SPEAKING_SCALE } else { 1.0 };
    }

    pub fn threshold(&self) -> f32 {
        (MIN_RMS.max(self.floor * FLOOR_FACTOR)) * self.scale
    }

    /// Whether speech is going on now (between `SpeechStart` and the end): no pause for a card or an outcome.
    pub fn in_speech(&self) -> bool {
        self.speaking
    }

    /// Feed samples of any length; what happened, in order.
    pub fn feed(&mut self, samples: &[i16]) -> Vec<Event> {
        self.pending.extend_from_slice(samples);
        let mut events = Vec::new();
        while self.pending.len() >= FRAME {
            let frame: Vec<i16> = self.pending.drain(..FRAME).collect();
            self.frame(frame, &mut events);
        }
        events
    }

    fn frame(&mut self, frame: Vec<i16>, events: &mut Vec<Event>) {
        let level = rms(&frame);
        let voiced = level > self.threshold();
        if !voiced {
            // The floor follows the quiet frames, slowly: a rising hum raises the bar, a word does not.
            self.floor = (self.floor * 0.95 + level * 0.05).min(4000.0);
        }
        if !self.speaking {
            self.preroll.push_back(frame);
            if self.preroll.len() > PREROLL + START_FRAMES as usize {
                self.preroll.pop_front();
            }
            self.voiced_run = if voiced { self.voiced_run + 1 } else { 0 };
            if self.voiced_run >= START_FRAMES {
                self.speaking = true;
                self.voiced_total = self.voiced_run;
                self.silent_run = 0;
                self.utterance = self.preroll.drain(..).flatten().collect();
                events.push(Event::SpeechStart);
            }
            return;
        }
        self.utterance.extend_from_slice(&frame);
        if voiced {
            self.voiced_total += 1;
            self.silent_run = 0;
        } else {
            self.silent_run += 1;
        }
        let ended = self.silent_run >= END_FRAMES;
        if ended || self.utterance.len() >= MAX_SAMPLES {
            events.push(if self.voiced_total >= MIN_VOICED { Event::Utterance(std::mem::take(&mut self.utterance)) } else { Event::Dropped });
            self.speaking = false;
            self.voiced_run = 0;
            self.utterance.clear();
            self.preroll.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ms` of a 300 Hz tone of amplitude `amp`.
    fn tone(ms: usize, amp: f32) -> Vec<i16> {
        (0..ms * 16).map(|i| ((i as f32 * 2.0 * std::f32::consts::PI * 300.0 / 16_000.0).sin() * amp) as i16).collect()
    }

    /// `ms` of quiet noise (a deterministic wobble of +-30).
    fn quiet(ms: usize) -> Vec<i16> {
        (0..ms * 16).map(|i| ((i * 7919 % 61) as i16) - 30).collect()
    }

    fn run(parts: &[Vec<i16>]) -> Vec<Event> {
        let mut s = Segmenter::default();
        parts.iter().flat_map(|p| s.feed(p)).collect()
    }

    #[test]
    fn silence_makes_nothing() {
        assert!(run(&[quiet(5000)]).is_empty());
    }

    #[test]
    fn a_sentence_is_one_utterance_after_700_ms_of_silence() {
        let ev = run(&[quiet(400), tone(1500, 6000.0), quiet(1000)]);
        assert_eq!(ev.len(), 2, "{ev:?}");
        assert_eq!(ev[0], Event::SpeechStart);
        let Event::Utterance(samples) = &ev[1] else { panic!("{ev:?}") };
        // The 1.5 s of speech, the 200 ms before it and the 720 ms of silence that ended it.
        let ms = samples.len() / 16;
        assert!((1500 + 600..=1500 + 1000).contains(&ms), "{ms} ms");
    }

    #[test]
    fn a_pause_shorter_than_700_ms_stays_inside_the_utterance_and_a_longer_one_splits_it() {
        let short = run(&[tone(800, 6000.0), quiet(500), tone(800, 6000.0), quiet(1000)]);
        assert_eq!(short.iter().filter(|e| matches!(e, Event::Utterance(_))).count(), 1, "{short:?}");
        let long = run(&[tone(800, 6000.0), quiet(900), tone(800, 6000.0), quiet(1000)]);
        assert_eq!(long.iter().filter(|e| matches!(e, Event::Utterance(_))).count(), 2, "{long:?}");
    }

    #[test]
    fn a_click_is_dropped_and_a_word_is_not() {
        // 160 ms of loud sound starts speech but is under the 240 ms of voice an utterance needs. (The quiet before is a whole number of frames.)
        let click = run(&[quiet(320), tone(160, 9000.0), quiet(1000)]);
        assert_eq!(click, vec![Event::SpeechStart, Event::Dropped]);
        let word = run(&[tone(400, 6000.0), quiet(1000)]);
        assert!(matches!(word.last(), Some(Event::Utterance(_))), "{word:?}");
        // A blip of two frames never starts speech.
        assert!(run(&[quiet(320), tone(80, 9000.0), quiet(1000)]).is_empty());
    }

    #[test]
    fn a_very_long_utterance_is_cut_at_30_seconds_and_listening_goes_on() {
        let ev = run(&[tone(65_000, 6000.0), quiet(1000)]);
        let cuts = ev.iter().filter(|e| matches!(e, Event::Utterance(s) if s.len() >= MAX_SAMPLES)).count();
        assert_eq!(cuts, 2, "two cuts of 30 s, then the rest: {}", ev.len());
        assert!(matches!(ev.last(), Some(Event::Utterance(_))));
    }

    #[test]
    fn a_hum_raises_the_bar_and_a_quiet_room_does_not() {
        let word = tone(800, 1400.0);
        // A steady hum under the minimum is never voice; the floor follows it and the bar goes up to three times it.
        let mut humming = Segmenter::default();
        assert!(humming.feed(&tone(4000, 600.0)).is_empty());
        assert!(humming.threshold() > 1200.0, "{}", humming.threshold());
        assert!(humming.feed(&word).is_empty(), "a word that is quiet next to the hum is not heard");
        let mut room = Segmenter::default();
        assert_eq!(room.feed(&[quiet(1000), word].concat()), vec![Event::SpeechStart], "the same word in a quiet room is");
        assert!(room.in_speech());
    }

    #[test]
    fn while_the_agent_speaks_the_bar_is_twice_as_high() {
        let echo = tone(800, 1400.0);
        let mut s = Segmenter::default();
        let normal = s.threshold();
        s.set_agent_speaking(true);
        assert_eq!(s.threshold(), normal * SPEAKING_SCALE);
        assert!(s.feed(&echo).is_empty(), "an echo at that level does not interrupt KAgent");
        let mut quiet_agent = Segmenter::default();
        assert_eq!(quiet_agent.feed(&echo), vec![Event::SpeechStart], "the same level is speech when KAgent is silent");
        // Samples may arrive in any chunk size.
        let mut t = Segmenter::default();
        let ev: Vec<Event> = tone(800, 6000.0).chunks(97).flat_map(|c| t.feed(c)).collect();
        assert_eq!(ev, vec![Event::SpeechStart]);
    }
}
