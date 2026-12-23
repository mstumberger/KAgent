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
  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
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
    throw new ApiError(res.status, err.code ?? "unknown", err.message ?? res.statusText);
  }
  return data as T;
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

/** What the built-in rules give a model, and what is sent with a request: the config of config.md section 3, resolved (models.md section 4). */
export interface ResolvedModelConfig {
  enabled: boolean;
  contextWindow: number;
  maxOutputTokens: number;
  supportsToolCall: boolean;
  supportsImage: boolean;
  reasoningLevels: string[];
  /** A level and the body patch sent for it. */
  reasoningPatches: Record<string, unknown>;
  supportsLive: boolean;
  /** The model answers to a JSON schema as `response_format` (models.md section 4). */
  supportsJsonSchema?: boolean;
  liveProtocol: string | null;
  requestPatch: unknown;
  roles: string[];
}

/** The personal patch of a model: what the owner changed. The dialog edits these six fields (models.md section 1). */
export interface ModelConfigPatch {
  contextWindow?: number;
  maxOutputTokens?: number;
  supportsToolCall?: boolean;
  supportsImage?: boolean;
  supportsJsonSchema?: boolean;
  reasoningLevels?: string[];
  reasoningPatches?: Record<string, unknown>;
}

/** What a provider's own list says about a model (models.md section 14). Prices are USD per million tokens. */
export interface ModelDetails {
  /** `chat`, `embedding`, or another type of the list (`decision`, `image`, `video`, `realtime`, `transcription`, `other`). */
  kind: string;
  recommendedApi?: string;
  inputPrice?: number;
  outputPrice?: number;
  free: boolean;
  /** USD per image, when the provider's list says (media.md section 8.1). */
  imagePrice?: number | null;
  /** A free model that answers only inside its vendor's own client, until a test with the owner's key answered. */
  gated: boolean;
  freeAnswered?: boolean | null;
}

/** One row of a provider in `GET /api/providers`. `inherited` is what the rules give it, `effective` what is sent. */
export interface ModelRow {
  id: string;
  name: string;
  enabled: boolean;
  /** `chat`, `live`, or empty: no job. */
  roles: string[];
  /** On: `config` holds only the overrides. Off: its six fields are the model's settings. */
  smart: boolean;
  /** The model's own API format; null: the provider's (models.md section 11). */
  apiType?: string | null;
  effectiveApiType?: string;
  details?: ModelDetails | null;
  /** Free only inside OpenCode, and not yet answered: cannot be picked. */
  locked?: boolean;
  config: ModelConfigPatch;
  inherited: ResolvedModelConfig;
  effective: ResolvedModelConfig;
  /** What the owner set about what the model takes and makes (media.md section 1). */
  capabilities?: CapabilitiesPatch;
  /** In force: the owner's, else the provider's list, else the id's rules, else text to text. */
  effectiveCapabilities?: Capabilities;
  /** The same with nothing the owner set. */
  inheritedCapabilities?: Capabilities;
  /** Where the kinds came from: `owner`, `list` or `rules`. */
  capabilitiesFrom?: { input: string; output: string };
  /** The price of its tokens in use (spend.md section 1); absent from a daemon of before. */
  tokenPrice?: PriceInUse;
}

/** A kind of content (media.md section 1). */
export type Medium = "text" | "image" | "audio" | "video";
export const MEDIA: Medium[] = ["text", "image", "audio", "video"];
export interface Capabilities {
  input: Medium[];
  output: Medium[];
  tools: boolean;
  reasoning: boolean;
}
/** What a call of an image model costs, as the owner typed it (media.md section 8.1): `amount` is decimal text. */
export interface MediaPrice {
  unit: "image" | "megapixel" | "second" | "kchars" | "request";
  amount: string;
  currency: string;
}
/** What a chat model's tokens cost (spend.md section 1): decimal text per million tokens; the cache parts may be left out. */
export interface TokenPrice {
  inputPerMTok: string;
  outputPerMTok: string;
  cacheReadPerMTok?: string;
  cacheWritePerMTok?: string;
  currency: string;
}
/** The price in use on a model row: the owner's, the provider's list or the template's; a local model; or null: no price. */
export type PriceInUse = { price: TokenPrice; source: "owner" | "list" | "template" } | { local: true } | null;
export type CapabilitiesPatch = Partial<Capabilities> & { price?: MediaPrice; tokenPrice?: TokenPrice };

/** What `POST /api/providers` sends: a template with its key, or `custom` with a name, an address and a format. */
export interface NewProvider {
  templateId: string;
  apiKey?: string;
  name?: string;
  baseUrl?: string;
  apiType?: string;
  /** `own`: a llama.cpp router on the owner's own machine, so it counts as local (local-models.md section 13.8). */
  machine?: "own";
}

export interface ProviderView {
  id: string;
  name: string;
  templateId: string;
  enabled: boolean;
  /** The provider is on this machine or network: the daemon decides (chooser.md section 2). */
  local?: boolean;
  /** The tightest limit of the provider, or null (usage.md section 5). */
  tightestLimit?: import("./usage").Limit | null;
  api: { type: string; baseUrl: string; headers: Record<string, string> };
  apiKeyMasked: string;
  hasKey: boolean;
  /** The named keys of the provider: names only, never a key (routes.md section 4). */
  credentials?: { name: string; hasKey: boolean }[];
  models: ModelRow[];
  modelsFetchedAt?: string | null;
  lastError: string;
}

/** One model of a list of `GET /api/models` (`chat`, `fast`, `live`, `vision`): enabled, with the role of its list. */
export interface ModelView {
  id: string;
  name: string;
  /** `<providerId>::<modelId>`. */
  ref: string;
  config: ResolvedModelConfig;
  /** The kinds it makes and takes (media.md section 1); absent from an older daemon. */
  makes?: Medium[];
  accepts?: Medium[];
  /** USD per image, when the provider's list says. */
  imagePrice?: number | null;
}

export interface Template {
  id: string;
  name: string;
  api: { type: string; baseUrl: string };
  keyUrl: string;
  models: string[];
  liveModels: string[];
  voices: string[];
}

/** `routed`: the chat model thinks and the live model reads its reply; `live`: the live model alone; `auto`: the live model decides per utterance. */
export type VoiceBrain = "routed" | "live" | "auto";

export interface Settings {
  chatModel: string;
  fastModel?: string;
  liveModel?: string;
  liveVoice?: string;
  fallbackModel?: string;
  visionModel?: string;
  imageModel?: string;
  /** media.md section 9.4: the models of video and music jobs. */
  videoModel?: string;
  musicModel?: string;
  /** settings.media (media.md section 8.3): the budgets per currency, the prices of the speech providers. */
  media?: { budgets?: Record<string, { day?: string | null; month?: string | null; conversation?: string | null }>; speechPrices?: Record<string, MediaPrice>; maxPerConversation?: number | null };
  permissionMode: "read-only" | "ask" | "trusted" | "full";
  rules: { tool: string; prefix: string }[];
  /** Tool name -> `allow`, `ask` or `deny`; applied after the mode, before the rules. */
  toolOverrides?: Record<string, string>;
  toolGroups: string[];
  /** The groups other agents may use over MCP. */
  mcpToolGroups?: string[];
  privilege?: "sudo" | "pkexec" | "none";
  maxIterations: number; silentRounds?: number; // silentRounds: rounds without a word before the daemon asks for one (agent-loop.md I.1); 0 = off
  /** Seconds a tool may run before its approval card counts as refused. */
  approvalTimeoutSec?: number;
  options: { reasoningLevel?: string | null; maxOutputTokens?: number | null; temperature?: number | null };
  persona: { name: string; address: string; language: string };
  startup?: { autostart: boolean; greeting: { enabled: boolean; text: string; spoken?: boolean } };
  /** Who thinks in a voice session (voice.md section 1). */
  voice?: { brain?: VoiceBrain; toolGroups?: string[]; context?: boolean; vocabulary?: boolean; pauseMedia?: boolean; volume?: number; listenOnStart?: boolean; listenOnStartIdleMinutes?: number; engine?: "live" | "pipeline"; sttProvider?: string; sttModel?: string; sttUrl?: string; ttsProvider?: string; ttsModel?: string; ttsVoice?: string; ttsUrl?: string; audio?: "page" | "daemon"; micDevice?: string; speakerDevice?: string; echoCancel?: boolean };
  /** settings.browser: the DevTools port and binary of KAgent's own window (empty = detect); `backend` (S27): `own` = that window, `attach` = the owner's running browser, with `attachProfile` = its user data folder (empty: the first found) and `attachTrust` `strict` | `normal` (browser.md). */
  browser?: { port?: number; binary?: string; backend?: "own" | "attach"; attachProfile?: string; attachTrust?: "strict" | "normal" };
  /** settings.extension (extension.md section 3): whether the browser extension may reach the daemon. */
  extension?: { enabled?: boolean };
  /** settings.agents (agent-integration.md section 6): the default of what an outside agent may read and propose. */
  agents?: { allow?: { read?: string[]; propose?: string[] } };
  /** settings.telegram (bots.md): the Telegram bot, off until the owner pairs a chat. */
  telegram?: { enabled?: boolean; notifyAlerts?: boolean; forwardApprovals?: boolean; approvalForwardSec?: number; allowPrivileged?: boolean; notifyRuns?: boolean; pinRunMessage?: boolean; voiceReplies?: "whenSpoken" | "always" | "never"; notifyUnanswered?: boolean; unansweredAfterMin?: number };
  /** settings.calendar (calendar.md): Google Calendar and the morning report. The client secret, the token and the Maps key are not here. */
  calendar?: {
    enabled?: boolean;
    clientId?: string;
    calendars?: string[];
    defaultCalendar?: string;
    defaultDurationMin?: number;
    home?: string;
    travelMarginMin?: number;
    report?: { enabled?: boolean; weekdays?: string; weekends?: string; spoken?: boolean; telegram?: boolean; tomorrow?: boolean; tasks?: boolean; leaveBy?: boolean };
  };
  desktop?: { editor?: string; projectRoots?: string[] };
  /** settings.footprint (footprint.md sections 7.1 and 8.2): a missing field is the default. */
  footprint?: {
    sweepHours?: number;
    screenshotDays?: number;
    imageDays?: number;
    taskOutDays?: number;
    logsMaxMb?: number;
    cacheMaxMb?: number;
    promptCacheMaxMb?: number;
    auditRotateMb?: number;
    keepAliveMinutes?: number;
    unloadIdle?: boolean;
    batterySaver?: boolean;
    windowKeepWarm?: boolean;
    windowCloseAfterSecs?: number;
    windowFlags?: boolean;
    /** Which program shows the window (shell.md section 10.14). */
    windowHost?: "browser" | "tauri";
  };
  /** settings.screenWatch (screen-watch.md): a missing field is the default. */
  screenWatch?: { enabled?: boolean; cloudConfirm?: boolean; telegram?: boolean; defaultMinutes?: number; everySec?: number };
  /** settings.tickets (tickets.md section 16.1): the Jira mirror, off until the owner switches it on, here. */
  tickets?: { jiraMirror?: { enabled?: boolean; project?: string; issueType?: string } };
  /** settings.tracker (time-tracker.md): off until the owner switches it on, here. */
  tracker?: {
    enabled?: boolean;
    keepDays?: number;
    sampleSec?: number;
    idleMin?: number;
    titleMax?: number;
    workDays?: number[];
    workStart?: string;
    workEnd?: string;
    workFolders?: string[];
    includeApps?: string[];
    excludeApps?: string[];
    excludeTitles?: string[];
    blockGapMin?: number;
    minBlockMin?: number;
    switch?: { ask?: boolean; afterMin?: number; everyMin?: number; notificationOnly?: boolean; spoken?: boolean };
    evidence?: { git?: boolean; shell?: boolean; ide?: boolean; browser?: boolean; agents?: boolean; huddles?: boolean; gh?: boolean; microphone?: boolean; maxItems?: number; timeoutSec?: number };
    jira?: { backend?: string; kind?: string; address?: string; email?: string; mcpServer?: string; allowLocal?: boolean; logging?: boolean; dayCapMin?: number };
    worklog?: { folder?: string; targetMin?: number; slotMin?: number; reviewAt?: string };
    breaks?: { stretch?: { on: boolean; min: number }; eyes?: { on: boolean; min: number }; lunch?: boolean; lunchFrom?: string; endOfDay?: boolean; spoken?: boolean };
  };
  /** settings.training (training.md section 7): the teacher a new run starts with, the night window, the validator's switches. */
  training?: { defaultTeacher?: string; windowFrom?: string; windowTo?: string; requireClippy?: boolean; cargo?: string };
  /** settings.home (home-assistant.md section 2): off until the owner switches it on; the token is never here. */
  home?: { enabled?: boolean; url?: string; maxEntities?: number; sensitive?: string[]; unattended?: string[]; maxActsPerTurn?: number };
  /** settings.markets (markets.md): off until the owner switches it on, here. The stock key is not here. */
  markets?: {
    enabled?: boolean;
    feeds?: { disabled?: string[]; custom?: { id: string; name: string; url: string; kind: string }[] };
    thresholds?: { crypto?: { pct: number; hours: number }; stock?: { pct: number; hours: number } };
    rules?: MarketRule[];
    channels?: { now?: { telegram: boolean; desktop: boolean }; soon?: { telegram: boolean; desktop: boolean }; digest?: { telegram: boolean; desktop: boolean } };
    spokenAlerts?: boolean;
    quietHours?: string;
    eveningAt?: string;
    maxNowPerHour?: number;
    localModel?: boolean;
    cloudHeadlines?: boolean;
    /** Holdings totals in one currency with the ECB reference rates; off until switched on. */
    fx?: { enabled?: boolean; currency?: string };
  };
  watchers?: { quietHours?: string; spoken?: boolean };
  /** The network guard (network-guard.md section 9); only the keys the page reads. */
  netguard?: { spoken?: "off" | "high" | "review"; spokenPer10Min?: number; [key: string]: unknown };
  /** Open the small widget when the daemon starts (default true). */
  startWidget?: boolean;
  [key: string]: unknown;
}

/** A row of the urgency table of markets.md section 7. */
export interface MarketRule {
  id: string;
  urgency: "now" | "soon" | "digest" | "drop";
  types?: string[];
  minSources?: number;
  touches?: boolean;
  price?: boolean;
  newOnly?: boolean;
  maxAgeMin?: number | null;
  note?: string;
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
  note?: string;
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
