// Local models (local-models.md section 4): what this machine can run, the recommended models
// per job with a fit verdict, and downloads through Ollama. KAgent installs nothing but models,
// and only when you press Download.
import { useState } from "react";
import CardState from "../form/CardState";
import type { SectionProps } from "../registry";
import { Confirm, GroupCard, SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { localModelsApi, size, type Recommended } from "../local-models/api";
import FolderCard from "../local-models/FolderCard";
import Group from "../local-models/Group";
import { JOBS } from "../local-models/jobs";
import Library, { type LibraryActions } from "../local-models/Library";
import Llama, { type LlamaActions } from "../local-models/Llama";
import Downloads, { type DownloadActions } from "../local-models/Downloads";
import Find, { type FindActions } from "../local-models/Find";
import { hubApi, picksApi } from "../local-models/hub-api";
import ModelDialog from "../local-models/ModelDialog";
import Picks, { type PicksActions } from "../local-models/Picks";
import { downloadsApi, libraryApi, routerApi, type LibraryFile } from "../local-models/library-api";
import Machine from "../local-models/Machine";
import MigrateOllama from "../local-models/MigrateOllama";
import Setup from "../local-models/Setup";
import { setOffload, useOffload } from "../local-models/live";
import { useAct } from "../local-models/useAct";
import { useDownloads } from "../local-models/useDownloads";
import { useHub } from "../local-models/useHub";
import { useLibrary } from "../local-models/useLibrary";
import { useMachine } from "../local-models/useMachine";
import type { Actions } from "../local-models/Row";
import OcrCard from "../ocr/OcrCard";
import "../local-models/local-models.css";

export default function LocalModels({ title, description }: SectionProps) {
  const { save, report } = useSettingPatch();
  const offload = useOffload();
  const machine = useMachine();
  const library = useLibrary();
  const dl = useDownloads();
  const hub = useHub();
  const [removing, setRemoving] = useState<Recommended | null>(null);
  const [removingLlama, setRemovingLlama] = useState<Recommended | null>(null);
  const [deleting, setDeleting] = useState<LibraryFile | null>(null);
  const reload = () => {
    machine.load.reload();
    library.load.reload();
    dl.load.reload();
    hub.picks.reload();
  };
  const { busy, act } = useAct(reload);
  const view = machine.view;
  const lib = library.lib;
  const downloads = dl.downloads;
  const picks = hub.picks.data ?? [];
  const { find, openRepo } = hub;

  const actions: Actions = {
    busy,
    download: (id) => void act("Download", () => localModelsApi.pull(id)),
    cancel: (id) => void act("Cancel", () => localModelsApi.cancel(id)),
    remove: (m) => setRemoving(m),
    use: (setting, ref) => void act("Saving", async () => void (await save(setting, ref)), setting === "visionModel" ? "Vision model set" : setting === "chatModel" ? "Brain set" : "Fallback set"),
  };

  const findActions: FindActions = {
    search: (q, sort) => void hub.search(q, sort, null),
    more: () => void hub.search(find.q, find.sort, find.next),
    open: (id) => void hub.open(id),
    addToList: (id) => void act("Add to my list", () => picksApi.add(id), "Added to your list"),
    inList: (id) => picks.some((p) => p.repo === id),
    tokenSet: hub.tokenSet,
    busy,
    saveToken: (token) =>
      void act("Saving the token", async () => {
        await hubApi.saveToken(token);
        hub.setTokenSet(true);
      }, "Token saved"),
    clearToken: () =>
      void act("Removing the token", async () => {
        await hubApi.clearToken();
        hub.setTokenSet(false);
      }, "Token removed"),
  };

  const picksActions: PicksActions = {
    busy,
    open: (repo) => void hub.open(repo),
    note: (repo, note) => void act("Saving the note", () => picksApi.note(repo, note)),
    remove: (repo) => void act("Remove", () => picksApi.remove(repo), "Taken off your list"),
    seed: () =>
      void act("Add the suggestions", async () => {
        const r = await picksApi.seed();
        report(`${r.added} models added to your list`);
      }),
  };

  const libraryActions: LibraryActions = {
    busy,
    add: (path) => void act("Add from disk", () => libraryApi.add(path), "Added from disk"),
    forget: (path) => void act("Forget", () => libraryApi.forget(path), "Taken off the list"),
    remove: (f) => setDeleting(f),
    register: (path) => void act("Register with Ollama", async () => void (await libraryApi.register(path)), "Registered with Ollama"),
    unregister: (path) => void act("Unregister", () => libraryApi.unregister(path), "Removed from Ollama"),
    load: (model) => void act("Load", () => routerApi.load(model), `${model} is loading`),
    unload: (model) => void act("Unload", () => routerApi.unload(model), `${model} unloaded`),
    measure: (path) => void act("Measure speed", () => libraryApi.measure(path), "Speed measured"),
  };

  const downloadActions: DownloadActions = {
    busy,
    start: (repo, file) => void act("Download", () => downloadsApi.start(repo, file), "Download started"),
    pause: (id) => void act("Pause", () => downloadsApi.pause(id)),
    resume: (id) => void act("Resume", () => downloadsApi.resume(id)),
    cancel: (id) => void act("Cancel", () => downloadsApi.cancel(id)),
  };

  const llamaActions: LlamaActions = {
    busy,
    install: (repo, file) => void act("Install", () => downloadsApi.start(repo, file), "Download started"),
    cancel: (ids) => void act("Cancel", () => Promise.all(ids.map((id) => downloadsApi.cancel(id)))),
    resume: (ids) => void act("Resume", () => Promise.all(ids.map((id) => downloadsApi.resume(id)))),
    remove: (m) => setRemovingLlama(m),
  };

  const reading = machine.load.loading || library.load.loading;
  const refresh = (
    <button type="button" disabled={busy} aria-busy={reading} onClick={reload}>
      Refresh
    </button>
  );

  return (
    <SectionPage title={title} description={description} actions={refresh}>
      <CardState load={machine.load}>{null}</CardState>
      {view && !view.ollama.reachable && (
        <GroupCard title="Ollama is not running" description="Models registered with Ollama run in it; the files below run in llama.cpp without it. KAgent does not install either.">
          <div className="lm-help">
            <p>
              Nothing answered at <code>{view.ollama.baseUrl}</code>. Start Ollama, then press Refresh:
            </p>
            <pre>systemctl start ollama{"\n"}# or, in a terminal:{"\n"}ollama serve</pre>
            <p className="hint">Not installed yet? Get it from ollama.com and follow its steps for your system. KAgent only downloads models, and only when you press Download.</p>
          </div>
        </GroupCard>
      )}
      {view && (
        <>
          <Machine view={view} offload={offload} onOffload={setOffload} busy={busy} onUseOwn={(p) => void act("Use this server", () => localModelsApi.useOwnServer(p), "Added: its models are in Settings, Models")} />
          <Picks picks={picks} actions={picksActions} />
          <Find st={find} actions={findActions} />
          <Downloads downloads={downloads} actions={downloadActions} />
          <FolderCard isDefault={lib?.dir.isDefault ?? null} tick={lib} onChanged={reload} />
          {lib && <Library lib={lib} actions={libraryActions} llama={view.runtimes?.llamaServer ?? null} />}
          <Setup downloads={downloads} />
          <Llama view={view} downloads={downloads} llama={view.runtimes?.llamaServer ?? null} actions={llamaActions} />
          <MigrateOllama />
        </>
      )}
      {view?.ollama.reachable && (
        <>
          {JOBS.map((j) => (
            <Group key={j.job} {...j} view={view} actions={actions} />
          ))}
          <GroupCard title="Other installed models" description="Managed in Settings -> Models.">
            {view.installed.filter((i) => !i.listed).length === 0 ? (
              <p className="hint lm-none">No other models are installed in Ollama.</p>
            ) : (
              <ul className="lm-others">
                {view.installed
                  .filter((i) => !i.listed)
                  .map((i) => (
                    <li key={i.id}>
                      <code>{i.id}</code>
                      <span className="hint">{i.sizeMb >= 1024 ? `${(i.sizeMb / 1024).toFixed(1)} GB` : `${i.sizeMb} MB`}</span>
                    </li>
                  ))}
              </ul>
            )}
          </GroupCard>
        </>
      )}
      <OcrCard />
      {openRepo && (
        <ModelDialog
          repo={openRepo.view}
          error={openRepo.error}
          actions={{
            busy,
            close: hub.close,
            inList: picks.some((p) => p.repo === openRepo.id),
            addToList: (repo, file) => void act("Add to my list", () => picksApi.add(repo, file ?? undefined), "Added to your list"),
            download: (repo, file) => {
              hub.close();
              void act("Download", () => downloadsApi.start(repo, file), "Download started");
            },
          }}
        />
      )}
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
      {removingLlama && (
        <Confirm
          title={`Remove ${removingLlama.name}?`}
          body={`${removingLlama.name} (${size(removingLlama.installedMb ?? removingLlama.sizeMb)}) is unloaded from llama.cpp and its ${(removingLlama.paths ?? []).length > 1 ? `${(removingLlama.paths ?? []).length} files are` : "file is"} deleted from this machine. You can install it again later.`}
          confirmLabel="Remove"
          danger
          onCancel={() => setRemovingLlama(null)}
          onConfirm={() => {
            const m = removingLlama;
            setRemovingLlama(null);
            void act("Remove", () => localModelsApi.removeCatalog(m.id, m.installedMb ?? 0), `${m.name} removed`);
          }}
        />
      )}
      {removing && (
        <Confirm
          title={`Remove ${removing.name}?`}
          body={`${removing.name} is deleted from this machine (${removing.id}). You can download it again later.`}
          confirmLabel="Remove"
          danger
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const id = removing.id;
            setRemoving(null);
            void act("Remove", () => localModelsApi.remove(id), `${removing.name} removed`);
          }}
        />
      )}
    </SectionPage>
  );
}
