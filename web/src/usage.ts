// Usage and limits as the daemon reports them (usage.md): the types of `GET /api/usage`, the read of it
// (at the start, when a card or the chooser opens, and on `usageChanged`) and the words of a limit.
import { useSyncExternalStore } from "react";
import { api } from "./api";

export type Level = "fine" | "close" | "nearlyOut" | "out";

/** One limit (usage.md section 3): `used` and `total` are null for a limit that is known to be out and not how big it is. */
export interface Limit {
  id: string;
  name: string;
  used: number | null;
  total: number | null;
  /** `usd`: `used` and `total` are whole cents; `credits`: whole hundredths of a credit (usage.md section 15). */
  unit: "requests" | "tokens" | "usd" | "credits";
  resetsAt: string | null;
  /** `provider`: the provider said it. `kagent`: KAgent's own count against a limit the owner typed. */
  source: "provider" | "kagent";
  level: Level;
  /** Set for a limit of some models only: `freeModels` (ids ending in `:free`). It is not the provider's tightest. */
  scope?: "freeModels";
  /** A fixed word about the reset ("resets weekly") for a limit with no reset time. */
  note?: string;
  /** When the provider's quota endpoint said it. */
  askedAt?: string;
  /** Asked too long ago to be current: shown with its age, never used to decide. */
  stale?: boolean;
}

/** What a quota endpoint said besides its limits, and how the asking went (usage.md section 15.6). */
export interface Quota {
  kind: string;
  who: string;
  askedAt: string | null;
  stale: boolean;
  noLimit: boolean;
  /** Credits used on the key; information only. */
  usage: { total: number | null; today: number | null; week: number | null; month: number | null; byok: number | null } | null;
  refused: string[];
  error: string | null;
  backoffSeconds: number | null;
}

export interface Totals {
  requests: number;
  inputTokens: number;
  outputTokens: number;
  /** What the provider's answers said they cost, in dollars; null when none of the window said (never an estimate, usage.md section 9). */
  costUsd?: number | null;
}

export interface KnownLimit {
  window: "minute" | "day" | "month";
  unit: "requests" | "tokens";
  total: number;
}

export interface UsageProvider {
  id: string;
  name: string;
  local: boolean;
  limits: Limit[];
  tightest: Limit | null;
  today: Totals;
  month: Totals;
  models: { model: string; today: Totals; month: Totals }[];
  knownLimits: KnownLimit[];
  checkedAt: string | null;
  /** Where the latest answer that said so was billed (an allowance, a balance). */
  billedFrom?: string | null;
  /** Present for a provider whose template has a quota endpoint. */
  quota?: Quota | null;
}

export interface UsageView {
  providers: UsageProvider[];
}

let current: UsageView | null = null;
const listeners = new Set<() => void>();

function set(next: UsageView) {
  current = next;
  listeners.forEach((l) => l());
}

/** The limits and counters read again. A daemon that cannot answer leaves the last read. */
export async function refreshUsage() {
  try {
    set(await api.get<UsageView>("/api/usage"));
  } catch {
    // keep what was read last
  }
}

export function getUsage(): UsageView | null {
  return current;
}

/** The usage of every provider, as read last (null before the first read). */
export function useUsage(): UsageView | null {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    getUsage,
  );
}

export function usageOf(view: UsageView | null, providerId: string): UsageProvider | undefined {
  return view?.providers.find((p) => p.id === providerId);
}

/** `used / total` of 1; a limit with no size is full. */
export function fraction(l: Limit): number {
  return l.used === null || l.total === null || l.total <= 0 ? 1 : Math.min(l.used / l.total, 1);
}

/** `47`, `12k`, `1.2M`. */
export function count(n: number): string {
  const round = (x: number) => String(Number(x.toFixed(1)));
  if (n >= 1_000_000) return `${round(n / 1_000_000)}M`;
  if (n >= 10_000) return `${round(n / 1_000)}k`;
  return String(n);
}

/** `94 %`, `out`, or `used` when the size is not known. */
export function percent(l: Limit): string {
  if (l.level === "out") return "out";
  return `${Math.round(fraction(l) * 100)} %`;
}

/** `$9.40`: whole cents as dollars. */
export function money(cents: number): string {
  return `$${Math.floor(cents / 100)}.${String(cents % 100).padStart(2, "0")}`;
}

/** Dollars as the provider reported them: `$0.42`, `<$0.01` below a cent, `$0.00` for a cost of nothing. */
export function dollars(n: number): string {
  if (n === 0) return "$0.00";
  return n < 0.005 ? "<$0.01" : `$${n.toFixed(2)}`;
}

/** `Spent today $0.42, this month $7.80`, or nothing when no answer of either window reported a cost. */
export function spentText(today: Totals, month: Totals): string {
  const parts = [today.costUsd == null ? "" : `today ${dollars(today.costUsd)}`, month.costUsd == null ? "" : `this month ${dollars(month.costUsd)}`].filter(Boolean);
  return parts.length ? `Spent ${parts.join(", ")}` : "";
}

/** `9.40 credits`: whole hundredths of a credit. */
export function credits(hundredths: number): string {
  return `${Math.floor(hundredths / 100)}.${String(hundredths % 100).padStart(2, "0")} credits`;
}

/** `47 / 50`, or nothing when the size is not known. A budget is in dollars: `$0.37 / $10.00`; a key's credit in credits. */
export function amount(l: Limit): string {
  if (l.used === null || l.total === null) return "";
  if (l.unit === "usd") return `${money(l.used)} / ${money(l.total)}`;
  if (l.unit === "credits") return `${credits(l.used)} / ${credits(l.total)}`;
  return `${count(l.used)} / ${count(l.total)}`;
}

/** `just now`, `3 min ago`, `2 h 5 min ago`, `3 days ago`. */
export function ageText(iso: string | null | undefined, now = new Date()): string {
  if (!iso) return "";
  const t = new Date(iso).getTime();
  if (Number.isNaN(t)) return "";
  const min = Math.max(0, Math.floor((now.getTime() - t) / 60000));
  if (min < 1) return "just now";
  if (min < 60) return `${min} min ago`;
  if (min < 1440) return `${Math.floor(min / 60)} h ${min % 60} min ago`;
  return `${Math.floor(min / 1440)} days ago`;
}

/** The owner's Refresh: ask the provider's quota endpoint now (the daemon allows one ask in 30 seconds). `waitSeconds` when too soon. */
export async function refreshQuota(providerId: string): Promise<{ asked: boolean; waitSeconds?: number }> {
  return api.post<{ asked: boolean; waitSeconds?: number }>("/api/usage/refresh", { provider: providerId });
}

/** `09:00`, or `Nov 29, 09:00` when it is not today. */
export function resetText(iso: string | null, now = new Date()): string {
  if (!iso) return "";
  const t = new Date(iso);
  if (Number.isNaN(t.getTime())) return "";
  const time = t.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
  return t.toDateString() === now.toDateString() ? time : `${t.toLocaleDateString([], { month: "short", day: "numeric" })}, ${time}`;
}

/** Where a limit's number comes from, in words. */
export function sourceText(l: Limit): string {
  return l.source === "kagent" ? "counted by KAgent: other apps using this key are not included" : "from the provider";
}

export function providerOfRef(ref: string): string {
  return ref.split("::")[0];
}
