// The routes of the security checks (api.md section 36, security-checks.md section 11). Every string of a target or a finding
// is data from a checked thing: the page draws it as text only.
import { api } from "../../api";

export type Kind = "repo" | "site" | "server";
export interface RunCheck {
  check: string;
  outcome: string;
  why?: string;
  note?: string;
}
export interface Run {
  id: string;
  at: number;
  endedAt?: number;
  state: string;
  checks: RunCheck[];
}
export interface Target {
  id: string;
  kind: Kind;
  value: string;
  label: string;
  proof: { state: "unproven" | "proven" | "lapsed"; at?: number; how?: string; problem?: string };
  token?: string;
  lastRun?: Run;
  /** A server: the attack signs switch and what the last pass said. */
  signs?: { on: boolean; behindProxy: boolean; last?: SignsPass };
  /** A repository: its deep audit. */
  audit?: Audit;
  /** A watched server: its decoy paths with the lines to put there. The owner's secret. */
  decoys?: { paths: string[]; robots: string[]; nginx: string[] };
}
/** The deep audit of a repository: counts and the daemon's own sentences. */
export interface Audit {
  /** The owner's switch: this repository's code may go to a cloud model. */
  cloudCode: boolean;
  /** The model that would read it; absent: `problem` says why there is none. */
  model?: { name: string; local: boolean };
  problem?: string;
  /** While the switch is off: the model that would read it with the switch on. */
  modelIfCloud?: { name: string; local: boolean };
  requestsMax: number;
  minutesMax: number;
  going?: { run: string; since: number; requests: number; area: number; areas: number };
  last?: Run;
}
/** Fixed sentences and counts of the daemon: never a line of a log. */
export interface SignsPass {
  at: number;
  state: string;
  notes: string[];
  judged: number;
  unparsed: number;
  dropped: number;
}
export interface WatchedServer {
  target: string;
  behindProxy: boolean;
}
export interface Check {
  id: string;
  kinds: Kind[];
  title: string;
}
export interface Pending {
  enabled: boolean;
  cloudReports: boolean;
  thisPc: boolean;
  watchedServers: number;
}
export interface Overview {
  /** Of the section as it stands: a change and a confirm name the one they were made from. */
  revision: string;
  enabled: boolean;
  cloudReports: boolean;
  changedOutside: boolean;
  /** Only while changed outside: what a confirm puts in force. */
  pending?: Pending;
  targets: Target[];
  checks: Check[];
  notChecked: string[];
  trusted: string[];
  thisPc: ThisPc;
}
/** The signs on this computer: the switch, the owner's list and the counts of the last look. */
export interface ThisPc {
  on: boolean;
  trustedPrograms: string[];
  /** The look that is going on has not finished in time. */
  stuck?: boolean;
  last?: { at: number; processes: number; beyond: number; unread: number; found: number; certsSkipped: number };
}
export interface EvidenceRow {
  sha256: string;
  role: string;
  size: number;
}
export interface Finding {
  id: string;
  target: string;
  severity: string;
  title: string;
  where: string;
  /** Of a deep audit: what a model wrote. */
  claim?: string;
  caveat: string;
  fix: string;
  state: "open" | "accepted" | "fixed";
  acceptedReason?: string;
  acceptedUntil?: number;
  evidence: EvidenceRow[];
  /** The key of the ticket made from it. */
  ticket?: string;
  /** Newest first, at most 50; `retestsTotal` counts the ones that went too. */
  retests: Retest[];
  retestsTotal: number;
}
export interface Retest {
  id: string;
  at: number;
  result: "gone" | "still_there" | "not_checked";
  reason: string;
}
export interface GuidePoint {
  id: string;
  point: string;
  why: string;
  coveredBy: string;
  /** The title of the check that covers it; absent: by hand. */
  check?: string;
  howToCheckByHand: string;
  results: { target: string; said: string }[];
}

const id = encodeURIComponent;

export const secApi = {
  overview: () => api.get<Overview>("/api/seccheck"),
  findings: () => api.get<{ findings: Finding[] }>("/api/seccheck/findings"),
  selftest: () => api.post<{ lines: string[] }>("/api/seccheck/selftest", {}),
  confirm: (revision: string) => api.post("/api/seccheck/settings/confirm", { revision }),
  add: (body: { kind: Kind; value: string; label: string }) => api.post<Target>("/api/seccheck/targets", body),
  remove: (target: string) => api.del(`/api/seccheck/targets/${id(target)}`),
  verify: (target: string) => api.post<Target>(`/api/seccheck/targets/${id(target)}/verify`),
  run: (target: string, check: string) => api.post<{ runId: string }>(`/api/seccheck/targets/${id(target)}/run`, { check }),
  makeDecoys: (target: string) => api.post<Target>(`/api/seccheck/targets/${id(target)}/decoys`),
  removeDecoys: (target: string) => api.del(`/api/seccheck/targets/${id(target)}/decoys`),
  audit: (target: string) => api.post<{ runId: string }>(`/api/seccheck/targets/${id(target)}/audit`),
  cloudCode: (target: string, on: boolean) => api.post<Target>(`/api/seccheck/targets/${id(target)}/cloud-code`, { on }),
  stop: (run: string) => api.post(`/api/seccheck/runs/${id(run)}/stop`),
  setState: (finding: string, body: { state: "accepted"; reason: string; until: string } | { state: "open" }) =>
    api.post<Finding>(`/api/seccheck/findings/${id(finding)}/state`, body),
  retest: (finding: string) => api.post<{ runId: string }>(`/api/seccheck/findings/${id(finding)}/retest`),
  ticket: (finding: string, project: string) => api.post<{ ticket: string; created: boolean }>(`/api/seccheck/findings/${id(finding)}/ticket`, { project }),
  guide: () => api.get<{ points: GuidePoint[] }>("/api/seccheck/guide"),
  evidence: (finding: string, sha: string) => api.get<{ text: string }>(`/api/seccheck/findings/${id(finding)}/evidence/${id(sha)}`),
};

/** Whether every value in it is `false`: nothing but switches that go off. */
const switchesOff = (patch: object): boolean =>
  !Array.isArray(patch) && Object.values(patch).every((v: unknown) => v === false || (typeof v === "object" && v !== null && switchesOff(v)));

/** The change with the revision it was made from (security-checks.md section 4, R5): switching off goes without one, so it never waits for a second look. */
export const madeFrom = (revision: string | undefined, patch: object) => (switchesOff(patch) ? patch : { revision, ...patch });

export const why = (e: unknown) => (e instanceof Error ? e.message : String(e));
