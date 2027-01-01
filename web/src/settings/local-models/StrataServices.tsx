// Strata's saved services on its page (local-models.md section 13H.2): start, stop, restart, free the memory, and add a model file that
// is already on this computer.
import { useEffect, useRef, useState, type FormEvent } from "react";
import CardState from "../form/CardState";
import Select from "../Select";
import { Badge, Confirm, Field, GroupCard, type BadgeTone } from "../ui";
import { useLoad } from "../useLoad";
import { strataApi, type NewService, type ServicePlan, type StrataService, type StrataView } from "./strata-api";
import "./services.css";

type Act = (what: string, run: () => Promise<unknown>, done?: string) => Promise<void>;

const TONE: Record<string, BadgeTone> = { ready: "ok", starting: "accent", stopped: "neutral" };
const WORD: Record<string, string> = { ready: "Running", starting: "Starting", stopped: "Stopped", failed: "Failed" };
const CONTEXTS = [32768, 65536, 131072, 262144];
const POLL_MS = 3000;

function ServiceRow({ s, busy, onAsk, act }: { s: StrataService; busy: boolean; onAsk: () => void; act: Act }) {
  const up = s.state !== "stopped" && s.state !== "failed";
  const facts = [s.model, s.context ? `${Math.round(s.context / 1024)}k window` : "", s.port ? `port ${s.port}` : ""].filter(Boolean).join(", ");
  return (
    <li className="lm-service" data-service={s.id}>
      <div>
        <strong>{s.name}</strong> <Badge tone={s.missing.length > 0 ? "bad" : (TONE[s.state] ?? "bad")}>{s.missing.length > 0 ? "Files missing" : (WORD[s.state] ?? s.state)}</Badge>
        <p className="hint">{facts}</p>
        {s.missing.length > 0 && <p className="ui-inline-bad">Gone from the disk: {s.missing.join(", ")}. KAgent switched its model off in Settings, Models.</p>}
      </div>
      <div className="lm-actions">
        {!up && (
          <button type="button" className="primary" disabled={busy || s.missing.length > 0} onClick={() => void act("Start", () => strataApi.start(s.id), "Strata is starting: about half a minute")}>
            Start
          </button>
        )}
        {up && (
          <>
            <button type="button" disabled={busy || s.state !== "ready"} title="The model leaves RAM and the graphics card; the next request loads it again" onClick={() => void act("Free memory", () => strataApi.free(s.id), `${s.model} is out of memory`)}>
              Free memory
            </button>
            <button type="button" disabled={busy} onClick={() => void act("Restart", () => strataApi.restart(s.id), "Strata is restarting")}>
              Restart
            </button>
            <button type="button" disabled={busy} onClick={onAsk}>
              Stop
            </button>
          </>
        )}
      </div>
    </li>
  );
}

function AddFile({ busy, act }: { busy: boolean; act: Act }) {
  const [draft, setDraft] = useState<NewService>({ path: "", name: "", context: CONTEXTS[0] });
  const [plan, setPlan] = useState<ServicePlan | null>(null);
  const look = (e: FormEvent) => {
    e.preventDefault();
    void act("Check", async () => setPlan(await strataApi.plan(draft)));
  };
  return (
    <form onSubmit={look} className="lm-add-service">
      <Field label="Model file or folder" hint="The full path of a .gguf or .strata file, or a folder with one, of a model Strata can run. It is used where it is.">
        <input type="text" value={draft.path} placeholder="/home/me/models/model.gguf" onChange={(e) => setDraft({ ...draft, path: e.target.value })} />
      </Field>
      <Field label="Name">
        <input type="text" value={draft.name} maxLength={40} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
      </Field>
      <Field label="Window" group hint="How much text it remembers at once. A larger one needs more memory.">
        <Select aria-label="Window" value={String(draft.context)} onChange={(e) => setDraft({ ...draft, context: Number(e.target.value) })}>
          {CONTEXTS.map((c) => (
            <option key={c} value={String(c)}>{`${c / 1024}k`}</option>
          ))}
        </Select>
      </Field>
      <button type="submit" disabled={busy || !draft.path.trim() || !draft.name.trim()}>
        Check and add
      </button>
      <p className="hint">Strata reads the whole file to check it: about a second for each GB. Nothing is changed or downloaded before you confirm.</p>
      {plan && (
        <Confirm
          title={`Add ${draft.name}?`}
          body={`${plan.title}, on port ${plan.port}. ${plan.text} Strata then prepares it and starts it; the first start can take several minutes.`}
          confirmLabel={plan.downloadGb > 0 ? `Download ${plan.downloadGb} GB and start` : "Add and start"}
          onCancel={() => setPlan(null)}
          onConfirm={() => {
            const gb = plan.downloadGb;
            setPlan(null);
            void act("Add", () => strataApi.add(draft, gb), "Strata is preparing it");
          }}
        />
      )}
    </form>
  );
}

export default function StrataServices({ busy, act, onChanged }: { busy: boolean; act: Act; onChanged: () => void }) {
  const load = useLoad<StrataView>(strataApi.view, []);
  const { reload } = load;
  const [stopping, setStopping] = useState<StrataService | null>(null);
  const op = load.data?.op ?? null;
  const going = !!op?.running || !!load.data?.services.some((s) => s.state === "starting");
  // While something starts: asked again; the page's own card is read once more when it ended.
  const was = useRef(false);
  useEffect(() => {
    if (was.current && !going) onChanged();
    was.current = going;
    if (!going) return;
    const t = setInterval(reload, POLL_MS);
    return () => clearInterval(t);
  }, [going, reload, onChanged]);
  const doing: Act = async (what, run, done) => {
    await act(what, run, done);
    reload();
  };
  const off = busy || going;
  return (
    <>
      <GroupCard title="Services" description="Each saved service is one model with its own settings. One runs at a time: they share the graphics card.">
        <CardState load={load}>
          {op?.running && <p className="hint" role="status">Working: {op.what} of {op.service.replace(/^launch-/, "")}</p>}
          {op?.error && <p className="ui-inline-bad" role="alert">{op.error}</p>}
          {load.data?.services.length === 0 && <p className="hint">No service yet. Add a model file below, or run strata launch in a terminal.</p>}
          <ul className="lm-services">
            {load.data?.services.map((s) => <ServiceRow key={s.id} s={s} busy={off} act={doing} onAsk={() => setStopping(s)} />)}
          </ul>
        </CardState>
      </GroupCard>
      <GroupCard title="Add a downloaded model">
        <AddFile busy={off} act={doing} />
      </GroupCard>
      {stopping && (
        <Confirm
          title={`Stop ${stopping.name}?`}
          body="The model leaves memory, and an answer that is being written now may be cut off. Start it here again when you need it."
          confirmLabel="Stop"
          onCancel={() => setStopping(null)}
          onConfirm={() => {
            const id = stopping.id;
            setStopping(null);
            void doing("Stop", () => strataApi.stop(id), "Strata is stopped");
          }}
        />
      )}
    </>
  );
}
