// Local models (local-models.md section 4): what this machine can run, the recommended models
// per job with a fit verdict, and downloads through Ollama. KAgent installs nothing but models,
// and only when you press Download.
import { useCallback, useEffect, useRef, useState } from "react";
import { events } from "../../events";
import type { SectionProps } from "../registry";
import { Confirm, EmptyState, GroupCard, SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { localModelsApi, size, type LocalModelsView, type Pull, type Recommended } from "../local-models/api";
import FolderCard from "../local-models/FolderCard";
import Group from "../local-models/Group";
import { JOBS } from "../local-models/jobs";
import Library, { type LibraryActions } from "../local-models/Library";
import Llama, { type LlamaActions } from "../local-models/Llama";
import Downloads, { type DownloadActions } from "../local-models/Downloads";
import Find, { type FindActions, type FindState } from "../local-models/Find";
import { hubApi, picksApi, type Pick, type RepoView } from "../local-models/hub-api";
import ModelDialog from "../local-models/ModelDialog";
import Picks, { type PicksActions } from "../local-models/Picks";
import { downloadsApi, libraryApi, routerApi, type Download, type LibraryFile, type LibraryView } from "../local-models/library-api";
import Machine from "../local-models/Machine";
import MigrateOllama from "../local-models/MigrateOllama";
import Setup from "../local-models/Setup";
import type { Actions } from "../local-models/Row";
import OcrCard from "../ocr/OcrCard";
import "../local-models/local-models.css";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

export default function LocalModels({ title, description }: SectionProps) {
  const { save, report } = useSettingPatch();
  const [view, setView] = useState<LocalModelsView | null>(null);
  const [busy, setBusy] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [removing, setRemoving] = useState<Recommended | null>(null);
  const [removingLlama, setRemovingLlama] = useState<Recommended | null>(null);
  const [offload, setOffload] = useState(false);
  const [lib, setLib] = useState<LibraryView | null>(null);
  const [downloads, setDownloads] = useState<Download[]>([]);
  const [deleting, setDeleting] = useState<LibraryFile | null>(null);
  const dlIds = useRef<string[]>([]);
  const [find, setFind] = useState<FindState>({ q: "", sort: "downloads", hits: [], next: null, searched: false, error: null, loading: false });
  const [tokenSet, setTokenSet] = useState(false);
  const [picks, setPicks] = useState<Pick[]>([]);
  const [openRepo, setOpenRepo] = useState<{ id: string; view: RepoView | null; error: string | null } | null>(null);
  const known = useRef<string[]>([]);

  // Reads of the page overlap (an event's read, an action's read, Refresh): what a read returns is used only when no
  // read that started later was used first, and pulls seen in an event are kept over a read that started before it.
  // Otherwise a slow read that began before a Retry put the failed row back over the running one. The same holds for the
  // downloads: a read that began before a modelDownloadsChanged event does not put the older list back over the event's.
  const seq = useRef<{ started: number; used: number; event: number; eventPulls: Pull[]; dlEvent: number; eventDownloads: Download[] }>({
    started: 0,
    used: 0,
    event: 0,
    eventPulls: [],
    dlEvent: 0,
    eventDownloads: [],
  });
  const [reading, setReading] = useState(0);
  const read = useCallback(
    async (alive: () => boolean = () => true) => {
      const my = ++seq.current.started;
      setReading((n) => n + 1);
      try {
        const next = await localModelsApi.view(offload);
        const files = await libraryApi.view(offload).catch(() => null);
        const dl = await downloadsApi.list().catch(() => [] as Download[]);
        const mine = await picksApi.list(offload).catch(() => [] as Pick[]);
        if (!alive() || my < seq.current.used) return;
        seq.current.used = my;
        const pulls = my <= seq.current.event ? seq.current.eventPulls : next.pulls;
        known.current = pulls.map((p) => p.id);
        setPicks(mine);
        const shown = my <= seq.current.dlEvent ? seq.current.eventDownloads : dl;
        dlIds.current = shown.map((d) => d.id);
        setDownloads(shown);
        setView({ ...next, pulls });
        setLib(files);
        setLoadError(null);
      } catch (e) {
        if (alive() && my >= seq.current.used) setLoadError(reason(e));
      } finally {
        setReading((n) => n - 1);
      }
    },
    [offload],
  );

  // The machine when the page opens; the downloads as the daemon reports them, and the whole
  // answer again when a download is over (the installed models changed).
  useEffect(() => {
    let open = true;
    const load = () => read(() => open);
    void load();
    const off = events.on((ev) => {
      if (ev.type === "modelDownloadsChanged" && open) {
        // A download that left the list is a file in the library (or a cancelled one): read the library again.
        const ids = ev.downloads.map((d) => d.id);
        const ended = dlIds.current.some((id) => !ids.includes(id));
        dlIds.current = ids;
        seq.current.dlEvent = seq.current.started;
        seq.current.eventDownloads = ev.downloads;
        setDownloads(ev.downloads);
        if (ended) void load();
        return;
      }
      if (ev.type !== "localModelsChanged" || !open) return;
      seq.current.event = seq.current.started;
      seq.current.eventPulls = ev.pulls;
      // A server started, stopped or measured while no pull runs: the library and the machine again.
      if (ev.pulls.length === 0 && known.current.length === 0) void load();
      const ids = ev.pulls.map((p) => p.id);
      const ended = known.current.some((id) => !ids.includes(id));
      known.current = ids;
      setView((v) => (v ? { ...v, pulls: ev.pulls } : v));
      if (ended) void load();
    });
    return () => {
      open = false;
      off();
    };
  }, [read]);

  // While a model of the router loads, its status is read again every 2 s (local-models.md section 13.7): the router sends no event.
  const loading = lib?.files.some((f) => f.router?.status === "loading") ?? false;
  useEffect(() => {
    if (!loading) return;
    const t = window.setInterval(() => {
      void libraryApi.view(offload).then(
        (files) => setLib(files),
        () => undefined,
      );
    }, 2000);
    return () => {
      window.clearInterval(t);
    };
  }, [loading, offload]);

  /** One action of the page: a failure goes to the header. */
  const act = async (what: string, run: () => Promise<unknown>, done?: string) => {
    setBusy(true);
    try {
      await run();
      if (done) report(done);
    } catch (e) {
      report(`${what} failed: ${reason(e)}`, true);
    } finally {
      setBusy(false);
      await read();
    }
  };

  const actions: Actions = {
    busy,
    download: (id) => void act("Download", () => localModelsApi.pull(id)),
    cancel: (id) => void act("Cancel", () => localModelsApi.cancel(id)),
    remove: (m) => setRemoving(m),
    use: (setting, ref) => void act("Saving", async () => void (await save(setting, ref)), setting === "visionModel" ? "Vision model set" : setting === "chatModel" ? "Brain set" : "Fallback set"),
  };

  useEffect(() => {
    void hubApi.tokenSet().then(setTokenSet, () => setTokenSet(false));
  }, []);

  const runSearch = async (q: string, sort: "downloads" | "recent", cursor: string | null) => {
    setFind((f) => ({ ...f, q, sort, loading: true, error: null }));
    try {
      const r = await hubApi.search(q, sort, cursor);
      setFind((f) => ({ ...f, hits: cursor ? [...f.hits, ...r.items] : r.items, next: r.next, searched: true, loading: false }));
    } catch (e) {
      setFind((f) => ({ ...f, hits: cursor ? f.hits : [], next: null, searched: true, loading: false, error: reason(e) }));
    }
  };

  const open = async (id: string) => {
    setOpenRepo({ id, view: null, error: null });
    try {
      const view = await hubApi.repo(id, offload);
      setOpenRepo((o) => (o && o.id === id ? { id, view, error: null } : o));
    } catch (e) {
      setOpenRepo((o) => (o && o.id === id ? { id, view: null, error: reason(e) } : o));
    }
  };

  const findActions: FindActions = {
    search: (q, sort) => void runSearch(q, sort, null),
    more: () => void runSearch(find.q, find.sort, find.next),
    open: (id) => void open(id),
    addToList: (id) => void act("Add to my list", () => picksApi.add(id), "Added to your list"),
    inList: (id) => picks.some((p) => p.repo === id),
    tokenSet,
    busy,
    saveToken: (token) =>
      void act("Saving the token", async () => {
        await hubApi.saveToken(token);
        setTokenSet(true);
      }, "Token saved"),
    clearToken: () =>
      void act("Removing the token", async () => {
        await hubApi.clearToken();
        setTokenSet(false);
      }, "Token removed"),
  };

  const picksActions: PicksActions = {
    busy,
    open: (repo) => void open(repo),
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

  const refresh = (
    <button type="button" disabled={busy} aria-busy={reading > 0} onClick={() => void read()}>
      Refresh
    </button>
  );

  return (
    <SectionPage title={title} description={description} actions={refresh}>
      {loadError && !view && <EmptyState title="Could not read this machine" hint={loadError} actions={refresh} />}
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
          <FolderCard isDefault={lib?.dir.isDefault ?? null} tick={lib} onChanged={() => void read()} />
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
            close: () => setOpenRepo(null),
            inList: picks.some((p) => p.repo === openRepo.id),
            addToList: (repo, file) => void act("Add to my list", () => picksApi.add(repo, file ?? undefined), "Added to your list"),
            download: (repo, file) => {
              setOpenRepo(null);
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
