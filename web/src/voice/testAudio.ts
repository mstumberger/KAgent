// The audio of the Test rows of Settings -> Voice -> Speech (voice-providers.md section 8): a short recording of the microphone as 16 kHz PCM16, and the
// playback of the PCM16 a text-to-speech provider returned. Only a click of the owner starts either.

const RATE = 16000;

function toBase64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/** Record `seconds` from the microphone: base64 PCM16 mono at 16 kHz. `onTick(secondsLeft)` runs once a second. Rejects when the microphone is not allowed. */
export async function recordPcm16(seconds: number, onTick: (left: number) => void): Promise<{ audio: string; rate: number }> {
  const stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true } });
  const ctx = new AudioContext({ sampleRate: RATE });
  const source = ctx.createMediaStreamSource(stream);
  const node = ctx.createScriptProcessor(4096, 1, 1);
  const chunks: Float32Array[] = [];
  node.onaudioprocess = (e) => {
    chunks.push(new Float32Array(e.inputBuffer.getChannelData(0)));
  };
  source.connect(node);
  node.connect(ctx.destination);
  try {
    for (let left = seconds; left > 0; left--) {
      onTick(left);
      await new Promise((r) => setTimeout(r, 1000));
    }
  } finally {
    node.disconnect();
    source.disconnect();
    stream.getTracks().forEach((t) => t.stop());
    await ctx.close().catch(() => {});
  }
  const total = chunks.reduce((n, c) => n + c.length, 0);
  const pcm = new Int16Array(total);
  let at = 0;
  for (const c of chunks) {
    for (let i = 0; i < c.length; i++) pcm[at++] = Math.max(-32768, Math.min(32767, Math.round(c[i] * 32767)));
  }
  return { audio: toBase64(new Uint8Array(pcm.buffer)), rate: ctx.sampleRate };
}

/** Play base64 PCM16 mono at `rate`; resolves when it has ended. */
export async function playPcm16(b64: string, rate: number): Promise<void> {
  const bin = atob(b64);
  const samples = new Float32Array(bin.length >> 1);
  for (let i = 0; i < samples.length; i++) samples[i] = (((bin.charCodeAt(2 * i) | (bin.charCodeAt(2 * i + 1) << 8)) << 16) >> 16) / 32768;
  const ctx = new AudioContext();
  const buffer = ctx.createBuffer(1, Math.max(1, samples.length), rate);
  buffer.copyToChannel(samples, 0);
  const src = ctx.createBufferSource();
  src.buffer = buffer;
  src.connect(ctx.destination);
  await new Promise<void>((resolve) => {
    src.onended = () => resolve();
    src.start();
  });
  await ctx.close().catch(() => {});
}
