// An idle page (footprint.md section 8.5): while the page is hidden (minimized, on another desktop, covered) and no voice
// session lives in it, its timers stop, its animations stop, and on return it asks the daemon what it missed. The daemon
// is the source of the state (the WebSocket keeps delivering, `GET /api/state` and the session routes answer), so nothing is
// lost: what the timers polled is read once when the page is shown again.
//
// Timers: `window.setInterval` and `clearInterval` are replaced once (`installIdle`), so every interval of the page, the
// present ones and the future ones, stops while idle and starts again on return. A function that an interval ran is called
// once on return: that is the catch-up of what it polled. Timeouts are not touched (one-shot, and the stream's flush needs
// them); the WebSocket stays open, the daemon's events are still applied.

type Fn = (...args: unknown[]) => void;
interface Reg {
  fn: Fn;
  ms: number;
  args: unknown[];
  native: number | null;
}

const regs = new Map<number, Reg>();
let next = 1_000_000_000;
let idle = false;
let idleSince = 0;
let installed = false;
let keepAwake: () => boolean = () => false;
const idleListeners = new Set<(idle: boolean) => void>();
const resumeListeners = new Set<(idleMs: number) => void>();

type SetInterval = typeof window.setInterval;
let nativeSet: SetInterval;
let nativeClear: typeof window.clearInterval;

/** Whether the page is idle now. */
export function isIdle(): boolean {
  return idle;
}

/** How many intervals the page has running (the test reads it through `window.__kagentIdle`). */
export function activeIntervals(): number {
  return [...regs.values()].filter((r) => r.native !== null).length;
}

/** A page that must stay awake while hidden: a voice session lives in it (its audio and its reports to the daemon). */
export function setKeepAwake(fn: () => boolean) {
  keepAwake = fn;
}

/** Told when the page becomes idle or awake (the orb stops its frames). */
export function onIdleChange(l: (idle: boolean) => void): () => void {
  idleListeners.add(l);
  return () => idleListeners.delete(l);
}

/** Told when the page is shown again after `idleMs` of being idle: it reads what it missed. */
export function onResume(l: (idleMs: number) => void): () => void {
  resumeListeners.add(l);
  return () => resumeListeners.delete(l);
}

/** Look at the page's visibility and the keep-awake rule, and switch. */
export function evaluate() {
  const want = document.visibilityState === "hidden" && !keepAwake();
  if (want === idle) return;
  idle = want;
  if (idle) {
    idleSince = Date.now();
    regs.forEach((r) => {
      if (r.native !== null) nativeClear(r.native);
      r.native = null;
    });
    idleListeners.forEach((l) => l(true));
    return;
  }
  const idleMs = Date.now() - idleSince;
  regs.forEach((r) => {
    r.native = nativeSet(r.fn as TimerHandler, r.ms, ...r.args);
  });
  idleListeners.forEach((l) => l(false));
  // What the intervals polled is read once, and the store reads what the daemon did meanwhile.
  [...regs.values()].forEach((r) => {
    try {
      r.fn(...r.args);
    } catch {
      // a poll that fails on return fails like it does on any tick
    }
  });
  resumeListeners.forEach((l) => l(idleMs));
}

export function installIdle() {
  if (installed) return;
  installed = true;
  nativeSet = window.setInterval.bind(window) as SetInterval;
  nativeClear = window.clearInterval.bind(window);
  window.setInterval = ((handler: TimerHandler, ms?: number, ...args: unknown[]) => {
    if (typeof handler !== "function") return nativeSet(handler, ms, ...args);
    const id = next++;
    regs.set(id, { fn: handler as Fn, ms: ms ?? 0, args, native: idle ? null : nativeSet(handler, ms, ...args) });
    return id;
  }) as SetInterval;
  window.clearInterval = ((id?: number) => {
    const r = id === undefined ? undefined : regs.get(id);
    if (!r) return nativeClear(id);
    if (r.native !== null) nativeClear(r.native);
    regs.delete(id as number);
  }) as typeof window.clearInterval;
  document.addEventListener("visibilitychange", evaluate);
  (window as unknown as { __kagentIdle: unknown }).__kagentIdle = { activeIntervals, isIdle, evaluate };
  evaluate();
}
