//! A voice session whose audio is the daemon's (voice-audio.md sections 4 and 5). `start` is the only way to open a capture program, and
//! it takes an `OwnerStart`: a value only the owner's own gestures make (the tray, `POST /api/voice/start`, listen on start; a walk test
//! fails on another place that makes one). A model's tool call, a task, a workflow, a hook, a subagent, the Telegram bot and the MCP
//! server have no path to it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};
use tokio::sync::{mpsc, Notify};
use tokio_util::sync::CancellationToken;

use super::aec::{self, Echo};
use super::bridge::{self, Control, Opts};
use super::pw::{self, PwIo};
use super::{AudioIo, Targets};
use crate::live::peer::Kind;
use crate::sections::VoiceAudio;
use crate::AppState;

/// The proof of the owner's own action. Its constructor is called in the three places of the spec and nowhere else.
pub struct OwnerStart(());

impl OwnerStart {
    pub(crate) fn new() -> Self {
        Self(())
    }
}

/// Why a session did not start, each in words that say where to set it.
#[derive(Debug, PartialEq, Eq)]
pub enum StartError {
    /// `voice.audio` is `page`.
    NotDaemon,
    Busy,
    Locked,
    /// The owner pressed Stop while the start was going on: nothing was opened.
    Stopped,
    /// The lock state cannot be read: the microphone stays off (it fails closed).
    LockUnknown,
    /// A second daemon (another `KAGENT_HOME`) does not run daemon audio: the first one's session and its fixed node names would break.
    SecondDaemon,
    /// The programs are missing, or refused by a debug build.
    Programs(String),
}

impl StartError {
    pub fn sentence(&self) -> String {
        match self {
            StartError::NotDaemon => "Voice audio is set to the window (Settings -> Voice -> Audio): the page records the microphone.".into(),
            StartError::Busy => "A voice session is already open.".into(),
            StartError::Locked => "The screen is locked: the microphone stays off.".into(),
            StartError::SecondDaemon => "This is a second KAgent daemon (another KAGENT_HOME): daemon audio runs in the owner's own daemon only, so the first one's microphone session is not broken.".into(),
            StartError::Stopped => "Stopped before the microphone opened.".into(),
            StartError::LockUnknown => "The lock state cannot be read, so the microphone stays off.".into(),
            StartError::Programs(p) => p.clone(),
        }
    }
    pub fn code(&self) -> &'static str {
        match self {
            StartError::Busy => "busy",
            _ => "unavailable",
        }
    }
}

struct Running {
    session: String,
    cancel: CancellationToken,
    muted: Arc<AtomicBool>,
    echo: Echo,
}

/// The daemon's one voice session, if any.
#[derive(Default)]
pub struct Daemon {
    running: Mutex<Option<Running>>,
    ended: Notify,
}

/// What `start` tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub session: String,
    pub echo: String,
    pub echo_sentence: String,
}

/// The one slot of the daemon's session, held from before the module is loaded and the recorder started: a second start is busy at once.
/// Dropped without `commit` (a start that failed), it frees the slot.
pub(super) struct Reservation<'a> {
    daemon: &'a Daemon,
    armed: bool,
}

impl Reservation<'_> {
    /// What the session is once its conversation and its echo state are known.
    pub(super) fn fill(&self, session: &str, echo: Echo) {
        if let Some(r) = self.daemon.running.lock().unwrap().as_mut() {
            r.session = session.to_string();
            r.echo = echo;
        }
    }
    /// The session task owns the slot from here (`Daemon::finished` frees it).
    pub(super) fn commit(mut self) {
        self.armed = false;
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if self.armed {
            *self.daemon.running.lock().unwrap() = None;
            self.daemon.ended.notify_waiters();
        }
    }
}

impl Daemon {
    /// Take the one slot, or say it is busy.
    pub(super) fn reserve(&self, ctl: &Control) -> Result<Reservation<'_>, StartError> {
        let mut r = self.running.lock().unwrap();
        if r.is_some() {
            return Err(StartError::Busy);
        }
        *r = Some(Running { session: String::new(), cancel: ctl.cancel.clone(), muted: ctl.muted.clone(), echo: Echo::HalfDuplex { why: "starting".into() } });
        Ok(Reservation { daemon: self, armed: true })
    }

    pub fn running(&self) -> bool {
        self.running.lock().unwrap().is_some()
    }

    /// The state the page, the tray and `GET /api/voice/state` show.
    pub fn state(&self) -> Value {
        match &*self.running.lock().unwrap() {
            Some(r) => json!({"running": true, "session": r.session, "muted": r.muted.load(Ordering::SeqCst), "echo": r.echo.name(), "detail": r.echo.sentence()}),
            None => json!({"running": false, "session": null, "muted": false, "echo": null, "detail": ""}),
        }
    }

    pub fn muted(&self) -> bool {
        self.running.lock().unwrap().as_ref().is_some_and(|r| r.muted.load(Ordering::SeqCst))
    }

    /// Mute or unmute; false when no session runs.
    pub fn mute(&self, on: bool) -> bool {
        match &*self.running.lock().unwrap() {
            Some(r) => {
                r.muted.store(on, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    /// End the session: its microphone is closed at once; false when none runs. Stopping is always allowed, from anyone.
    pub fn stop(&self) -> bool {
        match &*self.running.lock().unwrap() {
            Some(r) => {
                r.cancel.cancel();
                true
            }
            None => false,
        }
    }

    /// `stop`, and wait (at most `within`) until the session is over: its programs gone, its module unloaded.
    pub async fn stop_and_wait(&self, within: Duration) {
        let waiting = self.ended.notified();
        tokio::pin!(waiting);
        waiting.as_mut().enable();
        if self.stop() {
            let _ = tokio::time::timeout(within, waiting).await;
        }
    }

    fn finished(&self, session: &str) {
        let mut r = self.running.lock().unwrap();
        if r.as_ref().is_some_and(|x| x.session == session) {
            *r = None;
        }
        drop(r);
        self.ended.notify_waiters();
    }
}

/// Whether this daemon may run daemon audio (pure): the owner's own may; a second one only with the fake programs of a test (the seam of a
/// debug build), which touch nobody's audio.
pub fn allowed_here(second: bool, fake_programs: bool) -> bool {
    !second || fake_programs
}

/// Only a screen that is read as unlocked lets the microphone open.
async fn check_unlocked() -> Result<(), StartError> {
    verdict(super::lock::audio_locked().await)
}

async fn unlocked(locked: &bridge::Locked) -> Result<(), StartError> {
    verdict(locked().await)
}

fn verdict(state: Option<bool>) -> Result<(), StartError> {
    match state {
        Some(false) => Ok(()),
        Some(true) => Err(StartError::Locked),
        None => Err(StartError::LockUnknown),
    }
}

/// What `open_audio` opened.
pub(super) struct Opened {
    pub(super) source: Box<dyn super::Source>,
    pub(super) sink: Box<dyn super::Sink>,
    pub(super) aec: Option<aec::Aec>,
    pub(super) echo: Echo,
}

/// The module, the last lock read and the recorder, in that order. A Stop (`ctl.cancel`) is looked at after every wait and right before the
/// recorder is spawned: if it was pressed the module is unloaded, nothing is spawned and the start is `Stopped`.
pub(super) async fn open_audio(ctl: &Control, programs: kagent_core::platform::audio::Programs, echo_cancel: &bool, mic: &str, speaker: &str, locked: &bridge::Locked) -> Result<Opened, StartError> {
    let stopped = || ctl.cancel.is_cancelled();
    if stopped() {
        return Err(StartError::Stopped);
    }
    // The module, if it can be had: the capture and the playback then go through its nodes.
    let (aec, echo) = aec::begin(programs.pactl.as_deref(), *echo_cancel, mic, speaker).await;
    let targets = if aec.is_some() { Targets { mic: kagent_core::platform::audio::AEC_SOURCE.into(), speaker: kagent_core::platform::audio::AEC_SINK.into() } } else { Targets { mic: mic.into(), speaker: speaker.into() } };
    // Once more right before the microphone opens: the module took a moment.
    let verdict = if stopped() { Err(StartError::Stopped) } else { unlocked(locked).await };
    let verdict = verdict.and_then(|()| if stopped() { Err(StartError::Stopped) } else { Ok(()) });
    if let Err(e) = verdict {
        if let Some(a) = aec {
            a.unload().await;
        }
        return Err(e);
    }
    match (PwIo { programs }).open(&targets).await {
        Ok((source, sink)) => Ok(Opened { source, sink, aec, echo }),
        Err(e) => {
            if let Some(a) = aec {
                a.unload().await;
            }
            Err(StartError::Programs(e))
        }
    }
}

/// Open the microphone for a voice session of the daemon. Only the owner's gesture can: see `OwnerStart`.
pub async fn start(st: &Arc<AppState>, _owner: OwnerStart, session: Option<String>) -> Result<Started, StartError> {
    if !allowed_here(crate::instance::second(), crate::seams::seam(pw::SEAM).is_some()) {
        return Err(StartError::SecondDaemon);
    }
    let cfg = st.settings.read().unwrap().voice_config();
    if cfg.audio != VoiceAudio::Daemon {
        return Err(StartError::NotDaemon);
    }
    // The microphone and the speaker are named by the owner's settings: checked again here, not only where they are saved.
    for (what, name) in [("microphone", &cfg.mic_device), ("speaker", &cfg.speaker_device)] {
        if let Err(why) = kagent_core::platform::audio::check_device(name) {
            return Err(StartError::Programs(format!("The {what} name in Settings -> Voice -> Audio is not usable: {why}")));
        }
    }
    // The slot first, before anything is loaded or started: a second start is busy at once. A page session open now is busy too.
    let ctl = Control::default();
    let slot = st.voice_audio.reserve(&ctl)?;
    if !st.live_sessions.lock().unwrap().is_empty() {
        return Err(StartError::Busy);
    }
    check_unlocked().await?;
    let programs = pw::locate().map_err(StartError::Programs)?;
    let locked: bridge::Locked = Arc::new(|| Box::pin(super::lock::audio_locked()));
    let opened = open_audio(&ctl, programs, &cfg.echo_cancel, &cfg.mic_device, &cfg.speaker_device, &locked).await?;
    let (source, sink, aec, echo) = (opened.source, opened.sink, opened.aec, opened.echo);
    let id = match session {
        Some(s) => s,
        None => st.agent.store().create_with("Voice session", kagent_core::session::SessionOrigin::Voice, None).await.map_err(|e| StartError::Programs(format!("could not make the conversation: {e}")))?.id,
    };
    slot.fill(&id, echo.clone());
    slot.commit();
    let started = Started { session: id.clone(), echo: echo.name().into(), echo_sentence: echo.sentence() };
    let events = st.events.clone();
    let sid = id.clone();
    let publish: bridge::Publish = Arc::new(move |frame| {
        let _ = events.send(AgentEvent::VoiceFrame { session_id: sid.clone(), frame });
    });
    let (out_tx, out_rx) = mpsc::unbounded_channel::<Value>();
    let b = bridge::start(source, sink, out_rx, publish.clone(), ctl.clone(), Opts { half_duplex: matches!(echo, Echo::HalfDuplex { .. }), locked, lock_every: bridge::LOCK_EVERY });
    tokio::spawn(super::notice::listening(st.clone(), id.clone()));
    let st2 = st.clone();
    let cancel = ctl.cancel.clone();
    tokio::spawn(async move {
        // Held to the end of the task: dropped or unwound, the module is unloaded.
        let held = aec;
        let mut run = Box::pin(crate::live::run_session(st2.clone(), Some(id.clone()), b.peer, out_tx, Kind::Daemon));
        tokio::select! {
            r = &mut run => {
                if let Err(e) = r {
                    tracing::warn!("daemon voice session ended with error: {e:#}");
                }
            }
            _ = cancel.cancelled() => {
                // A stop: the engine gets a few seconds to say goodbye; the microphone is already closed.
                let _ = tokio::time::timeout(Duration::from_secs(3), &mut run).await;
            }
        }
        drop(run);
        cancel.cancel();
        let _ = b.task.await;
        if let Some(a) = held {
            a.unload().await;
        }
        st2.voice_audio.finished(&id);
        tracing::info!("daemon voice session over");
    });
    Ok(started)
}

/// At the daemon's start: unload an echo-cancel module an earlier daemon left (a crash).
pub async fn sweep_at_start() {
    // A second daemon's sweep would unload the first one's module and end its programs.
    if !allowed_here(crate::instance::second(), crate::seams::seam(pw::SEAM).is_some()) {
        return;
    }
    let ended = super::leftovers::sweep().await;
    if !ended.is_empty() {
        tracing::info!("voice audio: ended {} audio program(s) a crash left: {ended:?}", ended.len());
    }
    let Ok(programs) = pw::locate() else { return };
    if let Some(pactl) = programs.pactl {
        let n = aec::sweep(&pactl).await;
        if n > 0 {
            tracing::info!("voice audio: unloaded {n} echo-cancel module(s) a crash left");
        }
    }
}
