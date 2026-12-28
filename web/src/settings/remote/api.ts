// The routes of remote access (api.md section 34). No answer holds the Gateway key. The answer that makes a pairing code holds its text;
// this page takes the drawn matrix and the end time of it and keeps nothing else.
import { api } from "../../api";

export type Mode = "off" | "lan" | "vpn" | "public";

/** `settings.remote` without `push`, which this page does not show yet. */
export interface RemoteSettings {
  mode: Mode;
  address: string;
  port: number;
  advertise: string;
  pairingAddress: string;
  pairingPort: number;
  publicAcknowledgement: string;
  certFile: string;
  keyFile: string;
}

/** An address of this machine that the modes in `modes` accept. */
export interface Candidate {
  address: string;
  interface: string;
  kind: "lan" | "vpn" | "other";
  preferred: boolean;
  modes: Mode[];
}

export interface PairedDevice {
  id: string;
  name: string;
  pairedAt: string;
  lastSeen: string | null;
  connected: boolean;
  failures: number;
}

export interface GatewayState {
  state: "off" | "starting" | "running" | "refused" | "lost";
  status: number | null;
  sentence: string | null;
  address: string | null;
  port: number | null;
  fingerprint: string | null;
}

/** The answer of a revoke of one device: what of its work was stopped. */
export interface Revoked {
  revoked: string;
  stoppedTurns: number;
  stoppedRuns: number;
}

/** `RemoteView`. */
export interface RemoteView {
  settings: RemoteSettings;
  key: { issued: boolean; issuedAt: string | null };
  gateway: GatewayState;
  devices: PairedDevice[];
  pairing: { expiresAt: string; wrong: number } | null;
  pairingStopped: boolean;
  limits: { devices: number };
  /** For the window only; a phone's view has none. */
  candidates?: Candidate[];
}

/** The QR code as the daemon drew it: `rows[y][x]` is `1` for a dark module. */
export interface QrMatrix {
  size: number;
  rows: string[];
}

export interface PairingCode {
  qr: QrMatrix;
  expiresAt: string;
}

export const remoteApi = {
  view: () => api.get<RemoteView>("/api/remote"),
  save: (patch: Partial<RemoteSettings>) => api.put<RemoteView>("/api/remote/settings", patch),
  issueKey: () => api.post<RemoteView>("/api/remote/key"),
  revokeKey: () => api.del<unknown>("/api/remote/key"),
  revokeDevice: (id: string) => api.del<Revoked>(`/api/remote/devices/${encodeURIComponent(id)}`),
  async pairingCode(): Promise<PairingCode> {
    const { qr, expiresAt } = await api.post<PairingCode>("/api/remote/pairing-code");
    return { qr, expiresAt };
  },
  stopPairing: () => api.del<void>("/api/remote/pairing-code"),
};

export const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function when(iso: string | null): string {
  if (!iso) return "never";
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleString();
}
