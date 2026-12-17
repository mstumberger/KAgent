//! Pipeline voice (voice.md section 15): microphone, speech to text, the Brain, text to speech, speaker. The socket is `/live`, the same
//! as for live voice; `live::run` hands it here when `voice.engine` is `pipeline`. The microphone and the speaker stay in the page.
//! `vad` cuts utterances, `gate` decides what an utterance becomes, `speak` makes pieces of the Brain's text, `voice` makes and
//! sends the audio, `timing` measures the waits.

mod asked;
mod gate;
mod pause;
mod speak;
mod timing;
mod vad;
mod voice;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_pause;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message as WsMsg, WebSocket};
use futures::stream::SplitStream;
use futures::StreamExt;
use kagent_providers::voice::{wav, Kind};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use self::gate::{Decision, Gate};
use self::vad::{Event, Segmenter};
use self::voice::Ctl;
use super::approve::{self, Card, VoiceCards};
use super::brain::{self, Calls, FAILED, OK};
use super::protocol::{self, FunctionCall};
use super::session::status;
use crate::speech::SpeechError;
use crate::voice_levels::Who;
use crate::AppState;

/// The lock of the screen is read at most this often.
const LOCK_EVERY: Duration = Duration::from_secs(3);

/// What the session started at login adds to a pipeline session (voice.md section 14).
pub(super) struct Login {
    pub idle: Duration,
}

/// What speech to text made of one utterance.
struct Heard {
    result: Result<kagent_providers::voice::Transcript, SpeechError>,
    stt_ms: u64,
    /// When the utterance began and ended: words heard while KAgent spoke may be its own echo (`gate::echo`), and words begun before a
    /// question's audio began answer nothing (`asked.rs`).
    began: Instant,
    ended: Instant,
}

/// `Some(why)` while the screen is locked: an utterance heard then is dropped and costs no request (voice.md section 15.3).
pub fn lock_gate(locked: bool) -> Option<&'static str> {
    locked.then_some("the screen is locked")
}

/// Why the session cannot start, in words that say where to set it; `None` when it can.
pub fn cannot_start(missing_stt: &str, missing_tts: &str, chat_model_ok: bool) -> Option<String> {
    let mut parts: Vec<&str> = [missing_stt, missing_tts].into_iter().filter(|m| !m.is_empty()).collect();
    if !chat_model_ok {
        parts.push("Pipeline voice also needs a chat model: pick one in Settings -> Models.");
    }
    (!parts.is_empty()).then(|| format!("Pipeline voice cannot start. {}", parts.join(" ")))
}

/// One pipeline session on the socket. Returns the detail of the status the session ends with.
pub(super) async fn run(st: Arc<AppState>, session: String, mut b_rx: SplitStream<WebSocket>, out: mpsc::UnboundedSender<Value>, login: Option<Login>, greeting: Option<String>) -> String {
    if let Some(why) = cannot_start(&st.speech.missing(Kind::Stt), &st.speech.missing(Kind::Tts), brain::chat_model_usable(&st)) {
        status(&out, &st, &session, "error", &why);
        return String::new();
    }
    let name = |kind| st.speech.pick(kind).map(|p| format!("{} / {}", p.entry.name, p.model)).unwrap_or_default();
    let _ = out.send(json!({"type": "engine", "engine": "pipeline", "stt": name(Kind::Stt), "tts": name(Kind::Tts)}));

    let cancel = CancellationToken::new();
    let (ctl, pieces) = Ctl::new(out.clone());
    tokio::spawn(voice::synth(Arc::new(voice::RealMouth(st.clone())), ctl.clone(), pieces, cancel.clone()));
    let perms = st.agent.permissions().clone();
    tokio::spawn(voice::events(session.clone(), ctl.clone(), st.events.subscribe(), cancel.clone(), move || perms.mode() == kagent_core::permission::PermissionMode::Full));
    // Media paused while the session is open, as for live voice (voice.pauseMedia).
    let media_ctx = kagent_core::tool::ToolContext::standalone(Duration::from_secs(3), 64_000);
    let paused = if st.settings.read().unwrap().voice_pauses_media() { Some(kagent_core::tools::media::pause_playing(&media_ctx).await) } else { None };
    status(&out, &st, &session, "live", "");
    // The greeting and the morning report (with the runs that ended since the last one), read piece by piece to their end.
    if let Some(text) = crate::listen_start::spoken_turn(greeting.as_deref(), st.calendar.take_spoken().as_deref()) {
        for piece in speak::pieces(&text) {
            ctl.say(piece);
        }
    }

    let (heard_tx, mut heard_rx) = mpsc::unbounded_channel::<Heard>();
    let gate = Gate::default();
    let cards = Arc::new(VoiceCards::new());
    let calls = Arc::new(Calls::default());
    let mut seg = Segmenter::default();
    let mut lock: (Instant, bool) = (Instant::now() - LOCK_EVERY, false);
    let mut last_speech = Instant::now();
    let mut said_tail = String::new();
    let mut end_detail = String::new();
    let mut tick = tokio::time::interval(Duration::from_secs(10));
    tick.tick().await;
    // A card of another origin is said at a pause (voice.md section 12, amendment 2026-12-16).
    let side = pause::Side::start(st.clone(), session.clone());
    let mut pause_tick = tokio::time::interval(pause::TICK);
    // The last sound of the owner, and the utterances whose words are not back from speech to text yet.
    let mut last_voice = Instant::now();
    let mut stt_busy = 0usize;
    let mut speech_began = Instant::now();

    loop {
        tokio::select! {
            _ = tick.tick() => {
                if let Some(l) = &login {
                    if crate::listen_start::idle_expired(last_speech.elapsed(), l.idle) {
                        let minutes = l.idle.as_secs() / 60;
                        tracing::info!(session, "listen on start: no speech for {minutes} minutes, the session ends");
                        end_detail = format!("no speech for {minutes} minutes");
                        break;
                    }
                }
            }
            _ = pause_tick.tick() => {
                let silent = if seg.in_speech() || stt_busy > 0 { Duration::ZERO } else { last_voice.elapsed() };
                let held = pause::Held { quiet: pause::quiet(silent, &ctl), busy: calls.open(), holding: gate.holding(Instant::now()) };
                side.tick(&st, &session, held, &ctl).await;
            }
            b = b_rx.next() => match b {
                Some(Ok(WsMsg::Text(t))) => {
                    let Ok(v) = serde_json::from_str::<Value>(&t) else { continue };
                    match v.get("type").and_then(Value::as_str) {
                        Some("audio") => {
                            let samples = protocol::decode_pcm16(v.get("data").and_then(Value::as_str).unwrap_or(""));
                            st.levels.feed_pcm16(Who::User, &samples);
                            seg.set_agent_speaking(ctl.speaking());
                            if seg.in_speech() {
                                last_voice = Instant::now();
                            }
                            for ev in seg.feed(&samples) {
                                match ev {
                                    // Barge-in: the owner speaks while KAgent does.
                                    Event::SpeechStart => {
                                        speech_began = Instant::now();
                                        if ctl.speaking() {
                                            ctl.interrupt();
                                        }
                                    }
                                    Event::Dropped => {}
                                    Event::Utterance(samples) => {
                                        if lock.0.elapsed() >= LOCK_EVERY {
                                            lock = (Instant::now(), crate::screen::live::is_locked().await);
                                        }
                                        if let Some(why) = lock_gate(lock.1) {
                                            let _ = out.send(json!({"type": "ignored", "text": "", "why": why}));
                                            continue;
                                        }
                                        last_voice = Instant::now();
                                        ctl.timing.lock().unwrap().utterance_ended(Instant::now());
                                        stt_busy += 1;
                                        transcribe(st.clone(), samples, (speech_began, Instant::now()), heard_tx.clone());
                                    }
                                }
                            }
                        }
                        Some("text") => {
                            let text = v.get("text").and_then(Value::as_str).unwrap_or("").to_string();
                            last_voice = Instant::now();
                            ctl.timing.lock().unwrap().utterance_ended(Instant::now());
                            ctl.timing.lock().unwrap().stt_done(Instant::now());
                            if heard(&st, &session, &text, &out, &mut said_tail, login.is_some(), &mut last_speech) {
                                end_detail = "stopped by voice".into();
                                break;
                            }
                            // Typed words are never an echo.
                            handle(&st, &session, &text, None, &gate, &cards, &calls, &ctl, &out);
                        }
                        // The page's playback began after silence, or ended (web/src/voice/live.ts): measured, not reckoned.
                        Some("playback") => {
                            let chunk = v.get("chunk").and_then(Value::as_u64).unwrap_or(0);
                            ctl.page_played(v.get("state").and_then(Value::as_str) == Some("start"), chunk, Instant::now());
                        }
                        Some("stop") => break,
                        _ => {}
                    }
                }
                Some(Ok(WsMsg::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
            h = heard_rx.recv() => {
                let Some(h) = h else { break };
                stt_busy = stt_busy.saturating_sub(1);
                last_voice = Instant::now();
                ctl.timing.lock().unwrap().stt_done(Instant::now());
                match h.result {
                    Err(e) => {
                        tracing::warn!("pipeline voice: speech to text failed: {e}");
                        let _ = out.send(json!({"type": "notice", "text": e.plain()}));
                    }
                    Ok(t) => {
                        tracing::debug!("pipeline voice: heard in {} ms", h.stt_ms);
                        let text = t.text.trim().to_string();
                        // An empty transcript, one the provider doubts, and one with no word in it start no turn.
                        if text.is_empty() || !text.chars().any(char::is_alphanumeric) {
                            let _ = out.send(json!({"type": "ignored", "text": text, "why": "empty"}));
                        } else if t.low_confidence {
                            let _ = out.send(json!({"type": "ignored", "text": text, "why": "low confidence"}));
                        } else {
                            if heard(&st, &session, &text, &out, &mut said_tail, login.is_some(), &mut last_speech) {
                                end_detail = "stopped by voice".into();
                                break;
                            }
                            handle(&st, &session, &text, Some((h.began, h.ended)), &gate, &cards, &calls, &ctl, &out);
                        }
                    }
                }
            }
        }
    }
    cancel.cancel();
    if let Some(buses) = paused {
        kagent_core::tools::media::resume(&media_ctx, &buses).await;
    }
    end_detail
}

/// What the owner said, as it was heard: shown in the conversation, and offered to the phrases that act without the Brain ("stop
/// watching", "stop listening" in the session started at login). True when the session ends by that phrase.
fn heard(st: &AppState, session: &str, text: &str, out: &mpsc::UnboundedSender<Value>, tail: &mut String, at_login: bool, last_speech: &mut Instant) -> bool {
    let _ = out.send(json!({"type": "transcript", "who": "user", "text": text, "final": true}));
    *last_speech = Instant::now();
    kagent_core::tools::message::owner_turn(session);
    st.calendar.hear(text);
    if st.screen_watch.hear(text) {
        let _ = out.send(json!({"type": "status", "state": "live", "detail": "screen watch stopped"}));
    }
    at_login && crate::listen_start::stop::hear(tail, text)
}

/// Speech to text of one utterance, off the loop: the answer comes back through `tx`.
fn transcribe(st: Arc<AppState>, samples: Vec<i16>, (began, ended): (Instant, Instant), tx: mpsc::UnboundedSender<Heard>) {
    let seconds = samples.len() as f64 / 16_000.0;
    tokio::spawn(async move {
        let started = Instant::now();
        let pcm: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let result = st.speech.transcribe(wav::from_pcm16(&pcm, 16_000), "audio/wav", None, Some(seconds)).await;
        let _ = tx.send(Heard { result, stt_ms: started.elapsed().as_millis() as u64, began, ended });
    });
}

/// The words are the owner's: what they become (voice.md section 15.3). `heard`: when the utterance of the microphone began and ended
/// (`None` for typed words).
#[allow(clippy::too_many_arguments)]
fn handle(st: &Arc<AppState>, session: &str, text: &str, heard: Option<(Instant, Instant)>, gate: &Gate, cards: &Arc<VoiceCards>, calls: &Arc<Calls>, ctl: &Arc<Ctl>, out: &mpsc::UnboundedSender<Value>) {
    // KAgent's own speech heard back by the microphone is never an answer and never a request.
    if heard.is_some_and(|(began, ended)| gate::echo(text, began, ended, &ctl.spoken())) {
        let _ = out.send(json!({"type": "ignored", "text": text, "why": "echo"}));
        return;
    }
    let began = heard.map(|(began, _)| began);
    // A stop phrase while a Brain turn runs stops that turn: it answers no card and no outcome.
    let stopping = pause::stopping(calls.open(), text);
    // "wait" stops the turn as "stop" does.
    let text = if stopping && !approve::is_stop(text) { "stop" } else { text };
    // The card of another origin said last, answered with the rules of pipeline voice.
    if !stopping && pause::answer_card(st, session, text, began, ctl, out) {
        return;
    }
    // His words after an outcome: later, a question about it, or the go (factory.md section 6.6).
    if !stopping && pause::about_outcome(session, text, began, ctl) {
        let (st, session, text, ctl) = (st.clone(), session.to_string(), text.to_string(), ctl.clone());
        tokio::spawn(async move { pause::answer_outcome(&st, &session, &text, &ctl).await });
        return;
    }
    let full = approve::full(st);
    let pending: Vec<Card> = approve::pending(st, session).iter().map(|p| Card::of(p, full)).collect();
    let answered = cards.answered(Duration::from_secs(8));
    match gate.decide_with(text, &pending, &answered, Instant::now(), &super::noise::names_for(st, text, false)) {
        Decision::Ignore(why) => {
            let _ = out.send(json!({"type": "ignored", "text": text, "why": why}));
        }
        Decision::Ask(question) => {
            // Another question: an outcome told before is no longer what his answer is about.
            crate::live::hand_off::subject::global().end(session);
            ctl.say(question);
        }
        Decision::Run(words) => {
            if approve::is_stop(&words) {
                ctl.interrupt();
            }
            // New words, not an answer: a waiting root card is answered on the screen from now on (priv-ops.md section 8). In `full`
            // a word or two that is no answer does not spend it (voice.md section 12, 2026-12-16).
            for card in approve::pending(st, session).iter().filter(|c| c.root_action && !(full && crate::live::full_yes::is_filler(&words))) {
                approve::spend(&card.request_id);
            }
            let (st, session, out, cards, calls, ctl) = (st.clone(), session.to_string(), out.clone(), cards.clone(), calls.clone(), ctl.clone());
            // A Brain turn runs: no outcome is told over it (`calls.open`).
            let id = format!("pipe_{}", uuid::Uuid::new_v4().simple());
            calls.start_think(&id);
            tokio::spawn(async move {
                let _ = out.send(json!({"type": "tool", "callId": id, "name": "think", "state": "started"}));
                let before = ctl.turns_started();
                let call = FunctionCall { id: id.clone(), name: "think".into(), args: json!({"text": words}) };
                let (reply, status) = brain::think(&st, &session, &id, &call, &out, &cards, &calls, true).await;
                calls.finish(&id);
                let shown = match status {
                    FAILED => "error",
                    OK | brain::HANDLED => "ok",
                    _ => "cancelled",
                };
                let _ = out.send(json!({"type": "tool", "callId": id, "name": "think", "state": shown}));
                // A turn that never started has no event to speak its failure.
                if status == FAILED && ctl.turns_started() == before {
                    ctl.say(reply);
                }
            });
        }
    }
}
