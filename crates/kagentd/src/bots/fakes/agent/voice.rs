//! The fake speech of the bots tests: FakeVoice and FakeTranscriber (moved from agent.rs).

use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use crate::bots::voice::Transcriber;
use crate::bots::voice_io::{Heard, VoiceFile, VoiceIo};

/// Speech scripted by a test: what a voice note says, what a reply sounds like, and what each was asked.
pub struct FakeVoice {
    pub heard: Mutex<Result<Heard, String>>,
    pub said: Mutex<Result<VoiceFile, String>>,
    /// The texts `say` was given, in order.
    pub spoken: Mutex<Vec<String>>,
    /// The (size, seconds) of every clip `hear` was given.
    pub notes: Mutex<Vec<(usize, f64)>>,
    /// The type of every clip `hear` was given.
    pub mimes: Mutex<Vec<String>>,
    pub stt: bool,
    pub tts: bool,
}

impl FakeVoice {
    pub fn new(text: &str) -> Arc<Self> {
        Arc::new(Self {
            heard: Mutex::new(Ok(Heard { text: text.into(), language: Some("en".into()), low_confidence: false })),
            said: Mutex::new(Ok(VoiceFile { bytes: vec![79, 103, 103, 83, 1, 2, 3], mime: "audio/ogg" })),
            spoken: Mutex::new(Vec::new()),
            notes: Mutex::new(Vec::new()),
            mimes: Mutex::new(Vec::new()),
            stt: true,
            tts: true,
        })
    }
}

#[async_trait]
impl VoiceIo for FakeVoice {
    fn stt_set(&self) -> bool {
        self.stt
    }
    fn tts_set(&self) -> bool {
        self.tts
    }
    async fn hear(&self, audio: Vec<u8>, mime: &str, seconds: f64) -> Result<Heard, String> {
        self.notes.lock().unwrap().push((audio.len(), seconds));
        self.mimes.lock().unwrap().push(mime.to_string());
        self.heard.lock().unwrap().clone()
    }
    async fn say(&self, text: &str) -> Result<VoiceFile, String> {
        self.spoken.lock().unwrap().push(text.to_string());
        self.said.lock().unwrap().clone()
    }
}

/// A transcriber with a fixed answer.
pub struct FakeTranscriber(pub &'static str);

#[async_trait]
impl Transcriber for FakeTranscriber {
    async fn transcribe(&self, _audio: Vec<u8>) -> anyhow::Result<String> {
        Ok(self.0.to_string())
    }
}
