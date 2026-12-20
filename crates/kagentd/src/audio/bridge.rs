//! The daemon's end of a voice session (voice-audio.md section 5): the microphone becomes `PeerMsg::Audio`, what the engine says
//! (`audio`, `interrupted` and every other frame of `/live`) goes to the speaker or to the event bus, and the playback is reported back as
//! `PeerMsg::Playback`. One task owns the source and decides every end of the microphone: the stop, the screen lock, the death of the
//! program, the end of the engine. On each of them the recorder is killed before anything else is waited for.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use serde_json::{json, Value};
use tokio::sync::{mpsc, Notify};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::duplex;
use super::play::{self, Cmd, Speaking};
use super::{Sink, Source};
use crate::live::peer::{Peer, PeerMsg};
use crate::live::protocol::decode_pcm16;

/// Whether the screen is locked now: `None` when that cannot be told, which counts as locked.
pub type Locked = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<bool>> + Send>> + Send + Sync>;
/// Where the frames the page shows go (the event bus).
pub type Publish = Arc<dyn Fn(Value) + Send + Sync>;

/// At most this many frames of the microphone wait for the engine; the OLDEST is dropped for a new one.
pub const QUEUE_FRAMES: usize = 50;
/// A frame that waited longer than this is never delivered: audio captured while the engine was not reading (a reconnect) is dropped, not
/// sent later in a burst.
pub const MAX_AGE: Duration = Duration::from_millis(500);

/// What the engine reads: the frames and the control messages of the bridge. Frames are bounded and expire; a control message (a report
/// of the playback, the end) is never dropped.
pub struct PeerQueue {
    inner: Mutex<VecDeque<(Instant, PeerMsg)>>,
    notify: Arc<Notify>,
    closed: AtomicBool,
}

impl PeerQueue {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { inner: Mutex::new(VecDeque::new()), notify: Arc::new(Notify::new()), closed: AtomicBool::new(false) })
    }

    pub fn send(&self, m: PeerMsg) -> bool {
        let mut q = self.inner.lock().unwrap();
        if matches!(m, PeerMsg::Audio(_)) {
            while q.iter().filter(|(_, x)| matches!(x, PeerMsg::Audio(_))).count() >= QUEUE_FRAMES {
                match q.iter().position(|(_, x)| matches!(x, PeerMsg::Audio(_))) {
                    Some(i) => {
                        q.remove(i);
                    }
                    None => break,
                }
            }
        }
        q.push_back((Instant::now(), m));
        drop(q);
        self.notify.notify_one();
        true
    }

    /// No more messages follow what is queued.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.notify.notify_one();
    }

    fn pop(&self) -> Option<PeerMsg> {
        let mut q = self.inner.lock().unwrap();
        while let Some((at, m)) = q.pop_front() {
            if matches!(m, PeerMsg::Audio(_)) && at.elapsed() > MAX_AGE {
                continue;
            }
            return Some(m);
        }
        None
    }

    /// The queue as the engine's stream.
    pub fn stream(self: Arc<Self>) -> Peer {
        futures::stream::unfold(self, |q| async move {
            loop {
                let notify = q.notify.clone();
                let waiting = notify.notified();
                tokio::pin!(waiting);
                waiting.as_mut().enable();
                if let Some(m) = q.pop() {
                    return Some((m, q));
                }
                if q.closed.load(Ordering::SeqCst) {
                    return None;
                }
                waiting.await;
            }
        })
        .boxed()
    }
}

/// How often the lock is read.
pub const LOCK_EVERY: Duration = Duration::from_secs(2);

pub struct Opts {
    /// No echo cancellation: the microphone is silenced while KAgent speaks.
    pub half_duplex: bool,
    pub locked: Locked,
    pub lock_every: Duration,
}

/// What the owner can do to a running bridge.
#[derive(Clone, Default)]
pub struct Control {
    /// Ends the session: the microphone is closed within a second.
    pub cancel: CancellationToken,
    /// Frames are replaced by silence while set.
    pub muted: Arc<AtomicBool>,
}

/// A running bridge: the peer the engine reads, and the task to wait for after `cancel`.
pub struct Bridge {
    pub peer: Peer,
    pub task: JoinHandle<()>,
}

/// Start the bridge over a source and a sink; `out_rx` receives what the engine sends.
pub fn start(source: Box<dyn Source>, sink: Box<dyn Sink>, out_rx: mpsc::UnboundedReceiver<Value>, publish: Publish, ctl: Control, opts: Opts) -> Bridge {
    let peer_tx = PeerQueue::new();
    let (player_tx, player_rx) = mpsc::unbounded_channel::<Cmd>();
    let (events_tx, events_rx) = mpsc::unbounded_channel::<PeerMsg>();
    let (faults_tx, faults_rx) = mpsc::unbounded_channel::<String>();
    let speaking = Arc::new(Speaking::default());
    let player = tokio::spawn(play::run(sink, player_rx, events_tx, faults_tx, speaking.clone()));
    let task = tokio::spawn(run(Parts { source, out_rx, events_rx, faults_rx, peer_tx: peer_tx.clone(), player_tx, player, speaking, publish, ctl, opts }));
    Bridge { peer: peer_tx.stream(), task }
}

struct Parts {
    source: Box<dyn Source>,
    out_rx: mpsc::UnboundedReceiver<Value>,
    events_rx: mpsc::UnboundedReceiver<PeerMsg>,
    faults_rx: mpsc::UnboundedReceiver<String>,
    peer_tx: Arc<PeerQueue>,
    player_tx: mpsc::UnboundedSender<Cmd>,
    player: JoinHandle<()>,
    speaking: Arc<Speaking>,
    publish: Publish,
    ctl: Control,
    opts: Opts,
}

fn status_error(detail: &str) -> Value {
    json!({"type": "status", "status": "error", "detail": detail})
}

async fn run(mut p: Parts) {
    // The first read is at once. A read in progress is one arm of the select, so it never holds back a stop.
    let mut lock_tick = tokio::time::interval(p.opts.lock_every);
    let mut check: Option<Pin<Box<dyn Future<Output = Option<bool>> + Send>>> = None;
    // How the session ends, as the message the engine gets last.
    let end = loop {
        tokio::select! {
            biased;
            _ = p.ctl.cancel.cancelled() => break PeerMsg::Stop,
            out = p.out_rx.recv() => match out {
                // The engine is done: nothing more is said.
                None => break PeerMsg::Stop,
                Some(frame) => match frame.get("type").and_then(Value::as_str) {
                    Some("audio") => {
                        let pcm = decode_pcm16(frame.get("data").and_then(Value::as_str).unwrap_or(""));
                        let rate = frame.get("rate").and_then(Value::as_u64).unwrap_or(24_000) as u32;
                        if !pcm.is_empty() {
                            let _ = p.player_tx.send(Cmd::Play { pcm, rate });
                        }
                    }
                    Some("interrupted") => {
                        let _ = p.player_tx.send(Cmd::Flush);
                        (p.publish)(frame);
                    }
                    _ => (p.publish)(frame),
                },
            },
            Some(e) = p.events_rx.recv() => {
                let _ = p.peer_tx.send(e);
            }
            Some(why) = p.faults_rx.recv() => {
                (p.publish)(status_error(&why));
                break PeerMsg::Closed;
            }
            _ = lock_tick.tick(), if check.is_none() => {
                check = Some((p.opts.locked)());
            }
            state = async { check.as_mut().expect("guarded").await }, if check.is_some() => {
                check = None;
                if state != Some(false) {
                    (p.publish)(status_error(if state.is_none() { "the lock state cannot be read: the microphone is closed" } else { "the screen is locked: the microphone is closed" }));
                    break PeerMsg::Stop;
                }
            }
            frame = p.source.next() => match frame {
                Ok(f) => {
                    let silent = p.ctl.muted.load(Ordering::SeqCst) || (p.opts.half_duplex && p.speaking.at(Instant::now(), duplex::TAIL));
                    let _ = p.peer_tx.send(PeerMsg::Audio(duplex::gate(f, silent)));
                }
                Err(why) => {
                    (p.publish)(status_error(&why));
                    break PeerMsg::Closed;
                }
            },
        }
    };
    // The microphone first: nothing below may delay it.
    p.source.close().await;
    let _ = p.peer_tx.send(end);
    p.peer_tx.close();
    let _ = p.player_tx.send(Cmd::Flush);
    drop(p.player_tx);
    let _ = p.player.await;
}
