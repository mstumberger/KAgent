// Routes (routes.md section 9): ordered lists of models for a job. A card per route with its entries and what each is now;
// the first entry that can answer answers, the next takes over on a limit or a failure. Saved as you change them: one
// `PUT /api/settings {"routing": {"routes": {<name>: ...}}}` each (a null removes the route).
import { useState } from "react";
import type { ProviderView } from "../../../api";
import ChooserField from "../../../components/chooser/ChooserField";
import type { PickerModel } from "../../../picker";
import { entryLabel, type RouteJob, type RouteView } from "../../../routes";
import Select from "../../Select";
import { Badge, Confirm, GroupCard, type BadgeTone } from "../../ui";
import { useSettingPatch } from "../../useSettingPatch";
import "./routes.css";

type Entry = { model: string; credential: string | null };

const TONE: Record<string, BadgeTone> = { ready: "ok", cooling: "warn", out: "bad", "kept for you": "warn", "no key": "warn", "switched off": "neutral" };
const NAME = /^[A-Za-z0-9._-]{1,32}$/;

/** What a route is saved as. */
const body = (job: RouteJob, entries: Entry[]) => ({ job, entries: entries.map((e) => (e.credential ? e : { model: e.model })) });

function EntryRow({ e, i, last, credentials, onMove, onCredential, onRemove }: { e: RouteView["entries"][number]; i: number; last: boolean; credentials: string[]; onMove: (to: number) => void; onCredential: (name: string | null) => void; onRemove: () => void }) {
  return (
    <li className="rt-entry" data-state={e.state} data-model={e.model}>
      <span className="rt-n">{i + 1}</span>
      <span className="rt-label">{entryLabel(e)}</span>
      <Badge tone={TONE[e.state] ?? "neutral"}>{e.state}</Badge>
      {e.why && <span className="rt-why">{e.why}</span>}
      {credentials.length > 0 && (
        <Select aria-label={`Key of entry ${i + 1}`} value={e.credential ?? ""} onChange={(ev) => onCredential(ev.target.value || null)}>
          <option value="">Default key</option>
          {credentials.map((c) => (
            <option key={c} value={c}>
              {c}
            </option>
          ))}
        </Select>
      )}
      <span className="rt-actions">
        <button type="button" aria-label={`Move entry ${i + 1} up`} disabled={i === 0} onClick={() => onMove(i - 1)}>
          Up
        </button>
        <button type="button" aria-label={`Move entry ${i + 1} down`} disabled={last} onClick={() => onMove(i + 1)}>
          Down
        </button>
        <button type="button" aria-label={`Remove entry ${i + 1}`} onClick={onRemove}>
          Remove
        </button>
      </span>
    </li>
  );
}

function RouteBlock({ r, chat, providers, reload }: { r: RouteView; chat: PickerModel[]; providers: ProviderView[]; reload: () => void }) {
  const { save } = useSettingPatch();
  const [askDelete, setAskDelete] = useState(false);
  const entries: Entry[] = r.entries.map((e) => ({ model: e.model, credential: e.credential }));
  const models = r.job === "vision" ? chat.filter((m) => m.config.supportsImage) : chat;
  const put = async (next: Entry[]) => {
    if (await save("routing", { routes: { [r.name]: body(r.job, next) } })) reload();
  };
  const move = (from: number, to: number) => {
    const next = [...entries];
    next.splice(to, 0, ...next.splice(from, 1));
    void put(next);
  };
  const credentialsOf = (model: string) => (providers.find((p) => p.id === model.split("::")[0])?.credentials ?? []).map((c) => c.name);
  return (
    <section className="rt" data-route={r.name} aria-label={`Route ${r.name}`}>
      <header className="rt-head">
        <h4 className="rt-name">{r.name}</h4>
        <Badge tone="neutral">{r.job}</Badge>
        <code className="rt-ref">{r.ref}</code>
        <span className="spacer" />
        <button type="button" className="danger" onClick={() => setAskDelete(true)}>
          Delete route
        </button>
      </header>
      <ol className="rt-entries">
        {r.entries.map((e, i) => (
          <EntryRow
            key={`${e.model}/${e.credential ?? ""}`}
            e={e}
            i={i}
            last={i === r.entries.length - 1}
            credentials={credentialsOf(e.model)}
            onMove={(to) => move(i, to)}
            onCredential={(name) => void put(entries.map((x, j) => (j === i ? { ...x, credential: name } : x)))}
            onRemove={() => void put(entries.filter((_, j) => j !== i))}
          />
        ))}
      </ol>
      {r.entries.length < 8 ? (
        <div className="rt-add">
          <ChooserField ariaLabel={`Add a model to ${r.name}`} models={models} value="" none={{ label: "Add a model..." }} onChange={(ref) => ref && void put([...entries, { model: ref, credential: null }])} />
        </div>
      ) : (
        <span className="hint">A route holds at most 8 models.</span>
      )}
      {askDelete && (
        <Confirm
          title={`Delete route ${r.name}?`}
          body="A setting that names it has to be given another model first."
          confirmLabel="Delete"
          danger
          onCancel={() => setAskDelete(false)}
          onConfirm={() => {
            setAskDelete(false);
            void save("routing", { routes: { [r.name]: null } }).then((s) => s && reload());
          }}
        />
      )}
    </section>
  );
}

function NewRoute({ taken, chat, reload }: { taken: string[]; chat: PickerModel[]; reload: () => void }) {
  const { save, busy, error } = useSettingPatch();
  const [name, setName] = useState("");
  const [job, setJob] = useState<RouteJob>("chat");
  const [first, setFirst] = useState("");
  const models = job === "vision" ? chat.filter((m) => m.config.supportsImage) : chat;
  const nameOk = NAME.test(name) && !taken.includes(name);
  return (
    <form
      className="rt-new ui-form"
      aria-label="New route"
      onSubmit={(e) => {
        e.preventDefault();
        if (!nameOk || !first) return;
        void save("routing", { routes: { [name]: body(job, [{ model: first, credential: null }]) } }).then((s) => {
          if (!s) return;
          setName("");
          setFirst("");
          reload();
        });
      }}
    >
      <span className="ui-field-label">New route</span>
      <div className="row">
        <input aria-label="Route name" placeholder="name, for example main" value={name} maxLength={32} onChange={(e) => setName(e.target.value.trim())} />
        <Select aria-label="Job" value={job} onChange={(e) => (setJob(e.target.value as RouteJob), setFirst(""))}>
          <option value="chat">chat</option>
          <option value="vision">vision</option>
        </Select>
        <ChooserField ariaLabel="First model" models={models} value={first} none={{ label: "First model..." }} onChange={setFirst} />
        <button type="submit" className="primary" disabled={busy || !nameOk || !first}>
          Create route
        </button>
      </div>
      {name && !nameOk && <span className="ui-inline-bad">{taken.includes(name) ? "A route has that name." : "1 to 32 letters, digits, '.', '_' or '-'."}</span>}
      {error && <span className="ui-inline-bad">{error}</span>}
    </form>
  );
}

export default function RoutesCard({ routes, chat, providers, reload }: { routes: RouteView[]; chat: PickerModel[]; providers: ProviderView[]; reload: () => void }) {
  return (
    <GroupCard
      title="Routes"
      description="A route is an ordered list of models for a job. The first one that can answer answers; when a limit is reached or a provider fails, the next takes over, and it comes back by itself. It is for reliability and for keys that are yours to use: KAgent does not create accounts or rotate identities to multiply a free quota."
    >
      {routes.length === 0 && <p className="hint rt-empty">No route yet. Make one, then choose it in Model settings like a model.</p>}
      {routes.map((r) => (
        <RouteBlock key={r.name} r={r} chat={chat} providers={providers} reload={reload} />
      ))}
      <NewRoute taken={routes.map((r) => r.name)} chat={chat} reload={reload} />
    </GroupCard>
  );
}
