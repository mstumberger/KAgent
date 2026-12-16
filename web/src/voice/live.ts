// Live voice client for kagentd's /live socket (the daemon talks to Gemini; the API
// key never reaches the page). Audio plumbing ported from ReelGen's KITT live client:
// mic -> AudioWorklet -> 16 kHz PCM16 -> base64; 24 kHz PCM16 playback queue;
// `interrupted` flushes playback (barge-in). Analyser nodes on both directions feed
// the visualizers.

import { RESAMPLER_SRC } from "./resample";
import { api } from "../api";

export type LiveStatus = "idle" | "connecting" | "live" | "rolling" | "error";

export type LiveEvent =
  | { type: "status"; status: LiveStatus; detail?: string }
  | { type: "session"; sessionId: string }
  | { type: "transcript"; who: "user" | "assistant"; text: string }
  | { type: "tool"; callId: string; name: string; state: string }
  | { type: "turnComplete" }
  | { type: "interrupted" }
  /** Which engine runs this session, and for pipeline voice its providers (voice.md section 15.1). */
  | { type: "engine"; engine: "live" | "pipeline"; stt?: string; tts?: string }
  /** Pipeline voice: the waits of one answer, in ms. */
  | { type: "timing"; sttMs: number; brainMs: number; ttsMs: number; totalMs: number }
  /** Pipeline voice: an utterance that started no turn. */
  | { type: "ignored"; text: string; why: string }
  /** A notice for the status line (a speech provider failed). */
  | { type: "notice"; text: string };


// The worklet resamples by the real ratio of the context's rate to 16 kHz (resample.ts) and sends 40 ms frames of 640 samples.
const WORKLET = `${RESAMPLER_SRC}
class KagentMic extends AudioWorkletProcessor {
  constructor() {
    super();
    this.rs = new Resampler16k(sampleRate, 640);
    this.rs.send = (frame) => this.port.postMessage(frame, [frame.buffer]);
  }
  process(inputs) {
    const ch = inputs[0] && inputs[0][0];
    if (ch) this.rs.push(ch);
    return true;
  }
}
registerProcessor("kagent-mic", KagentMic);
`;

function b64(buf: Int16Array): string {
  const bytes = new Uint8Array(buf.buffer);
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

// Little-endian PCM16 -> float. The <<16>>16 sign extension is required: without it
// every negative sample decodes as a large positive one (screeching).
export function pcm16ToFloat(data: string): Float32Array<ArrayBuffer> {
  const bin = atob(data);
  const out = new Float32Array(new ArrayBuffer((bin.length >> 1) * 4));
  for (let i = 0; i < out.length; i++) {
    const v = ((bin.charCodeAt(2 * i) | (bin.charCodeAt(2 * i + 1) << 8)) << 16) >> 16;
    out[i] = v / 32768;
  }
  return out;
}

export class LiveClient {
  private ws: WebSocket | null = null;
  private micCtx: AudioContext | null = null;
  private playCtx: AudioContext | null = null;
  private stream: MediaStream | null = null;
  private sources: AudioBufferSourceNode[] = [];
  private nextAt = 0;
  /** Audio messages got on this socket: the daemon counts the ones it sent, and a report of playback names one (voice.md 15.7). */
  private chunks = 0;
  private playGain: GainNode | null = null;
  private volume = 0.6;
  /** settings.voice.volume (0..1): KAgent's speech level, on top of this page's own volume. */
  private settingsGain = 1;
  /** Muted: the session stays open but no microphone audio is sent. */
  muted = false;
  micAnalyser: AnalyserNode | null = null;
  playAnalyser: AnalyserNode | null = null;
  status: LiveStatus = "idle";

  private onEvent: (e: LiveEvent) => void;

  constructor(onEvent: (e: LiveEvent) => void) {
    this.onEvent = onEvent;
  }

  get active() {
    return this.ws !== null;
  }

  async start(sessionId: string | null, voice?: string) {
    if (this.ws) return;
    this.emitStatus("connecting");
    try {
      this.stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
      });
    } catch {
      this.emitStatus("error", "microphone unavailable (permission denied?)");
      return;
    }
    // A one-time ticket for this session: the token is in no address (token-guard.md section 4.2).
    let url: string;
    try {
      url = await api.socketUrl("live", sessionId);
    } catch {
      this.stream.getTracks().forEach((t) => t.stop());
      this.stream = null;
      this.emitStatus("error", "connection to kagentd failed");
      return;
    }
    const ws = new WebSocket(url);
    this.ws = ws;
    this.chunks = 0;
    ws.onopen = () => ws.send(JSON.stringify({ type: "start", voice: voice ?? "" }));
    ws.onmessage = (m) => this.onMessage(JSON.parse(String(m.data)));
    ws.onclose = () => this.teardown();
    ws.onerror = () => this.emitStatus("error", "connection to kagentd failed");
  }

  stop() {
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify({ type: "stop" }));
    setTimeout(() => this.teardown(), 300);
  }

  /** Playback volume 0..1 (Gemini's voice is loud at unity gain). */
  setVolume(v: number) {
    this.volume = Math.max(0, Math.min(1, v));
    this.applyGain();
  }

  /** settings.voice.volume, 0..100: applied live, without a reconnect. */
  setSettingsVolume(pct: number) {
    this.settingsGain = Math.max(0, Math.min(100, pct)) / 100;
    this.applyGain();
  }

  private applyGain() {
    if (this.playGain) this.playGain.gain.value = this.volume * this.settingsGain;
  }

  setMuted(m: boolean) {
    this.muted = m;
    this.stream?.getAudioTracks().forEach((t) => (t.enabled = !m));
  }

  sendText(text: string) {
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify({ type: "text", text }));
  }

  private emitStatus(status: LiveStatus, detail = "") {
    this.status = status;
    this.onEvent({ type: "status", status, detail });
  }

  private onMessage(msg: Record<string, unknown>) {
    switch (msg.type) {
      case "status":
        this.status = msg.status as LiveStatus;
        if (msg.status === "live") this.openAudio();
        this.onEvent(msg as LiveEvent);
        if (msg.status === "idle" || (msg.status === "error" && msg.detail === "busy")) this.teardown();
        break;
      case "audio":
        this.chunks += 1;
        this.playChunk(String(msg.data), Number(msg.rate) || 24000);
        break;
      case "interrupted":
        this.flush();
        this.onEvent({ type: "interrupted" });
        break;
      default:
        this.onEvent(msg as LiveEvent);
    }
  }

  private openAudio() {
    if (!this.micCtx && this.stream) {
      const ctx = new AudioContext();
      this.micCtx = ctx;
      const url = URL.createObjectURL(new Blob([WORKLET], { type: "application/javascript" }));
      void ctx.audioWorklet.addModule(url).then(() => {
        URL.revokeObjectURL(url);
        if (!this.stream || this.micCtx !== ctx) return;
        const node = new AudioWorkletNode(ctx, "kagent-mic");
        node.port.onmessage = (e) => {
          if (!this.muted && this.ws?.readyState === WebSocket.OPEN)
            this.ws.send(JSON.stringify({ type: "audio", data: b64(e.data as Int16Array) }));
        };
        const src = ctx.createMediaStreamSource(this.stream);
        this.micAnalyser = ctx.createAnalyser();
        this.micAnalyser.fftSize = 512;
        src.connect(this.micAnalyser);
        src.connect(node);
        // Analysers exist now: let visualizers pick them up.
        this.onEvent({ type: "status", status: this.status });
      });
    }
    if (!this.playCtx) {
      this.playCtx = new AudioContext();
      this.playGain = this.playCtx.createGain();
      this.playGain.gain.value = this.volume * this.settingsGain;
      this.playAnalyser = this.playCtx.createAnalyser();
      this.playAnalyser.fftSize = 512;
      this.playGain.connect(this.playAnalyser);
      this.playAnalyser.connect(this.playCtx.destination);
      this.nextAt = 0;
    }
  }

  private playChunk(data: string, rate: number) {
    const ctx = this.playCtx;
    if (!ctx || !this.playGain) return;
    const f = pcm16ToFloat(data);
    if (!f.length) return;
    const buf = ctx.createBuffer(1, f.length, rate);
    buf.copyToChannel(f, 0);
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.connect(this.playGain);
    const t = Math.max(ctx.currentTime + 0.03, this.nextAt);
    src.start(t);
    this.nextAt = t + buf.duration;
    // Playback begins after silence with this message: the daemon measures the start of a question by it (pipeline voice).
    if (this.sources.length === 0) this.report("start", this.chunks);
    this.sources.push(src);
    const n = this.chunks;
    src.onended = () => {
      this.sources = this.sources.filter((s) => s !== src);
      // Everything got so far was played: the daemon's end of KAgent's speech, for the echo rule (a stopped source reports nothing).
      if (this.sources.length === 0) this.report("end", n);
    };
  }

  /** Tell the daemon when playback began or ended; live voice ignores it. */
  private report(state: "start" | "end", chunk: number) {
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify({ type: "playback", state, chunk }));
  }

  private flush() {
    for (const s of this.sources) {
      s.onended = null;
      try {
        s.stop();
      } catch {
        /* already stopped */
      }
    }
    this.sources = [];
    this.nextAt = 0;
  }

  private teardown() {
    if (!this.ws && !this.stream) return;
    this.flush();
    try {
      this.ws?.close();
    } catch {
      /* closed */
    }
    this.ws = null;
    this.stream?.getTracks().forEach((t) => t.stop());
    this.stream = null;
    void this.micCtx?.close().catch(() => {});
    this.micCtx = null;
    void this.playCtx?.close().catch(() => {});
    this.playCtx = null;
    this.micAnalyser = null;
    this.playAnalyser = null;
    if (this.status !== "error") this.emitStatus("idle");
  }
}
