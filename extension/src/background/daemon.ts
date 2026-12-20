// The calls to the daemon (docs/specs/extension.md sections 4 and 8.4): the key as a bearer, nothing else, no cookies, 10 seconds.

import type { Answer, CaptureBody, Projects } from "../shared/types.ts";
import { getKey } from "./keys.ts";
import { selfId } from "../shared/ext.ts";

/** The daemon's address: fixed at build time; a test build may add one spare port. */
export const DAEMON = __DAEMON__;
const TIMEOUT_MS = 10_000;

export type Reply<T> =
  | { ok: true; status: number; body: T }
  | { ok: false; status: number; code: string; message: string; retryAfterSec: number }
  | { ok: false; status: 0; code: "unreachable"; message: string; retryAfterSec: 0 };

async function call<T>(path: string, init: { method: string; body?: unknown; key?: string }): Promise<Reply<T>> {
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(), TIMEOUT_MS);
  try {
    // Chrome sends no `Origin` with an extension's own GET: the id header stands in for it there (docs/specs/extension.md section 4.1).
    const headers: Record<string, string> = { "content-type": "application/json", "x-kagent-extension": selfId() };
    if (init.key) headers["authorization"] = `Bearer ${init.key}`;
    const res = await fetch(`${DAEMON}${path}`, {
      method: init.method,
      headers,
      credentials: "omit",
      cache: "no-store",
      redirect: "error",
      signal: ctl.signal,
      ...(init.body === undefined ? {} : { body: JSON.stringify(init.body) }),
    });
    const text = await res.text();
    let parsed: unknown = null;
    try {
      parsed = text ? JSON.parse(text) : null;
    } catch {
      parsed = null;
    }
    if (res.ok) return { ok: true, status: res.status, body: parsed as T };
    const err = (parsed as { error?: { code?: string; message?: string; retryAfterSec?: number } } | null)?.error;
    return { ok: false, status: res.status, code: err?.code ?? "error", message: err?.message ?? `the daemon answered ${res.status}`, retryAfterSec: err?.retryAfterSec ?? 0 };
  } catch (e) {
    return { ok: false, status: 0, code: "unreachable", message: `KAgent did not answer (${e instanceof Error ? e.name : "error"})`, retryAfterSec: 0 };
  } finally {
    clearTimeout(timer);
  }
}

export async function pair(code: string, name: string): Promise<Reply<{ key: string }>> {
  return call("/api/capture/pair", { method: "POST", body: { code: code.trim(), extensionId: selfId(), name } });
}

async function withKey<T>(path: string, method: string, body?: unknown): Promise<Reply<T>> {
  const paired = await getKey();
  if (!paired) return { ok: false, status: 401, code: "not_paired", message: "not paired with KAgent: open the extension's options and type the code from Settings -> Browser", retryAfterSec: 0 };
  return call<T>(path, { method, key: paired.key, ...(body === undefined ? {} : { body }) });
}

export function projects(): Promise<Reply<Projects>> {
  return withKey<Projects>("/api/capture/projects", "GET");
}

export function sendCapture(body: CaptureBody): Promise<Reply<Answer>> {
  return withKey<Answer>("/api/capture", "POST", body);
}
