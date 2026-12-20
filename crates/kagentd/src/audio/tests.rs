//! The audio layer against fake programs (`kagent_core::testkit::write_program`) and a fake sink: arguments, frames, the death of a
//! program, the flush, the pacing, the seam. No test opens a device or runs a real audio program.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use kagent_core::platform::audio::{self, Backend, Programs, FRAME_SAMPLES};
use kagent_core::testkit::write_program;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::fake::{FakeSink, SinkLog};
use super::play::{self, Cmd, Pacer, Speaking};
use super::pw::{PwSink, PwSource, SEAM};
use super::{Sink, Source};
use crate::live::peer::PeerMsg;

fn programs(dir: &Path) -> Programs {
    audio::find(Some(dir)).unwrap()
}

fn gone(pid: u32) -> bool {
    for _ in 0..50 {
        if !Path::new(&format!("/proc/{pid}")).exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn ramp(n: usize) -> Vec<u8> {
    (0..n).flat_map(|i| ((i % 30_000) as i16).to_le_bytes()).collect()
}

/// A folder with the three fake programs: the recorder prints a fixture and ends, the player appends what it is given to `play.raw`.
fn bin(record_tail: &str) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("fixture.raw"), ramp(FRAME_SAMPLES * 3 + 50)).unwrap();
    write_program(d.path().join("pw-record"), format!("#!/bin/sh\nd=$(dirname \"$0\")\nprintf '%s\\n' \"$@\" > \"$d/record.args\"\necho $$ > \"$d/record.pid\"\ncat \"$d/fixture.raw\"\n{record_tail}\n"));
    write_program(d.path().join("pw-play"), "#!/bin/sh\nd=$(dirname \"$0\")\nprintf '%s\\n' \"$@\" > \"$d/play.args\"\necho $$ >> \"$d/play.pids\"\nexec cat >> \"$d/play.raw\"\n");
    write_program(d.path().join("pactl"), "#!/bin/sh\nexit 0\n");
    d
}

fn read(p: PathBuf) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

async fn until(what: &str, ok: impl Fn() -> bool) {
    for _ in 0..200 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out: {what}");
}

#[tokio::test]
async fn the_recorder_gives_frames_of_640_and_its_end_is_an_error_with_what_it_said() {
    let d = bin("echo 'node not found: nope' >&2\nexit 3");
    let mut s = PwSource::start(&programs(d.path()), "").unwrap();
    for n in 0..3 {
        let f = s.next().await.unwrap();
        assert_eq!(f.len(), FRAME_SAMPLES);
        assert_eq!(f[0], (n * FRAME_SAMPLES) as i16, "frames follow each other");
    }
    let e = s.next().await.unwrap_err();
    assert!(e.starts_with("pw-record ended (exit status: 3)") && e.contains("node not found: nope"), "{e}");
}

#[tokio::test]
async fn the_recorder_runs_with_the_exact_arguments_and_no_path() {
    let d = bin("exit 0");
    let mut s = PwSource::start(&programs(d.path()), "kagent_aec_source").unwrap();
    let _ = s.next().await;
    let args = read(d.path().join("record.args"));
    let want = audio::capture_args(Backend::PipeWire, "kagent_aec_source").unwrap();
    assert_eq!(args.lines().map(String::from).collect::<Vec<_>>(), want);
    assert_eq!(want.last().unwrap(), "-", "standard output");
    assert!(!want.iter().any(|a| a.starts_with('/') || a.starts_with('~') || [".raw", ".wav", ".pcm"].iter().any(|x| a.ends_with(x))), "no path in {want:?}");
    s.close().await;
}

#[tokio::test]
async fn closing_the_source_ends_the_recorder_at_once() {
    let d = bin("exec sleep 60");
    let mut s = PwSource::start(&programs(d.path()), "").unwrap();
    let _ = s.next().await.unwrap();
    let pid = s.id().unwrap();
    assert!(Path::new(&format!("/proc/{pid}")).exists());
    s.close().await;
    assert!(gone(pid), "the recorder is still there");
}

#[tokio::test]
async fn dropping_the_source_kills_the_recorder() {
    let d = bin("exec sleep 60");
    let mut s = PwSource::start(&programs(d.path()), "").unwrap();
    let _ = s.next().await.unwrap();
    let pid = s.id().unwrap();
    drop(s);
    assert!(gone(pid), "kill_on_drop did not end the recorder");
}

fn sink(d: &Path, target: &str) -> PwSink {
    PwSink::new(programs(d), target)
}

#[tokio::test]
async fn the_player_gets_the_samples_and_the_flush_kills_it_and_the_next_write_starts_another() {
    let d = bin("exit 0");
    let mut k = sink(d.path(), "");
    k.write(&[1, 2, 3, 4], 24_000).await.unwrap();
    until("the player has the samples", || std::fs::metadata(d.path().join("play.raw")).map(|m| m.len() == 8).unwrap_or(false)).await;
    assert_eq!(read(d.path().join("play.args")).lines().map(String::from).collect::<Vec<_>>(), audio::play_args(Backend::PipeWire, 24_000, "").unwrap());
    let first = k.id().unwrap();
    let t = std::time::Instant::now();
    k.flush().await;
    assert!(gone(first) && t.elapsed() < Duration::from_secs(1), "the flush ends the player within a second");
    assert!(k.id().is_none());
    k.write(&[5, 6], 24_000).await.unwrap();
    let second = k.id().unwrap();
    assert_ne!(first, second, "a new player");
    k.close().await;
    assert!(gone(second));
}

#[tokio::test]
async fn a_player_that_died_is_an_error_of_the_next_writes() {
    let d = bin("exit 0");
    write_program(d.path().join("pw-play"), "#!/bin/sh\necho 'no such target' >&2\nexit 1\n");
    let mut k = sink(d.path(), "");
    let mut err = None;
    for _ in 0..40 {
        if let Err(e) = k.write(&[0; 4800], 24_000).await {
            err = Some(e);
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let e = err.expect("a write to a dead player fails");
    assert!(e.starts_with("the playback program ended"), "{e}");
    k.close().await;
}

#[test]
fn a_debug_build_runs_only_the_programs_of_the_seam_folder() {
    let _g = crate::seams::test_guard();
    std::env::remove_var(SEAM);
    let e = super::pw::locate().unwrap_err();
    assert!(e.contains(SEAM), "{e}");
    let empty = tempfile::tempdir().unwrap();
    std::env::set_var(SEAM, empty.path());
    assert_eq!(super::pw::locate().unwrap_err(), audio::MISSING);
    let d = bin("exit 0");
    std::env::set_var(SEAM, d.path());
    let p = super::pw::locate().unwrap();
    assert!(p.record.starts_with(d.path()) && p.play.starts_with(d.path()), "{p:?}");
    std::env::remove_var(SEAM);
}

/// S8 of the second review: a debug build refuses a seam folder whose programs are links to the real system ones.
#[test]
fn the_seam_folder_may_hold_fake_programs_only_never_links_to_system_ones() {
    let _g = crate::seams::test_guard();
    let d = tempfile::tempdir().unwrap();
    for name in ["pw-record", "pw-play"] {
        std::os::unix::fs::symlink("/bin/sh", d.path().join(name)).unwrap();
    }
    std::env::set_var(SEAM, d.path());
    let e = super::pw::locate().unwrap_err();
    assert!(e.contains("is a system program"), "{e}");
    std::env::remove_var(SEAM);
}

#[test]
fn the_pacer_keeps_at_most_200_ms_queued_after_a_write() {
    let t0 = Instant::now();
    let mut p = Pacer::default();
    let slice = Duration::from_millis(100);
    let mut now = t0;
    let mut writes = Vec::new();
    for _ in 0..6 {
        now += p.delay(now, slice);
        p.wrote(now, slice);
        writes.push(now - t0);
        assert!(p.until().unwrap() - now <= play::AHEAD, "{:?}", p.until().unwrap() - now);
    }
    let ms: Vec<u128> = writes.iter().map(|d| d.as_millis()).collect();
    assert_eq!(ms, [0, 0, 100, 200, 300, 400]);
    p.reset();
    assert_eq!(p.delay(now, slice), Duration::ZERO);
    assert!(!p.playing(now));
}

struct Rig {
    tx: mpsc::UnboundedSender<Cmd>,
    events: mpsc::UnboundedReceiver<PeerMsg>,
    faults: mpsc::UnboundedReceiver<String>,
    log: Arc<SinkLog>,
    speaking: Arc<Speaking>,
    task: tokio::task::JoinHandle<()>,
}

fn rig() -> Rig {
    let (tx, rx) = mpsc::unbounded_channel();
    let (ev_tx, events) = mpsc::unbounded_channel();
    let (f_tx, faults) = mpsc::unbounded_channel();
    let log = Arc::new(SinkLog::default());
    let speaking = Arc::new(Speaking::default());
    let task = tokio::spawn(play::run(Box::new(FakeSink(log.clone())), rx, ev_tx, f_tx, speaking.clone()));
    Rig { tx, events, faults, log, speaking, task }
}

fn play_ms(ms: usize) -> Cmd {
    Cmd::Play { pcm: vec![7; 16 * ms], rate: 16_000 }
}

#[tokio::test(start_paused = true)]
async fn the_player_paces_its_writes_and_reports_the_start_and_the_end() {
    let mut r = rig();
    let t0 = Instant::now();
    r.tx.send(play_ms(300)).unwrap();
    assert_eq!(r.events.recv().await, Some(PeerMsg::Playback { started: true, chunk: Some(1) }));
    assert_eq!(r.events.recv().await, Some(PeerMsg::Playback { started: false, chunk: Some(1) }));
    assert_eq!(Instant::now() - t0, Duration::from_millis(300), "the end is when the audio ends");
    let at: Vec<u128> = r.log.at.lock().unwrap().iter().map(|t| (*t - t0).as_millis()).collect();
    assert_eq!(at, [0, 0, 100], "two slices at once, the third when 200 ms are left");
    assert!(r.speaking.at(Instant::now(), Duration::from_millis(100)) && !r.speaking.at(Instant::now(), Duration::ZERO), "speaking for a tail after the end");
}

#[tokio::test(start_paused = true)]
async fn audio_that_follows_audio_is_one_playback_and_the_chunks_are_counted() {
    let mut r = rig();
    r.tx.send(play_ms(100)).unwrap();
    r.tx.send(play_ms(100)).unwrap();
    assert_eq!(r.events.recv().await, Some(PeerMsg::Playback { started: true, chunk: Some(1) }));
    assert_eq!(r.events.recv().await, Some(PeerMsg::Playback { started: false, chunk: Some(2) }), "one start, one end, both messages counted");
    r.tx.send(play_ms(100)).unwrap();
    assert_eq!(r.events.recv().await, Some(PeerMsg::Playback { started: true, chunk: Some(3) }), "after silence a new playback");
}

#[tokio::test(start_paused = true)]
async fn a_flush_drops_the_queue_stops_the_player_and_reports_no_end() {
    let mut r = rig();
    r.tx.send(play_ms(2000)).unwrap();
    assert_eq!(r.events.recv().await, Some(PeerMsg::Playback { started: true, chunk: Some(1) }));
    tokio::time::sleep(Duration::from_millis(50)).await;
    r.tx.send(Cmd::Flush).unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(r.log.flushes.load(Ordering::SeqCst), 1);
    assert_eq!(r.log.writes.lock().unwrap().len(), 2, "what was queued is not written after the flush");
    assert!(r.events.try_recv().is_err(), "an interrupted answer reports no end");
    assert!(!r.speaking.at(Instant::now(), Duration::ZERO));
}

#[tokio::test(start_paused = true)]
async fn the_player_ends_and_closes_its_sink_when_its_channel_closes() {
    let r = rig();
    drop(r.tx);
    r.task.await.unwrap();
    assert!(r.log.closed.load(Ordering::SeqCst));
    let mut faults = r.faults;
    assert!(faults.try_recv().is_err());
}

#[tokio::test]
async fn the_programs_io_opens_a_source_and_a_sink_for_the_targets() {
    use super::{AudioIo, Targets};
    let d = bin("exit 0");
    let io = super::pw::PwIo { programs: programs(d.path()) };
    let (mut source, mut sink) = io.open(&Targets { mic: "mic.1".into(), speaker: "spk.2".into() }).await.unwrap();
    assert_eq!(source.next().await.unwrap().len(), FRAME_SAMPLES);
    assert_eq!(read(d.path().join("record.args")).lines().map(String::from).collect::<Vec<_>>(), audio::capture_args(Backend::PipeWire, "mic.1").unwrap());
    sink.write(&[1, 2], 16_000).await.unwrap();
    until("the player started", || d.path().join("play.args").exists()).await;
    assert_eq!(read(d.path().join("play.args")).lines().map(String::from).collect::<Vec<_>>(), audio::play_args(Backend::PipeWire, 16_000, "spk.2").unwrap());
    source.close().await;
    sink.close().await;
}

#[tokio::test]
async fn the_fake_io_hands_out_its_ends_once() {
    use super::fake::FakeIo;
    use super::{AudioIo, Targets};
    let (io, mic, log) = FakeIo::new();
    let (mut source, mut sink) = io.open(&Targets::default()).await.unwrap();
    mic.send(vec![1; FRAME_SAMPLES]).unwrap();
    assert_eq!(source.next().await.unwrap().len(), FRAME_SAMPLES);
    sink.write(&[3], 24_000).await.unwrap();
    assert_eq!(log.writes.lock().unwrap().len(), 1);
    assert!(io.open(&Targets::default()).await.is_err());
    source.close().await;
    assert!(source.next().await.is_err());
}

/// A fake `pactl`: it logs every call, and answers from files in its folder.
fn fake_pactl(d: &Path) {
    write_program(
        d.join("pactl"),
        "#!/bin/sh\nd=$(dirname \"$0\")\necho \"$*\" >> \"$d/pactl.log\"\ncase \"$1\" in\n  load-module) if [ -f \"$d/load.fail\" ]; then echo 'Failure: Module initialization failed' >&2; exit 1; fi; echo 42 ;;\n  list) cat \"$d/$2-$3.txt\" 2>/dev/null ;;\nesac\nexit 0\n",
    );
}

fn calls(d: &Path) -> Vec<String> {
    read(d.join("pactl.log")).lines().map(String::from).collect()
}

fn with_nodes(d: &Path) {
    std::fs::write(d.join("short-sources.txt"), "7\tkagent_aec_source\tPipeWire\ts16le\tRUNNING\n").unwrap();
    std::fs::write(d.join("short-sinks.txt"), "8\tkagent_aec_sink\tPipeWire\ts16le\tRUNNING\n").unwrap();
}

#[tokio::test]
async fn the_module_is_loaded_for_the_session_and_unloaded_by_its_index() {
    let d = tempfile::tempdir().unwrap();
    fake_pactl(d.path());
    with_nodes(d.path());
    let (aec, echo) = super::aec::begin(Some(&d.path().join("pactl")), true, "mic.1", "").await;
    assert_eq!(echo, super::aec::Echo::Cancelled);
    assert_eq!(aec.as_ref().unwrap().index(), 42);
    assert_eq!(calls(d.path())[0], "load-module module-echo-cancel aec_method=webrtc source_name=kagent_aec_source sink_name=kagent_aec_sink source_master=mic.1");
    aec.unwrap().unload().await;
    assert_eq!(calls(d.path()).last().unwrap(), "unload-module 42");
    assert_eq!(calls(d.path()).iter().filter(|c| c.starts_with("unload-module")).count(), 1, "unloaded once, not again by the drop");
}

#[tokio::test]
async fn without_the_module_the_session_is_half_duplex_and_says_why() {
    let d = tempfile::tempdir().unwrap();
    fake_pactl(d.path());
    let (a, off) = super::aec::begin(Some(&d.path().join("pactl")), false, "", "").await;
    assert!(a.is_none() && matches!(&off, super::aec::Echo::HalfDuplex { why } if why.contains("turned off")));
    assert!(calls(d.path()).is_empty(), "turned off: pactl is not run");
    let (a, none) = super::aec::begin(None, true, "", "").await;
    assert!(a.is_none() && matches!(&none, super::aec::Echo::HalfDuplex { why } if why.contains("not installed")));
    std::fs::write(d.path().join("load.fail"), "").unwrap();
    let (a, failed) = super::aec::begin(Some(&d.path().join("pactl")), true, "", "").await;
    assert!(a.is_none());
    assert!(matches!(&failed, super::aec::Echo::HalfDuplex { why } if why == "Failure: Module initialization failed"), "{failed:?}");
    assert!(failed.sentence().contains("barge-in is off, headphones recommended"));
}

#[tokio::test]
async fn nodes_that_do_not_appear_unload_the_module_and_half_duplex_follows() {
    let d = tempfile::tempdir().unwrap();
    fake_pactl(d.path());
    let (aec, echo) = super::aec::begin(Some(&d.path().join("pactl")), true, "", "").await;
    assert!(aec.is_none() && matches!(echo, super::aec::Echo::HalfDuplex { .. }));
    for _ in 0..100 {
        if calls(d.path()).last().is_some_and(|c| c == "unload-module 42") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let c = calls(d.path());
    assert!(c.first().unwrap().starts_with("load-module") && c.last().unwrap() == "unload-module 42", "{c:?}");
}

#[tokio::test]
async fn the_module_is_unloaded_when_the_session_task_panics() {
    let d = tempfile::tempdir().unwrap();
    fake_pactl(d.path());
    with_nodes(d.path());
    let (aec, _) = super::aec::begin(Some(&d.path().join("pactl")), true, "", "").await;
    let task = tokio::spawn(async move {
        let _held = aec;
        panic!("the session failed");
    });
    assert!(task.await.unwrap_err().is_panic());
    // The unload runs on a thread of its own: wait for it.
    for _ in 0..100 {
        if calls(d.path()).last().is_some_and(|c| c == "unload-module 42") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(calls(d.path()).last().unwrap(), "unload-module 42", "Drop unloaded it");
}

#[tokio::test]
async fn the_sweep_at_start_unloads_what_a_crash_left_and_only_that() {
    let d = tempfile::tempdir().unwrap();
    fake_pactl(d.path());
    std::fs::write(d.path().join("short-modules.txt"), "3\tmodule-device-restore\t\n19\tmodule-echo-cancel\taec_method=webrtc source_name=kagent_aec_source sink_name=kagent_aec_sink\n20\tmodule-echo-cancel\tsource_name=mine\n").unwrap();
    assert_eq!(super::aec::sweep(&d.path().join("pactl")).await, 1);
    assert_eq!(calls(d.path()), ["list short modules", "unload-module 19"]);
}

/// A fake `loginctl`: `show_session` is what the question of the lock does; the session is this user's and x11 unless a test says otherwise.
fn fake_loginctl(d: &Path, show_session: &str) {
    fake_loginctl_of(d, show_session, "$(id -u)", "x11");
}

fn fake_loginctl_of(d: &Path, show_session: &str, user: &str, kind: &str) {
    write_program(d.join("loginctl"), format!("#!/bin/sh\ncase \"$1\" in\n  show-user) echo c7 ;;\n  show-session) case \"$4\" in\n    User) echo {user} ;;\n    Type) echo {kind} ;;\n    LockedHint) {show_session} ;;\n  esac ;;\nesac\n"));
}

#[tokio::test]
async fn the_lock_state_is_read_from_loginctl_and_fails_closed() {
    use super::lock::read;
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("loginctl");
    for (body, want) in [("echo yes", Some(true)), ("echo no", Some(false)), ("exit 1", None), ("echo", None), ("echo maybe", None)] {
        fake_loginctl(d.path(), body);
        assert_eq!(read(&p, Some("c3")).await, want, "{body}");
        assert_eq!(read(&p, None).await, want, "{body}: with no session in the environment the user's Display session is asked");
    }
    assert_eq!(read(&d.path().join("missing"), Some("c3")).await, None, "no loginctl");
    fake_loginctl(d.path(), "echo no");
    assert_eq!(read(&p, Some("bad id; rm")).await, Some(false), "a bad id in the environment is not used: the Display session is");
}

/// S7 of the second review: the session must be this user's and graphical; a tty or ssh session (its `LockedHint` is always "no") and
/// another user's are unknown, which counts as locked.
#[tokio::test]
async fn a_session_that_is_not_the_owners_or_not_graphical_is_an_unknown_lock() {
    use super::lock::read;
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("loginctl");
    for kind in ["tty", "unspecified", "web"] {
        fake_loginctl_of(d.path(), "echo no", "$(id -u)", kind);
        assert_eq!(read(&p, Some("c3")).await, None, "{kind}");
    }
    fake_loginctl_of(d.path(), "echo no", "0", "x11");
    assert_eq!(read(&p, Some("c3")).await, None, "another user's session");
    for kind in ["x11", "wayland", "mir"] {
        fake_loginctl_of(d.path(), "echo no", "$(id -u)", kind);
        assert_eq!(read(&p, Some("c3")).await, Some(false), "{kind}");
    }
}

#[tokio::test]
async fn a_loginctl_that_hangs_is_none_within_two_seconds_and_is_killed() {
    use super::lock::read;
    let d = tempfile::tempdir().unwrap();
    fake_loginctl(d.path(), "echo $$ > \"$(dirname \"$0\")/pid\"; exec sleep 60");
    let t = std::time::Instant::now();
    assert_eq!(read(&d.path().join("loginctl"), Some("c3")).await, None);
    assert!(t.elapsed() < Duration::from_secs(4));
    let pid = read_pid(d.path());
    assert!(gone(pid), "the hanging loginctl was killed");
}

fn read_pid(d: &Path) -> u32 {
    read(d.join("pid")).trim().parse().unwrap()
}

/// A `pactl unload-module` that hangs does not hold a worker and is killed after 2 s: the drop returns at once.
#[tokio::test]
async fn a_hanging_unload_on_drop_blocks_nothing_and_is_killed() {
    let d = tempfile::tempdir().unwrap();
    write_program(d.path().join("pactl"), "#!/bin/sh\nd=$(dirname \"$0\")\ncase \"$1\" in\n  load-module) echo 42 ;;\n  list) cat \"$d/$2-$3.txt\" 2>/dev/null ;;\n  unload-module) echo $$ > \"$d/hang.pid\"; exec sleep 60 ;;\nesac\n");
    with_nodes(d.path());
    let (aec, _) = super::aec::begin(Some(&d.path().join("pactl")), true, "", "").await;
    let t = std::time::Instant::now();
    drop(aec);
    assert!(t.elapsed() < Duration::from_millis(500), "the drop did not wait for pactl: {:?}", t.elapsed());
    for _ in 0..100 {
        if d.path().join("hang.pid").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let pid: u32 = read(d.path().join("hang.pid")).trim().parse().unwrap();
    assert!(Path::new(&format!("/proc/{pid}")).exists());
    tokio::time::sleep(Duration::from_millis(2300)).await;
    assert!(gone(pid), "killed after its 2 seconds");
}
