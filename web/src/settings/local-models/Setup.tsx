// Set up llama.cpp (local-models.md section 13F.9): KAgent fetches the official build for this machine on the owner's click.
// The plan is read first and said in words; nothing is sent before Confirm, and the request carries only the plan id and the tick.
// Everything from the API (programs, units, commands, reasons, errors) is shown as text only.
import { useCallback, useEffect, useState } from "react";
import { events } from "../../events";
import { Badge, Confirm, GroupCard, Toggle } from "../ui";
import { size } from "./api";
import type { Download } from "./library-api";
import { setupApi, type ForeignServer, type RuntimeView, type SetupPlan, type SetupReport } from "./setup-api";

const MB = 1024 * 1024;

function why(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function Foreign({ list, note }: { list: ForeignServer[]; note: string | null }) {
  return (
    <div className="lm-setup-foreign" data-foreign={list.length}>
      <p className="hint">{note ?? "A llama-server that is not KAgent's is left alone: KAgent never stops, changes or asks it anything."}</p>
      {list.map((f) => (
        <div key={f.pid} className="lm-setup-server" data-pid={f.pid}>
          <code>{f.program}</code>
          <span className="hint">
            pid {f.pid}, {f.ports.length > 0 ? `port ${f.ports.join(", ")}` : "no port"}
            {f.unit ? `, unit ${f.unit}` : ""}
            {typeof f.vramMb === "number" ? `, holds ${size(f.vramMb)} of graphics memory` : ""}
          </span>
          <p className="hint">
            KAgent leaves it alone and sends it nothing. If you need its graphics memory, stop it yourself by running this in a terminal (KAgent never runs it): <code>{f.stop}</code>
          </p>
        </div>
      ))}
    </div>
  );
}

function PlanView({ p }: { p: SetupPlan }) {
  const total = p.assets.reduce((s, a) => s + a.size, 0) / MB;
  return (
    <div className="lm-setup-plan" data-tag={p.tag} data-plan={p.planId ?? ""}>
      {p.backend && (
        <>
          <p>
            Build <code>{p.tag}</code>, <b>{p.backend}</b>: <span>{p.why}</span>
          </p>
          <ul className="lm-setup-assets" aria-label="Files to download">
            {p.assets.map((a) => (
              <li key={a.name}>
                <code>{a.name}</code> <span className="hint">{size(a.sizeMb)}</span>
              </li>
            ))}
          </ul>
          <p className="hint">
            {size(total)} from <code>{p.host}</code>. They go to <code>{p.folder}</code> once unpacked and proven. Disk: {p.diskNeededMb !== null ? size(p.diskNeededMb) : "?"} needed, {p.diskFreeMb !== null ? `${size(p.diskFreeMb)} free` : "free space unknown"}.
          </p>
          <p className="hint" data-pinned={p.pinned ? "1" : "0"}>
            {p.pinned ? "pinned by KAgent" : (p.digestNote ?? "digest from GitHub, not pinned by KAgent")}
          </p>
        </>
      )}
      {p.stop && (
        <p className="lm-error" role="alert" data-stop>
          {p.stop}
        </p>
      )}
      <Foreign list={p.foreign} note={p.foreignNote} />
      {p.loadTestNote && (
        <p className="hint" data-load-note>
          {p.loadTestNote}
        </p>
      )}
    </div>
  );
}

function Report({ r }: { r: SetupReport }) {
  return (
    <div className="lm-setup-report" aria-label="What the setup did">
      <p>
        Installed <code>{r.build.tag}</code> ({r.build.backend}).
      </p>
      <p className="hint" data-router={r.router?.state ?? ""}>
        Router: {r.router ? r.router.state : "not started"}
        {r.router?.why ? `: ${r.router.why}` : ""}
      </p>
      {r.loadTest && (
        <p className="hint" data-load={r.loadTest.result}>
          Load test: {r.loadTest.result}
          {r.loadTest.model ? ` (${r.loadTest.model})` : ""}
          {r.loadTest.why ? `: ${r.loadTest.why}` : ""}
        </p>
      )}
      <p className="hint">{r.routerAtStart ? "The router starts with KAgent." : "The router starts at the first local request."}</p>
      {r.note && <p className="hint">{r.note}</p>}
    </div>
  );
}

type Ask = null | "setup" | "update" | "rollback" | "remove";

export default function Setup({ downloads, onRuntime }: { downloads: Download[]; onRuntime?: (rt: RuntimeView) => void }) {
  const [rt, setRt] = useState<RuntimeView | null>(null);
  const [plan, setPlan] = useState<SetupPlan | null>(null);
  const [newer, setNewer] = useState<SetupPlan | null>(null);
  const [tick, setTick] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [ask, setAsk] = useState<Ask>(null);

  const read = useCallback(() => {
    setupApi
      .runtime()
      .then((v) => {
        setRt(v);
        onRuntime?.(v);
      })
      .catch((e) => setError(`Read: ${why(e)}`));
    setupApi
      .plan()
      .then(setPlan)
      .catch(() => {});
  }, [onRuntime]);

  useEffect(() => {
    read();
    const off = events.on((ev) => {
      if (ev.type === "llamaSetupChanged") read();
    });
    return () => {
      off();
    };
  }, [read]);

  const act = (label: string, f: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    f()
      .then(() => read())
      .catch((e) => setError(`${label}: ${why(e)}`))
      .finally(() => setBusy(false));
  };

  const lookNewer = () => {
    setBusy(true);
    setError(null);
    setupApi
      .plan("newest")
      .then(setNewer)
      .catch((e) => setError(`Check for a newer build: ${why(e)}`))
      .finally(() => setBusy(false));
  };

  const rows = downloads.filter((d) => d.repo === "llama");
  const running = rt?.phase === "downloading" || rt?.phase === "installing";
  const installed = rt?.active ?? null;
  const shown = plan;
  const canSetUp = !!shown?.planId && !shown.stop && !running && !busy;
  const target = ask === "update" ? newer : shown;
  const newerUseful = newer && newer.planId && newer.tag !== installed?.tag;

  return (
    <GroupCard title="Set up llama.cpp" description="KAgent fetches the official llama-server for this machine from GitHub, checks it against its published SHA-256, unpacks it in its own folder and proves it runs. Only your click starts it.">
      <div className="lm-setup" aria-label="Set up llama.cpp" data-phase={rt?.phase ?? ""}>
        {error && (
          <p className="lm-error" role="alert">
            {error}
          </p>
        )}
        {installed && (
          <p data-installed={installed.tag}>
            KAgent's build: <code>{installed.tag}</code> <Badge tone="ok">{installed.backend}</Badge>
            {rt?.previous ? <span className="hint"> (earlier build: {rt.previous.tag})</span> : null}
          </p>
        )}
        {rt?.recordError && (
          <p className="lm-error" role="alert">
            {rt.recordError}
          </p>
        )}
        {rt?.phase === "failed" && (
          <p className="lm-error" role="alert" data-failed>
            {rt.error ?? "The last setup failed. Try again."}
          </p>
        )}
        {running && (
          <div className="lm-setup-progress" data-running={rt?.phase}>
            <p>{rt?.phase === "downloading" ? "Downloading the archives" : "Unpacking and proving the build"}...</p>
            {rows.map((d) => {
              const pct = d.sizeBytes > 0 ? Math.min(100, Math.round((d.doneBytes / d.sizeBytes) * 100)) : 0;
              return (
                <div key={d.id} className="lm-progress" role="progressbar" aria-label={`Download of ${d.file}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
                  <span style={{ width: `${pct}%` }} />
                </div>
              );
            })}
          </div>
        )}
        {!installed && shown && <PlanView p={shown} />}
        {installed && <Foreign list={rt?.foreign ?? []} note={shown?.foreignNote ?? null} />}
        {rt?.report && !running && <Report r={rt.report} />}
        {!installed && (
          <Toggle checked={tick} onChange={setTick} label="Start the router with KAgent (models.routerAtStart)" />
        )}
        <div className="lm-setup-actions">
          {!installed && (
            <button type="button" className="primary" disabled={!canSetUp} onClick={() => setAsk("setup")}>
              Set up llama.cpp
            </button>
          )}
          {installed && (
            <button type="button" disabled={busy || running} onClick={lookNewer}>
              Check for a newer build
            </button>
          )}
          {installed && newerUseful && (
            <button type="button" className="primary" disabled={busy || running || !!newer.stop} onClick={() => setAsk("update")}>
              Update to {newer.tag}
            </button>
          )}
          {installed && rt?.previous && (
            <button type="button" disabled={busy || running} onClick={() => setAsk("rollback")}>
              Roll back to {rt.previous.tag}
            </button>
          )}
          {(installed || rt?.source === "kagent") && (
            <button type="button" className="danger" disabled={busy || running} onClick={() => setAsk("remove")}>
              Remove
            </button>
          )}
        </div>
        {newer && installed && newer.tag === installed.tag && <p className="hint">KAgent's build is the newest one GitHub lists.</p>}
        {newer && newerUseful && <PlanView p={newer} />}
      </div>
      {ask === "setup" && shown?.planId && (
        <Confirm
          title="Set up llama.cpp?"
          body={`KAgent downloads ${shown.assets.map((a) => a.name).join(" and ")} from ${shown.host}, checks them, unpacks them into ${shown.folder} and starts its own router once to try it. It writes installed.json there${tick ? " and turns on models.routerAtStart" : ""}. A llama-server of your own is not touched.${shown.loadTestNote ? ` ${shown.loadTestNote}` : ""}`}
          confirmLabel="Set up"
          onCancel={() => setAsk(null)}
          onConfirm={() => {
            const id = shown.planId as string;
            setAsk(null);
            act("Set up", () => setupApi.apply(id, tick));
          }}
        />
      )}
      {ask === "update" && target?.planId && (
        <Confirm
          title={`Update to ${target.tag}?`}
          body={`KAgent's router stops first, so a running local chat ends. ${target.assets.map((a) => a.name).join(" and ")} come from ${target.host}; the earlier build is kept for Roll back. ${target.pinned ? "" : "The digest comes from GitHub, not pinned by KAgent."}`}
          confirmLabel="Update"
          onCancel={() => setAsk(null)}
          onConfirm={() => {
            const id = target.planId as string;
            setAsk(null);
            setNewer(null);
            act("Update", () => setupApi.apply(id, false));
          }}
        />
      )}
      {ask === "rollback" && rt?.previous && (
        <Confirm
          title={`Roll back to ${rt.previous.tag}?`}
          body="KAgent's router stops, so a running chat with a local model ends. The earlier build becomes the active one after it is checked again, and the router starts again if it ran."
          confirmLabel="Roll back"
          onCancel={() => setAsk(null)}
          onConfirm={() => {
            setAsk(null);
            act("Roll back", () => setupApi.rollback());
          }}
        />
      )}
      {ask === "remove" && (
        <Confirm
          title="Remove KAgent's llama.cpp?"
          body="KAgent's router stops, so a running chat with a local model ends. The builds, the staging folder and installed.json under KAgent's llama folder are removed. A llama-server on your PATH, your own server and your models are not touched."
          confirmLabel="Remove"
          danger
          onCancel={() => setAsk(null)}
          onConfirm={() => {
            setAsk(null);
            act("Remove", () => setupApi.remove());
          }}
        />
      )}
    </GroupCard>
  );
}
