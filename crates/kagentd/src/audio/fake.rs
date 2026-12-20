//! A fake source and sink for tests of what is built on `Source` and `Sink`: no program, no device.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio::sync::mpsc;

use super::{AudioIo, Sink, Source, Targets};

/// What the test sees of the fake sink.
#[derive(Default)]
pub struct SinkLog {
    /// Every write: the samples and the rate.
    pub writes: Mutex<Vec<(Vec<i16>, u32)>>,
    /// When each write happened.
    pub at: Mutex<Vec<tokio::time::Instant>>,
    pub flushes: AtomicUsize,
    pub closed: AtomicBool,
}

pub struct FakeSource {
    rx: mpsc::UnboundedReceiver<Vec<i16>>,
    pub closed: Arc<AtomicBool>,
}

#[async_trait]
impl Source for FakeSource {
    async fn next(&mut self) -> Result<Vec<i16>, String> {
        if self.closed.load(Ordering::SeqCst) {
            return Err("closed".into());
        }
        self.rx.recv().await.ok_or_else(|| "the fake microphone ended".to_string())
    }
    async fn close(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

pub struct FakeSink(pub Arc<SinkLog>);

#[async_trait]
impl Sink for FakeSink {
    async fn write(&mut self, pcm: &[i16], rate: u32) -> Result<(), String> {
        self.0.writes.lock().unwrap().push((pcm.to_vec(), rate));
        self.0.at.lock().unwrap().push(tokio::time::Instant::now());
        Ok(())
    }
    async fn flush(&mut self) {
        self.0.flushes.fetch_add(1, Ordering::SeqCst);
    }
    async fn close(&mut self) {
        self.0.closed.store(true, Ordering::SeqCst);
    }
}

/// `FakeIo` hands out one source and one sink; the test keeps the other ends.
pub struct FakeIo {
    source: Mutex<Option<FakeSource>>,
    sink: Arc<SinkLog>,
}

impl FakeIo {
    /// The io, the sender of microphone frames, and the log of the sink.
    pub fn new() -> (Self, mpsc::UnboundedSender<Vec<i16>>, Arc<SinkLog>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let sink = Arc::new(SinkLog::default());
        (Self { source: Mutex::new(Some(FakeSource { rx, closed: Arc::new(AtomicBool::new(false)) })), sink: sink.clone() }, tx, sink)
    }
}

#[async_trait]
impl AudioIo for FakeIo {
    async fn open(&self, _targets: &Targets) -> Result<(Box<dyn Source>, Box<dyn Sink>), String> {
        let source = self.source.lock().unwrap().take().ok_or("the fake io opens once")?;
        Ok((Box::new(source), Box::new(FakeSink(self.sink.clone()))))
    }
}
