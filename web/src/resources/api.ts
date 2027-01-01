// The shapes of `/api/resources` (docs/specs/resources.md sections 2 and 3).
export interface Held {
  id: string;
  kind: "ownRouter" | "router" | "ollama" | "helper" | "daemon";
  name: string;
  state: string;
  busy: boolean;
  gpuMb: number | null;
  ramMb: number | null;
  swapMb: number | null;
  freeable: boolean;
  why: string | null;
}
export interface Reading {
  gpus: { index: number; name: string; usedMb: number; totalMb: number }[];
  memory: { availableMb: number | null; swapUsedMb: number | null; swapTotalMb: number | null };
  held: Held[];
  others: { gpuMb: number | null; swapMb: number | null };
}
export interface Named {
  name: string;
  why: string;
}
export interface Outcome {
  freed: { name: string; gpuMb: number | null; ramMb: number | null; swapMb: number | null }[];
  skipped: Named[];
  failed: Named[];
  before: Reading;
  after: Reading;
}

/** A number of MB as text; one that could not be read is "unknown", never 0. */
export const gb = (mb: number | null) => (mb === null ? "unknown" : `${(mb / 1024).toFixed(1)} GB`);

/** What came back, measured before and after: graphics memory, RAM and swap. */
export function cameBack(o: Outcome): string {
  const used = (r: Reading) => r.gpus.reduce((n, g) => n + g.usedMb, 0);
  const diff = (a: number | null, b: number | null) => (a === null || b === null ? null : Math.max(0, a - b));
  const gpu = o.before.gpus.length > 0 ? Math.max(0, used(o.before) - used(o.after)) : null;
  const ram = diff(o.after.memory.availableMb, o.before.memory.availableMb);
  const swap = diff(o.before.memory.swapUsedMb, o.after.memory.swapUsedMb);
  return `${gb(gpu)} GPU, ${gb(ram)} RAM, ${gb(swap)} swap`;
}
