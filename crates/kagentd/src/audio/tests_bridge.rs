//! The bridge between the engines and the audio: the microphone in, the answer out, the barge-in, every way the session ends and the
//! programs it leaves behind (none). Fake source and sink, and, for the processes, fake programs; no device.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use kagent_core::platform::audio::FRAME_SAMPLES;
use kagent_core::testkit::write_program;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::bridge::{self, Bridge, Control, Opts};
use super::fake::{FakeIo, SinkLog};
use super::{AudioIo, Sink, Targets};
use crate::live::peer::PeerMsg;
use crate::live::protocol::encode_pcm16;

struct Rig {
    b: Bridge,
    mic: mpsc::UnboundedSender<Vec<i16>>,
    out: mpsc::UnboundedSender<Value>,
    log: Arc<SinkLog>,
    ctl: Control,
    locked: Arc<AtomicBool>,
    published: Arc<Mutex<Vec<Value>>>,
}

fn rig(half_duplex: bool) -> Rig {
    let (io, mic, log) = FakeIo::new();
    let (src, sink) = futures::executor::block_on(io.open(&Targets::default())).unwrap();
    rig_with(src, sink, mic, log, half_duplex)
}

fn rig_with(src: Box<dyn super::Source>, sink: Box<dyn Sink>, mic: mpsc::UnboundedSender<Vec<i16>>, log: Arc<SinkLog>, half_duplex: bool) -> Rig {
    let (out, out_rx) = mpsc::unbounded_channel();
    let published = Arc::new(Mutex::new(Vec::new()));
    let p = published.clone();
    let locked = Arc::new(AtomicBool::new(false));
    let l = locked.clone();
    let ctl = Control::default();
    let opts = Opts { half_duplex, locked: Arc::new(move || { let l = l.clone(); Box::pin(async move { Some(l.load(Ordering::SeqCst)) }) }), lock_every: Duration::from_millis(20) };
    let b = bridge::start(src, sink, out_rx, Arc::new(move |v| p.lock().unwrap().push(v)), ctl.clone(), opts);
    Rig { b, mic, out, log, ctl, locked, published }
}

fn frame(v: i16) -> Vec<i16> {
    vec![v; FRAME_SAMPLES]
}

fn audio_frame(samples: &[i16]) -> Value {
    json!({"type": "audio", "data": encode_pcm16(samples), "rate": 24000})
}

async fn next(r: &mut Rig) -> PeerMsg {
    tokio::time::timeout(Duration::from_secs(2), r.b.peer.next()).await.expect("a message within 2 s").expect("the peer ended")
}

async fn until(what: &str, ok: impl Fn() -> bool) {
    for _ in 0..300 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out: {what}");
}

fn details(r: &Rig) -> Vec<String> {
    r.published.lock().unwrap().iter().filter(|v| v["type"] == "status").map(|v| v["detail"].as_str().unwrap_or("").to_string()).collect()
}

#[tokio::test]
async fn the_microphone_reaches_the_engine_as_audio_and_mute_makes_it_silence() {
    let mut r = rig(false);
    r.mic.send(frame(5)).unwrap();
    assert_eq!(next(&mut r).await, PeerMsg::Audio(frame(5)));
    r.ctl.muted.store(true, Ordering::SeqCst);
    r.mic.send(frame(6)).unwrap();
    assert_eq!(next(&mut r).await, PeerMsg::Audio(frame(0)), "muted: silence of the same length");
    r.ctl.muted.store(false, Ordering::SeqCst);
    r.mic.send(frame(7)).unwrap();
    assert_eq!(next(&mut r).await, PeerMsg::Audio(frame(7)));
}

#[tokio::test]
async fn the_answer_plays_into_the_sink_and_its_start_and_end_come_back() {
    let mut r = rig(false);
    let answer: Vec<i16> = (0..2400).map(|i| i as i16).collect();
    r.out.send(audio_frame(&answer)).unwrap();
    assert_eq!(next(&mut r).await, PeerMsg::Playback { started: true, chunk: Some(1) });
    assert_eq!(next(&mut r).await, PeerMsg::Playback { started: false, chunk: Some(1) });
    let writes = r.log.writes.lock().unwrap().clone();
    assert_eq!(writes.iter().flat_map(|(s, _)| s.clone()).collect::<Vec<_>>(), answer, "every sample reached the player, in order");
    assert!(writes.iter().all(|(_, rate)| *rate == 24_000));
}

#[tokio::test]
async fn a_barge_in_flushes_the_sink_and_every_other_frame_goes_to_the_page() {
    let r = rig(false);
    r.out.send(audio_frame(&vec![1; 48_000])).unwrap();
    until("the player began", || !r.log.writes.lock().unwrap().is_empty()).await;
    r.out.send(json!({"type": "interrupted"})).unwrap();
    until("the flush", || r.log.flushes.load(Ordering::SeqCst) == 1).await;
    r.out.send(json!({"type": "transcript", "who": "user", "text": "hello", "final": true})).unwrap();
    until("the frames are published", || r.published.lock().unwrap().len() == 2).await;
    let kinds: Vec<String> = r.published.lock().unwrap().iter().map(|v| v["type"].as_str().unwrap().to_string()).collect();
    assert_eq!(kinds, ["interrupted", "transcript"], "audio never goes on the bus");
}

#[tokio::test]
async fn without_echo_cancellation_the_microphone_is_silent_while_kagent_speaks() {
    let mut half = rig(true);
    half.out.send(audio_frame(&vec![3; 24_000])).unwrap();
    until("speaking", || !half.log.writes.lock().unwrap().is_empty()).await;
    half.mic.send(frame(9)).unwrap();
    assert_eq!(next_audio(&mut half).await, frame(0), "half duplex: silence while it speaks");
    let mut cancelled = rig(false);
    cancelled.out.send(audio_frame(&vec![3; 24_000])).unwrap();
    until("speaking", || !cancelled.log.writes.lock().unwrap().is_empty()).await;
    cancelled.mic.send(frame(9)).unwrap();
    assert_eq!(next_audio(&mut cancelled).await, frame(9), "with echo cancellation the microphone is heard while it speaks");
}

async fn next_audio(r: &mut Rig) -> Vec<i16> {
    loop {
        if let PeerMsg::Audio(a) = next(r).await {
            return a;
        }
    }
}

#[tokio::test]
async fn a_stop_closes_the_microphone_and_the_speaker_within_a_second() {
    let mut r = rig(false);
    let t = std::time::Instant::now();
    r.ctl.cancel.cancel();
    assert_eq!(next(&mut r).await, PeerMsg::Stop);
    tokio::time::timeout(Duration::from_secs(1), &mut r.b.task).await.expect("the bridge ends within a second").unwrap();
    assert!(r.log.closed.load(Ordering::SeqCst), "the sink is closed");
    assert!(t.elapsed() < Duration::from_secs(1));
}

#[tokio::test]
async fn a_locked_screen_ends_the_session_and_says_so() {
    let mut r = rig(false);
    r.locked.store(true, Ordering::SeqCst);
    assert_eq!(next_stop(&mut r).await, PeerMsg::Stop);
    (&mut r.b.task).await.unwrap();
    assert!(details(&r).iter().any(|d| d.contains("the screen is locked")), "{:?}", details(&r));
    assert!(r.log.closed.load(Ordering::SeqCst));
}

/// The message that ends the session: not the audio and the playback reports before it.
async fn next_stop(r: &mut Rig) -> PeerMsg {
    loop {
        let m = next(r).await;
        if matches!(m, PeerMsg::Stop | PeerMsg::Closed) {
            return m;
        }
    }
}

#[tokio::test]
async fn the_death_of_the_microphone_program_is_noticed_and_never_restarted() {
    let mut r = rig(false);
    drop(std::mem::replace(&mut r.mic, mpsc::unbounded_channel().0));
    assert_eq!(next(&mut r).await, PeerMsg::Closed);
    (&mut r.b.task).await.unwrap();
    assert!(details(&r).iter().any(|d| d.contains("the fake microphone ended")), "{:?}", details(&r));
}

#[tokio::test]
async fn the_end_of_the_engine_ends_the_microphone() {
    let mut r = rig(false);
    drop(std::mem::replace(&mut r.out, mpsc::unbounded_channel().0));
    assert_eq!(next(&mut r).await, PeerMsg::Stop);
    (&mut r.b.task).await.unwrap();
    assert!(r.log.closed.load(Ordering::SeqCst));
}

struct DeadSink;

#[async_trait]
impl Sink for DeadSink {
    async fn write(&mut self, _pcm: &[i16], _rate: u32) -> Result<(), String> {
        Err("the playback program ended: no such target".into())
    }
    async fn flush(&mut self) {}
    async fn close(&mut self) {}
}

#[tokio::test]
async fn a_player_that_died_ends_the_session_with_its_sentence() {
    let (io, mic, log) = FakeIo::new();
    let (src, _) = io.open(&Targets::default()).await.unwrap();
    let mut r = rig_with(src, Box::new(DeadSink), mic, log, false);
    r.out.send(audio_frame(&[1; 480])).unwrap();
    assert_eq!(next_stop(&mut r).await, PeerMsg::Closed);
    assert!(details(&r).iter().any(|d| d.contains("no such target")), "{:?}", details(&r));
}

fn alive(pid: &str) -> bool {
    Path::new(&format!("/proc/{}", pid.trim())).exists()
}

/// The real programs' wrapper, with fake programs: after a stop and after the end of the engine no process of the session is left.
#[tokio::test]
async fn no_program_is_left_after_a_stop_or_after_the_end_of_the_engine() {
    for how in ["stop", "engine ends"] {
        let d = tempfile::tempdir().unwrap();
        write_program(d.path().join("pw-record"), "#!/bin/sh\nd=$(dirname \"$0\")\necho $$ > \"$d/record.pid\"\nwhile true; do head -c 1280 /dev/zero; sleep 0.02; done\n");
        write_program(d.path().join("pw-play"), "#!/bin/sh\nd=$(dirname \"$0\")\necho $$ >> \"$d/play.pids\"\nexec cat > /dev/null\n");
        let io = super::pw::PwIo { programs: kagent_core::platform::audio::find(Some(d.path())).unwrap() };
        let (src, sink) = io.open(&Targets::default()).await.unwrap();
        let (mic, _unused) = mpsc::unbounded_channel();
        let mut r = rig_with(src, sink, mic, Arc::new(SinkLog::default()), false);
        assert!(matches!(next(&mut r).await, PeerMsg::Audio(_)));
        r.out.send(audio_frame(&vec![2; 4800])).unwrap();
        until("the player started", || d.path().join("play.pids").exists()).await;
        let (rec, play) = (std::fs::read_to_string(d.path().join("record.pid")).unwrap(), std::fs::read_to_string(d.path().join("play.pids")).unwrap());
        assert!(alive(&rec) && alive(&play), "{how}: both run");
        let t = std::time::Instant::now();
        if how == "stop" {
            r.ctl.cancel.cancel();
        } else {
            drop(std::mem::replace(&mut r.out, mpsc::unbounded_channel().0));
        }
        tokio::time::timeout(Duration::from_secs(2), &mut r.b.task).await.expect("the bridge ends").unwrap();
        for _ in 0..50 {
            if !alive(&rec) && !alive(&play) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!alive(&rec) && !alive(&play), "{how}: a program is left");
        assert!(t.elapsed() < Duration::from_secs(1), "{how}: took {:?}", t.elapsed());
    }
}

#[tokio::test]
async fn a_lock_state_that_cannot_be_read_ends_the_session_and_says_so() {
    let (io, mic, log) = FakeIo::new();
    let (src, sink) = io.open(&Targets::default()).await.unwrap();
    let (out, out_rx) = mpsc::unbounded_channel();
    let published = Arc::new(Mutex::new(Vec::new()));
    let p = published.clone();
    let opts = Opts { half_duplex: false, locked: Arc::new(|| Box::pin(async { None })), lock_every: Duration::from_millis(20) };
    let mut b = bridge::start(src, sink, out_rx, Arc::new(move |v| p.lock().unwrap().push(v)), Control::default(), opts);
    loop {
        match tokio::time::timeout(Duration::from_secs(2), b.peer.next()).await.expect("ended") {
            Some(PeerMsg::Stop) => break,
            Some(_) => {}
            None => panic!("no stop"),
        }
    }
    (&mut b.task).await.unwrap();
    assert!(published.lock().unwrap().iter().any(|v| v["detail"].as_str().is_some_and(|d| d.contains("lock state cannot be read"))));
    assert!(log.closed.load(Ordering::SeqCst));
    drop((mic, out));
}

/// A lock read that hangs never holds back a stop.
#[tokio::test]
async fn a_hanging_lock_read_does_not_hold_back_a_stop() {
    let (io, _mic, log) = FakeIo::new();
    let (src, sink) = io.open(&Targets::default()).await.unwrap();
    let (_out, out_rx) = mpsc::unbounded_channel();
    let ctl = Control::default();
    let opts = Opts { half_duplex: false, locked: Arc::new(|| Box::pin(std::future::pending())), lock_every: Duration::from_millis(20) };
    let mut b = bridge::start(src, sink, out_rx, Arc::new(|_| {}), ctl.clone(), opts);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let t = std::time::Instant::now();
    ctl.cancel.cancel();
    tokio::time::timeout(Duration::from_secs(1), &mut b.task).await.expect("the stop is not held back").unwrap();
    assert!(t.elapsed() < Duration::from_secs(1) && log.closed.load(Ordering::SeqCst));
}

fn audio_of(v: i16) -> PeerMsg {
    PeerMsg::Audio(vec![v; 4])
}

#[tokio::test(start_paused = true)]
async fn the_queue_to_the_engine_holds_50_frames_and_drops_the_oldest_and_never_a_control_message() {
    let q = bridge::PeerQueue::new();
    q.send(PeerMsg::Playback { started: true, chunk: Some(1) });
    for i in 0..80 {
        q.send(audio_of(i));
    }
    q.send(PeerMsg::Stop);
    q.close();
    let all: Vec<PeerMsg> = q.stream().collect().await;
    let audio: Vec<i16> = all.iter().filter_map(|m| if let PeerMsg::Audio(a) = m { Some(a[0]) } else { None }).collect();
    assert_eq!(audio.len(), bridge::QUEUE_FRAMES);
    assert_eq!(audio.first(), Some(&30), "the oldest 30 were dropped");
    assert_eq!(all.first(), Some(&PeerMsg::Playback { started: true, chunk: Some(1) }), "a report is kept");
    assert_eq!(all.last(), Some(&PeerMsg::Stop));
}

#[tokio::test(start_paused = true)]
async fn audio_that_waited_while_the_engine_did_not_read_is_never_sent_later() {
    let q = bridge::PeerQueue::new();
    for i in 0..10 {
        q.send(audio_of(i));
    }
    tokio::time::sleep(bridge::MAX_AGE + Duration::from_millis(1)).await;
    q.send(audio_of(99));
    q.send(PeerMsg::Stop);
    q.close();
    let all: Vec<PeerMsg> = q.stream().collect().await;
    assert_eq!(all, vec![audio_of(99), PeerMsg::Stop], "the old frames are gone, the new one and the stop come");
}
