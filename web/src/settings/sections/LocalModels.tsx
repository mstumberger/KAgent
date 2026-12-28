// Settings -> Models -> Local models (local-models.md section 4, ui-settings.md section 30): what is on this machine: the
// graphics cards and memory, the model files, and the models folder. Each card reads and draws on its own.
import { useState } from "react";
import CardState from "../form/CardState";
import { size } from "../local-models/api";
import FolderCard from "../local-models/FolderCard";
import Library, { type LibraryActions } from "../local-models/Library";
import { libraryApi, routerApi, type LibraryFile } from "../local-models/library-api";
import { setOffload, useOffload } from "../local-models/live";
import Machine from "../local-models/Machine";
import { useAct } from "../local-models/useAct";
import { useLibrary } from "../local-models/useLibrary";
import { useMachine } from "../local-models/useMachine";
import type { SectionProps } from "../registry";
import { Confirm, SectionPage } from "../ui";
import "../local-models/local-models.css";

export default function LocalModels({ title, description }: SectionProps) {
  const offload = useOffload();
  const machine = useMachine();
  const library = useLibrary();
  const [deleting, setDeleting] = useState<LibraryFile | null>(null);
  const reload = () => {
    machine.load.reload();
    library.load.reload();
  };
  const { busy, act } = useAct(reload);
  const view = machine.view;
  const lib = library.lib;

  const actions: LibraryActions = {
    busy,
    add: (path) => void act("Add from disk", () => libraryApi.add(path), "Added from disk"),
    forget: (path) => void act("Forget", () => libraryApi.forget(path), "Taken off the list"),
    remove: (f) => setDeleting(f),
    unregister: (path) => void act("Unregister", () => libraryApi.unregister(path), "Removed from Ollama"),
    load: (model) => void act("Load", () => routerApi.load(model), `${model} is loading`),
    unload: (model) => void act("Unload", () => routerApi.unload(model), `${model} unloaded`),
    measure: (path) => void act("Measure speed", () => libraryApi.measure(path), "Speed measured"),
  };

  const refresh = (
    <button type="button" disabled={busy} aria-busy={machine.load.loading || library.load.loading} onClick={reload}>
      Refresh
    </button>
  );

  return (
    <SectionPage title={title} description={description} actions={refresh}>
      <CardState load={machine.load}>{view && <Machine view={view} offload={offload} onOffload={setOffload} />}</CardState>
      <CardState load={library.load}>
        {lib && <Library lib={lib} actions={actions} llama={view ? (view.runtimes?.llamaServer ?? null) : undefined} elsewhere={view ? view.installed.length : null} />}
      </CardState>
      <FolderCard isDefault={lib?.dir.isDefault ?? null} tick={lib} onChanged={reload} />
      {deleting && (
        <Confirm
          title={`Delete ${deleting.name}?`}
          body={`${deleting.name} (${size(deleting.sizeMb)}) is deleted from ${deleting.path}. You can download it again later.`}
          confirmLabel="Delete"
          danger
          onCancel={() => setDeleting(null)}
          onConfirm={() => {
            const f = deleting;
            setDeleting(null);
            void act("Delete", () => libraryApi.remove(f.path, f.sizeMb), `${f.name} deleted`);
          }}
        />
      )}
    </SectionPage>
  );
}
