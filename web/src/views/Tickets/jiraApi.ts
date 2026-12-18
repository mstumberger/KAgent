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

/** One side of the difference: each line, and whether the other side has it. */
export function marked(lines: string[], other: string[]): { text: string; same: boolean }[] {
  const there = new Set(other);
  return lines.map((text) => ({ text, same: there.has(text) }));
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
