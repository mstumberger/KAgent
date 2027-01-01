// The context of a conversation (context.md section 2): what its last model request carried, with the answer's count, read from
// `GET /api/sessions/:id/context` and kept current by `contextUsage` events. Kept outside React, one view per session.
import { useSyncExternalStore } from "react";
import { api } from "./api";

export interface ContextPart {
  id: string;
  label: string;
  chars: number;
  tokens: number;
}

export interface RequestTokens {
  input: number;
  /** The part of `input` read from the provider's prompt cache. */
  cached: number;
  /** The part of `input` written to the provider's prompt cache (context.md section 6.4); absent from a daemon of before. */
  written?: number;
  output: number;
  reasoning: number;
}

export interface TokenTotals {
  requests: number;
  input: number;
  cached: number;
  /** Written to the provider's prompt cache; absent from a daemon of before. */
  written?: number;
  output: number;
  reasoning: number;
  /** What the answers said they cost (USD); null when none did (never an estimate). */
  costUsd: number | null;
  /** What the requests cost by currency, in micro-units: reported, else estimated from the model's price (spend.md section 2.4). */
  spent?: Record<string, number>;
  /** Requests whose cost is unknown: the model has no price. */
  unpriced?: number;
}

/** What one request cost: `micro` null is unknown (no price), never 0; no currency is a local model's (free). */
export interface Charge {
  micro: number | null;
  currency: string;
  estimated: boolean;
}

export interface ContextUsage {
  sessionId: string;
  model: string;
  /** The model's context window; 0 is unknown. */
  window: number;
  /** Where compaction summarizes; 0 when it never does. */
  compactAt: number;
  /** The provider's count of the prompt (`measured`), else the estimate. */
  used: number;
  measured: boolean;
  parts: ContextPart[];
  tools: number;
  messages: number;
  last: RequestTokens | null;
  /** What the request cost; null before its answer or without a guard. */
  cost?: Charge | null;
  total: TokenTotals;
  at: string;
}

/** Items of a part or of an item that are not listed. */
export interface ContextMore {
  count: number;
  chars: number;
  tokens: number;
}

/** What an item of the detail can be left out as (context.md section 10): `name` is what the route takes. */
export interface Leave {
  kind: "toolGroup" | "mcpServer" | "tool" | "skill" | "memory";
  name: string;
}

/** One thing the owner left out of the conversation. */
export interface LeftOutEntry extends Leave {
  label: string;
}

export interface ContextItem {
  id: string;
  label: string;
  chars: number;
  tokens: number;
  count?: number;
  /** The stored index of a message. */
  index?: number;
  note?: string;
  leave?: Leave;
  children?: ContextItem[];
  more?: ContextMore;
}

export interface ContextGroup {
  part: string;
  items: ContextItem[];
  more?: ContextMore;
}

/** What exists but was not sent with the last request. */
export interface NotSent {
  tools: { group: string; count: number; chars: number }[];
  skillsByName: string[];
  shortened: { count: number; chars: number };
  leftOut?: LeftOutEntry[];
}

/** What `?detail=1` adds to the view (context.md section 3); the `contextUsage` event never carries it. */
export interface ContextDetail {
  groups?: ContextGroup[];
  notSent?: NotSent;
}

const views = new Map<string, ContextUsage>();
/** How many `contextUsage` events came per conversation: an open card reads the detail again on each. */
const events = new Map<string, number>();
const listeners = new Set<() => void>();

function subscribe(l: () => void) {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
}

/** A view the daemon sent (`contextUsage`) or answered. */
export function setContext(view: ContextUsage) {
  views.set(view.sessionId, view);
  listeners.forEach((l) => l());
}

/** A `contextUsage` event. */
export function contextEvent(view: ContextUsage) {
  events.set(view.sessionId, (events.get(view.sessionId) ?? 0) + 1);
  setContext(view);
}

export function useContextEventCount(sessionId: string): number {
  return useSyncExternalStore(subscribe, () => events.get(sessionId) ?? 0);
}

/** The conversations whose last change no request has carried yet: the count of events when it was made. */
const changed = new Map<string, number>();

/** Something was left out or put back: it "applies to the next request" until a `contextUsage` event comes. */
export function markNextRequest(sessionId: string) {
  changed.set(sessionId, events.get(sessionId) ?? 0);
  listeners.forEach((l) => l());
}

export function useAppliesNext(sessionId: string): boolean {
  return useSyncExternalStore(subscribe, () => changed.get(sessionId) === (events.get(sessionId) ?? 0));
}

/** The detail of the view; null from a daemon that has none, undefined when the read failed. */
export async function readContextDetail(sessionId: string): Promise<ContextDetail | null | undefined> {
  try {
    const got = await api.get<ContextDetail>(`/api/sessions/${encodeURIComponent(sessionId)}/context?detail=1`);
    return got.groups || got.notSent ? { groups: got.groups, notSent: got.notSent } : null;
  } catch {
    return undefined;
  }
}

/** Read the view of a conversation: when it opens, when the card opens, after a compaction. A failure keeps what was shown. */
export async function readContext(sessionId: string): Promise<void> {
  try {
    setContext(await api.get<ContextUsage>(`/api/sessions/${encodeURIComponent(sessionId)}/context`));
  } catch {
    // an older daemon or a session that is gone: the ring stays as it was
  }
}

export function useContextUsage(sessionId: string | null): ContextUsage | null {
  return useSyncExternalStore(subscribe, () => (sessionId ? (views.get(sessionId) ?? null) : null));
}

/** A count of tokens as the card writes it (context.md section 3): 581, 84.9K, 1.0K, 200K, 1M, 1.2M. */
export function tokenText(n: number): string {
  const v = Math.max(0, Math.round(n));
  if (v < 1000) return String(v);
  const k = v / 1000;
  if (k < 99.95) return `${k.toFixed(1)}K`;
  if (k < 999.5) return `${Math.round(k)}K`;
  const m = v / 1_000_000;
  const one = m.toFixed(1);
  return one.endsWith(".0") ? `${one.slice(0, -2)}M` : `${one}M`;
}

/** `part` of `whole` as a whole percentage; above 0 and under 1 it is "<1 %". */
export function percentText(part: number, whole: number): string {
  if (whole <= 0 || part <= 0) return "0 %";
  const p = (part / whole) * 100;
  return p < 1 ? "<1 %" : `${Math.round(p)} %`;
}

/** How full the window is: `close` from where compaction summarizes, `bad` from 95 % of the window. */
export function contextLevel(v: ContextUsage): "fine" | "close" | "bad" {
  if (v.window > 0 && v.used >= v.window * 0.95) return "bad";
  if (v.compactAt > 0 && v.used >= v.compactAt) return "close";
  return "fine";
}

/** Micro-units of a currency with two decimals (under a cent and not nothing: "< 0.01"); "≈ " before an estimate. */
export function moneyText(micro: number, currency: string, estimated: boolean): string {
  const amount = micro > 0 && micro < 10_000 ? "< 0.01" : (micro / 1_000_000).toFixed(2);
  return `${estimated ? "≈ " : ""}${amount} ${currency}`;
}

/** What one request cost, as the card says it (spend.md section 6): unknown, free, or the amount. */
export function chargeText(c: Charge): string {
  if (c.micro === null) return "unknown: no price";
  if (!c.currency) return "free";
  return moneyText(c.micro, c.currency, c.estimated);
}

/** What a conversation cost, by currency, with its unknown requests; null when nothing is known either way. */
export function spentText(t: TokenTotals): string | null {
  const parts = Object.entries(t.spent ?? {}).map(([currency, micro]) => moneyText(micro, currency, true));
  if (t.unpriced) parts.push(`${t.unpriced} ${t.unpriced === 1 ? "request" : "requests"} unknown`);
  return parts.length > 0 ? parts.join(", ") : null;
}
