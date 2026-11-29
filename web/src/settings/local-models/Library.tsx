// The library card of the Local models page (local-models.md section 9): the folder models are kept in
// with its free space, the files in it and the ones added from disk, each with what its header says.
import { useState } from "react";
import { Badge, GroupCard, Row, type BadgeTone } from "../ui";
import { size, type LlamaServer, type PlaceClass } from "./api";
import type { LibraryFile, LibraryView } from "./library-api";

const PLACE: Record<PlaceClass, { label: string; tone: BadgeTone }> = {
  oneCard: { label: "Fits one card", tone: "ok" },
  allCards: { label: "Fits all cards", tone: "ok" },
  offload: { label: "With offload", tone: "warn" },
  cpu: { label: "Processor only", tone: "warn" },
  tooBig: { label: "Too big", tone: "neutral" },
};

export interface LibraryActions {
  busy: boolean;
  saveDir: (dir: string) => void;
  add: (path: string) => void;
  forget: (path: string) => void;
  register: (path: string) => void;
  unregister: (path: string) => void;
  serve: (path: string) => void;
  stop: () => void;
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

function FileRow({ f, actions, llama, ollamaUp }: { f: LibraryFile; actions: LibraryActions; llama: LlamaServer | null; ollamaUp: boolean }) {
  const h = f.header;
  const place = PLACE[f.placement.class];
  const reg = f.ollama?.registered ?? false;
  const serving = f.serving ?? null;
  const canServe = !!llama?.installed && f.placement.class !== "tooBig" && !f.headerError;
  const serveWhy = !llama?.installed ? "llama-server is not installed: see Local models, This machine" : f.placement.class === "tooBig" ? "It does not fit this machine" : f.headerError ? "The file's header could not be read" : "Start a llama-server for this file, on this machine only";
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
          {serving && <Badge tone={serving.state === "failed" ? "bad" : serving.state === "running" ? "ok" : "accent"}>llama-server {serving.state}{serving.state === "running" ? ` on port ${serving.port}` : ""}</Badge>}{" "}
          <Speed f={f} />
        </p>
        {f.needsLlama && !llama?.installed && (
          <p className="hint" data-needs="llama-server">
            This needs llama-server (a split across cards, or part in RAM): it is not installed. Ollama can still try it.
          </p>
        )}
        {serving?.error && (
          <p className="lm-error" role="alert">
            {serving.error}
          </p>
        )}
        {serving?.skipped?.map((s) => (
          <p key={s} className="hint">
            {s}
          </p>
        ))}
      </div>
      <div className="lm-side">
        <Badge tone={place.tone}>
          <span>{place.label}</span>
        </Badge>
        <div className="lm-actions">
          {!reg ? (
            <button type="button" disabled={actions.busy || !ollamaUp || !!f.headerError} title={!ollamaUp ? "Start Ollama first" : "Make it a model of Ollama, through a Modelfile that points at this file"} onClick={() => actions.register(f.path)}>
              Register with Ollama
            </button>
          ) : (
            <button type="button" disabled={actions.busy} title="Remove it from Ollama; the file stays" onClick={() => actions.unregister(f.path)}>
              Unregister
            </button>
          )}
          {serving && serving.state !== "failed" ? (
            <button type="button" disabled={actions.busy} onClick={actions.stop}>
              Stop server
            </button>
          ) : (
            <button type="button" disabled={actions.busy || !canServe} title={serveWhy} onClick={() => actions.serve(f.path)}>
              Start with llama-server
            </button>
          )}
          {(reg || serving?.state === "running") && (
            <button type="button" disabled={actions.busy} title="Run one short answer and record tokens per second and memory" onClick={() => actions.measure(f.path)}>
              Measure speed
            </button>
          )}
          {f.source === "disk" && (
            <button type="button" disabled={actions.busy} title="Take it off this list; the file stays where it is" onClick={() => actions.forget(f.path)}>
              Forget
            </button>
          )}
          {f.source === "downloaded" && (
            <button type="button" className="danger" disabled={actions.busy} title={`Delete ${f.name} from this machine`} onClick={() => actions.remove(f)}>
              Delete
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

export default function Library({ lib, actions, llama, ollamaUp }: { lib: LibraryView; actions: LibraryActions; llama: LlamaServer | null; ollamaUp: boolean }) {
  const [dir, setDir] = useState<string | null>(null);
  const [path, setPath] = useState("");
  const shown = dir ?? lib.dir.setting;
  return (
    <GroupCard title="Library" description="Model files KAgent downloaded, and files you pointed it at. Nothing here is downloaded or run without your click.">
      <Row label="Folder for models" hint={`${lib.dir.exists ? "" : "Created at the first download. "}${lib.dir.freeMb != null ? `${size(lib.dir.freeMb)} free on its disk.` : "Free space unknown."} Layout: author/repository/file.`} stacked>
        <div className="lm-dir">
          <input type="text" aria-label="Folder for models" placeholder={`~/models (now ${lib.dir.path})`} value={shown} onChange={(e) => setDir(e.target.value)} />
          <button type="button" disabled={actions.busy || dir === null || dir === lib.dir.setting} onClick={() => actions.saveDir((dir ?? "").trim())}>
            Save folder
          </button>
        </div>
      </Row>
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
      {lib.files.length === 0 ? (
        <p className="hint lm-none">No model files yet: {lib.dir.path} has none and nothing was added from disk.</p>
      ) : (
        <div className="lm-list" role="list" aria-label="Library files">
          {lib.files.map((f) => (
            <FileRow key={f.path} f={f} actions={actions} llama={llama} ollamaUp={ollamaUp} />
          ))}
        </div>
      )}
    </GroupCard>
  );
}
