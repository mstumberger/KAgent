// The settings types of the API (api.md section 2), moved from api.ts.
import type { MediaPrice, VoiceBrain } from "./modelTypes";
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
  /** decision.md section 5: the model that answers pick-one and yes-or-no questions for KAgent itself. */
  decisionModel?: string;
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
