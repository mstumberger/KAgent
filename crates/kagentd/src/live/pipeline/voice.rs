//! KAgent's voice in pipeline voice (voice.md section 15.2): what the Brain writes becomes pieces, each piece a text-to-speech request,
//! each answer's audio sent to the page as it comes. `Ctl` is what the loop holds: say something, stop at once (barge-in), ask whether
//! KAgent is speaking. Two tasks serve it: `events` turns the Brain's events into pieces, `synth` makes and sends the audio.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine;
use kagent_core::protocol::{AgentEvent, TurnStatus, Via};
use kagent_providers::voice::{AudioFormat, SpeechAudio};
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::asked::{Asked, Lost, Question};
use super::speak::Chunker;
use super::timing::Timing;
use crate::live::{brain, confirm};
use crate::speech::SpeechError;
use crate::voice_levels::Who;
use crate::AppState;

/// Half a second of 24 kHz PCM16: audio is sent in blocks of this size, so a barge-in stops within half a second of audio even
/// for a long piece, and the orb follows the voice.
const BLOCK_BYTES: usize = 24_000;

/// What makes the audio of a piece: the daemon's text-to-speech provider, or a script in a test.
#[async_trait]
pub(super) trait Mouth: Send + Sync {
    async fn speak(&self, text: &str) -> Result<SpeechAudio, SpeechError>;
    /// The loudness of audio that goes out (the orb follows it).
    fn level(&self, _samples: &[i16]) {}
}

pub(super) struct RealMouth(pub Arc<AppState>);

#[async_trait]
impl Mouth for RealMouth {
    async fn speak(&self, text: &str) -> Result<SpeechAudio, SpeechError> {
        self.0.speech.speak(text, AudioFormat::Pcm).await
    }
    fn level(&self, samples: &[i16]) {
        self.0.levels.feed_pcm16(Who::Assistant, samples);
    }
}

pub(super) enum Piece {
    /// `mark`: 0, or the number `say_marked` gave, told by `audio_began` when the piece's audio starts.
    Say { epoch: u64, text: String, mark: u64 },
    /// The answer is over: tell the page, unless it was interrupted since.
    Done { epoch: u64 },
}

/// What the loop holds of KAgent's voice.
pub struct Ctl {
    /// Raised by every barge-in and every cancelled answer: a piece made under an older epoch is dropped.
    epoch: AtomicU64,
    /// Pieces handed to `synth` and not finished yet.
    pending: AtomicUsize,
    /// When the audio sent so far has been played, as far as the page can tell.
    playing_until: Mutex<Instant>,
    turns_started: AtomicU64,
    /// The last mark given, and the last mark whose audio began.
    marks: AtomicU64,
    began: AtomicU64,
    /// What KAgent said lately, with when its audio played: an utterance that is only an echo of it is no answer (`gate::echo`).
    spoken: Mutex<Vec<Spoken>>,
    /// The audio messages sent to the page so far: the page counts them too, and names one in its reports of playback.
    chunks: AtomicU64,
    /// When the page reported its playback ended, with the count of audio messages it had got then.
    ends: Mutex<Vec<(u64, Instant)>>,
    /// The question said last, the only one his words answer (`asked.rs`).
    asked: Mutex<Asked>,
    tx: mpsc::UnboundedSender<Piece>,
    out: mpsc::UnboundedSender<Value>,
    pub timing: Mutex<Timing>,
}

impl Ctl {
    pub(super) fn new(out: mpsc::UnboundedSender<Value>) -> (Arc<Self>, mpsc::UnboundedReceiver<Piece>) {
        let (tx, rx) = mpsc::unbounded_channel::<Piece>();
        (
            Arc::new(Self {
                epoch: AtomicU64::new(0),
                pending: AtomicUsize::new(0),
                // Nothing has played yet: the session starts quiet.
                playing_until: Mutex::new(Instant::now().checked_sub(Duration::from_secs(60)).unwrap_or_else(Instant::now)),
                turns_started: AtomicU64::new(0),
                marks: AtomicU64::new(0),
                began: AtomicU64::new(0),
                spoken: Mutex::new(Vec::new()),
                chunks: AtomicU64::new(0),
                ends: Mutex::new(Vec::new()),
                asked: Mutex::new(Asked::default()),
                tx,
                out,
                timing: Mutex::new(Timing::default()),
            }),
            rx,
        )
    }

    /// Say `text` as one piece (a question of the gate, a greeting, the Brain's words, a failure). It is newer than the question asked
    /// before it, which his words no longer answer.
    pub fn say(&self, text: String) {
        self.asked.lock().unwrap().other();
        self.send_piece(text, 0);
    }

    /// Ask `question` with `text` as one piece: from now on the only question his words answer, once its audio plays (`asked.rs`).
    /// The number is the piece's: `audio_began` tells when its audio started (an outcome is told then).
    pub fn ask(&self, question: Question, text: String) -> u64 {
        let mark = self.marks.fetch_add(1, Ordering::SeqCst) + 1;
        self.asked.lock().unwrap().ask(question, mark);
        self.send_piece(text, mark);
        mark
    }

    /// The question words answer: `began` is when he began to speak, `None` for typed words.
    pub fn answers(&self, began: Option<Instant>) -> Option<Question> {
        self.asked.lock().unwrap().answers(began).cloned()
    }

    /// He answered the question (or it is over): his next words answer nothing.
    pub fn answered(&self) {
        self.asked.lock().unwrap().end();
    }

    /// The question that stopped being answerable before he answered it, once.
    pub fn take_lost(&self) -> Option<(Question, Lost)> {
        self.asked.lock().unwrap().take_lost()
    }

    fn send_piece(&self, text: String, mark: u64) {
        self.pending.fetch_add(1, Ordering::SeqCst);
        let _ = self.tx.send(Piece::Say { epoch: self.epoch.load(Ordering::SeqCst), text, mark });
    }

    /// The audio of the piece `say_marked` numbered `mark` began.
    pub fn audio_began(&self, mark: u64) -> bool {
        mark != 0 && self.began.load(Ordering::SeqCst) == mark
    }

    /// Nothing is being made and nothing has played for `d`.
    pub fn quiet_for(&self, d: Duration) -> bool {
        self.pending.load(Ordering::SeqCst) == 0 && Instant::now() >= *self.playing_until.lock().unwrap() + d
    }

    /// What KAgent said within `ECHO_MEMORY` of now, each with the end of its playback the page reported, if it did.
    pub fn spoken(&self) -> Vec<Spoken> {
        let mut spoken = self.spoken.lock().unwrap();
        spoken.retain(|s| s.until.elapsed() <= super::gate::ECHO_MEMORY);
        let ends = self.ends.lock().unwrap();
        spoken.iter().map(|s| Spoken { heard_end: heard_end(&ends, s), ..s.clone() }).collect()
    }

    /// The page reported its playback (`{"type": "playback", "state": "start"|"end", "chunk": n}`, web/src/voice/live.ts): it began with
    /// audio message `n` after silence, or it ended with all `n` messages it got played. Measured ends replace the daemon's reckoning.
    pub fn page_played(&self, started: bool, chunk: u64, at: Instant) {
        if started {
            self.asked.lock().unwrap().page_started(chunk, at);
            return;
        }
        let mut ends = self.ends.lock().unwrap();
        ends.retain(|(_, e)| e.elapsed() <= super::gate::ECHO_MEMORY);
        ends.push((chunk, at));
    }

    /// The outcome of piece `mark` is still the question said last, not cut (its subject is set only then).
    pub fn still_asks(&self, mark: u64) -> bool {
        self.asked.lock().unwrap().still_asks(mark)
    }

    fn done(&self) {
        let _ = self.tx.send(Piece::Done { epoch: self.epoch.load(Ordering::SeqCst) });
    }

    /// Stop at once: the pieces in flight are dropped, the page flushes what it holds, and the rest of the answer in progress is not spoken.
    pub fn interrupt(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        let now = Instant::now();
        *self.playing_until.lock().unwrap() = now;
        self.asked.lock().unwrap().interrupted(now);
        let _ = self.out.send(json!({"type": "interrupted"}));
    }

    /// KAgent speaks or is about to: a piece is being made, or audio is still playing.
    pub fn speaking(&self) -> bool {
        self.pending.load(Ordering::SeqCst) > 0 || Instant::now() < *self.playing_until.lock().unwrap()
    }

    pub fn turns_started(&self) -> u64 {
        self.turns_started.load(Ordering::SeqCst)
    }

    fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }
}

/// The first end of playback the page reported for piece `s`: one that came with its last audio message or later. A report earlier than
/// the piece's start is an older piece's (or a wrong clock) and is ignored.
pub(super) fn heard_end(ends: &[(u64, Instant)], s: &Spoken) -> Option<Instant> {
    ends.iter().filter(|(n, at)| *n >= s.last_chunk && *at >= s.from).map(|(_, at)| *at).min()
}

/// A piece KAgent said, and when its audio played.
#[derive(Debug, Clone)]
pub struct Spoken {
    pub text: String,
    pub from: Instant,
    /// The daemon's reckoning of the end of its playback.
    pub until: Instant,
    /// The number of its last audio message.
    pub last_chunk: u64,
    /// When the page reported its playback over (with this piece played), if it did.
    pub heard_end: Option<Instant>,
}

/// Make the audio of each piece, in order, and send it to the page.
pub(super) async fn synth(mouth: Arc<dyn Mouth>, ctl: Arc<Ctl>, mut rx: mpsc::UnboundedReceiver<Piece>, cancel: CancellationToken) {
    loop {
        let piece = tokio::select! {
            p = rx.recv() => match p { Some(p) => p, None => return },
            _ = cancel.cancelled() => return,
        };
        match piece {
            Piece::Done { epoch } => {
                if epoch == ctl.epoch() {
                    let _ = ctl.out.send(json!({"type": "turnComplete"}));
                }
            }
            Piece::Say { epoch, text, mark } => {
                if epoch == ctl.epoch() {
                    ctl.timing.lock().unwrap().tts_requested(Instant::now());
                    match mouth.speak(&text).await {
                        Ok(audio) if epoch == ctl.epoch() && !audio.bytes.is_empty() => {
                            if mark != 0 {
                                ctl.began.store(mark, Ordering::SeqCst);
                            }
                            let from = (*ctl.playing_until.lock().unwrap()).max(Instant::now());
                            ctl.asked.lock().unwrap().playing(mark, from, ctl.chunks.load(Ordering::SeqCst) + 1);
                            send_audio(mouth.as_ref(), &ctl, &audio.bytes, audio.rate, epoch);
                            let until = *ctl.playing_until.lock().unwrap();
                            if epoch == ctl.epoch() {
                                ctl.asked.lock().unwrap().played_until(mark, until);
                            }
                            let last_chunk = ctl.chunks.load(Ordering::SeqCst);
                            ctl.spoken.lock().unwrap().push(Spoken { text: text.clone(), from, until, last_chunk, heard_end: None });
                        }
                        Ok(audio) => ctl.asked.lock().unwrap().dropped(mark, !audio.bytes.is_empty()),
                        Err(e) => {
                            ctl.asked.lock().unwrap().dropped(mark, false);
                            tracing::warn!("pipeline voice: text to speech failed: {e}");
                            let _ = ctl.out.send(json!({"type": "notice", "text": e.plain()}));
                        }
                    }
                } else {
                    // Dropped by a barge-in before it was made.
                    ctl.asked.lock().unwrap().dropped(mark, true);
                }
                ctl.pending.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }
}

fn send_audio(mouth: &dyn Mouth, ctl: &Ctl, pcm: &[u8], rate: u32, epoch: u64) {
    let report = ctl.timing.lock().unwrap().first_audio(Instant::now());
    if let Some(r) = report {
        tracing::info!("pipeline voice: stt {} ms, brain {} ms, tts {} ms, {} ms to the first sound", r.stt_ms, r.brain_ms, r.tts_ms, r.total_ms);
        let _ = ctl.out.send(json!({"type": "timing", "sttMs": r.stt_ms, "brainMs": r.brain_ms, "ttsMs": r.tts_ms, "totalMs": r.total_ms}));
    }
    for block in pcm.chunks(BLOCK_BYTES) {
        if epoch != ctl.epoch() {
            return;
        }
        let samples: Vec<i16> = block.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        mouth.level(&samples);
        let _ = ctl.out.send(json!({"type": "audio", "data": base64::engine::general_purpose::STANDARD.encode(block), "rate": rate}));
        ctl.chunks.fetch_add(1, Ordering::SeqCst);
        let mut until = ctl.playing_until.lock().unwrap();
        let from = (*until).max(Instant::now());
        *until = from + Duration::from_millis(block.len() as u64 * 1000 / (2 * u64::from(rate.max(1))));
    }
}

/// The Brain's events of this session become spoken pieces (voice.md section 15.2). `full` reads the permission mode when a card
/// is said: in `full` every card is asked with "Say yes" and KAgent's short summary (voice.md section 12, 2026-12-16).
pub(super) async fn events(session: String, ctl: Arc<Ctl>, mut rx: broadcast::Receiver<AgentEvent>, cancel: CancellationToken, full: impl Fn() -> bool + Send + 'static) {
    let mut chunker = Chunker::default();
    let mut turn: Option<String> = None;
    // The answer being spoken was interrupted: the rest of it is dropped (it stays in the conversation).
    let mut muted = false;
    // The cards this loop asked about: the owner's answer to one is what the turn was waiting for, so what it says next is spoken.
    let mut asked: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut seen_epoch = ctl.epoch();
    loop {
        let ev = tokio::select! {
            e = rx.recv() => match e {
                Ok(e) => e,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            },
            _ = cancel.cancelled() => return,
        };
        if ctl.epoch() != seen_epoch {
            seen_epoch = ctl.epoch();
            muted = true;
            chunker.reset();
        }
        match ev {
            AgentEvent::TurnStarted { session_id, turn_id, via, .. } if session_id == session => {
                ctl.turns_started.fetch_add(1, Ordering::SeqCst);
                if via == Via::Voice {
                    turn = Some(turn_id);
                    muted = false;
                    chunker.reset();
                } else {
                    turn = None;
                }
            }
            // The daemon's account at the request limit is for the page: the speech says the short line when the turn ends.
            AgentEvent::TextDelta { session_id, turn_id, text } if session_id == session && turn.as_deref() == Some(turn_id.as_str()) && !muted && !kagent_core::agent::is_limit_account(&text) => {
                ctl.timing.lock().unwrap().first_token(Instant::now());
                for piece in chunker.push(&text) {
                    ctl.say(piece);
                }
            }
            // A card of this session is a question for the owner: said out loud as live voice says it (voice.md section 12), also after a barge-in.
            // A card of another origin (an outside agent's too) waits for a pause and is said by `pause.rs`.
            AgentEvent::ApprovalRequested(request) if request.session_id == session => {
                asked.insert(request.request_id.clone());
                // It is another question: the outcome told before is no longer what his answer is about.
                crate::live::hand_off::subject::global().end(&session);
                ctl.say(if crate::live::phone::confirms(&request) {
                    crate::live::phone::ON_PHONE.into()
                } else if full() {
                    // Full mode: one short true sentence of what it does (a rule's card with its reason), "say yes" only where the broker
                    // takes a spoken yes (`spoken::card_sentence`).
                    crate::live::spoken::card_sentence(&request)
                } else if request.root_action && !request.voice_ok && !request.privileged {
                    // A change of the network guard from a Brain turn: the card and a click only (network-guard.md section 13.7).
                    confirm::sentence_click(&request.summary)
                } else if request.root_action && !request.voice_ok {
                    // Outside `full` a root action is confirmed on the screen only (priv-ops.md section 8).
                    confirm::sentence_screen(&request.summary)
                } else {
                    confirm::sentence(&request.summary, request.privileged || request.destructive, request.destructive)
                });
            }
            // The owner answered the question (by voice, which interrupted the speech, or by a click): the answer to it is not "the rest".
            AgentEvent::ApprovalResolved { request_id, .. } if asked.remove(&request_id) => {
                if muted {
                    muted = false;
                    chunker.reset();
                }
            }
            AgentEvent::TurnFinished { session_id, turn_id, status, error, .. } if session_id == session && turn.as_deref() == Some(turn_id.as_str()) => {
                turn = None;
                match status {
                    // The kill switch, a stop phrase: nothing more is said, and what plays stops.
                    TurnStatus::Cancelled => {
                        ctl.interrupt();
                        chunker.reset();
                        seen_epoch = ctl.epoch();
                    }
                    TurnStatus::Failed if !muted => {
                        let why = error.as_deref().filter(|e| !e.is_empty()).unwrap_or("the turn failed");
                        // At the request limit the model's words that streamed are said first (the end of a sentence still in the
                        // chunker too), then the short line in place of the account (context.md section 5).
                        if kagent_core::agent::short_ending(why).is_some() {
                            for piece in chunker.finish() {
                                ctl.say(piece);
                            }
                        }
                        ctl.say(brain::failed_line(why));
                        ctl.done();
                    }
                    _ if muted => {}
                    _ => {
                        let rest = chunker.finish();
                        let nothing = rest.is_empty() && chunker.spoken() == 0;
                        for piece in rest {
                            ctl.say(piece);
                        }
                        // A turn that ends with no text would leave the owner in silence (voice.md section 2).
                        if nothing {
                            ctl.say(brain::sorry("the brain gave no answer"));
                        }
                        ctl.done();
                    }
                }
                chunker.reset();
            }
            _ => {}
        }
    }
}
