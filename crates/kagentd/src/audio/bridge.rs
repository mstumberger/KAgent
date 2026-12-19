//! The daemon's end of a voice session (voice-audio.md section 5): the microphone becomes `PeerMsg::Audio`, what the engine says
//! (`audio`, `interrupted` and every other frame of `/live`) goes to the speaker or to the event bus, and the playback is reported back as
//! `PeerMsg::Playback`. One task owns the source and decides every end of the microphone: the stop, the screen lock, the death of the
//! program, the end of the engine. On each of them the recorder is killed before anything else is waited for.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use serde_json::{json, Value};
use tokio::sync::mpsc;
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
    let (peer_tx, peer_rx) = mpsc::unbounded_channel::<PeerMsg>();
    let (player_tx, player_rx) = mpsc::unbounded_channel::<Cmd>();
    let (events_tx, events_rx) = mpsc::unbounded_channel::<PeerMsg>();
    let (faults_tx, faults_rx) = mpsc::unbounded_channel::<String>();
    let speaking = Arc::new(Speaking::default());
    let player = tokio::spawn(play::run(sink, player_rx, events_tx, faults_tx, speaking.clone()));
    let task = tokio::spawn(run(Parts { source, out_rx, events_rx, faults_rx, peer_tx, player_tx, player, speaking, publish, ctl, opts }));
    Bridge { peer: futures::stream::unfold(peer_rx, |mut rx| async move { rx.recv().await.map(|m| (m, rx)) }).boxed(), task }
}

struct Parts {
    source: Box<dyn Source>,
    out_rx: mpsc::UnboundedReceiver<Value>,
    events_rx: mpsc::UnboundedReceiver<PeerMsg>,
    faults_rx: mpsc::UnboundedReceiver<String>,
    peer_tx: mpsc::UnboundedSender<PeerMsg>,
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
    let _ = p.player_tx.send(Cmd::Flush);
    drop(p.player_tx);
    let _ = p.player.await;
}
