// Flows (docs/specs/flow-canvas.md): tabs along the top, the Map first, then the canvas of each open workflow or
// graph flow. The active tab is the
// address (`/flows/<name>`, shell.md section 2); the open tabs are kept in this browser profile.
import { useCallback, useEffect, useMemo, useState } from "react";
import { countRender } from "../../perfCount";
import { quiet } from "../../router/quiet";
import { patch, setPlace, useStore } from "../../store";
import { Confirm } from "../../settings/ui";
import { workflowsApi } from "../../settings/workflows/api";
import "../../settings/controls.css";
import "../../settings/settings.css";
import "../../settings/workflows/workflows.css";
import Chooser from "./Chooser";
import { smallest } from "./draft";
import { dropDraft, useDirty } from "./drafts";
import { flowsApi } from "./flowApi";
import { smallestFlow } from "./flowEdit";
import FlowTab from "./FlowTab";
import MapTab from "./MapTab";
import Undrawn from "./Undrawn";
import TabBar from "./TabBar";
import { closeTab, idOfTab, loadTabs, MAP_ID, moveTab, saveTabs, tabOfId } from "./tabs";
import { useFlowsData } from "./useFlowsData";
import WorkflowTab from "./WorkflowTab";
import "./flows.css";

const stem = (file: string) => file.replace(/\.ya?ml$/, "");

export default function Flows() {
  const s = useStore();
  countRender("Flows");
  const data = useFlowsData();
  const [open, setOpen] = useState(() => loadTabs().open);
  const [note, setNote] = useState("");
  const [choosing, setChoosing] = useState(false);
  /** A workflow made here that the list does not name yet. */
  const [made, setMade] = useState("");
  const [closing, setClosing] = useState("");
  const dirtyNames = useDirty();
  const dirty = useMemo(() => new Set(dirtyNames.split(" ").filter(Boolean)), [dirtyNames]);
  const id = s.placeId;
  // At `/flows` (the menu) the tab that was left open; the address then says it.
  const active = tabOfId(id) ?? loadTabs().active;
  useEffect(() => {
    if (id === null) setPlace(idOfTab(loadTabs().active));
  }, [id]);

  if (made && (data.list?.workflows.some((w) => w.name === made) || data.flows?.flows.some((f) => f.name === made))) setMade("");
  // Only with both lists read is a name known to be gone.
  const known = useMemo(
    () => (data.list && data.flows ? new Set([...data.list.workflows.map((w) => w.name), ...data.flows.flows.map((f) => f.name), ...[...data.list.invalid, ...data.flows.invalid].map((i) => stem(i.file))]) : null),
    [data.list, data.flows],
  );
  const flowNames = useMemo(() => new Set([...(data.flows?.flows.map((f) => f.name) ?? []), ...(data.flows?.invalid.map((i) => stem(i.file)) ?? [])]), [data.flows]);
  if (active && known?.has(active) && !open.includes(active)) setOpen([...open, active]);

  // A workflow that is not there any more closes its tab. A list that could not be read closes nothing.
  useEffect(() => {
    if (!known) return;
    const gone = [...new Set([...open, ...(active ? [active] : [])])].filter((n) => !known.has(n) && n !== made);
    if (gone.length === 0) return;
    setNote(`The workflow or flow ${gone.join(", ")} no longer exists; its tab was closed.`);
    setOpen((o) => o.filter((n) => known.has(n)));
    gone.forEach(dropDraft);
    if (gone.includes(active)) quiet(() => setPlace(MAP_ID));
  }, [known, open, active, made]);
  useEffect(() => {
    if (!active || open.includes(active)) saveTabs({ open, active });
  }, [open, active]);

  const pick = useCallback((name: string) => setPlace(idOfTab(name)), []);
  const show = useCallback(
    (name: string) => {
      setChoosing(false);
      setOpen((o) => (o.includes(name) ? o : [...o, name]));
      pick(name);
    },
    [pick],
  );
  const close = (name: string) => {
    setClosing("");
    dropDraft(name);
    const r = closeTab(open, name);
    setOpen(r.open);
    if (name === active) pick(r.next);
  };

  const rows = data.list?.workflows;
  const row = active ? rows?.find((w) => w.name === active) : undefined;
  const broken = active ? data.list?.invalid.find((i) => stem(i.file) === active) : undefined;
  const flow = active && !row ? data.flows?.flows.find((f) => f.name === active) : undefined;
  const brokenFlow = active ? data.flows?.invalid.find((i) => stem(i.file) === active) : undefined;
  const edit = () => patch({ view: "settings", settingsSection: "workflows", placeId: active, placeSub: null });
  const create = async (name: string) => {
    await workflowsApi.create(smallest(name));
    showNew(name);
  };
  const createFlow = async (name: string) => {
    await flowsApi.create(smallestFlow(name));
    showNew(name);
  };
  /** A workflow or flow just made: the list that names it is not read yet, and its tab is kept until it is. */
  const showNew = (name: string) => {
    setMade(name);
    data.retry();
    show(name);
  };
  return (
    <div className="flows">
      <div className="fl-top">
        <TabBar open={open} active={active} running={data.running} flows={flowNames} dirty={dirty} onPick={pick} onClose={(n) => (dirty.has(n) ? setClosing(n) : close(n))} onMove={(a, b) => setOpen((o) => moveTab(o, a, b))} onAdd={() => setChoosing(true)} />
        {choosing && <Chooser rows={rows ?? []} flows={data.flows?.flows ?? []} onPick={show} onClose={() => setChoosing(false)} onNew={create} onNewFlow={createFlow} />}
      </div>
      {note && (
        <div className="fl-line" role="status">
          {note} <button type="button" onClick={() => setNote("")}>Dismiss</button>
        </div>
      )}
      {data.flowsError && <div className="fl-line" role="alert">The flows could not be read: {data.flowsError}</div>}
      <div className="fl-panel" id="fl-panel" role="tabpanel" aria-label={active || "Map"}>
        {data.error ? (
          <div className="fl-state" role="alert">
            <h3>The workflows could not be read</h3>
            <p>{data.error}</p>
            <button type="button" className="primary" onClick={data.retry}>Try again</button>
          </div>
        ) : !data.list ? (
          <div className="fl-state" role="status">Loading the workflows.</div>
        ) : !active ? (
          <div className="fl-page">
            {data.triggersError && <div className="fl-line" role="alert">The triggers could not be read: {data.triggersError}</div>}
            {!data.list.workflows.some((w) => !w.shipped) && <div className="fl-line">You have no workflows of your own yet. Duplicate a shipped one, or press + for a new one.</div>}
            {data.triggersRead ? (
              <MapTab list={data.list} triggers={data.triggers} hashes={data.hashes} mode={data.mode} onChanged={data.retry} onOpen={show} />
            ) : (
              <div className="fl-state" role="status">Loading the Map.</div>
            )}
          </div>
        ) : broken ? (
          <Undrawn reason={broken.reason} />
        ) : row ? (
          <WorkflowTab key={row.name} row={row} workers={data.list.workers} onChanged={data.retry} onShow={showNew} onEdit={edit} />
        ) : brokenFlow ? (
          <Undrawn reason={brokenFlow.reason} what="flow" />
        ) : flow ? (
          <FlowTab key={flow.name} name={flow.name} listed={JSON.stringify(flow)} workflows={data.list.workflows.map((w) => w.name)} workers={data.list.workers} onChanged={data.retry} />
        ) : null}
      </div>
      {closing && <Confirm title={`Close ${closing}?`} body="The changes you did not save are lost." confirmLabel="Close" danger onCancel={() => setClosing("")} onConfirm={() => close(closing)} />}
    </div>
  );
}
