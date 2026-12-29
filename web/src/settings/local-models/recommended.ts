// The one list of recommended models (ui-settings.md section 30): which rows it has, what "fits" says of each, and the order.
import type { BadgeTone } from "../ui";
import { cardsOf, size, type Job, type LocalModelsView, type Recommended } from "./api";
import { JOBS } from "./jobs";
import type { Download } from "./library-api";

export type Runtime = "all" | "llama" | "ollama";
export interface Filters {
  job: Job | "all";
  runtime: Runtime;
  fitsOnly: boolean;
}

export const runtimeOf = (m: Recommended): "llama" | "ollama" => (m.engine === "llama" ? "llama" : "ollama");

const FIT: Record<Recommended["fit"], { label: string; tone: BadgeTone; title: string }> = {
  fits: { label: "Fits", tone: "ok", title: "Fits in this card's memory with room to spare" },
  tight: { label: "Tight", tone: "warn", title: "Fits when nothing else uses the card" },
  tooBig: { label: "Too big", tone: "neutral", title: "More than this machine has" },
  slow: { label: "Slow", tone: "warn", title: "No graphics card: it runs on the processor" },
};

const PLACED: Record<string, { label: string; tone: BadgeTone }> = {
  allCards: { label: "Fits all cards", tone: "ok" },
  offload: { label: "With offload", tone: "warn" },
  cpu: { label: "Processor only", tone: "warn" },
};

/** Why a model too big for this machine is not offered, in words. */
function tooBig(m: Recommended, view: LocalModelsView): string {
  if (m.engine === "llama") {
    const cards = cardsOf(view);
    const have = cards.length === 0 ? "no graphics card" : cards.length === 1 ? `one card of ${size(cards[0].vramTotalMb)}` : `${cards.length} cards, ${size(cards.reduce((s, c) => s + c.vramTotalMb, 0))} together`;
    return `This machine has ${have}; it needs ${m.needs ?? size(m.vramMb)}`;
  }
  return view.gpu ? `Needs about ${size(m.vramMb)} of graphics memory; this card has ${size(view.gpu.vramTotalMb)}` : `Needs about ${size(m.vramMb)}; this machine has ${size(view.ramTotalMb)} of RAM`;
}

export interface FitWord {
  label: string;
  tone: BadgeTone;
  /** The reason, for the tooltip. */
  why: string;
  /** No download is offered and "Only what fits" hides it. */
  blocked: boolean;
}

export function fitOf(m: Recommended, view: LocalModelsView): FitWord {
  const place = m.placement?.class;
  const split = place === "allCards" || place === "offload";
  const llama = m.engine === "llama";
  const blocked = llama ? place === "tooBig" : m.fit === "tooBig" && !split;
  const chip = llama ? (place === "tooBig" ? FIT.tooBig : ((place && PLACED[place]) ?? FIT[m.fit])) : FIT[m.fit];
  const title = "title" in chip ? (chip.title as string) : null;
  const why = [
    blocked ? tooBig(m, view) : title,
    llama ? (m.needs ? `needs ${m.needs}` : null) : `needs about ${size(m.vramMb)}`,
    m.fit !== "fits" ? m.fitNote : null,
    place !== "tooBig" ? m.placement?.note : null,
    !llama && !view.ollama.reachable ? "Start Ollama first" : null,
  ];
  return { label: chip.label, tone: chip.tone, why: why.filter(Boolean).join(". "), blocked };
}

/** The downloads of a llama.cpp entry: its repository, one of its files. */
export function rowsOf(m: Recommended, downloads: Download[]): Download[] {
  const files = m.files ?? [];
  return m.engine === "llama" ? downloads.filter((d) => d.repo === m.repo && files.includes(d.file)) : [];
}

/** All jobs: what is installed or can be installed here first. Then by job, the recommended one of a job first; Ollama's entries only while it answers. */
export function listed(view: LocalModelsView, f: Filters): Recommended[] {
  const here = (m: Recommended) => f.job !== "all" || m.installed || (m.engine === "llama" && !fitOf(m, view).blocked);
  const rank = (m: Recommended) => {
    const job = f.job === "all" ? (JOBS.find((j) => m.jobs.includes(j.job))?.job ?? "stt") : f.job;
    return JOBS.findIndex((j) => j.job === job) * 2 + (m.recommendedFor.includes(job) ? 0 : 1);
  };
  return view.recommended
    .filter((m) => m.engine === "llama" || view.ollama.reachable)
    .filter((m) => f.job === "all" || m.jobs.includes(f.job))
    .filter((m) => f.runtime === "all" || runtimeOf(m) === f.runtime)
    .filter((m) => !f.fitsOnly || !fitOf(m, view).blocked)
    .sort((a, b) => Number(here(b)) - Number(here(a)) || rank(a) - rank(b));
}
