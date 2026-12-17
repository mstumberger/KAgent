// What the Network view reads (network-guard.md section 12, ui-settings.md section 23). Every string is already cleaned by the daemon and is
// shown as plain text; nothing here changes the router.
import { api } from "../../api";
import type { Alert } from "../../api";

export interface Overview {
  blocking: { enabled: boolean; caps: { entries: number; perMinute: number; perHour: number }; used: { entries: number; lastMinute: number; lastHour: number } };
  router: { ok: boolean };
  containmentReady: boolean | null;
  containment?: { block: boolean; quarantine: boolean } | null;
  pauseUntil: number | null;
  counts: { devices: number; names: number; openGuardAlerts: number; openHighGuardAlerts: number };
}

export interface Device {
  ip: string;
  mac: string;
  hostname: string;
  /** The owner's own name for the device (empty when none). */
  name?: string;
  quarantined?: boolean;
  firstSeen: number;
  lastSeen: number;
}

export interface Conn {
  src: string;
  sport: number;
  dst: string;
  dport: number;
  proto: string;
  origBytes: number;
  replBytes: number;
  state: string;
  name: string;
  process: { pid: number; name: string } | null;
}

export interface Conns {
  rows: Conn[];
  total: number;
  cut: boolean;
  max: number;
  unreadable: number;
  thisPc: boolean;
  processNote: string;
}

export interface Rate {
  name: string;
  type: string;
  running: boolean;
  rxBytes: number;
  txBytes: number;
  rxBps: number | null;
  txBps: number | null;
}

export interface Block {
  id: string;
  /** `active` and `ended` rows are KAgent's own (the registry); `unknown` is an entry of its lists that someone else made. */
  state?: "active" | "ended" | "unknown";
  kind?: "block" | "quarantine";
  endReason?: string;
  ended?: number;
  list: string;
  target: string;
  reason: string;
  by: string;
  created: number;
  expires: number;
  secondsLeft: number;
}

export interface Entry {
  value: string;
  note: string;
}

export interface Lists {
  trusted?: Entry[];
  neverBlock?: Entry[];
  neverQuarantine?: Entry[];
}

export interface Top {
  device: string;
  remote: string;
  port: number;
  proto: number;
  bytes: number;
}

/** Alerts of the network guard and the flow rules: the rule ids of `view::threats` in the daemon. */
const THREAT_RULES = ["guard-", "flow-", "router-", "lan-"];
const THREAT_DAYS = 7;

export const isThreat = (a: Alert, now = Date.now()) => THREAT_RULES.some((p) => a.rule.startsWith(p)) && now - Date.parse(a.ts) <= THREAT_DAYS * 86_400_000;
export const THREAT_WINDOW = `${THREAT_DAYS} days`;

/** The lines the owner pastes on the router, as `kagentd mikrotik-setup` prints them. */
export interface Setup {
  pc: string;
  lines: string[];
}

export const read = {
  setup: () => api.get<Setup>("/api/netguard/setup"),
  overview: () => api.get<Overview>("/api/netguard"),
  devices: () => api.get<Device[]>("/api/netguard/devices"),
  rates: () => api.get<Rate[]>("/api/netguard/rates"),
  blocks: () => api.get<Block[]>("/api/netguard/blocks"),
  lists: () => api.get<Lists>("/api/netguard/lists"),
  alerts: () => api.get<Alert[]>("/api/alerts?limit=200"),
  top: () => api.get<Top[]>("/api/net/top?minutes=60"),
  /** One bounded read of the router's connection table: only ever on the owner's request (or the ticked refresh). */
  connections: (device: string) => api.get<Conns>(`/api/netguard/connections${device ? `?device=${encodeURIComponent(device)}` : ""}`),
};

/** How often the cards read again while the view is shown. A page may set `window.__kagentNetPoll` (ms, at least 50): the suites do. */
export function pollMs(): number {
  const v = (window as unknown as { __kagentNetPoll?: number }).__kagentNetPoll;
  return typeof v === "number" && v >= 50 ? v : 15_000;
}
