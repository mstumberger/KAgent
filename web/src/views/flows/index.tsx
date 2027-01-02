// Flows (docs/specs/flow-canvas.md): tabs along the top, the Map first, then a picture of each open workflow. Read-only. The active
// tab is the address (`/flows/<name>`, shell.md section 2); the open tabs are kept in this browser profile.
import { useCallback, useEffect, useMemo, useState } from "react";
import { countRender } from "../../perfCount";
import { quiet } from "../../router/quiet";
import { patch, setPlace, useStore } from "../../store";
import Chooser from "./Chooser";
import { definitionToFlow } from "./definitionToFlow";
import { mapToFlow, schedulesOf } from "./mapToFlow";
import Picture, { Undrawn } from "./Picture";
import SidePanel from "./SidePanel";
import TabBar from "./TabBar";
import { closeTab, idOfTab, loadTabs, MAP_ID, moveTab, saveTabs, tabOfId } from "./tabs";
import { useFlowsData } from "./useFlowsData";
import "./flows.css";

const stem = (file: string) => file.replace(/\.ya?ml$/, "");

export default function Flows() {
  const s = useStore();
  countRender("Flows");
  const data = useFlowsData();
  const [open, setOpen] = useState(() => loadTabs().open);
  const [note, setNote] = useState("");
  const [choosing, setChoosing] = useState(false);
  const [chosen, setChosen] = useState<{ tab: string; id: string | null }>({ tab: "", id: null });
  const id = s.placeId;
  // At `/flows` (the menu) the tab that was left open; the address then says it.
  const active = tabOfId(id) ?? loadTabs().active;
  useEffect(() => {
    if (id === null) setPlace(idOfTab(loadTabs().active));
  }, [id]);

  const known = useMemo(() => (data.list ? new Set([...data.list.workflows.map((w) => w.name), ...data.list.invalid.map((i) => stem(i.file))]) : null), [data.list]);
  if (active && known?.has(active) && !open.includes(active)) setOpen([...open, active]);

  // A workflow that is not there any more closes its tab. A list that could not be read closes nothing.
  useEffect(() => {
    if (!known) return;
    const gone = [...new Set([...open, ...(active ? [active] : [])])].filter((n) => !known.has(n));
    if (gone.length === 0) return;
    setNote(`The workflow ${gone.join(", ")} no longer exists; its tab was closed.`);
    setOpen((o) => o.filter((n) => known.has(n)));
    if (gone.includes(active)) quiet(() => setPlace(MAP_ID));
  }, [known, open, active]);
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
    const r = closeTab(open, name);
    setOpen(r.open);
    if (name === active) pick(r.next);
  };

  const rows = data.list?.workflows;
  const row = active ? rows?.find((w) => w.name === active) : undefined;
  const broken = active ? data.list?.invalid.find((i) => stem(i.file) === active) : undefined;
  const map = useMemo(() => (rows && !active ? mapToFlow(rows, schedulesOf(rows), data.triggers) : null), [rows, active, data.triggers]);
  const picture = useMemo(() => (row ? definitionToFlow(row) : null), [row]);
  const openNode = useCallback(
    (node: string) => {
      const name = map?.workflows[node];
      if (name) show(name);
    },
    [map, show],
  );
  const onChosen = useCallback((node: string | null) => setChosen({ tab: active, id: node }), [active]);
  const ref = picture && "refs" in picture && chosen.tab === active && chosen.id ? picture.refs[chosen.id] : undefined;
  const edit = () => patch({ view: "settings", settingsSection: "workflows", placeId: active, placeSub: null });

  return (
    <div className="flows">
      <div className="fl-top">
        <TabBar open={open} active={active} running={data.running} onPick={pick} onClose={close} onMove={(a, b) => setOpen((o) => moveTab(o, a, b))} onAdd={() => setChoosing(true)} />
        {choosing && <Chooser rows={rows ?? []} onPick={show} onClose={() => setChoosing(false)} />}
      </div>
      {note && (
        <div className="fl-line" role="status">
          {note} <button type="button" onClick={() => setNote("")}>Dismiss</button>
        </div>
      )}
      <div className="fl-panel" id="fl-panel" role="tabpanel" aria-label={active || "Map"}>
        {data.error ? (
          <div className="fl-state" role="alert">
            <h3>The workflows could not be read</h3>
            <p>{data.error}</p>
            <button type="button" className="primary" onClick={data.retry}>Try again</button>
          </div>
        ) : !data.list ? (
          <div className="fl-state" role="status">Loading the workflows.</div>
        ) : map ? (
          <div className="fl-page">
            {data.triggersError && <div className="fl-line" role="alert">The triggers could not be read: {data.triggersError}</div>}
            {!data.list.workflows.some((w) => !w.shipped) && <div className="fl-line">You have no workflows of your own yet. Duplicate a shipped one in Settings.</div>}
            <Picture flow={map.flow} onOpen={openNode} />
          </div>
        ) : broken ? (
          <Undrawn reason={broken.reason} />
        ) : row && picture ? (
          "error" in picture ? (
            <Undrawn reason={picture.error} />
          ) : (
            <div className="fl-split">
              <Picture flow={picture.flow} onChosen={onChosen} />
              <SidePanel row={row} chosen={ref} onEdit={edit} />
            </div>
          )
        ) : null}
      </div>
    </div>
  );
}
