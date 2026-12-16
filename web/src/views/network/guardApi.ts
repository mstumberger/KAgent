// What the Lockdown and DNS cards read (network-guard.md sections 22.4 and 23.5). Every name is cleaned by the daemon and shown as plain text.
import { api } from "../../api";

export interface LockStatus {
  active: boolean;
  /** The router's own remaining time at the read; null when the router does not answer. */
  secondsLeft: number | null;
  until: number | null;
  blockId: string | null;
  madeByKAgent: boolean | null;
  /** The owner's `kagent:lockdown` rule: found, missing, or not read. */
  rule: boolean | null;
  routerOk: boolean;
  blockingEnabled: boolean;
  minutes: { min: number; max: number; default: number };
  /** The IPv6 half: its entry, and the owner's rule in /ipv6/firewall/filter. Without both, IPv6 traffic is not cut. */
  ipv6?: { active: boolean; secondsLeft: number | null; madeByKAgent: boolean | null; rule?: boolean | null };
}

export interface DnsSession {
  enabled: boolean;
  running: boolean;
  device: string;
  until: number | null;
  secondsLeft: number | null;
  received: number;
  dropped: number;
  foreign: number;
  sessionMinutes: number;
  lastError: string;
  /** A stop or the writing back of the owner's settings did not reach the router: Stop tries again. */
  stuck?: boolean;
}

export interface DnsRow {
  ts: number;
  name: string;
  type: string;
  qtype: number;
}

export interface DnsRows {
  device: string;
  rows: DnsRow[];
  total: number;
  session: DnsSession;
}

export const guard = {
  lockdown: () => api.get<LockStatus>("/api/netguard/lockdown"),
  endLockdown: () => api.del<{ removed: number; text: string }>("/api/netguard/lockdown"),
  dnsSession: () => api.get<DnsSession>("/api/netguard/dns/session"),
  dns: (device: string, minutes = 1440) => api.get<DnsRows>(`/api/netguard/dns?device=${encodeURIComponent(device)}&minutes=${minutes}`),
  stopDns: () => api.del<{ ok: boolean; text: string }>("/api/netguard/dns/session"),
};

/** "7:05" for seconds left. */
export function clockLeft(s: number): string {
  const t = Math.max(0, Math.floor(s));
  return `${Math.floor(t / 60)}:${String(t % 60).padStart(2, "0")}`;
}
