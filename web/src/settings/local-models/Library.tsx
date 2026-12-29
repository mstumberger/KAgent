// The library card of the Local models page (local-models.md section 9): the folder models are kept in
// with its free space, the files in it and the ones added from disk, each with what its header says.
import { useState } from "react";
import type { MenuItem } from "../../components/Menu";
import { setSection } from "../../store";
import { Badge, EmptyState, GroupCard, Row, type BadgeTone } from "../ui";
import { size, type LlamaServer, type PlaceClass } from "./api";
import type { LibraryFile, LibraryView, RouterModelStatus } from "./library-api";
import MoreMenu from "./MoreMenu";
import { OLLAMA_STORE } from "./ollama-store";

/** The status of a file's model in the llama.cpp router (local-models.md section 13.7). */
const ROUTER: Record<RouterModelStatus, { label: string; tone: BadgeTone }> = {
  loaded: { label: "Loaded", tone: "ok" },
  sleeping: { label: "Sleeping", tone: "neutral" },
  loading: { label: "Loading", tone: "accent" },
  unloaded: { label: "Not loaded", tone: "neutral" },
  failed: { label: "Failed to load", tone: "bad" },
};

const PLACE: Record<PlaceClass, { label: string; tone: BadgeTone }> = {
  oneCard: { label: "Fits one card", tone: "ok" },
  allCards: { label: "Fits all cards", tone: "ok" },
  offload: { label: "With offload", tone: "warn" },
  cpu: { label: "Processor only", tone: "warn" },
  tooBig: { label: "Too big", tone: "neutral" },
};

export interface LibraryActions {
  busy: boolean;
  add: (path: string) => void;
  forget: (path: string) => void;
  unregister: (path: string) => void;
  /** Load the file's model in the llama.cpp router (it starts when needed). */
  load: (model: string) => void;
  unload: (model: string) => void;
  measure: (path: string) => void;
  /** Ask, then delete the file (the confirmation names its size). */
  remove: (f: LibraryFile) => void;
}

function Speed({ f }: { f: LibraryFile }) {
  if (!f.measured) return <span className="hint">speed: not measured yet</span>;
  return (
    <span className="hint">
      {f.measured.tokensPerSecond.toFixed(1)} tokens/s{f.measured.memoryMb ? `, ${size(f.measured.memoryMb)} in memory` : ""} (measured {f.measured.at.slice(0, 10)})
    </span>
  );
}

function FileRow({ f, actions, llama }: { f: LibraryFile; actions: LibraryActions; llama: LlamaServer | null | undefined }) {
  const h = f.header;
  const place = PLACE[f.placement.class];
  const reg = f.ollama?.registered ?? false;
  const rm = f.router ?? null;
  const st = rm ? (ROUTER[rm.status] ?? { label: rm.status, tone: "neutral" as BadgeTone }) : null;
  const up = rm?.status === "loaded" || rm?.status === "sleeping" || rm?.status === "loading";
  const canLoad = !!llama?.installed && !!rm && !f.headerError;
  const missing = llama?.available ? "KAgent has no llama-server of its own to load it with" : "llama-server is not installed";
  const loadWhy = llama === undefined ? "Reading this machine..." : !llama?.installed ? `${missing}: see Models -> llama.cpp` : !rm ? "Not in the router's presets: it does not fit this machine, or its header could not be read" : "Load it in the llama.cpp router now (the first request would load it too)";
  const rare: MenuItem[] = [
    reg
      ? { id: "unregister", label: "Unregister", title: "Remove it from Ollama; the file stays", disabled: actions.busy }
      : { id: "register", label: "Register with Ollama", title: OLLAMA_STORE, disabled: true },
  ];
  if (f.source === "disk") rare.push({ id: "forget", label: "Forget", title: "Take it off this list; the file stays where it is", disabled: actions.busy });
  if (f.source === "downloaded") rare.push({ id: "delete", label: "Delete", icon: "trash", danger: true, separated: true, title: `Delete ${f.name} from this machine`, disabled: actions.busy });
  const pick = (id: string) => (id === "unregister" ? actions.unregister(f.path) : id === "forget" ? actions.forget(f.path) : actions.remove(f));
  return (
    <div className="lm-row lm-file" data-file={f.name} data-source={f.source} data-place={f.placement.class}>
      <div className="lm-main">
        <div className="lm-title">
          <span className="lm-name">{h?.name ?? f.name}</span>
          {f.source === "disk" && <Badge tone="neutral">From disk</Badge>}
          {f.sparse && <Badge tone="accent">Sparse (mixture of experts)</Badge>}
        </div>
        <div className="lm-meta">
          <code>{f.name}</code>
          <span>{size(f.sizeMb)}</span>
          {h?.quantisation && <span>{h.quantisation}</span>}
          {f.sizeLabel && <span>{f.sizeLabel}</span>}
          {h && <span>{h.architecture}</span>}
          {h?.contextLength != null && <span>context {h.contextLength.toLocaleString("en-US")}</span>}
        </div>
        <p className="hint lm-note">
          <code>{f.path}</code>
        </p>
        {f.headerError && (
          <p className="lm-error" role="alert">
            {f.headerError}
          </p>
        )}
        {f.placement.note && <p className="hint lm-place">{f.placement.note}</p>}
        <p className="lm-runtime">
          {reg && <Badge tone="ok">Registered with Ollama as {f.ollama?.name}</Badge>}{" "}
          {rm && st && (
            <span data-router-status={rm.status}>
              <Badge tone={st.tone}>llama.cpp: {st.label}</Badge>
            </span>
          )}{" "}
          <Speed f={f} />
        </p>
        {f.needsLlama && llama !== undefined && !llama?.installed && (
          <p className="hint" data-needs="llama-server">
            This needs llama-server (a split across cards, or part in RAM): {llama?.available ? "KAgent has none of its own (set it up under Models -> llama.cpp)" : "it is not installed"}. Ollama can still try it.
          </p>
        )}
        {rm?.failed && (
          <p className="lm-error" role="alert">
            The llama.cpp router could not load {rm.id}
            {rm.exitCode != null ? ` (its process ended with code ${rm.exitCode})` : ""}. Load tries again.
          </p>
        )}
      </div>
      <div className="lm-side">
        <Badge tone={place.tone}>
          <span>{place.label}</span>
        </Badge>
        <div className="lm-actions">
          {rm && up ? (
            <button type="button" disabled={actions.busy || rm.status === "loading"} title="Free its memory now; the next request loads it again" onClick={() => actions.unload(rm.id)}>
              Unload
            </button>
          ) : (
            <button type="button" disabled={actions.busy || !canLoad} title={loadWhy} onClick={() => rm && actions.load(rm.id)}>
              Load
            </button>
          )}
          {(reg || canLoad) && (
            <button type="button" disabled={actions.busy} title="Run one short answer and record tokens per second and memory" onClick={() => actions.measure(f.path)}>
              Measure speed
            </button>
          )}
          <MoreMenu name={f.name} items={rare} onPick={pick} />
        </div>
      </div>
    </div>
  );
}

/** `elsewhere`: the models Ollama has, or null while that is not known. */
export default function Library({ lib, actions, llama, elsewhere }: { lib: LibraryView; actions: LibraryActions; llama: LlamaServer | null | undefined; elsewhere: number | null }) {
  const [path, setPath] = useState("");
  return (
    <GroupCard title="Library" description="Model files KAgent downloaded, and files you pointed it at. Nothing here is downloaded or run without your click.">
      <Row label="Add from disk" hint="The full path of a .gguf file, or of a folder with some. The file is not copied or moved." stacked>
        <div className="lm-dir">
          <input type="text" aria-label="Path to add" placeholder="/path/to/model.gguf" value={path} onChange={(e) => setPath(e.target.value)} />
          <button
            type="button"
            disabled={actions.busy || path.trim() === ""}
            onClick={() => {
              actions.add(path.trim());
              setPath("");
            }}
          >
            Add
          </button>
        </div>
      </Row>
      {(lib.notInLayout?.length ?? 0) > 0 && (
        <div className="hint lm-notin" data-not-in-layout>
          <p>These files of KAgent are not in the folder&apos;s layout (<code>kagent/</code>), so they are not loaded until you move them (Move from the old folder, below):</p>
          <ul>
            {lib.notInLayout?.map((p) => (
              <li key={p}>
                <code className="lm-longpath">{p}</code>
              </li>
            ))}
          </ul>
        </div>
      )}
      {lib.files.length === 0 && elsewhere === 0 ? (
        <EmptyState
          title="No models yet"
          hint={`${lib.dir.path} has none and nothing was added from disk.`}
          actions={
            <button type="button" className="primary" onClick={() => setSection("model-downloads")}>
              Download models
            </button>
          }
        />
      ) : lib.files.length === 0 ? (
        <p className="hint lm-none">No model files yet: {lib.dir.path} has none and nothing was added from disk.</p>
      ) : (
        <div className="lm-list" role="list" aria-label="Library files">
          {lib.files.map((f) => (
            <FileRow key={f.path} f={f} actions={actions} llama={llama} />
          ))}
        </div>
      )}
    </GroupCard>
  );
}
