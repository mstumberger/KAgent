// The side questions of the window (side-question.md): one per conversation, in memory only. A question is asked beside the
// conversation; its answer comes as `sideAnswer` events and never enters the messages.
import { useSyncExternalStore } from "react";
import { api, ApiError } from "../../api";
import type { Charge } from "../../contextUsage";

export interface Price {
  estimateMicro: number;
  currency: string;
  tokens: number;
}

export interface Side {
  question: string;
  /** `open`: nothing asked yet; `price`: the owner sees what it costs first. */
  phase: "open" | "asking" | "price" | "writing" | "done" | "stopped" | "failed";
  sideId?: string;
  model?: string;
  /** A local model whose turn runs now: it may answer that first. */
  waits?: boolean;
  text: string;
  error?: string;
  cost?: Charge;
  price?: Price;
}

export interface SideEvent {
  sessionId: string;
  sideId: string;
  state: "writing" | "done" | "stopped" | "failed";
  text: string;
  error?: string;
  cost?: Charge;
}

const sides = new Map<string, Side>();
/** The latest event of an answer whose request has not returned its id yet. */
const early = new Map<string, SideEvent>();
const listeners = new Set<() => void>();

function subscribe(l: () => void) {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
}

function put(session: string, side: Side | null) {
  if (side) sides.set(session, side);
  else sides.delete(session);
  listeners.forEach((l) => l());
}

export function useSide(session: string | null): Side | null {
  return useSyncExternalStore(subscribe, () => (session ? (sides.get(session) ?? null) : null));
}

export const busy = (side: Side | null | undefined) => side?.phase === "asking" || side?.phase === "writing";

/** The owner's no to a price that is shown (side-question.md section 5), recorded by the daemon; one it no longer holds answers 404.
 * Whatever takes a shown price off the panel without a yes is such a no: closing, opening anew, another question. */
function declineShown(session: string): Promise<unknown> | undefined {
  if (sides.get(session)?.phase !== "price") return undefined;
  return api.post(`/api/sessions/${encodeURIComponent(session)}/side/decline`, {}).catch(() => {});
}

/** The panel opens with an empty box; one that answers stays. */
export function openSide(session: string) {
  if (busy(sides.get(session))) return;
  void declineShown(session);
  put(session, { question: "", phase: "open", text: "" });
}

/** Ask. False, and nothing changes, while another one of this conversation is being answered. */
export function askSide(session: string, question: string, accept?: number): boolean {
  if (busy(sides.get(session))) return false;
  // Another question in place of a price: the no goes first, so it is not taken for a no to the price of this one.
  const before = accept === undefined ? declineShown(session) : undefined;
  const side: Side = { question, phase: "asking", text: "" };
  put(session, side);
  void send(session, side, accept, before);
  return true;
}

async function send(session: string, side: Side, accept?: number, before?: Promise<unknown>) {
  const path = `/api/sessions/${encodeURIComponent(session)}/side`;
  // Closed or asked anew while the request was on its way.
  const mine = () => sides.get(session) === side;
  try {
    await before;
    const r = await api.post<{ sideId: string; model: string; waits: boolean }>(path, accept === undefined ? { question: side.question } : { question: side.question, accept });
    if (!mine()) {
      void api.del(`${path}/${r.sideId}`).catch(() => {});
      return;
    }
    put(session, { ...side, phase: "writing", sideId: r.sideId, model: r.model, waits: r.waits });
    const event = early.get(session);
    early.delete(session);
    if (event) onSideAnswer(event);
  } catch (e) {
    if (!mine()) return;
    if (e instanceof ApiError && e.code === "cost") put(session, { ...side, phase: "price", price: e.data as unknown as Price });
    else put(session, { ...side, phase: "failed", error: e instanceof Error ? e.message : String(e) });
  }
}

export function onSideAnswer(ev: SideEvent) {
  const side = sides.get(ev.sessionId);
  if (side?.phase === "asking") {
    early.set(ev.sessionId, ev);
    return;
  }
  // Only the window that asked shows it.
  if (!side || side.sideId !== ev.sideId || side.phase !== "writing") return;
  put(ev.sessionId, { ...side, phase: ev.state, text: ev.text, error: ev.error, cost: ev.cost });
}

export async function stopSide(session: string) {
  const side = sides.get(session);
  if (!side?.sideId || side.phase !== "writing") return;
  try {
    await api.del(`/api/sessions/${encodeURIComponent(session)}/side/${side.sideId}`);
  } catch {
    // It is over, or the daemon is away: its last event did not come.
    const now = sides.get(session);
    if (now?.sideId === side.sideId && now.phase === "writing") put(session, { ...now, phase: "stopped" });
  }
}

/** Closing loses the question and its answer; one that is being written is stopped, and a price that was not accepted is declined. */
export function closeSide(session: string) {
  void declineShown(session);
  void stopSide(session);
  early.delete(session);
  put(session, null);
}
