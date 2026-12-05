// The cleanup groups of the Disk page as /api/disk/cleanup gives them (docs/specs/health.md section 7.1 to 7.3).
export type GroupId = "dev" | "docker" | "models" | "vms" | "old" | "browsers";
export type ItemState = "safe" | "warn" | "inUse" | "listOnly";
export interface CleanupItem {
  id: string;
  kind: string;
  title: string;
  detail: string;
  path: string | null;
  bytes: number;
  lastUsed: number | null;
  state: ItemState;
  warning: string | null;
  how: string;
  removable: boolean;
}
export interface GroupList {
  listedAt: number;
  tookMs: number;
  items: CleanupItem[];
  totalBytes: number;
  removableBytes: number;
  shown: number;
  found: number;
  partial: boolean;
  partialReason: string | null;
  unavailable: string | null;
  ownerCommands: { text: string }[];
  note: string | null;
}
export interface GroupStatus {
  id: GroupId;
  name: string;
  blurb: string;
  phase: "idle" | "running" | "removing" | "done" | "failed";
  error: string | null;
  list: GroupList | null;
}
export interface ItemResult {
  id: string;
  ok: boolean;
  error: string | null;
  trashed: boolean;
  bytes: number;
}
export interface RemoveOutcome {
  results: ItemResult[];
  removed: number;
  failed: number;
  freedBytes: number;
  trashedBytes: number;
  before: number;
  after: number;
  list: GroupList;
}

export const BADGE: Record<ItemState, string> = { safe: "safe", warn: "warning", inUse: "in use", listOnly: "list only" };

/** "3 days ago" for a unix time in seconds; "unknown" without one. */
export function ago(t: number | null, now = Date.now() / 1000): string {
  if (t === null) return "unknown";
  const s = Math.max(0, now - t);
  if (s < 3600) return `${Math.max(1, Math.round(s / 60))} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  if (s < 86400 * 60) return `${Math.round(s / 86400)} days ago`;
  return `${Math.round(s / 86400 / 30)} months ago`;
}

/** The state word of a card's header. */
export function stateWord(s: GroupStatus): string {
  if (s.phase === "running") return "listing";
  if (s.phase === "removing") return "removing";
  if (!s.list) return "not listed yet";
  if (s.list.unavailable) return "not available";
  return s.list.items.length === 0 ? "nothing found" : `${s.list.items.length} ${s.list.items.length === 1 ? "item" : "items"}`;
}
