// The health report as GET /api/health gives it (docs/specs/health.md).
export interface Evidence {
  command: string;
  count: number | null;
  note: string;
}
export interface OwnerCmd {
  text: string;
  root: boolean;
  why: string;
}
export type Action =
  | { kind: "no_root"; what: string; reversible: boolean }
  | { kind: "owner_command"; commands: OwnerCmd[] }
  | { kind: "not_fixable"; reason: string };
export interface Cause {
  id: string;
  title: string;
  area: string;
  count: number;
  bytes: number;
  confidence: "high" | "medium" | "low";
  summary: string;
  evidence: Evidence[];
  items: string[];
  actions: Action[];
}
export interface Unavailable {
  area: string;
  command: string;
  reason: string;
}
export interface Report {
  scannedAt: string;
  tookMs: number;
  causes: Cause[];
  unavailable: Unavailable[];
}
export interface ToolAnswer {
  status: string;
  output: string;
}

/** 1.5 GB, 112 MB: decimal units like the daemon's. */
export function human(bytes: number): string {
  const units: [string, number][] = [["TB", 1e12], ["GB", 1e9], ["MB", 1e6], ["kB", 1e3]];
  for (const [name, size] of units) {
    if (bytes >= size) {
      const v = bytes / size;
      return name === "MB" || name === "kB" ? `${v.toFixed(0)} ${name}` : `${v.toFixed(1)} ${name}`;
    }
  }
  return `${bytes} B`;
}

export function clock(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}
