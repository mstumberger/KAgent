// The Jira mirror of a ticket (tickets.md section 16.3): the owner's routes. Every text that comes from Jira is untrusted: shown as text only.
import { api } from "../../api";
import type { JiraRecord, Ticket } from "./api";

/** What will be sent, made by the daemon: the page shows it and sends back only its digest. */
export interface MirrorPreview {
  summary: string;
  description: string;
  digest: string;
  removed: boolean;
  /** How many hidden characters (zero-width, bidi controls) were taken out. */
  hidden: number;
}

export interface MirrorView {
  enabled: boolean;
  project: string;
  issueType: string;
  site: string;
  backend: string | null;
  canWrite: boolean;
  why?: string;
  preview: MirrorPreview;
  jira: JiraRecord | null;
}

/** Jira's issue now (untrusted text, cut by the daemon). */
export interface RemoteIssue {
  key: string;
  summary: string;
  status: string;
  description: string;
  digest: string;
  /** Whether the issue carries the ticket's label and is of the configured project (an update is refused otherwise). */
  ours?: boolean;
}

const base = (key: string) => `/api/tickets/${encodeURIComponent(key)}/jira`;

export const mirrorApi = {
  view: (key: string) => api.get<MirrorView>(base(key)),
  remote: (key: string) => api.get<RemoteIssue>(`${base(key)}/remote`),
  create: (key: string, digest: string, site: string) => api.post<Ticket>(`${base(key)}/create`, { digest, site }),
  update: (key: string, digest: string, site: string, remoteDigest: string) => api.post<Ticket>(`${base(key)}/update`, { digest, site, remoteDigest }),
};

/** One side of the difference: each line, and whether it is in the longest run of lines both sides share in the same order (a line that
 *  only moved is a change). The texts are cut by the daemon (4000 characters), so the table stays small. */
export function marked(lines: string[], other: string[]): { text: string; same: boolean }[] {
  const n = lines.length;
  const m = other.length;
  // lcs[i][j]: the longest common run of lines[i..] and other[j..].
  const lcs: number[][] = Array.from({ length: n + 1 }, () => new Array<number>(m + 1).fill(0));
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      lcs[i][j] = lines[i] === other[j] ? lcs[i + 1][j + 1] + 1 : Math.max(lcs[i + 1][j], lcs[i][j + 1]);
    }
  }
  const same = new Array<boolean>(n).fill(false);
  for (let i = 0, j = 0; i < n && j < m; ) {
    if (lines[i] === other[j]) {
      same[i] = true;
      i++;
      j++;
    } else if (lcs[i + 1][j] >= lcs[i][j + 1]) {
      i++;
    } else {
      j++;
    }
  }
  return lines.map((text, i) => ({ text, same: same[i] }));
}

/** A link only for an address KAgent built (http or https); anything else is not a link. */
export function safeUrl(url: string | undefined): string | null {
  if (!url) return null;
  try {
    const u = new URL(url);
    return u.protocol === "https:" || u.protocol === "http:" ? u.toString() : null;
  } catch {
    return null;
  }
}
