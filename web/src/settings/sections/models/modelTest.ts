// The result of testing a model, as ZCode shows it (models.md section 17): one toast per provider and model that goes from "Testing" to
// "connected" or "Failed to connect", the row's mark that stays until the page is left, and the models whose test is running.
import { useSyncExternalStore } from "react";
import { ApiError, api, type ModelRow, type ProviderView } from "../../../api";
import { pushNotice } from "../../../components/toasts";

export type TestError = { code: string; message: string };
export type TestResult = { ok: boolean; latencyMs: number; reply?: string; unlocked?: boolean; error?: TestError };

/** The label of each code the daemon answers with (ZCode's texts). */
export const REASON: Record<string, string> = {
  auth: "Authentication failed",
  model_not_found: "Model not found",
  rate_limit: "Rate limited",
  network: "Network error",
  server: "Server error",
  no_endpoint: "No endpoint configured",
  provider_unavailable: "This provider is currently unavailable",
  model_unavailable: "This model is currently unavailable",
  unknown: "Test failed",
};

/** How long the failure toast stays. */
export const FAILURE_MS = 8000;
const MESSAGE_SHOWN = 200;

/** The label of the code, then the provider's own words when they add something. */
export function reasonText(e: TestError): string {
  const label = REASON[e.code] ?? REASON.unknown;
  const own = e.message.trim();
  if (!own || own.toLowerCase() === label.toLowerCase()) return label;
  return `${label}: ${own.length > MESSAGE_SHOWN ? `${own.slice(0, MESSAGE_SHOWN)}...` : own}`;
}

/** What a row says of its latest test: a green dot, or a red one with the reason; the title is the words. */
export type Mark = { ok: boolean; title: string };
export type Outcome = { ok: boolean; mark: Mark; unlocked: boolean };

/** The key of a test's toast: a model's, or the provider's alone. */
export const testKey = (providerId: string, modelId?: string) => (modelId ? `model-test:${providerId}:${modelId}` : `model-test:${providerId}`);
const refOf = (providerId: string, modelId: string) => `${providerId}::${modelId}`;

// The page's own small store: the marks (until the page is left) and the tests that run now.
let marks = new Map<string, Mark>();
let running = new Set<string>();
const listeners = new Set<() => void>();
const changed = () => listeners.forEach((l) => l());
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
};
const snapshot = () => marks;
const runningNow = () => running;

/** The marks of the rows, by `provider::model`. A new map with each change. */
export function useMarks(): Map<string, Mark> {
  return useSyncExternalStore(subscribe, snapshot);
}

/** The `provider::model` whose test runs now. */
export function useRunning(): Set<string> {
  return useSyncExternalStore(subscribe, runningNow);
}

function setRunning(ref: string, on: boolean) {
  running = new Set(running);
  if (on) running.add(ref);
  else running.delete(ref);
  changed();
}

function setMark(ref: string, mark: Mark) {
  marks = new Map(marks).set(ref, mark);
  changed();
}

/** The reply as the toast and the row show it: the first words, on one line. */
const firstWords = (reply: string) => {
  const one = reply.replace(/\s+/g, " ").trim();
  return one.length > 60 ? `${one.slice(0, 60)}...` : one;
};

/** A test that did not get an answer from the daemon: the page's own failure. */
function failedToAsk(e: unknown): TestResult {
  if (e instanceof ApiError) return { ok: false, latencyMs: 0, error: { code: "unknown", message: e.message } };
  return { ok: false, latencyMs: 0, error: { code: "network", message: e instanceof Error ? e.message : String(e) } };
}

/**
 * Test one model (`modelId`) or the provider's first (`undefined`): the pending toast, the request, then the same toast as a success or a
 * failure. Never throws.
 */
export async function testModel(provider: { id: string; name: string }, modelId?: string): Promise<Outcome> {
  const key = testKey(provider.id, modelId);
  const ref = modelId ? refOf(provider.id, modelId) : null;
  const name = modelId ? `${provider.name} / ${modelId.replace(/^models\//, "")}` : provider.name;
  pushNotice({ level: "info", kind: "info", key, text: `Testing ${name}`, pending: true, replace: true });
  if (ref) setRunning(ref, true);
  let result: TestResult;
  try {
    result = await api.post<TestResult>(`/api/providers/${provider.id}/test`, modelId ? { modelId } : {});
  } catch (e) {
    result = failedToAsk(e);
  }
  if (ref) setRunning(ref, false);
  if (result.ok) {
    const timing = `${result.latencyMs} ms${result.reply ? `, "${firstWords(result.reply)}"` : ""}`;
    const detail = result.unlocked ? `${timing}. It answered: it can be used now.` : timing;
    pushNotice({ level: "info", kind: "info", key, text: `${name} connected`, detail, replace: true });
    const mark = { ok: true, title: timing };
    if (ref) setMark(ref, mark);
    return { ok: true, mark, unlocked: !!result.unlocked };
  }
  const reason = reasonText(result.error ?? { code: "unknown", message: "" });
  pushNotice({ level: "error", kind: "error", key, text: `Failed to connect ${name}: ${reason}`, ms: FAILURE_MS, replace: true });
  const mark = { ok: false, title: reason };
  if (ref) setMark(ref, mark);
  return { ok: false, mark, unlocked: false };
}

/** The line that ends a Test all (models.md section 17.4). */
export function summaryText(provider: string, connected: number, failed: number, notTested: number): string {
  return `${provider}: ${connected} connected, ${failed} failed${notTested ? `, ${notTested} not tested` : ""}`;
}

/** The one summary toast of a Test all: an error when any model failed, else a result. */
export function summarize(provider: { id: string; name: string }, connected: number, failed: number, notTested: number) {
  const text = summaryText(provider.name, connected, failed, notTested);
  pushNotice({ level: failed > 0 ? "error" : "info", kind: failed > 0 ? "error" : "info", key: `${testKey(provider.id)}:all`, text, replace: true });
}

/** The models a Test all calls: enabled, with the chat role (not the live-only and embedding rows). */
export const testable = (p: ProviderView): ModelRow[] => p.models.filter((m) => m.enabled && m.roles.includes("chat") && m.details?.kind !== "embedding" && m.details?.kind !== "decision");
