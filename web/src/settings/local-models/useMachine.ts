// GET /api/local-models: the machine, Ollama, llama.cpp, the recommended list and Ollama's running pulls. An event's pulls are
// kept over a read that started before it, so a slow read never puts an older row back.
import { useRef } from "react";
import { useLoad } from "../useLoad";
import { localModelsApi, type LocalModelsView, type Pull } from "./api";
import { useDownloadsEnded, useEvent, useOffload, useShown } from "./live";

export function useMachine() {
  const offload = useOffload();
  const seq = useRef<{ reads: number; event: number; pulls: Pull[]; known: string[] }>({ reads: 0, event: 0, pulls: [], known: [] });
  const load = useLoad<LocalModelsView>(async () => {
    const my = ++seq.current.reads;
    const next = await localModelsApi.view(offload);
    const pulls = my <= seq.current.event ? seq.current.pulls : next.pulls;
    seq.current.known = pulls.map((p) => p.id);
    return { ...next, pulls };
  }, [offload]);
  const [view, patch] = useShown(load.data);
  useEvent((ev) => {
    if (ev.type !== "localModelsChanged") return;
    const s = seq.current;
    s.event = s.reads;
    s.pulls = ev.pulls;
    const ids = ev.pulls.map((p) => p.id);
    const ended = s.known.some((id) => !ids.includes(id));
    // A server started, stopped or measured while no pull runs: the machine again.
    const idle = ev.pulls.length === 0 && s.known.length === 0;
    s.known = ids;
    patch((v) => ({ ...v, pulls: ev.pulls }));
    if (ended || idle) load.reload();
  });
  useDownloadsEnded(load.reload);
  return { view, load };
}

export type Machine = ReturnType<typeof useMachine>;
