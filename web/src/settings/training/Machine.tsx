// What the training stands on (training.md sections 6, 9, 10): the sandbox of the validator, the toolchain, the environment of the trainer and its one
// click, and the night window.
import { useState } from "react";
import { Badge, Field, GroupCard, Row } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";
import { trainingApi, type Overview } from "./api";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));
const time = (t: string) => /^([01]\d|2[0-3]):[0-5]\d$/.test(t);

export default function Machine({ view, onChange }: { view: Overview; onChange: () => void }) {
  const { save } = useSettingPatch();
  const [error, setError] = useState<string | null>(null);
  const v = view.validator;
  const env = view.env;
  const [from, setFrom, fromDirty] = useDraft(view.window.from);
  const [to, setTo, toDirty] = useDraft(view.window.to);
  const act = (f: () => Promise<unknown>) => {
    setError(null);
    f()
      .then(onChange)
      .catch((e: unknown) => {
        setError(reason(e));
      });
  };
  return (
    <>
      <GroupCard title="The machine" description="Teacher-written code is run to check it. It runs in a sandbox with no network, or not at all.">
        <Row label="Sandbox" hint="Each sample is checked with no network, a private folder, a time limit and limits on memory and processes.">
          <div className="tr-cell" data-testid="sandbox">
            {v.sandbox.mechanism ? <Badge tone="ok">{v.sandbox.mechanism}</Badge> : <Badge tone="bad">none</Badge>}
            {v.sandbox.mechanism && <span className="hint">{v.sandbox.scope ? "with a systemd scope for memory and process limits" : "limits by the process only (no systemd user scope)"}</span>}
            {v.sandbox.missing && <span className="ui-inline-bad">{v.sandbox.missing}</span>}
          </div>
        </Row>
        <Row label="Rust toolchain" hint="`cargo check`, `cargo clippy -- -D warnings` and `cargo test`, offline. A sample is never accepted without them.">
          <div className="tr-cell" data-testid="toolchain">
            {v.cargo ? <Badge tone="ok">cargo found</Badge> : <Badge tone="bad">no cargo</Badge>}
            {v.cargo && (v.cargo.clippy ? <Badge tone="ok">clippy</Badge> : <Badge tone={v.requireClippy ? "bad" : "warn"}>{v.requireClippy ? "no clippy: samples are skipped" : "no clippy: not required"}</Badge>)}
            {v.cargo && <span className="hint">{v.cargo.path}</span>}
            {v.cargoMissing && <span className="ui-inline-bad">{v.cargoMissing}</span>}
          </div>
        </Row>
        <Row label="Training environment" hint={`A Python environment under the data folder, made when you press the button: ${env.packages.join(", ")} from ${env.from.join(", ")}, about ${env.sizeGb} GB. Nothing system-wide, no root. ${env.needs}`}>
          <div className="tr-cell" data-testid="env">
            <Badge tone={env.state === "ready" ? "ok" : env.state === "failed" ? "bad" : env.state === "running" ? "warn" : "neutral"}>{env.state === "none" ? "not set up" : env.state}</Badge>
            {env.state !== "ready" && env.state !== "running" && (
              <button className="primary" onClick={() => act(() => trainingApi.setupEnv())}>
                Set up the training environment
              </button>
            )}
            {env.state === "running" && <button onClick={() => act(() => trainingApi.cancelEnv())}>Stop the setup</button>}
            {env.error && <span className="ui-inline-bad">{env.error}</span>}
          </div>
        </Row>
        {env.state === "running" && env.tail.length > 0 && <pre className="tr-tail" aria-label="Setup output">{env.tail.join("\n")}</pre>}
        {error && <p className="ui-inline-bad">{error}</p>}
      </GroupCard>
      <GroupCard title="Night window" description="A run set to wait for the night trains only inside it, and only when no local model is loaded. Starting a run with Now ignores the window.">
        <form
          className="ui-form"
          onSubmit={(e) => {
            e.preventDefault();
            if ((fromDirty || toDirty) && time(from) && time(to)) void save("training", { windowFrom: from, windowTo: to }).then(onChange);
          }}
        >
          <div className="tr-times">
            <Field label="From" hint="HH:MM">
              <input aria-label="Window from" value={from} onChange={(e) => setFrom(e.target.value)} maxLength={5} />
            </Field>
            <Field label="To" hint="HH:MM">
              <input aria-label="Window to" value={to} onChange={(e) => setTo(e.target.value)} maxLength={5} />
            </Field>
          </div>
          <div className="row">
            <button className="primary" type="submit" disabled={!(fromDirty || toDirty) || !time(from) || !time(to)}>
              Save window
            </button>
            <span className="hint">{view.card.inWindow ? "It is inside the window now." : "It is outside the window now."} {view.card.loaded.length > 0 ? `In use on the card: ${view.card.loaded.join(", ")}.` : "No local model is loaded."}</span>
          </div>
        </form>
      </GroupCard>
    </>
  );
}
