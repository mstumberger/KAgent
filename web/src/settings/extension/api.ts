// The routes of the browser extension's pairing (extension.md section 5, api.md section 16). The window never sees a capture key or a
// hash: it sees the keys' names, ids and times, and the one code it asked for.
import { api } from "../../api";

/** A paired extension (a capture key): what the list shows. */
export interface PairedKey {
  id: string;
  name: string;
  extensionId: string;
  /** RFC 3339. */
  createdAt: string;
  lastUsedAt: string | null;
}

/** `GET /api/extension`. */
export interface ExtensionStatus {
  enabled: boolean;
  keys: PairedKey[];
  /** A code is waiting (the code itself is shown once, when it is made). */
  pairing: { expiresAt: string } | null;
  /** The id the packaged extension has (a fixed key in its manifest). */
  extensionId: string;
}

/** `POST /api/extension/pairing-code`: six digits, two minutes, one use. */
export interface PairingCode {
  code: string;
  expiresAt: string;
  ttlSec: number;
}

export const extensionApi = {
  status: () => api.get<ExtensionStatus>("/api/extension"),
  pairingCode: () => api.post<PairingCode>("/api/extension/pairing-code", {}),
  revoke: (id: string) => api.del<void>(`/api/extension/keys/${encodeURIComponent(id)}`),
};
