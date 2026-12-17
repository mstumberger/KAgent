// The microphone's resampler to 16 kHz, whatever rate the AudioContext runs at (44,100 Hz in WebKit, 48,000 Hz or 96,000 Hz on some
// devices). It is plain JavaScript in a string because it runs inside the AudioWorklet (live.ts adds it to the worklet's source);
// tests build the same text with `new Function`.
//
// Area averaging: each output sample is the mean of the input over a window of `rate / 16000` input samples, the window's edges
// weighted by the fraction they cover. That is a box low-pass against aliasing and the resampling in one pass, with the real
// ratio (2.75625 at 44,100 Hz, not 3). For a whole ratio (48,000 Hz: 3) it is the plain mean of 3 samples, as before; at 16,000 Hz
// it is a copy. State (the open window's sum and what is left of it) is kept across the worklet's blocks, so there is no click at
// a block edge and the rate does not drift. It allocates nothing per block: a cheap loop for an audio thread.
export const RESAMPLER_SRC = `
class Resampler16k {
  constructor(rate, frame) {
    this.ratio = Math.max(1, rate / 16000);
    this.acc = 0;
    this.left = this.ratio;
    this.out = new Int16Array(frame);
    this.n = 0;
    this.send = null;
  }
  push(ch) {
    const r = this.ratio;
    for (let i = 0; i < ch.length; i++) {
      let w = 1;
      const x = ch[i];
      while (w > 1e-9) {
        const take = w < this.left ? w : this.left;
        this.acc += x * take;
        this.left -= take;
        w -= take;
        if (this.left <= 1e-9) {
          const s = (this.acc / r) * 32767;
          this.out[this.n++] = s > 32767 ? 32767 : s < -32768 ? -32768 : s;
          this.acc = 0;
          this.left = r;
          if (this.n === this.out.length) {
            const frame = this.out;
            this.out = new Int16Array(frame.length);
            this.n = 0;
            this.send(frame);
          }
        }
      }
    }
  }
}
`;

export type Resampler = { push(block: Float32Array): void; send: ((frame: Int16Array) => void) | null };

/** The same class outside the worklet (tests). */
export function makeResampler(rate: number, frame: number): Resampler {
  return new Function(`${RESAMPLER_SRC}; return new Resampler16k(${Number(rate)}, ${Number(frame)});`)() as Resampler;
}
