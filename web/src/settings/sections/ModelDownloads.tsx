// Settings -> Models -> Download models (ui-settings.md section 30): what is coming down, the recommended models of both
// runtimes, the search of the Hub and "My list". Nothing is downloaded without the owner's click.
import { useState } from "react";
import CardState from "../form/CardState";
import { localModelsApi, size, type Recommended as Model } from "../local-models/api";
import Downloading, { type DownloadActions } from "../local-models/Downloading";
import Downloads from "../local-models/Downloads";
import Find, { type FindActions } from "../local-models/Find";
import { hubApi, picksApi } from "../local-models/hub-api";
import { downloadsApi } from "../local-models/library-api";
import ModelDialog from "../local-models/ModelDialog";
import Picks, { type PicksActions } from "../local-models/Picks";
import Recommended from "../local-models/Recommended";
import type { RecActions } from "../local-models/RecRow";
import { useAct } from "../local-models/useAct";
import { useDownloads } from "../local-models/useDownloads";
import { useHub } from "../local-models/useHub";
import { useMachine } from "../local-models/useMachine";
import { useOllamaActions } from "../local-models/useOllamaActions";
import type { SectionProps } from "../registry";
import { Confirm, SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import "../local-models/local-models.css";

const all = (ids: string[], one: (id: string) => Promise<unknown>) => Promise.all(ids.map(one));

export default function ModelDownloads({ title, description }: SectionProps) {
  const { report } = useSettingPatch();
  const machine = useMachine();
  const dl = useDownloads();
  const hub = useHub();
  const [removing, setRemoving] = useState<Model | null>(null);
  const reload = () => {
    machine.load.reload();
    dl.load.reload();
    hub.picks.reload();
  };
  const { busy, act } = useAct(reload);
  const ollama = useOllamaActions(busy, act);
  const view = machine.view;
  const { find, openRepo } = hub;
  const picks = hub.picks.data ?? [];
  const start = (repo: string, file: string) => void act("Download", () => downloadsApi.start(repo, file), "Download started");

  const downloadActions: DownloadActions = {
    busy,
    pause: (ids) => void act("Pause", () => all(ids, downloadsApi.pause)),
    resume: (ids) => void act("Resume", () => all(ids, downloadsApi.resume)),
    cancel: (ids) => void act("Cancel", () => all(ids, downloadsApi.cancel)),
    cancelPull: (id) => void act("Cancel", () => localModelsApi.cancel(id)),
  };

  const recActions: RecActions = {
    busy,
    install: (repo, file) => void act("Install", () => downloadsApi.start(repo, file), "Download started"),
    removeLlama: setRemoving,
    ollama: ollama.actions,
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

  const refresh = (
    <button type="button" disabled={busy} aria-busy={machine.load.loading || dl.load.loading || hub.picks.loading} onClick={reload}>
      Refresh
    </button>
  );

  return (
    <SectionPage title={title} description={description} actions={refresh}>
      <CardState load={dl.load}>
        <Downloading view={view} downloads={dl.downloads} actions={downloadActions} />
      </CardState>
      <CardState load={machine.load}>{view && <Recommended view={view} downloads={dl.downloads} actions={recActions} />}</CardState>
      <Find st={find} actions={findActions} />
      <Downloads busy={busy} onStart={start} />
      <CardState load={hub.picks}>
        <Picks picks={picks} actions={picksActions} />
      </CardState>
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
              start(repo, file);
            },
          }}
        />
      )}
      {removing && (
        <Confirm
          title={`Remove ${removing.name}?`}
          body={`${removing.name} (${size(removing.installedMb ?? removing.sizeMb)}) is unloaded from llama.cpp and its ${(removing.paths ?? []).length > 1 ? `${(removing.paths ?? []).length} files are` : "file is"} deleted from this machine. You can install it again later.`}
          confirmLabel="Remove"
          danger
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const m = removing;
            setRemoving(null);
            void act("Remove", () => localModelsApi.removeCatalog(m.id, m.installedMb ?? 0), `${m.name} removed`);
          }}
        />
      )}
      {ollama.dialogs}
    </SectionPage>
  );
}
