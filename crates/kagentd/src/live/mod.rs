//! Live voice through the daemon (IMPLEMENTATION.md S10, api.md section 5).
//!
//! Browser <-> `/live` <-> kagentd <-> Gemini BidiGenerateContent. The API key never
//! leaves the daemon; tool calls run through the same agent path as text turns
//! (permissions, approvals, audit); transcripts land in the session; levels feed the
//! visualizers. The browser socket survives upstream rolls (goAway / drops) thanks to
//! session resumption handles. Who thinks is `voice.brain` (voice.md): `brain.rs` has
//! the `think` call, `context.rs` what the live model is told, `instruction.rs` its text.

mod alert_voice;
mod announce;
pub mod approve;
pub mod brain;
pub(crate) mod card_voice;
mod confirm;
mod full_yes;
mod spoken;
#[cfg(test)]
pub(crate) use spoken::card_sentence;
pub mod hand_off;
mod heard_last;
mod line;
mod returns;
mod root_runs;
mod net_voice;
mod noise;
pub mod peer;
mod phone;
mod pipeline;
pub mod context;
pub(crate) mod instruction;
pub mod protocol;
pub use think_times::median_ms as think_median_ms;
mod think_times;
mod session;
mod tool_call;
mod voice_roll;

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message as WsMsg, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as UpMsg;
use tokio_util::sync::CancellationToken;

use crate::sections::{VoiceBrain, VoiceEngine};
use crate::voice_levels::Who;
use crate::AppState;
use crate::usage::live_meter::{self, LiveMeter};
use peer::{Kind, Peer, PeerMsg};
use protocol::{ServerEvent, SetupParams};
use session::{flush_transcripts, may_enter, resolve_target, send_up, status, BusyGuard};

const MAX_ROLLS: u32 = 30;

pub async fn ws_live(
    State(st): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Query(params): Query<HashMap<String, String>>,
    ws: WebSocketUpgrade,
) -> Response {
    // Before the credentials are read: a key that ends in between still ends this session.
    let cut = st.remote.cut();
    let phone = match st.remote.authenticate_socket(&headers, "/live") {
        Ok(phone) => phone,
        Err(refused) => return refused.into_response(),
    };
    // A ticket of `POST /api/socket-ticket` for this session, and the daemon's own Origin (token-guard.md section 4.2).
    let session = params.get("session").cloned().filter(|s| !s.is_empty());
    let purpose = crate::socket_ticket::Purpose::Live(session.clone());
    let gate = crate::socket_ticket::gate_for(&st.socket_tickets, &headers, &params, &purpose, phone.as_ref().map(|p| p.device.as_str()), crate::paths::port(), std::time::Instant::now());
    if let Some(refused) = crate::socket_ticket::refusal(&gate) {
        return refused;
    }
    if gate == crate::socket_ticket::Gate::OldPage {
        return crate::socket_ticket::tell_old_page(ws, json!({"type": "status", "status": "error", "detail": crate::socket_ticket::OLD_PAGE}));
    }
    let out = phone.as_ref().map(|p| st.remote.clone().until_out(p.device.clone(), cut));
    ws.on_upgrade(move |socket| async move {
        // Everything of the session has the phone behind it: the broker takes no spoken yes of a phone where a Step-up is needed.
        if let Err(e) = kagent_core::audit::remote::scope(phone, run(st, socket, session, out)).await {
            tracing::warn!("live session ended with error: {e:#}");
        }
    })
}

/// How long a session whose phone is out may take to end by itself; then it is dropped where it is.
const OUT_GRACE: Duration = Duration::from_secs(1);

/// `phone_out`: ends when the phone of this session may not be here any more; `None` for a page.
async fn run(st: Arc<AppState>, socket: WebSocket, session: Option<String>, phone_out: Option<impl Future<Output = ()>>) -> anyhow::Result<()> {
    let kind = if phone_out.is_some() { Kind::Phone } else { Kind::Page };
    let (mut b_tx, b_rx) = socket.split();
    let gone = CancellationToken::new();
    // Browser writer: everything for the browser goes through one channel.
    let (out, mut out_rx) = mpsc::unbounded_channel::<Value>();
    let closes = gone.clone();
    let writer = phone::spawn(async move {
        let pump = async {
            while let Some(v) = out_rx.recv().await {
                if b_tx.send(WsMsg::Text(v.to_string().into())).await.is_err() {
                    break;
                }
            }
        };
        // Around the send: a phone that reads nothing is cut off too.
        tokio::select! {
            _ = pump => return,
            () = closes.cancelled() => {}
        }
        let _ = tokio::time::timeout(OUT_GRACE, b_tx.send(crate::ws::revoked())).await;
    });
    let peer = peer::socket_peer(b_rx).take_until(gone.clone().cancelled_owned()).boxed();
    let session = run_session(st, session, peer, out, kind);
    tokio::pin!(session);
    let result = tokio::select! {
        ended = &mut session => ended,
        _ = crate::ws::cut_off(phone_out) => {
            gone.cancel();
            tokio::time::timeout(OUT_GRACE, &mut session).await.unwrap_or(Ok(()))
        }
    };
    let _ = writer.await;
    result
}

/// One voice session of `kind`: the engines read `peer` and write their frames to `out` (the page's socket writer, or the daemon's
/// audio, `audio/session.rs`). The session ends when `peer` says `Stop` or `Closed`, or ends.
pub(crate) async fn run_session(st: Arc<AppState>, session: Option<String>, peer: Peer, out: mpsc::UnboundedSender<Value>, kind: Kind) -> anyhow::Result<()> {
    let busy = json!({"type": "status", "status": "error", "detail": "busy"});
    let session = match session {
        Some(s) => s,
        // Looked at before the conversation is made: a refused call of a phone leaves none behind. `enter` decides.
        None if !may_enter(&st.live_sessions.lock().unwrap(), "", kind, || st.voice_audio.running()) => {
            let _ = out.send(busy);
            return Ok(());
        }
        None => st.agent.store().create_with("Voice session", kagent_core::session::SessionOrigin::Voice, None).await?.id,
    };
    let Some(_guard) = BusyGuard::enter(&st, &session, kind) else {
        let _ = out.send(busy);
        return Ok(());
    };
    // One microphone at a time: a page's socket is refused while the daemon's own audio runs (the daemon refuses the other way round).
    if kind == Kind::Page && st.voice_audio.running() {
        let _ = out.send(json!({"type": "status", "status": "error", "detail": "KAgent's own microphone is in use by a voice session of the daemon; stop it first (the tray's Stop listening)"}));
        return Ok(());
    }
    // The session started at login (voice.md section 14): it ends by itself after a time without speech of the owner.
    let login = if kind == Kind::Phone { None } else { st.listen_start.claim(std::time::Instant::now()) };
    let login_idle = login.as_ref().map(|l| l.plan.idle);
    // Said once, first, in that session only (voice.md section 14.5).
    let mut greeting = login.as_ref().filter(|l| l.plan.greeting).map(|_| crate::listen_start::greeting_now(&st));
    let mut last_speech = std::time::Instant::now();
    let mut end_detail = String::new();
    // What the owner said last, kept only to hear "stop listening" in the session started at login.
    let mut said_tail = String::new();
    let _ = out.send(json!({"type": "session", "sessionId": session}));
    // A conversation of a ruled project talks only to voice models its rule allows (routes.md section 12.12.3).
    if let Some(why) = crate::project_rules::outside::voice_refusal(&st.settings, &st.providers, st.agent.store(), &session).await {
        status(&out, &st, &session, "error", &why);
        return Ok(());
    }
    // Which engine runs is read when the session connects (voice.md section 15.1).
    if st.settings.read().unwrap().voice_config().engine == VoiceEngine::Pipeline {
        let detail = pipeline::run(st.clone(), session.clone(), peer, out.clone(), login_idle.map(|idle| pipeline::Login { idle }), greeting.take()).await;
        status(&out, &st, &session, "idle", &detail);
        return Ok(());
    }
    let _ = out.send(json!({"type": "engine", "engine": "live"}));
    let mut line = line::Line::new(peer);

    let (tool_tx, mut tool_rx) = mpsc::unbounded_channel::<Value>();
    // A hit of the screen watch is spoken into this session while it is open (screen-watch.md section 3).
    let _spoken_into = crate::screen_watch::say::register(&session, tool_tx.clone());
    let cancel = CancellationToken::new();
    // Also when this session is dropped: its tool calls end with it.
    let _ends = cancel.clone().drop_guard();
    // Who thinks is read when the session connects (voice.md section 1): a change applies to the next session.
    let (section, mode, detail) = brain::mode(&st);
    let routed = mode == VoiceBrain::Routed;
    let instruction = instruction::of(&st, mode);
    let tools = brain::tools(&st.agent, &session, mode, &section.tool_groups).await;
    let vocabulary = if section.vocabulary { context::vocabulary(&st).await } else { Vec::new() };
    let calls = Arc::new(brain::Calls::default());
    calls.declare(&tools);
    let voice_cards = Arc::new(approve::VoiceCards::new());
    // A card another origin raised (an outside agent, a subagent, a workflow worker, a task) is said at a pause (voice.md section 12).
    let announce = announce::Announce::start(st.clone(), session.clone());
    let mut announce_tick = tokio::time::interval(Duration::from_millis(300));
    // What the owner waits for is told here at a pause (factory.md section 6); `routed` has the toast.
    let returns_side = (!routed).then(|| returns::Returns::start(st.outcomes.clone(), session.clone()));
    // Alerts are said at a pause too (network-guard.md section 13.3): in `live` and `auto`, never `routed`.
    let alert_side = (!routed).then(|| alert_voice::AlertVoice::start(st.clone()));
    // The card or outcome his words answer: only once the turn that says it is over, and only the one said last (heard_last.rs).
    let asked = std::sync::Mutex::new(heard_last::HeardLast::default());
    let settle = || heard_last::settle(&asked, &announce, &session);
    let mut conn = 0u32;
    let mut last_audio = std::time::Instant::now() - announce::QUIET_FOR;
    // Calls the engine would ask about are asked out loud first (voice.md section 12).
    // The permission mode is read at every answer and every repeated call (voice.md section 12, 2026-12-16).
    let perms = st.agent.permissions().clone();
    let voice_confirm = Arc::new(confirm::VoiceConfirm::with_full(Arc::new(move || perms.mode() == kagent_core::permission::PermissionMode::Full)));
    let repeats = Arc::new(confirm::Repeats::default());
    // What the owner said this turn: a changing call that follows only a noise fragment is asked first (noise.rs).
    let heard = Arc::new(noise::Heard::default());
    let mut voice = st.settings.read().unwrap().live_voice.clone();
    let mut handle: Option<String> = None;
    let (mut user_buf, mut asst_buf) = (String::new(), String::new());
    let mut rolls = 0u32;
    let mut meter: Option<LiveMeter> = None;
    let mut ever_connected = false;
    // Set when a roll changes the voice: a server that refuses the handle with the new voice gets a fresh connection.
    let mut voice_rolled = false;
    // Media paused when the session went live, resumed when it ends (voice.pauseMedia).
    let media_ctx = kagent_core::tool::ToolContext::standalone(Duration::from_secs(3), 64_000);
    let mut paused: Option<Vec<String>> = None;
    // A turn the brain turn wrote to the session (`routed`, or `auto` with `think`) is not stored twice.
    macro_rules! close_turn {
        () => {
            heard.clear();
            if routed || calls.take_think_used() {
                user_buf.clear();
                asst_buf.clear();
            } else {
                flush_transcripts(&st, &session, &mut user_buf, &mut asst_buf).await;
            }
        };
    }

    'conn: loop {
        if rolls > MAX_ROLLS {
            status(&out, &st, &session, "error", "too many reconnects");
            break;
        }
        status(&out, &st, &session, if ever_connected { "rolling" } else { "connecting" }, "");
        // Again at each connection: the conversation may have moved into a ruled project (routes.md section 12.12.3).
        if let Some(why) = crate::project_rules::outside::voice_refusal(&st.settings, &st.providers, st.agent.store(), &session).await {
            status(&out, &st, &session, "error", &why);
            break;
        }
        let target = match resolve_target(&st) {
            Ok(t) => t,
            Err(e) => {
                status(&out, &st, &session, "error", &e);
                break;
            }
        };
        // Each wait for the server watches the client too: one that is gone holds its place no longer.
        let Some(tried) = line.during(tokio::time::timeout(Duration::from_secs(10), tokio_tungstenite::connect_async(&target.url))).await else { break };
        let up = match tried {
            Ok(Ok((up, _))) => up,
            other => {
                let why = match other {
                    Ok(Err(e)) => e.to_string(),
                    _ => "timeout".into(),
                };
                tracing::warn!("live upstream connect failed: {}", why.replace(&target.url, "<url>"));
                rolls += 1;
                match line.during(tokio::time::sleep(Duration::from_millis(800 * rolls as u64))).await {
                    Some(()) => continue,
                    None => break,
                }
            }
        };
        rolls += 1;
        conn += 1;
        // What the connection before this one used is counted; the meter follows the live model of the session (usage.md section 14).
        match meter.as_mut() {
            Some(m) => m.end_connection(&st.usage),
            None => meter = Some(LiveMeter::new(&target.provider, &target.model, &session, live_meter::COUNTING)),
        }
        let (mut up_tx, mut up_rx) = up.split();
        let first = handle.is_none();
        let mut set_up = false;
        let setup = protocol::setup_message(&SetupParams {
            model: &target.model,
            voice: &voice,
            instruction: &instruction,
            tools: &tools,
            resume_handle: handle.as_deref(),
            history: first && !routed,
            vocabulary: &vocabulary,
        });
        match line.during(send_up(&mut up_tx, UpMsg::Text(setup.to_string().into()))).await {
            Some(true) => {}
            Some(false) => continue,
            None => break,
        }
        // What follows `setupComplete` (voice.md section 4); `routed` sends neither: the brain turn has it.
        let mut opening = if routed { Vec::new() } else { context::opening(&st, &session, first, section.context).await };
        // Watchdog: Google sometimes leaves the socket open but dead (no close, writes pile
        // up unsent). Ping every 10 s; no traffic at all for 25 s = reconnect with resumption.
        let mut ping = tokio::time::interval(Duration::from_secs(10));
        ping.tick().await;
        let mut last_seen = std::time::Instant::now();

        loop {
            tokio::select! {
                _ = ping.tick() => {
                    if login_idle.is_some_and(|idle| crate::listen_start::idle_expired(last_speech.elapsed(), idle)) {
                        let minutes = login_idle.map(|d| d.as_secs() / 60).unwrap_or_default();
                        tracing::info!(session, "listen on start: no speech for {minutes} minutes, the session ends");
                        end_detail = format!("no speech for {minutes} minutes");
                        let _ = up_tx.send(UpMsg::Close(None)).await;
                        break 'conn;
                    }
                    if last_seen.elapsed() > Duration::from_secs(25) {
                        tracing::warn!(session, "live upstream silent for {:?}: reconnecting", last_seen.elapsed());
                        continue 'conn;
                    }
                    if !send_up(&mut up_tx, UpMsg::Ping(Vec::new().into())).await {
                        continue 'conn;
                    }
                }
                _ = announce_tick.tick(), if set_up => {
                    let quiet = last_speech.elapsed() >= announce::QUIET_FOR && last_audio.elapsed() >= announce::QUIET_FOR;
                    let pause = returns::Pause { st: &st, session: &session, quiet, conn, announce: &announce, calls: &calls, confirm: &voice_confirm, alerts: alert_side.as_deref(), asked: &asked };
                    for frame in returns::at_pause(pause, returns_side.as_ref()).await {
                        if !send_up(&mut up_tx, UpMsg::Text(frame.to_string().into())).await {
                            continue 'conn;
                        }
                    }
                }
                b = line.next() => match b {
                    Some(PeerMsg::Audio(samples)) => {
                        st.levels.feed_pcm16(Who::User, &samples);
                        if !send_up(&mut up_tx, UpMsg::Text(protocol::audio_input(&protocol::encode_pcm16(&samples)).to_string().into())).await {
                            continue 'conn;
                        }
                    }
                    Some(PeerMsg::Text(text)) => {
                        user_buf.push_str(&text);
                        heard.push(&text);
                        if !text.trim().is_empty() {
                            hand_off::heard(&session);
                            asked.lock().unwrap().words(std::time::Instant::now());
                            settle();
                        }
                        last_speech = std::time::Instant::now();
                        kagent_core::tools::message::owner_turn(&session);
                        if !send_up(&mut up_tx, UpMsg::Text(protocol::text_input(&text).to_string().into())).await {
                            continue 'conn;
                        }
                    }
                    // The page played what it got to its end (web/src/voice/live.ts): a quick answer after it is no late transcript.
                    Some(PeerMsg::Playback { started: false, chunk: Some(n) }) => {
                        let all = {
                            let mut a = asked.lock().unwrap();
                            a.played(n);
                            a.all_played()
                        };
                        // A spoken question or card is heard to its end: a quick yes after it is his answer (confirm.rs).
                        if all {
                            voice_confirm.played_all();
                        }
                    }
                    Some(PeerMsg::Start { voice: Some(vc) }) => voice = vc,
                    Some(PeerMsg::Stop) => {
                        let _ = up_tx.send(UpMsg::Close(None)).await;
                        break 'conn;
                    }
                    Some(PeerMsg::Closed) | None => {
                        let _ = up_tx.send(UpMsg::Close(None)).await;
                        break 'conn;
                    }
                    Some(_) => {}
                },
                u = up_rx.next() => {
                    last_seen = std::time::Instant::now();
                    let text = match u {
                        Some(Ok(UpMsg::Text(t))) => t.to_string(),
                        Some(Ok(UpMsg::Binary(b))) => String::from_utf8_lossy(&b).into_owned(),
                        Some(Ok(UpMsg::Close(frame))) => {
                            // Google explains refusals here (quota, model, bad setup).
                            let why = frame.map(|f| format!("{} {}", f.code, f.reason)).unwrap_or_default();
                            tracing::warn!(session, "live upstream closed: {why}");
                            if voice_roll::refused(voice_rolled, set_up) {
                                handle = None;
                                voice_rolled = false;
                            }
                            if !ever_connected && !why.is_empty() {
                                status(&out, &st, &session, "error", &format!("Gemini closed the connection: {why}"));
                                break 'conn;
                            }
                            continue 'conn;
                        }
                        None | Some(Err(_)) => {
                            if voice_roll::refused(voice_rolled, set_up) {
                                handle = None;
                                voice_rolled = false;
                            }
                            continue 'conn;
                        }
                        _ => continue,
                    };
                    let Ok(msg) = serde_json::from_str::<Value>(&text) else { continue };
                    if tracing::enabled!(tracing::Level::DEBUG) {
                        let keys: Vec<&String> = msg.as_object().map(|o| o.keys().collect()).unwrap_or_default();
                        tracing::debug!(session, "gemini -> {:?} {}", keys, kagent_core::util::truncate_str(&text, 300));
                    }
                    for ev in protocol::translate(&msg) {
                        match ev {
                            ServerEvent::SetupComplete => {
                                // A working connection: reconnect budget starts over (long
                                // sessions roll on every goAway).
                                rolls = 0;
                                ever_connected = true;
                                if let Some(m) = meter.as_mut() {
                                    m.connected();
                                }
                                set_up = true;
                                voice_rolled = false;
                                // An outcome sent on an older connection and never said waits again (factory.md section 6.4).
                                if let Some(r) = &returns_side {
                                    r.connected(conn);
                                }
                                asked.lock().unwrap().connected();
                                settle();
                                if paused.is_none() && kind != Kind::Phone && st.settings.read().unwrap().voice_pauses_media() {
                                    paused = Some(kagent_core::tools::media::pause_playing(&media_ctx).await);
                                }
                                for frame in opening.drain(..) {
                                    if !send_up(&mut up_tx, UpMsg::Text(frame.to_string().into())).await {
                                        continue 'conn;
                                    }
                                }
                                // The greeting of a session started at login, and the morning report that waits for the first
                                // session after its time (calendar.md section 6): one [SAY] text turn, read as it stands, once.
                                if first {
                                    let report = st.calendar.take_spoken();
                                    if let Some(text) = crate::listen_start::spoken_turn(greeting.take().as_deref(), report.as_deref()) {
                                        if !send_up(&mut up_tx, UpMsg::Text(protocol::say_frame(&text).to_string().into())).await {
                                            continue 'conn;
                                        }
                                    }
                                }
                                status(&out, &st, &session, "live", detail);
                            }
                            ServerEvent::Audio { data, rate } => {
                                last_audio = std::time::Instant::now();
                                // Only the audio of the turn after the outcome's frame tells it, never the tail of an earlier reply; it makes
                                // it his subject only while it is still the question.
                                let began = asked.lock().unwrap().audio();
                                settle();
                                voice_confirm.audio();
                                if let (true, Some(r)) = (began.told, &returns_side) {
                                    let subject = r.audio();
                                    if let (Some(heard_last::Question::Outcome), Some(subject)) = (began.question, subject) {
                                        returns::set_subject(&st, &session, subject, &heard.text()).await;
                                    }
                                }
                                st.levels.feed_pcm16(Who::Assistant, &protocol::decode_pcm16(&data));
                                let _ = out.send(json!({"type": "audio", "data": data, "rate": rate}));
                            }
                            ServerEvent::UserTranscript(t) => {
                                user_buf.push_str(&t);
                                heard.push(&t);
                                if !t.trim().is_empty() {
                                    hand_off::heard(&session);
                                    last_speech = std::time::Instant::now();
                                    kagent_core::tools::message::owner_turn(&session);
                                }
                                if t.chars().any(char::is_alphanumeric) {
                                    asked.lock().unwrap().words(std::time::Instant::now());
                                    settle();
                                }
                                st.calendar.hear(&t);
                                if login.is_some() && crate::listen_start::stop::hear(&mut said_tail, &t) {
                                    tracing::info!(session, "listen on start: 'stop listening' heard, the session ends");
                                    end_detail = "stopped by voice".into();
                                    let _ = up_tx.send(UpMsg::Close(None)).await;
                                    break 'conn;
                                }
                                // "Stop watching" ends the screen watch without a model call (voice-control.md section 4).
                                if st.screen_watch.hear(&t) {
                                    let _ = out.send(json!({"type": "status", "state": "live", "detail": "screen watch stopped"}));
                                }
                                voice_cards.hear(&st, &session, &t, &out, &|went_up| voice_confirm.card_armed(went_up, std::time::Instant::now()));
                                if let Some(answer) = voice_confirm.hear(&t) {
                                    let said = if answer == approve::Answer::Yes { "confirmed by voice" } else { "refused by voice" };
                                    let _ = out.send(json!({"type": "status", "state": "live", "detail": said}));
                                }
                                let _ = out.send(json!({"type": "transcript", "who": "user", "text": t, "final": false}));
                            }
                            ServerEvent::AssistantTranscript(t) => {
                                asst_buf.push_str(&t);
                                let _ = out.send(json!({"type": "transcript", "who": "assistant", "text": t, "final": false}));
                            }
                            ServerEvent::Interrupted => {
                                // He cut into the model's turn: what he says now is a new utterance, and a question he cut off was not heard.
                                asked.lock().unwrap().boundary(true, std::time::Instant::now());
                                settle();
                                voice_cards.utterance_end(&st, &session);
                                let _ = out.send(json!({"type": "interrupted"}));
                            }
                            ServerEvent::TurnComplete => {
                                let ended = asked.lock().unwrap().boundary(false, std::time::Instant::now());
                                settle();
                                if ended == Some(heard_last::Question::Outcome) {
                                    returns::told_turn_over(&st, &session, &heard.text()).await;
                                }
                                // A root action's question is answered in the first utterance after it, or it is void.
                                voice_confirm.utterance_end();
                                voice_cards.utterance_end(&st, &session);
                                // The owner answered a question of the interview with another subject: no ticket, said once (factory.md 4.6).
                                if let Some(said) = hand_off::turn_end(&session) {
                                    if !send_up(&mut up_tx, UpMsg::Text(protocol::say_frame(&said).to_string().into())).await {
                                        continue 'conn;
                                    }
                                }
                                close_turn!();
                                let _ = out.send(json!({"type": "turnComplete"}));
                                // `settings set liveVoice` (voice-control.md section 2): the sentence that
                                // announced the change is over, so the connection rolls with the new voice.
                                if let Some(next) = voice_roll::changed(&st.settings.read().unwrap().live_voice, &voice) {
                                    tracing::info!(session, "live voice {voice} -> {next}: rolling the connection");
                                    voice = next;
                                    voice_rolled = true;
                                    continue 'conn;
                                }
                            }
                            ServerEvent::ToolCalls(list) => {
                                for c in list {
                                    let id = if c.id.is_empty() { format!("live_{}", uuid::Uuid::new_v4().simple()) } else { c.id.clone() };
                                    // Registered here, before the task starts: a cancellation that follows at once must find the call.
                                    if mode != VoiceBrain::Live && c.name == "think" {
                                        let state = calls.start_think(&id);
                                        brain::spawn_think(st.clone(), session.clone(), c, id, state, out.clone(), tool_tx.clone(), voice_cards.clone(), calls.clone());
                                    } else if !routed && c.name == kagent_core::permission::voice_work::HAND_OFF {
                                        calls.start_tool(id.clone(), cancel.child_token());
                                        hand_off::called(&session);
                                        hand_off::spawn(st.clone(), session.clone(), c, id, out.clone(), tool_tx.clone(), calls.clone(), heard.clone());
                                    } else {
                                        let own = cancel.child_token();
                                        calls.start_tool(id.clone(), own.clone());
                                        tool_call::spawn_tool(st.clone(), session.clone(), c, id, own, out.clone(), tool_tx.clone(), cancel.clone(), calls.clone(), voice_confirm.clone(), repeats.clone(), (heard.text(), heard.recent()));
                                    }
                                }
                            }
                            // Cancelling the call does not cancel the brain turn (voice.md sections 2 and 6).
                            ServerEvent::ToolCallCancellation(ids) => brain::cancel_calls(&st, &session, &ids, &calls),
                            ServerEvent::ResumeHandle(h) => handle = Some(h),
                            ServerEvent::GoAway => continue 'conn,
                            ServerEvent::Usage(i, o) => {
                                if let Some(m) = meter.as_mut() {
                                    m.report(i, o);
                                }
                            }
                            ServerEvent::Error(e) => status(&out, &st, &session, "error", &e),
                        }
                    }
                },
                r = tool_rx.recv() => {
                    if let Some(r) = r {
                        tracing::debug!(session, "gemini <- {}", kagent_core::util::truncate_str(&r.to_string(), 300));
                        // A spoken confirmation is another question: the outcome is no longer what his answer is about.
                        if returns::asks_owner(&r) {
                            hand_off::subject::global().end(&session);
                            asked.lock().unwrap().other();
                            settle();
                        }
                        if !send_up(&mut up_tx, UpMsg::Text(r.to_string().into())).await {
                            continue 'conn;
                        }
                    }
                }
            }
        }
    }
    cancel.cancel();
    if let Some(mut m) = meter.take() {
        m.finish(&st.usage);
    }
    if let Some(buses) = paused {
        kagent_core::tools::media::resume(&media_ctx, &buses).await;
    }
    close_turn!();
    status(&out, &st, &session, "idle", &end_detail);
    Ok(())
}
