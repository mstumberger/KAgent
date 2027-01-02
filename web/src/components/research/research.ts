// Deep research in the window (docs/specs/research.md sections 1 and 7): the jobs of the conversations that were opened, kept current by
// `researchUpdated`, and the sheet that starts one. Titles, claims and quotes come from pages: shown as text only.
import { useSyncExternalStore } from "react";
import { api } from "../../api";
import type { Charge } from "../../contextUsage";
import { notify } from "../toasts";

export type Depth = "quick" | "normal" | "thorough";
/** A depth as the owner reads it, on the sheet and on the card. */
export const DEPTH_NAMES: Record<Depth, string> = { quick: "Quick", normal: "Normal", thorough: "Thorough" };
export type ResearchState = "running" | "done" | "partial" | "failed" | "interrupted";
export type ResearchStep = "plan" | "search" | "read" | "write";

export interface ResearchJob {
  id: string;
  question: string;
  depth: Depth;
  state: ResearchState;
  step: ResearchStep;
  pages: number;
  maxPages: number;
  claims: number;
  cost: Charge;
  maxCost: string | null;
  currency: string;
  error: string | null;
  hasReport: boolean;
}

export interface Point {
  text: string;
  claims: number[];
  notInSource: string[];
}

export interface Report {
  question: string;
  answer: Point[];
  findings: { title: string; points: Point[] }[];
  disagree: Point[];
  claims: { source: number; text: string; quote: string }[];
  sources: { url: string; host: string; title: string; readAt: string; cut: boolean }[];
  open: string[];
}

export type FullJob = ResearchJob & { report: Report | null; markdown: string | null };

/** What a new research would work with. */
export interface Offer {
  depth: Depth;
  depths: { depth: Depth; pages: number; searches: number; minutes: number; maxCost: string }[];
  model: string | null;
  reader: string | null;
  refusal: string | null;
  priced: boolean;
  currency: string;
}

export interface ResearchEvent {
  sessionId: string;
  id: string;
  state: ResearchState;
  step: ResearchStep;
  pages: number;
  cost: Charge;
}

interface All {
  jobs: Record<string, ResearchJob[]>;
  offers: Record<string, Offer>;
  /** The conversation whose sheet is open, and the question it opens with. */
  sheet: { session: string; question: string } | null;
  /** Cards the owner closed, and the ones that ran while this page was open: an old failure has no card. */
  hidden: string[];
  seen: string[];
}

let all: All = { jobs: {}, offers: {}, sheet: null, hidden: [], seen: [] };
const subs = new Set<() => void>();

function set(next: Partial<All>) {
  all = { ...all, ...next };
  subs.forEach((f) => f());
}

export function useResearch(): All {
  return useSyncExternalStore(
    (f) => {
      subs.add(f);
      return () => {
        subs.delete(f);
      };
    },
    () => all,
  );
}

const path = (session: string, rest = "") => `/api/sessions/${session}/research${rest}`;
export const failed = (e: unknown) => notify(e instanceof Error ? e.message : String(e));

export async function loadResearch(session: string): Promise<void> {
  const r = await api.get<{ research: ResearchJob[]; new: Offer }>(path(session));
  const running = r.research.filter((j) => j.state === "running").map((j) => j.id);
  set({ jobs: { ...all.jobs, [session]: r.research }, offers: { ...all.offers, [session]: r.new }, seen: [...new Set([...all.seen, ...running])] });
}

/** Progress goes into the job at once; an unknown job and an end are read from the daemon. */
export function onResearch(ev: ResearchEvent) {
  const jobs = all.jobs[ev.sessionId];
  const known = jobs?.some((j) => j.id === ev.id);
  if (known) {
    const next = jobs.map((j) => (j.id === ev.id ? { ...j, state: ev.state, step: ev.step, pages: ev.pages, cost: ev.cost } : j));
    set({ jobs: { ...all.jobs, [ev.sessionId]: next }, seen: all.seen.includes(ev.id) ? all.seen : [...all.seen, ev.id] });
  }
  if ((jobs && !known) || ev.state !== "running") loadResearch(ev.sessionId).catch(() => undefined);
}

export const openSheet = (session: string, question: string) => set({ sheet: { session, question } });
export const closeSheet = () => set({ sheet: null });
export const hideCard = (id: string) => set({ hidden: [...all.hidden, id] });

export interface Start {
  question: string;
  depth: Depth;
  sites: string[];
  without: string[];
  maxCost?: string;
}

export async function startResearch(session: string, body: Start): Promise<void> {
  await api.post(path(session), body);
  await loadResearch(session);
}

export const stopResearch = (session: string, id: string) => api.post(path(session, `/${id}/stop`), {}).catch(failed);

export async function writeReport(session: string, id: string): Promise<void> {
  try {
    await api.post(path(session, `/${id}/write`), {});
    await loadResearch(session);
  } catch (e) {
    failed(e);
  }
}

export const readReport = (session: string, id: string) => api.get<FullJob>(path(session, `/${id}`));

/** Host names as typed: by commas, spaces or lines. */
export const hosts = (text: string) => text.split(/[\s,]+/).filter(Boolean);

/** The research a message of the conversation reports, or null: the daemon writes the line under its label. */
export function reportOf(content: string): { id: string; question: string } | null {
  const m = /^\[untrusted:[^\n]*\]\nThe report of the research (rs_[0-9a-f]{32}) \("(.*)"\):\n/.exec(content);
  return m ? { id: m[1], question: m[2] } : null;
}

/** What the card says about where it is. */
export function progressText(j: ResearchJob): string {
  if (j.state === "running") return { plan: "Planning", search: "Searching", read: "Reading", write: "Writing the report" }[j.step];
  return { done: "Done", partial: "Ended early", failed: j.error ?? "Failed", interrupted: "KAgent was stopped while it ran" }[j.state];
}
