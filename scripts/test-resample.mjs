// The microphone resampler (web/src/voice/resample.ts): the rate to 16 kHz by the real ratio. No browser needed:
//   node scripts/test-resample.mjs
// Node here has no TypeScript: the worklet's text is cut out of the source file, so what runs is exactly what the page ships.
import { readFileSync } from "node:fs";

const src = readFileSync(new URL("../web/src/voice/resample.ts", import.meta.url), "utf8");
const RESAMPLER_SRC = src.match(/RESAMPLER_SRC = `([\s\S]*?)`;/)[1];
const makeResampler = (rate, frame) => new Function(`${RESAMPLER_SRC}; return new Resampler16k(${rate}, ${frame});`)();

let failed = 0;
const check = (name, ok, more = "") => {
  console.log(`${ok ? "PASS" : "FAIL"} ${name} ${more}`);
  if (!ok) failed++;
};

const peak = (a) => a.reduce((m, v) => Math.max(m, Math.abs(v)), 0);

/** `seconds` of a sine through the resampler in blocks of `block` samples (the worklet's block is 128). */
function run(rate, hz, seconds, block, amp = 0.5) {
  const rs = makeResampler(rate, 640);
  const frames = [];
  rs.send = (f) => frames.push(f);
  const total = Math.round(rate * seconds);
  const buf = new Float32Array(block);
  for (let at = 0; at < total; at += block) {
    for (let i = 0; i < block; i++) buf[i] = amp * Math.sin((2 * Math.PI * hz * (at + i)) / rate);
    rs.push(buf);
  }
  const out = new Int16Array(frames.length * 640);
  frames.forEach((f, i) => out.set(f, i * 640));
  return out;
}

/** The frequency by Goertzel over a scan around the guess (the strongest bin at 0.5 Hz steps). */
function peakHz(pcm, lo, hi) {
  let best = [0, -1];
  for (let f = lo; f <= hi; f += 0.5) {
    const w = (2 * Math.PI * f) / 16000;
    let s1 = 0, s2 = 0;
    for (let i = 0; i < pcm.length; i++) {
      const s = pcm[i] + 2 * Math.cos(w) * s1 - s2;
      s2 = s1;
      s1 = s;
    }
    const p = s1 * s1 + s2 * s2 - 2 * Math.cos(w) * s1 * s2;
    if (p > best[1]) best = [f, p];
  }
  return best[0];
}

for (const rate of [44100, 48000, 16000, 96000]) {
  const seconds = 10;
  const out = run(rate, 440, seconds, 128);
  const perSecond = out.length / seconds;
  // whole 640-sample frames only: the last partial frame stays in the resampler
  check(`${rate} Hz: 16000 samples per second within 0.1 %`, Math.abs(perSecond - 16000) / 16000 < 0.001, `(${perSecond})`);
  check(`${rate} Hz: a 440 Hz tone stays 440 Hz`, Math.abs(peakHz(out.subarray(1600, 1600 + 16000), 400, 480) - 440) <= 1);
  // the same input in other block sizes gives the same samples: nothing happens at a block edge
  const other = run(rate, 440, seconds, 97);
  const n = Math.min(out.length, other.length);
  let diff = 0;
  for (let i = 0; i < n; i++) diff = Math.max(diff, Math.abs(out[i] - other[i]));
  check(`${rate} Hz: the output does not depend on the block size`, diff <= 1 && Math.abs(out.length - other.length) <= 640, `(max diff ${diff})`);
  // no click: a 440 Hz sine of amplitude 0.5 moves at most 0.5*2*pi*440/16000 per sample
  let step = 0;
  for (let i = 1; i < out.length; i++) step = Math.max(step, Math.abs(out[i] - out[i - 1]));
  const limit = 1.1 * 0.5 * 32767 * ((2 * Math.PI * 440) / 16000); // 10 % for the held edges of a fractional window; a click is a jump of the whole amplitude
  check(`${rate} Hz: no click (largest step ${step} <= ${limit.toFixed(0)})`, step <= limit);
  const amp = peak(out.subarray(1600));
  check(`${rate} Hz: the level is kept`, amp > 0.5 * 32767 * 0.97 && amp <= 0.5 * 32767 * 1.01, `(${amp})`);
}

// 48,000 Hz behaves as before: the plain mean of 3 samples
{
  const rs = makeResampler(48000, 640);
  const got = [];
  rs.send = (f) => got.push(...f);
  const x = new Float32Array(128 * 15);
  for (let i = 0; i < x.length; i++) x[i] = Math.sin(i * 0.37) * 0.8;
  for (let at = 0; at < x.length; at += 128) rs.push(x.subarray(at, at + 128));
  let diff = 0;
  for (let j = 0; j < got.length; j++) {
    const m = ((x[3 * j] + x[3 * j + 1] + x[3 * j + 2]) / 3) * 32767;
    diff = Math.max(diff, Math.abs(got[j] - Math.trunc(m)));
  }
  check("48000 Hz: each output is the mean of 3 inputs, as before", got.length === 640 && diff <= 1, `(${got.length} samples, max diff ${diff})`);
}
// a tone above the new Nyquist is attenuated, not folded in at full level
{
  const out = run(44100, 12000, 2, 128);
  const amp = peak(out.subarray(1600));
  check("44100 Hz: a 12 kHz tone is attenuated against aliasing", amp < 0.5 * 32767 * 0.5, `(${amp})`);
}
process.exit(failed ? 1 : 0);
