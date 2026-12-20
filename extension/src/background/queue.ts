// The queue (docs/specs/extension.md section 8.4): up to 50 captures kept while the daemon does not answer, sent later, counted on the
// toolbar icon. A capture the daemon refuses is not kept: the owner is told why.

import { QUEUE_LIMIT, type Answer, type CaptureBody, type SendResult } from "../shared/types.ts";
import { sendCapture } from "./daemon.ts";
import { ext } from "../shared/ext.ts";

interface Queued {
  body: CaptureBody;
  notBefore: number;
  queuedAt: number;
}

const RETRY_MS = 60_000;
let timer: ReturnType<typeof setTimeout> | null = null;

async function read(): Promise<Queued[]> {
  const got = await ext.storage.local.get("queue");
  return Array.isArray(got["queue"]) ? (got["queue"] as Queued[]) : [];
}

async function write(items: Queued[]): Promise<void> {
  await ext.storage.local.set({ queue: items });
  await ext.action.setBadgeText({ text: items.length ? String(items.length) : "" });
  await ext.action.setBadgeBackgroundColor({ color: "#b45309" });
}

export async function count(): Promise<number> {
  return (await read()).length;
}

/** The words the owner reads after a send, and the address that opens the result in KAgent. */
export function wording(a: Answer): { message: string; url: string } {
  if (a.ticket && a.conversation) return { message: `${a.ticket.key} created, conversation started`, url: a.conversation.url };
  if (a.ticket) return { message: `${a.ticket.key} created`, url: a.ticket.url };
  if (a.conversation) return { message: "Conversation started", url: a.conversation.url };
  if (a.memory) return { message: "Memory candidate saved for review", url: a.memory.url };
  return { message: "Sent", url: "" };
}

function schedule(): void {
  if (timer) clearTimeout(timer);
  timer = setTimeout(() => void flush(), RETRY_MS);
}

/** Send one capture; keep it when the daemon cannot be reached. */
export async function send(body: CaptureBody): Promise<SendResult> {
  const clientId = body.clientId ?? crypto.randomUUID();
  const withId = { ...body, clientId };
  const r = await sendCapture(withId);
  if (r.ok) return { status: "sent", answer: r.body, ...wording(r.body) };
  const transient = r.status === 0 || r.status >= 500 || r.status === 429;
  if (!transient) return { status: "refused", message: r.message, code: r.code };
  const items = await read();
  if (items.length >= QUEUE_LIMIT) return { status: "refused", message: `queue full: ${QUEUE_LIMIT} captures wait for KAgent; start it, or clear them in the options`, code: "queue_full" };
  items.push({ body: withId, notBefore: Date.now() + (r.retryAfterSec > 0 ? r.retryAfterSec * 1000 : 0), queuedAt: Date.now() });
  await write(items);
  schedule();
  return { status: "queued", message: r.status === 0 ? "KAgent is not running: kept, and sent when it answers" : `KAgent answered ${r.status}: kept, and sent later` };
}

/** Try every kept capture, oldest first; stop at the first one the daemon cannot take now. */
export async function flush(): Promise<number> {
  let items = await read();
  let sent = 0;
  while (items.length) {
    const first = items[0] as Queued;
    if (first.notBefore > Date.now()) break;
    const r = await sendCapture(first.body);
    if (!r.ok && (r.status === 0 || r.status >= 500 || r.status === 429)) break;
    items = items.slice(1);
    if (r.ok) sent += 1;
    await write(items);
  }
  if (items.length) schedule();
  else await write([]);
  return sent;
}

export async function clearQueue(): Promise<void> {
  await write([]);
}

export async function restoreBadge(): Promise<void> {
  const items = await read();
  await ext.action.setBadgeText({ text: items.length ? String(items.length) : "" });
  if (items.length) schedule();
}
