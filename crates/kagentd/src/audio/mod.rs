//! Voice audio in the daemon (docs/specs/voice-audio.md): the daemon records the microphone and plays the answer of a voice session through
//! PipeWire's programs, so a session does not need the page. `pw` runs the programs, `play` paces and reports the playback, and the
//! pure helpers (arguments, device names, `pactl` lists) are `kagent_core::platform::audio`. Nothing here opens a device in a test: the
//! programs are looked up in the folder of the seam `KAGENT_AUDIO_BIN_DIR` only (`pw::locate`).

use async_trait::async_trait;

mod aec;
pub mod bridge;
pub mod duplex;
pub mod http;
mod leftovers;
pub mod lock;
pub mod notice;
#[cfg(test)]
pub mod fake;
pub mod play;
mod pw;
pub mod session;
pub mod tray;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_bridge;
#[cfg(test)]
mod tests_lock;
#[cfg(test)]
mod tests_session;
#[cfg(test)]
mod tests_walk;

/// The nodes a session records from and plays to (a name of `kagent_core::platform::audio::check_device`; empty is the default device).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Targets {
    pub mic: String,
    pub speaker: String,
}

/// The microphone: frames of `FRAME_SAMPLES` samples, 16 kHz mono.
#[async_trait]
pub trait Source: Send {
    /// The next frame; `Err(sentence)` once the capture has ended (its program died, or `close`).
    async fn next(&mut self) -> Result<Vec<i16>, String>;
    /// End the capture now and wait until its program is gone.
    async fn close(&mut self);
}

/// The speaker.
#[async_trait]
pub trait Sink: Send {
    /// Hand the samples to the player; the pacing is the caller's (`play::Pacer`).
    async fn write(&mut self, pcm: &[i16], rate: u32) -> Result<(), String>;
    /// Stop what is playing at once (the player is killed and starts again on the next write).
    async fn flush(&mut self);
    /// End the playback and wait until its program is gone.
    async fn close(&mut self);
}

/// Where a source and a sink come from: the programs, or a fake in a test.
#[async_trait]
pub trait AudioIo: Send + Sync {
    async fn open(&self, targets: &Targets) -> Result<(Box<dyn Source>, Box<dyn Sink>), String>;
}
