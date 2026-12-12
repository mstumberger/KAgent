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
  total: TokenTotals;
  at: string;
}

const views = new Map<string, ContextUsage>();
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
