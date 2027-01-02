// API client: the window opens with a one-time `#ticket=` (shell.md section 10.4), exchanged once for the token -> localStorage.

const BASE = "";
const TOKEN_KEY = "kagent.token";

/** Session to open from the URL (`#ticket=..&session=..`). */
export let initialSession: string | null = null;
/** View to open from the URL (`#view=alerts`). */
export let initialView: string | null = null;
/** Settings page to open from the URL (`#view=settings&section=tools`). */
export let initialSection: string | null = null;

/** Why the window has no token: the sentence the gate shows (shell.md section 10.4). */
export const REFUSED_TOKEN = "This address carries KAgent's API token, which is no longer accepted there: other programs could read it. Open KAgent from the tray.";
export const REFUSED_TICKET = "This window's ticket is used or expired. Open KAgent again from the tray.";

export type Captured = { token: string | null; refused?: string };

/**
 * The fragment is removed with `replaceState` before anything else runs, so neither a ticket nor the token is ever in an
 * address the router writes or in the history. A `#ticket=` is exchanged once for the token (`POST /api/ticket/redeem`),
 * which goes to localStorage. A `#token=` is refused and not stored. The old fragments (`#view=..&section=..&session=..`)
 * are kept for the router, which turns them into a path (shell.md section 2).
 */
export async function captureToken(): Promise<Captured> {
  const hash = window.location.hash;
  const ticket = hash.match(/ticket=([0-9A-Za-z]+)/);
  const old = /(^#|&)token=/.test(hash);
  const sess = hash.match(/session=([0-9a-f-]+)/);
  if (sess) initialSession = sess[1];
  const view = hash.match(/view=([a-z]+)/);
  if (view) initialView = view[1];
  const section = hash.match(/section=([a-z-]+)/);
  if (section) initialSection = section[1];
  if (hash) history.replaceState(history.state, "", window.location.pathname + window.location.search);
  if (old) return { token: null, refused: REFUSED_TOKEN };
  if (ticket) {
    try {
      const res = await fetch(`${BASE}/api/ticket/redeem`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ ticket: ticket[1] }) });
      const data = await res.json().catch(() => ({}));
      if (res.ok && typeof data?.token === "string") {
        localStorage.setItem(TOKEN_KEY, data.token);
        return { token: data.token };
      }
      return { token: null, refused: data?.error?.message ?? REFUSED_TICKET };
    } catch {
      return { token: null, refused: REFUSED_TICKET };
    }
  }
  return { token: localStorage.getItem(TOKEN_KEY) };
}

export class ApiError extends Error {
  status: number;
  code: string;
  /** The whole body of the refusal: some carry more than a message (the price of a side question). */
  data: Record<string, unknown>;
  constructor(status: number, code: string, message: string, data: Record<string, unknown> = {}) {
    super(message);
    this.status = status;
    this.code = code;
    this.data = data;
  }
}

async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  const token = localStorage.getItem(TOKEN_KEY) ?? "";
  const res = await fetch(`${BASE}${path}`, {
    method,
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${token}`,
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (res.status === 204) return undefined as T;
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    const err = data?.error ?? {};
    throw new ApiError(res.status, err.code ?? "unknown", err.message ?? res.statusText, data);
  }
  return data as T;
}

/** `POST` of a text as it is, not as JSON: a secret, which no parser on the way may echo (secret-request.md section 4). */
async function postText(path: string, text: string): Promise<void> {
  const res = await fetch(`${BASE}${path}`, { method: "POST", headers: { "Content-Type": "text/plain; charset=utf-8", Authorization: `Bearer ${localStorage.getItem(TOKEN_KEY) ?? ""}` }, body: text });
  if (!res.ok) {
    const data = await res.json().catch(() => ({}));
    const err = data?.error ?? {};
    throw new ApiError(res.status, err.code ?? "unknown", err.message ?? res.statusText, data);
  }
}

/** A request that outlives the page (`keepalive`): what a window that is closing still has to send. No answer is read. */
export function sendOnExit(method: string, path: string) {
  try {
    void fetch(`${BASE}${path}`, { method, keepalive: true, headers: { Authorization: `Bearer ${localStorage.getItem(TOKEN_KEY) ?? ""}` } }).catch(() => {});
  } catch {
    // nothing more can be done while the page goes away
  }
}

export const api = {
  get: <T>(path: string) => request<T>("GET", path),
  put: <T>(path: string, body: unknown) => request<T>("PUT", path, body),
  post: <T>(path: string, body?: unknown) => request<T>("POST", path, body),
  postText,
  patch: <T>(path: string, body: unknown) => request<T>("PATCH", path, body),
  /** `DELETE`, with a body where a route reads one (`{removeSkills}` of a source). */
  del: <T>(path: string, body?: unknown) => request<T>("DELETE", path, body),
  /**
   * The address of a socket (`/ws` for the events, `/live` for voice) with a one-time ticket asked for with the bearer header:
   * the token is in no address (token-guard.md section 4.2). A new ticket for every connection; it throws when none is given.
   */
  async socketUrl(socket: "events" | "live", session?: string | null): Promise<string> {
    const body: { socket: string; session?: string } = { socket };
    if (session) body.session = session;
    const { ticket } = await request<{ ticket: string }>("POST", "/api/socket-ticket", body);
    const proto = location.protocol === "https:" ? "wss" : "ws";
    const q = new URLSearchParams({ ticket });
    if (socket === "live" && session) q.set("session", session);
    return `${proto}://${location.host}/${socket === "events" ? "ws" : "live"}?${q}`;
  },
};

// ---- shared API types (api.md section 2); the session ones are in sessionApi.ts
export * from "./sessionApi";
export * from "./modelTypes";
export * from "./settingsTypes";
import type { Settings } from "./settingsTypes";

export interface Message {
  role: "user" | "assistant" | "tool";
  content: string;
  toolCalls?: { id: string; name: string; input: unknown }[];
  toolCallId?: string;
  toolName?: string;
  isError?: boolean;
  via?: "text" | "voice" | "telegram" | "task" | "agent" | "watch" | "note";
  /** The images of a user message (vision.md section 1). */
  images?: ImageRef[];
  /** A flow the owner edited (diagrams.md section 13.7): drawn in place of the text, which the daemon wrote for the model. */
  diagramEdit?: { of: string; changes: { text: string; under?: string[] }[]; diagram: unknown };
}

/** An image stored beside the session: fetched with `GET /api/sessions/:id/images/:imageId`. */
export interface ImageRef {
  id: string;
  mime: string;
  width: number;
  height: number;
  bytes: number;
  /** What the vision model said it shows, when the Brain cannot read images itself. */
  description?: string;
  readBy?: string;
}

export interface ToolView {
  contract: {
    name: string;
    description: string;
    sideEffect: string;
    readOnly: boolean;
    destructive: boolean;
    privileged: boolean;
    risk: string;
  };
  group: string;
  enabled: boolean;
  mcp?: boolean;
}

export interface ApprovalRequest {
  /** `plan` for a plan to approve (its text is `preview`), `question` for an ask_owner card (tools.md section 19b; its questions are in `input`); left out by a daemon before S24, and then a tool call. */
  kind?: "tool" | "plan" | "question" | "spend";
  preview?: string;
  requestId: string;
  sessionId: string;
  tool: string;
  input: unknown;
  summary: string;
  reason: string;
  risk: string;
  privileged: boolean;
  canRemember: boolean;
  ruleKey: string;
  /** An outside agent asks (agent-integration.md section 5): its token's name, and its own words (untrusted: plain text only). */
  agent?: { name: string; reason: string; tokenId?: string; proposalId?: string };
  /** An update, upgrade or root shell command (priv-ops.md section 8): never remembered, answered by a click (by voice only when `voiceOk`). */
  rootAction?: boolean;
  voiceOk?: boolean;
  destructive?: boolean;
}

export interface StateView {
  version: string;
  settings: Settings;
  pendingApprovals: ApprovalRequest[];
  running: string[];
  chatModelValid: boolean;
  privHelper: string;
  /** The full path of the running daemon: `kagentd` is on no PATH after an install (the unit and the packages name the file). */
  daemonPath?: string;
  alertsOpen: number;
  /** The installed version of the list of what is new, "v0.0.3" (whats-new.md section 7.4); absent or null from an older daemon. */
  whatsNew?: string | null;
  /** thinkMedianMs: the median of the last 5 brain turns of a voice session (null: none yet). */
  voice?: { thinkMedianMs: number | null };
}

export interface Alert {
  id: string;
  ts: string;
  lastSeen: string;
  count: number;
  rule: string;
  severity: "info" | "review" | "high";
  status: "open" | "acked" | "resolved";
  title: string;
  cause: string;
  evidence: { kind: string; text: string }[];
  proposal: string;
  /** Acknowledging it always asks: high, or it can be an intruder's trace (alerts.md section 1.1, rule 2). */
  asks?: boolean;
  note?: string;
  /** Who acknowledged it (alerts.md section 1.1). */
  ackedBy?: { by: "owner" | "telegram" | "agent"; sessionId?: string; at: string };
}

export interface Change {
  id: string;
  ts: string;
  tool: string;
  summary: string;
  undo: unknown | null;
  privileged: boolean;
  status: "applied" | "failed" | "undone" | "undo_failed";
  before?: string;
  after?: string;
  note?: string;
}
