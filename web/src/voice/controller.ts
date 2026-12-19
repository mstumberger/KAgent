// One voice session for the whole UI: the Voice tab, the overlay, the tray and the
// agent's `ui` tool all drive this, so switching tabs no longer ends the call.
import { api } from "../api";
import { LiveClient, type LiveEvent, type LiveStatus } from "./live";
import { assistantLevels, followLevels, userLevels } from "./levels";

export interface Line {
  who: "user" | "assistant" | "tool";
  text: string;
}

type Listener = () => void;
const listeners = new Set<Listener>();
let client: LiveClient | null = null;
let sessionHook: ((id: string) => void) | null = null;
let saidTimer: ReturnType<typeof setTimeout> | null = null;
/** Stops the polling of the levels hub while a session of the daemon's audio runs. */
let stopLevels: (() => void) | null = null;
const SAID_MS = 6000;

function readNum(key: string, dflt: number): number {
  const v = Number(localStorage.getItem(key));
  return Number.isFinite(v) && localStorage.getItem(key) !== null ? v : dflt;
}

export const voice = {
  status: "idle" as LiveStatus,
  detail: "",
  muted: false,
  volume: readNum("kagent.volume", 0.6),
  /** settings.voice.volume, 0..100: set by the owner or by the agent's `settings` tool (voice-control.md section 2). */
  settingsVolume: 100,
  lines: [] as Line[],
  /** What was said in the current turn, not yet stored in the session (shown live in chat). */
  pending: [] as Line[],
  /** The chat session this voice conversation belongs to. */
  sessionId: null as string | null,
  version: 0,
  /** A brain turn runs for what was just said (the `think` call of the live model); the status line says so. */
  thinking: false,
  /** A notice said by the status line for a few seconds (notices.md section 2); empty when none. */
  said: "",
  /** The engine of the session that runs (voice.md section 15.1), its speech providers, and the waits of the last answer (pipeline voice). */
  engine: "" as "" | "live" | "pipeline",
  /** `voice.audio` of the settings: where the microphone and the speaker are (voice-audio.md). */
  audio: "page" as "page" | "daemon",
  /** A session whose audio is the daemon's runs (the daemon says so: the answer of start, `voiceFrame`, `GET /api/voice/state`). */
  daemonRunning: false,
  /** How the daemon's session hears itself: the sentence of the echo state, empty when none. */
  echoNote: "",
  providers: { stt: "", tts: "" },
  timing: null as null | { sttMs: number; brainMs: number; ttsMs: number; totalMs: number },

  get active(): boolean {
    return (client?.active ?? false) || voice.daemonRunning;
  },
  get micAnalyser(): AnalyserNode | null {
    return client?.micAnalyser ?? (voice.daemonRunning ? (userLevels as unknown as AnalyserNode) : null);
  },
  get playAnalyser(): AnalyserNode | null {
    return client?.playAnalyser ?? (voice.daemonRunning ? (assistantLevels as unknown as AnalyserNode) : null);
  },

  subscribe(l: Listener): () => void {
    listeners.add(l);
    return () => {
      listeners.delete(l);
    };
  },
  onSession(h: (id: string) => void) {
    sessionHook = h;
  },

  start(sessionId: string | null, voiceName?: string) {
    if (client?.active || voice.daemonRunning) return;
    // The audio is the daemon's: the page never asks for the microphone (voice-audio.md section 8).
    if (voice.audio === "daemon") {
      void startDaemon(sessionId);
      return;
    }
    // Same conversation: keep its transcript; another one: start clean.
    if (sessionId !== voice.sessionId) voice.lines = [];
    voice.sessionId = sessionId;
    voice.pending = [];
    voice.thinking = false;
    voice.engine = "";
    voice.timing = null;
    client = new LiveClient(handle);
    client.setVolume(voice.volume);
    client.setSettingsVolume(voice.settingsVolume);
    client.setMuted(voice.muted);
    void client.start(sessionId, voiceName);
    changed();
  },
  stop() {
    client?.stop();
    if (voice.daemonRunning) void api.post("/api/voice/stop").catch(() => {});
  },
  toggle(sessionId: string | null, voiceName?: string) {
    if (client?.active || voice.daemonRunning) voice.stop();
    else voice.start(sessionId, voiceName);
  },
  sendText(text: string) {
    client?.sendText(text);
  },
  /** The status line says `text` for a few seconds (an error notice in a live session). */
  say(text: string) {
    voice.said = text;
    changed();
    if (saidTimer) clearTimeout(saidTimer);
    saidTimer = setTimeout(() => {
      voice.said = "";
      changed();
    }, SAID_MS);
  },
  setMuted(m: boolean) {
    voice.muted = m;
    client?.setMuted(m);
    if (voice.daemonRunning) void api.post("/api/voice/mute", { on: m }).catch(() => {});
    changed();
  },
  setSettingsVolume(pct: number) {
    voice.settingsVolume = Math.max(0, Math.min(100, Number.isFinite(pct) ? pct : 100));
    client?.setSettingsVolume(voice.settingsVolume);
    changed();
  },
  setVolume(v: number) {
    voice.volume = Math.max(0, Math.min(1, v));
    localStorage.setItem("kagent.volume", String(voice.volume));
    client?.setVolume(voice.volume);
    changed();
  },
  /** `voice.audio` of the settings (page or daemon). */
  setAudio(mode: string | undefined) {
    voice.audio = mode === "daemon" ? "daemon" : "page";
  },
  /** A frame of the daemon's session, from the `voiceFrame` event: what a socket would have said (voice-audio.md section 5). */
  onFrame(sessionId: string, frame: LiveEvent) {
    if (voice.audio !== "daemon") return;
    if (frame.type === "status") {
      setDaemonRunning(frame.status !== "idle" && frame.status !== "error");
      if (frame.status === "error") setDaemonRunning(false);
    } else if (!voice.daemonRunning) {
      setDaemonRunning(true);
    }
    if (voice.sessionId !== sessionId) {
      voice.lines = [];
      voice.pending = [];
      voice.sessionId = sessionId;
      sessionHook?.(sessionId);
    }
    handle(frame);
  },
  /** At load: a session the tray started with no window is shown too. */
  async syncDaemon() {
    if (voice.audio !== "daemon") return;
    try {
      const s = await api.get<{ running: boolean; session: string | null; muted: boolean; detail: string }>("/api/voice/state");
      if (s.running && !voice.daemonRunning) {
        setDaemonRunning(true);
        voice.status = "live";
        voice.sessionId = s.session;
        voice.echoNote = s.detail;
        voice.muted = s.muted;
        changed();
      }
    } catch {
      // No state: nothing runs.
    }
  },
};

function setDaemonRunning(on: boolean) {
  if (on === voice.daemonRunning) return;
  voice.daemonRunning = on;
  stopLevels?.();
  stopLevels = on ? followLevels() : null;
  if (!on) voice.echoNote = "";
}

/** Listen with the audio in the daemon: the page posts once and then only displays (status, transcript and timing come as `voiceFrame`). */
async function startDaemon(sessionId: string | null) {
  if (sessionId !== voice.sessionId) voice.lines = [];
  voice.pending = [];
  voice.thinking = false;
  voice.timing = null;
  voice.status = "connecting";
  voice.detail = "";
  setDaemonRunning(true);
  changed();
  try {
    const r = await api.post<{ session: string; echo: string; detail: string }>("/api/voice/start", sessionId ? { session: sessionId } : {});
    voice.echoNote = r.detail;
    if (voice.sessionId !== r.session) {
      voice.sessionId = r.session;
      sessionHook?.(r.session);
    }
  } catch (e) {
    setDaemonRunning(false);
    voice.status = "error";
    voice.detail = e instanceof Error ? e.message : String(e);
  }
  changed();
}

function changed() {
  voice.version++;
  listeners.forEach((l) => l());
}

function handle(e: LiveEvent) {
  switch (e.type) {
    case "status":
      voice.status = e.status;
      if (e.status === "idle" || e.status === "error") setDaemonRunning(false);
      voice.detail = e.detail ?? "";
      if (e.status === "idle") voice.engine = "";
      // A roll or a barge-in does not end the thinking; the end of the session does.
      if (e.status === "idle" || e.status === "error" || e.status === "connecting") voice.thinking = false;
      break;
    case "session":
      voice.sessionId = e.sessionId;
      sessionHook?.(e.sessionId);
      break;
    case "turnComplete":
      // The daemon stores the turn in the session now; chat shows it from there.
      voice.pending = [];
      break;
    case "transcript": {
      const last = voice.lines[voice.lines.length - 1];
      voice.lines =
        last && last.who === e.who ? [...voice.lines.slice(0, -1), { who: e.who, text: last.text + e.text }] : [...voice.lines, { who: e.who, text: e.text }];
      const lastP = voice.pending[voice.pending.length - 1];
      voice.pending =
        lastP && lastP.who === e.who ? [...voice.pending.slice(0, -1), { who: e.who, text: lastP.text + e.text }] : [...voice.pending, { who: e.who, text: e.text }];
      break;
    }
    case "engine":
      voice.engine = e.engine;
      voice.providers = { stt: e.stt ?? "", tts: e.tts ?? "" };
      break;
    case "timing":
      voice.timing = { sttMs: e.sttMs, brainMs: e.brainMs, ttsMs: e.ttsMs, totalMs: e.totalMs };
      break;
    case "ignored": {
      // Shown in the conversation like a tool line: what was heard and why it started nothing.
      const line: Line = { who: "tool", text: `ignored (${e.why})${e.text ? `: ${e.text}` : ""}` };
      voice.lines = [...voice.lines, line];
      voice.pending = [...voice.pending, line];
      break;
    }
    case "notice":
      voice.say(e.text);
      break;
    case "tool":
      if (e.name === "think") {
        // From the moment the brain is asked until it has answered.
        voice.thinking = e.state === "started";
      } else {
        voice.lines = [...voice.lines, { who: "tool", text: `${e.name}: ${e.state}` }];
      }
      break;
  }
  changed();
}
