// The orb of a session whose audio is the daemon's (voice-audio.md section 8): the page has no microphone and no playback, so there is no
// analyser. The daemon's levels hub (`GET /api/voice/levels`, the one the plasmoid reads) says how loud each side is; this makes the two
// methods the orb reads (`getByteFrequencyData`, `getByteTimeDomainData`) from its 16 bands.
import { api } from "../api";

interface Frame {
  seq: number;
  who: "user" | "assistant";
  bands: number[];
}

/** What the orb sees of one side: the last bands, held for a moment and then silence. */
export class LevelAnalyser {
  private bands: number[] = new Array(16).fill(0);
  private at = 0;
  private static HOLD_MS = 350;

  set(bands: number[]) {
    this.bands = bands;
    this.at = performance.now();
  }
  private live(): number[] {
    return performance.now() - this.at > LevelAnalyser.HOLD_MS ? this.bands.map(() => 0) : this.bands;
  }
  getByteFrequencyData(out: Uint8Array) {
    const b = this.live();
    for (let i = 0; i < out.length; i++) out[i] = Math.round(Math.min(1, Math.max(0, b[Math.floor((i / out.length) * b.length)] ?? 0)) * 255);
  }
  getByteTimeDomainData(out: Uint8Array) {
    const amp = Math.max(...this.live());
    for (let i = 0; i < out.length; i++) out[i] = 128 + Math.round(Math.sin(i * 0.45) * amp * 127);
  }
}

export const userLevels = new LevelAnalyser();
export const assistantLevels = new LevelAnalyser();

/** Poll the hub while a daemon session runs; returns the stop. */
export function followLevels(): () => void {
  let since = 0;
  let busy = false;
  const tick = async () => {
    if (busy) return;
    busy = true;
    try {
      const r = await api.get<{ seq: number; frames: Frame[] }>(`/api/voice/levels?since=${since}`);
      since = r.seq;
      for (const f of r.frames) (f.who === "user" ? userLevels : assistantLevels).set(f.bands);
    } catch {
      // The daemon is away for a moment: the orb falls silent by itself.
    } finally {
      busy = false;
    }
  };
  const id = setInterval(() => void tick(), 100);
  return () => clearInterval(id);
}
