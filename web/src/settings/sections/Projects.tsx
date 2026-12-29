// Settings -> Projects (ui-settings.md section 24): the projects the owner added, the folders found under the roots, the roots,
// and for the picked project its name, coder profile, note, provider rule link, sessions and tickets. The memory section is deferred.
import { useCallback, useEffect, useState } from "react";
import type { AddedProject, ProjectView } from "../../api";
import { refreshProjects } from "../../components/sidebar/store";
import { getStore, patch, useStore } from "../../store";
import { errorMessage } from "../../views/runs/api";
import type { SectionProps } from "../registry";
import { Badge, GroupCard, ListDetail, SectionPage } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";
import { codersApi } from "../coders/api";
import { projectsApi, type ProjectsView } from "../projects/api";
import Detail, { type RuleLine } from "../projects/Detail";
import Sessions from "../projects/Sessions";
import "../projects/projects.css";

export default function Projects({ title, description }: SectionProps) {
  const st = useStore();
  const { save } = useSettingPatch();
  const settings = st.state?.settings;
  const [view, setView] = useState<ProjectsView | null>(null);
  const [counts, setCounts] = useState<Record<string, number> | null>(null);
  const [profiles, setProfiles] = useState<string[]>([]);
  // A link from the Tickets board names a folder: it is picked once.
  const [picked, setPicked] = useState<string | null>(() => getStore().projectFolder);
  useEffect(() => {
    patch({ projectFolder: null });
  }, []);
  const [error, setError] = useState("");
  const [addError, setAddError] = useState("");
  const [folder, setFolder] = useState("");
  const [roots, setRoots, rootsDirty] = useDraft((settings?.desktop?.projectRoots ?? []).join("\n"));
  const lines = roots.split("\n").map((x) => x.trim()).filter(Boolean);

  const load = useCallback(async () => {
    try {
      setView(await projectsApi.list());
      setError("");
    } catch (e) {
      setError(errorMessage(e));
    }
    void projectsApi.ticketCounts().then(setCounts, () => setCounts(null));
    // The side menu lists the same registry: keep it in step.
    void refreshProjects();
  }, []);
  // A changed switch changes what the daemon says of each project: the list is read again.
  const switches = JSON.stringify((settings?.desk as { auto?: unknown } | undefined)?.auto ?? {});
  useEffect(() => {
    void load();
  }, [load, switches]);
  useEffect(() => {
    void codersApi.list().then((c) => setProfiles(c.profiles.map((p) => p.name)), () => setProfiles([]));
  }, []);

  const added: AddedProject[] = view?.added ?? [];
  const entry = added.find((p) => p.path === picked) ?? (picked === null ? added[0] : undefined);
  const openCount = (path: string) => st.sessions.filter((s) => s.project === path && !s.archived && s.origin !== "subagent" && s.origin !== "coder").length;
  const rules = (settings?.projectRules as { rules?: Record<string, RuleLine> } | undefined)?.rules ?? {};

  const add = async (path: string, from: "available" | "folder") => {
    if (from === "folder") setAddError("");
    else setError("");
    try {
      const made = await projectsApi.add(path);
      setPicked(made.path);
      if (from === "folder") setFolder("");
      await load();
    } catch (e) {
      (from === "folder" ? setAddError : setError)(errorMessage(e));
    }
  };

  const detail = entry ? (
    <>
      <Detail key={entry.path} entry={entry} profiles={profiles} rule={rules[entry.path]} tickets={counts ? (counts[entry.path] ?? 0) : null} onChanged={(path) => { setPicked(path); void load(); }} onRemoved={() => { setPicked(null); void load(); }} />
      <Sessions folder={entry.path} sessions={st.sessions} />
    </>
  ) : (
    <p className="hint" data-testid="pj-pick">{view && picked ? `${picked} is not in the list: add it below first.` : "Pick a project"}</p>
  );

  return (
    <SectionPage title={title} description={description} wide>
      <ListDetail<AddedProject>
        label="Added projects"
        empty="No project added yet. Add one from the folders found below."
        items={added}
        keyOf={(p) => p.path}
        selectedKey={entry?.path ?? null}
        onSelect={(p) => setPicked(p.path)}
        renderRow={(p) => (
          <span className="pj-row" data-project={p.name}>
            <span className="pj-name">
              {p.name} {p.hidden && <Badge tone="neutral">hidden</Badge>}
            </span>
            <span className="hint pj-path" title={p.path}>{p.path}</span>
            <span className="hint">{openCount(p.path)} sessions, {counts ? (counts[p.path] ?? 0) : "-"} tickets</span>
          </span>
        )}
        detail={detail}
        actions={
          <div className="pj-left">
            <h3 className="pj-h">Available</h3>
            <ul className="pj-available" aria-label="Available folders">
              {(view?.available ?? []).map((p: ProjectView) => (
                <li key={p.path} data-path={p.path}>
                  <span className="pj-name">{p.name}</span>
                  <span className="hint pj-path" title={p.path}>{p.path}</span>
                  <button type="button" aria-label={`Add ${p.name}`} onClick={() => void add(p.path, "available")}>Add</button>
                </li>
              ))}
              {view && view.available.length === 0 && <li className="hint">Nothing else found under the project folders.</li>}
            </ul>
            <GroupCard title="Add a folder" description="A folder outside the project folders. KAgent's own folders are refused.">
              <input aria-label="Folder to add" placeholder="/home/you/code/app or ~/code/app" value={folder} onChange={(e) => setFolder(e.target.value)} />
              <div className="row">
                <button type="button" className="primary" disabled={!folder.trim()} onClick={() => void add(folder.trim(), "folder")}>Add folder</button>
              </div>
              {addError && <p className="ui-inline-bad" role="alert" data-testid="pj-add-error">{addError}</p>}
            </GroupCard>
            <GroupCard title="Project folders" description="Their subfolders are the projects found. One per line; empty means the built-in folders.">
              <textarea aria-label="Project folders" rows={4} value={roots} onChange={(e) => setRoots(e.target.value)} />
              <div className="row">
                <button type="button" className="primary" disabled={!rootsDirty} onClick={() => void save("desktop", { projectRoots: lines }).then((ok) => ok && load())}>Save folders</button>
              </div>
            </GroupCard>
            {error && <p className="ui-inline-bad" role="alert" data-testid="pj-list-error">{error}</p>}
          </div>
        }
      />
    </SectionPage>
  );
}
